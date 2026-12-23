//! The connection and the session against a fake server that plays the recorded lines.

use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::Duration;

use agent_codex::rpc::RpcError;
use agent_codex::server::{AppServer, Approvals, Error, HistoryError, ServerConfig, StartOptions};
use agent_codex::session::{Answer, Approval, Decision, Event, Prompted, Session, What};
use hub_protocol::{Answers, ModEvent, Row};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};
use tokio::sync::mpsc::UnboundedReceiver;

const SESSION: &str = "session.jsonl";
const AGENTS: &str = "agents.jsonl";
const THREAD: &str = "01a2a089-d249-7fd1-93ea-3ca30782add4";
const CHILD: &str = "01a2a08b-20fd-7a01-8bf1-74b314aba38b";
const SLEEP_TURN: &str = "01a2a089-f404-77e3-bb94-52d93af5396c";

const WAIT: Duration = Duration::from_secs(5);

/// The message on line `n` of a fixture, counted from 1.
fn line(fixture: &str, n: usize) -> Value {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let line = text.lines().nth(n - 1).unwrap();
    serde_json::from_str::<Value>(line).unwrap()["msg"].take()
}

struct Fake {
    from: Lines<BufReader<ReadHalf<DuplexStream>>>,
    to: WriteHalf<DuplexStream>,
}

impl Fake {
    async fn recv(&mut self) -> Value {
        let line = tokio::time::timeout(WAIT, self.from.next_line())
            .await
            .expect("nothing from the client")
            .unwrap()
            .expect("the client closed");
        serde_json::from_str(&line).unwrap()
    }

    async fn closed(&mut self) {
        let line = tokio::time::timeout(WAIT, self.from.next_line())
            .await
            .expect("the client didn't close");
        assert_eq!(line.unwrap(), None);
    }

    async fn expect(&mut self, method: &str) -> Value {
        let message = self.recv().await;
        assert_eq!(message["method"], method, "{message}");
        message
    }

    async fn send(&mut self, message: &Value) {
        self.to
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn reply(&mut self, request: &Value, result: Value) {
        self.send(&json!({ "id": request["id"], "result": result }))
            .await;
    }

    /// Answers `request` with a recorded reply or error.
    async fn replay(&mut self, request: &Value, fixture: &str, n: usize) {
        let mut message = line(fixture, n);
        message["id"] = request["id"].clone();
        self.send(&message).await;
    }

    /// Sends the server's notifications and requests among the lines.
    async fn play(&mut self, fixture: &str, lines: RangeInclusive<usize>) {
        for n in lines {
            let message = line(fixture, n);
            let ours = message["method"].as_str().is_some_and(|m| {
                m.starts_with("item/")
                    || m.starts_with("turn/")
                    || m.starts_with("thread/")
                    || m.starts_with("serverRequest/")
                    || m.starts_with("account/")
            });
            let call = matches!(
                message["method"].as_str(),
                Some(
                    "turn/start"
                        | "turn/steer"
                        | "turn/interrupt"
                        | "thread/start"
                        | "thread/resume"
                        | "thread/list"
                        | "thread/compact/start"
                        | "account/rateLimits/read"
                )
            );
            if ours && !call {
                self.send(&message).await;
            }
        }
    }
}

async fn connect() -> (AppServer, Fake) {
    let (client, server) = tokio::io::duplex(1 << 20);
    let (reader, writer) = tokio::io::split(client);
    let (from, to) = tokio::io::split(server);
    let mut fake = Fake {
        from: BufReader::new(from).lines(),
        to,
    };
    let handshake = async {
        let initialize = fake.expect("initialize").await;
        assert_eq!(initialize["params"]["clientInfo"]["name"], "agent-codex");
        fake.replay(&initialize, SESSION, 2).await;
        fake.expect("initialized").await;
    };
    let (app, ()) = tokio::join!(AppServer::connect(reader, writer), handshake);
    (app.unwrap(), fake)
}

async fn start(app: &AppServer, fake: &mut Fake) -> (Session, UnboundedReceiver<Event>) {
    let options = StartOptions {
        cwd: Some("/tmp/scratch".into()),
        effort: Some("low".into()),
        approvals: Some(Approvals::Untrusted),
        ..StartOptions::default()
    };
    let server = async {
        let request = fake.expect("thread/start").await;
        assert_eq!(
            request["params"],
            json!({
                "cwd": "/tmp/scratch",
                "approvalPolicy": "untrusted",
                "config": {"model_reasoning_effort": "low"},
            })
        );
        fake.replay(&request, SESSION, 9).await;
    };
    let (session, ()) = tokio::join!(app.start(options), server);
    let (session, mut events) = session.unwrap();
    assert_eq!(session.thread_id(), THREAD);
    assert!(matches!(
        next(&mut events).await,
        Event::Settings { model, .. } if model == "gpt-6-luna"
    ));
    (session, events)
}

/// A prompt answered with the recorded reply on line `n`.
async fn prompt(session: &Session, fake: &mut Fake, fixture: &str, n: usize) -> Prompted {
    let server = async {
        let request = fake.expect("turn/start").await;
        assert_eq!(request["params"]["threadId"], THREAD);
        fake.replay(&request, fixture, n).await;
    };
    let (prompted, ()) = tokio::join!(session.prompt("go", &[]), server);
    prompted.unwrap()
}

async fn next(events: &mut UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(WAIT, events.recv())
        .await
        .expect("no event")
        .expect("the events ended")
}

/// The events up to the first that `last` picks, and that one.
async fn until(
    events: &mut UnboundedReceiver<Event>,
    last: impl Fn(&Event) -> bool,
) -> (Vec<Event>, Event) {
    let mut before = Vec::new();
    loop {
        let event = next(events).await;
        if last(&event) {
            return (before, event);
        }
        before.push(event);
    }
}

async fn approval(events: &mut UnboundedReceiver<Event>) -> (Vec<Event>, Approval) {
    let (before, event) = until(events, |e| matches!(e, Event::Approval(_))).await;
    let Event::Approval(approval) = event else {
        unreachable!()
    };
    (before, approval)
}

fn rows(events: &[Event]) -> Vec<&Row> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Hub(ModEvent::Row(row)) => Some(row),
            _ => None,
        })
        .collect()
}

async fn settle(events: &mut UnboundedReceiver<Event>, fake: &mut Fake) -> Vec<Event> {
    fake.send(&json!({"method": "thread/name/updated",
        "params": {"threadId": THREAD, "threadName": "marker"}}))
        .await;
    let (before, _) = until(
        events,
        |e| matches!(e, Event::Name(Some(name)) if name == "marker"),
    )
    .await;
    before
}

#[tokio::test]
async fn approvals_are_answered_once() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    let prompted = prompt(&session, &mut fake, SESSION, 13).await;
    assert!(!prompted.steered);

    fake.play(SESSION, 12..=20).await;
    let (before, command) = approval(&mut events).await;
    assert!(before.iter().any(
        |e| matches!(e, Event::Hub(ModEvent::TurnStart { agent_id: None, at_ms }) if *at_ms > 0)
    ));
    assert_eq!(rows(&before).len(), 2);
    assert_eq!(command.id, "0");
    assert!(matches!(
        &command.what,
        What::Command { command, cwd }
            if command == "touch made-by-shell && ls" && cwd == "/tmp/scratch"
    ));
    assert_eq!(
        command.decisions,
        [Decision::Accept, Decision::Decline, Decision::Cancel]
    );
    let refused = session
        .answer("0", Answer::Decision(Decision::AcceptForSession))
        .await;
    assert!(matches!(refused, Err(Error::WrongAnswer)));
    session
        .answer("0", Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    assert_eq!(
        fake.recv().await,
        json!({"id": 0, "result": {"decision": "accept"}})
    );
    let again = session
        .answer("0", Answer::Decision(Decision::Accept))
        .await;
    assert!(matches!(again, Err(Error::UnknownRequest)));

    fake.play(SESSION, 21..=29).await;
    let (before, change) = approval(&mut events).await;
    // Our own answer's `resolved` closes nothing.
    assert!(
        !before
            .iter()
            .any(|e| matches!(e, Event::RequestClosed { .. }))
    );
    assert!(before.iter().any(|e| matches!(e, Event::Context { .. })));
    assert!(before.iter().any(|e| matches!(e, Event::Limits(_))));
    let What::FileChange { changes } = &change.what else {
        panic!("{change:?}");
    };
    assert_eq!(changes[0].path, "/tmp/scratch/notes.txt");
    assert_eq!(change.decisions.len(), 4);
    session
        .answer(&change.id, Answer::Decision(Decision::Decline))
        .await
        .unwrap();
    // Nothing was sent for the second answer to the command.
    assert_eq!(
        fake.recv().await,
        json!({"id": 1, "result": {"decision": "decline"}})
    );

    fake.play(SESSION, 30..=44).await;
    let (before, _) = until(
        &mut events,
        |e| matches!(e, Event::Hub(ModEvent::TurnEnd { reason: Some(r), .. }) if r == "completed"),
    )
    .await;
    assert!(!rows(&before).is_empty());
}

#[tokio::test]
async fn a_prompt_during_a_turn_steers_and_an_interrupt_stops_it() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    // With nothing running nothing is sent.
    assert!(!session.interrupt().await.unwrap());

    let first = prompt(&session, &mut fake, SESSION, 46).await;
    assert_eq!(
        first,
        Prompted {
            turn_id: SLEEP_TURN.into(),
            steered: false
        }
    );
    let second = prompt(&session, &mut fake, SESSION, 46).await;
    assert!(second.steered);

    let server = async {
        let request = fake.expect("turn/interrupt").await;
        assert_eq!(
            request["params"],
            json!({"threadId": THREAD, "turnId": SLEEP_TURN})
        );
        fake.reply(&request, json!({})).await;
    };
    let (stopped, ()) = tokio::join!(session.interrupt(), server);
    assert!(stopped.unwrap());

    // The turn ended before the server saw the interrupt.
    let server = async {
        let request = fake.expect("turn/interrupt").await;
        fake.replay(&request, AGENTS, 123).await;
    };
    let (stopped, ()) = tokio::join!(session.interrupt(), server);
    assert!(!stopped.unwrap());

    fake.send(
        &json!({"method": "turn/completed", "params": {"threadId": THREAD,
        "turn": {"id": SLEEP_TURN, "status": "interrupted", "completedAt": 7}}}),
    )
    .await;
    let (before, _) = until(&mut events, |e| {
        matches!(e, Event::Hub(ModEvent::TurnEnd { reason: Some(r), at_ms: 7000, .. })
            if r == "aborted")
    })
    .await;
    assert_eq!(rows(&before)[0].uuid, format!("{SLEEP_TURN}/end"));
    assert!(!session.interrupt().await.unwrap());

    let server = async {
        let request = fake.expect("thread/compact/start").await;
        fake.reply(&request, json!({})).await;
        let request = fake.expect("thread/name/set").await;
        assert_eq!(request["params"]["name"], "new");
        fake.reply(&request, json!({})).await;
        let request = fake.expect("turn/start").await;
        assert_eq!(
            request["params"]["input"],
            json!([{"type": "localImage", "path": "/a.png"}])
        );
        fake.replay(&request, SESSION, 13).await;
    };
    let client = async {
        session.compact().await.unwrap();
        session.rename("new").await.unwrap();
        session
            .prompt("", &[PathBuf::from("/a.png")])
            .await
            .unwrap()
    };
    tokio::join!(client, server);
}

#[tokio::test]
async fn a_request_the_server_closes_takes_no_answer() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    fake.play(SESSION, 20..=20).await;
    let (_, command) = approval(&mut events).await;
    fake.play(SESSION, 22..=22).await;
    fake.send(&json!({"method": "serverRequest/resolved",
        "params": {"threadId": THREAD, "requestId": 0}}))
        .await;
    let (_, closed) = until(&mut events, |e| matches!(e, Event::RequestClosed { .. })).await;
    assert!(matches!(closed, Event::RequestClosed { id } if id == command.id));
    let late = session
        .answer(&command.id, Answer::Decision(Decision::Accept))
        .await;
    assert!(matches!(late, Err(Error::UnknownRequest)));
}

#[tokio::test]
async fn a_subagent_reports_on_the_same_session() {
    let (app, mut fake) = connect().await;
    let server = async {
        let request = fake.expect("thread/resume").await;
        assert_eq!(
            request["params"],
            json!({"threadId": THREAD, "excludeTurns": true})
        );
        fake.replay(&request, AGENTS, 6).await;
    };
    let (session, ()) = tokio::join!(app.resume(THREAD, StartOptions::default()), server);
    let (session, mut events) = session.unwrap();
    prompt(&session, &mut fake, AGENTS, 9).await;

    fake.play(AGENTS, 10..=40).await;
    let (_, change) = approval(&mut events).await;
    session
        .answer(&change.id, Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    fake.recv().await;

    fake.play(AGENTS, 41..=58).await;
    let (before, command) = approval(&mut events).await;
    assert_eq!(command.agent_id.as_deref(), Some(CHILD));
    assert!(matches!(&command.what, What::Command { command, .. } if command == "ls"));
    let agent = before
        .iter()
        .position(|e| matches!(e, Event::Hub(ModEvent::Agent(a)) if a.id == CHILD))
        .expect("no agent");
    let child_turn = before
        .iter()
        .position(|e| {
            matches!(e, Event::Hub(ModEvent::TurnStart { agent_id: Some(a), .. }) if a == CHILD)
        })
        .expect("no child turn");
    assert!(agent < child_turn);
    assert!(
        rows(&before)
            .iter()
            .any(|r| r.agent_id.as_deref() == Some(CHILD))
    );
    session
        .answer(&command.id, Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    assert_eq!(
        fake.recv().await,
        json!({"id": 1, "result": {"decision": "accept"}})
    );

    fake.play(AGENTS, 59..=89).await;
    let (before, _) = until(&mut events, |e| {
        matches!(e, Event::Hub(ModEvent::TurnEnd { agent_id: None, .. }))
    })
    .await;
    assert!(before.iter().any(|e| matches!(
        e,
        Event::Hub(ModEvent::AgentReport { agent_id, status, .. })
            if agent_id == CHILD && status == "completed"
    )));
    assert!(
        before
            .iter()
            .any(|e| matches!(e, Event::Hub(ModEvent::Agent(a)) if a.status == "completed"))
    );
}

#[tokio::test]
async fn an_unknown_model_or_effort_sends_no_settings() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    let server = async {
        let request = fake.expect("model/list").await;
        fake.replay(&request, SESSION, 5).await;
    };
    let (refused, ()) = tokio::join!(session.set_model("no-such-model"), server);
    let Err(Error::UnknownModel { known, .. }) = refused else {
        panic!("{refused:?}");
    };
    assert!(known.contains(&"gpt-6-luna".to_string()));

    let server = async {
        let request = fake.expect("model/list").await;
        fake.replay(&request, SESSION, 5).await;
    };
    let (refused, ()) = tokio::join!(session.set_effort("enormous"), server);
    assert!(matches!(refused, Err(Error::UnknownEffort { .. })));

    // The next thing sent is the known model's settings.
    let server = async {
        let request = fake.expect("model/list").await;
        fake.replay(&request, SESSION, 5).await;
        let request = fake.expect("thread/settings/update").await;
        assert_eq!(
            request["params"],
            json!({"threadId": THREAD, "model": "gpt-6.3-astra"})
        );
        fake.reply(&request, json!({})).await;
    };
    let (set, ()) = tokio::join!(session.set_model("gpt-6.3-astra"), server);
    set.unwrap();

    let mut settings = line(SESSION, 12);
    settings["params"]["threadSettings"]["effort"] = json!("high");
    fake.send(&settings).await;
    let (_, event) = until(&mut events, |e| matches!(e, Event::Settings { .. })).await;
    assert!(matches!(event, Event::Settings { effort: Some(e), .. } if e == "high"));
}

/// A turn of history with one message.
fn turn(id: &str) -> Value {
    json!({"id": id, "status": "completed", "items": [
        {"type": "agentMessage", "id": "m", "text": id, "startedAtMs": 1, "completedAtMs": 2},
    ]})
}

async fn page(
    app: &AppServer,
    fake: &mut Fake,
    before: Option<&str>,
    limit: usize,
    served: &[(Option<&str>, Value, Option<&str>)],
) -> Result<agent_codex::server::Page, HistoryError> {
    let server = async {
        for (cursor, turns, next) in served {
            let request = fake.expect("thread/turns/list").await;
            assert_eq!(request["params"]["cursor"].as_str(), *cursor);
            assert_eq!(request["params"]["sortDirection"], "desc");
            fake.reply(&request, json!({"data": turns, "nextCursor": next}))
                .await;
        }
    };
    let (page, ()) = tokio::join!(app.history(THREAD, before, limit), server);
    page
}

fn ids(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.uuid.as_str()).collect()
}

#[tokio::test]
async fn history_pages_back_from_the_cursor_it_kept() {
    let (app, mut fake) = connect().await;
    let newest = || json!([turn("t6"), turn("t5")]);
    let middle = || json!([turn("t4"), turn("t3")]);
    let oldest = || json!([turn("t2"), turn("t1")]);

    let first = page(
        &app,
        &mut fake,
        None,
        3,
        &[
            (None, newest(), Some("c1")),
            (Some("c1"), middle(), Some("c2")),
        ],
    )
    .await
    .unwrap();
    assert_eq!(ids(&first.rows), ["t4/m", "t5/m", "t6/m"]);
    assert!(!first.start);
    assert_eq!(first.rows[0].door, "history");

    // `t4` was seen in the page at `c1`.
    let second = page(
        &app,
        &mut fake,
        Some("t4/m"),
        2,
        &[
            (Some("c1"), middle(), Some("c2")),
            (Some("c2"), oldest(), None),
        ],
    )
    .await
    .unwrap();
    assert_eq!(ids(&second.rows), ["t2/m", "t3/m"]);
    assert!(!second.start);

    let last = page(
        &app,
        &mut fake,
        Some("t2/m"),
        2,
        &[(Some("c2"), oldest(), None)],
    )
    .await
    .unwrap();
    assert_eq!(ids(&last.rows), ["t1/m"]);
    assert!(last.start);

    let missing = page(
        &app,
        &mut fake,
        Some("t2/nope"),
        2,
        &[(Some("c2"), oldest(), None)],
    )
    .await;
    assert!(matches!(missing, Err(HistoryError::UnknownRow)));
    let missing = page(
        &app,
        &mut fake,
        Some("t9/m"),
        2,
        &[
            (None, newest(), Some("c1")),
            (Some("c1"), middle(), Some("c2")),
            (Some("c2"), oldest(), None),
        ],
    )
    .await;
    assert!(matches!(missing, Err(HistoryError::UnknownRow)));
}

#[tokio::test]
async fn history_of_a_running_turn_has_no_result_for_a_running_call() {
    let (app, mut fake) = connect().await;
    let command = |id: &str, completed: Value| {
        json!({"type": "commandExecution", "id": id, "command": "x", "status": "inProgress",
               "startedAtMs": 1, "completedAtMs": completed})
    };
    let turns = json!([
        {"id": "b", "status": "inProgress",
         "items": [command("done", json!(2)), command("running", Value::Null)]},
        {"id": "a", "status": "interrupted", "items": []},
    ]);
    let got = page(&app, &mut fake, None, 10, &[(None, turns, None)])
        .await
        .unwrap();
    assert_eq!(
        ids(&got.rows),
        ["a/end", "b/done", "b/done/result", "b/running"]
    );
    assert!(got.start);
}

#[tokio::test]
async fn questions_and_permissions() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    fake.send(
        &json!({"id": "q", "method": "item/tool/requestUserInput", "params": {
        "threadId": THREAD, "turnId": "t", "itemId": "i", "questions": [
            {"id": "colour", "header": "H", "question": "Which?",
             "options": [{"label": "red", "description": "warm"}]},
        ]}}),
    )
    .await;
    let (_, event) = until(&mut events, |e| matches!(e, Event::Question { .. })).await;
    let Event::Question { id, questions, .. } = event else {
        unreachable!()
    };
    assert_eq!(questions[0].question, "Which?");
    assert_eq!(questions[0].options[0].label, "red");
    let answers = Answers::from([("Which?".to_string(), "red".to_string())]);
    session.answer(&id, Answer::Answers(answers)).await.unwrap();
    assert_eq!(
        fake.recv().await,
        json!({"id": "q", "result": {"answers": {"colour": {"answers": ["red"]}}}})
    );

    let asked = json!({"network": {"enabled": true}, "fileSystem": null});
    for (request, decision, result) in [
        (
            7,
            Decision::AcceptForSession,
            json!({"permissions": {"network": {"enabled": true}}, "scope": "session"}),
        ),
        (
            8,
            Decision::Decline,
            json!({"permissions": {}, "scope": "turn"}),
        ),
    ] {
        fake.send(
            &json!({"id": request, "method": "item/permissions/requestApproval",
            "params": {"threadId": THREAD, "turnId": "t", "itemId": "i", "reason": "why",
                       "permissions": asked}}),
        )
        .await;
        let (_, permissions) = approval(&mut events).await;
        assert!(matches!(permissions.what, What::Permissions { .. }));
        assert_eq!(permissions.reason.as_deref(), Some("why"));
        session
            .answer(&permissions.id, Answer::Decision(decision))
            .await
            .unwrap();
        assert_eq!(fake.recv().await, json!({"id": request, "result": result}));
    }
}

#[tokio::test]
async fn cancelling_a_subagents_permissions_interrupts_its_turn() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    prompt(&session, &mut fake, SESSION, 13).await;
    fake.send(
        &json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "t",
        "item": {"type": "subAgentActivity", "id": "a", "kind": "started",
                 "agentThreadId": CHILD, "agentPath": "/root/c"}}}),
    )
    .await;
    fake.send(
        &json!({"id": 4, "method": "item/permissions/requestApproval",
        "params": {"threadId": CHILD, "turnId": "child-turn", "itemId": "i",
                   "permissions": {"network": {"enabled": true}}}}),
    )
    .await;
    let (_, permissions) = approval(&mut events).await;
    assert_eq!(permissions.agent_id.as_deref(), Some(CHILD));
    let server = async {
        assert_eq!(
            fake.recv().await,
            json!({"id": 4, "result": {"permissions": {}, "scope": "turn"}})
        );
        let request = fake.expect("turn/interrupt").await;
        assert_eq!(
            request["params"],
            json!({"threadId": CHILD, "turnId": "child-turn"})
        );
        fake.reply(&request, json!({})).await;
    };
    let answer = Answer::Decision(Decision::Cancel);
    let (cancelled, ()) = tokio::join!(session.answer(&permissions.id, answer), server);
    cancelled.unwrap();
}

#[tokio::test]
async fn requests_not_handled_are_refused() {
    let (app, mut fake) = connect().await;
    let (_session, mut events) = start(&app, &mut fake).await;
    for (id, method, thread) in [
        (1, "item/tool/call", THREAD),
        (2, "item/commandExecution/requestApproval", "another"),
    ] {
        fake.send(&json!({"id": id, "method": method, "params": {"threadId": thread}}))
            .await;
        let answer = fake.recv().await;
        assert_eq!(answer["id"], id);
        assert_eq!(answer["error"]["code"], -32601);
    }
    fake.send(&json!({"id": 3, "method": "mcpServer/elicitation/request",
        "params": {"threadId": THREAD}}))
        .await;
    assert_eq!(fake.recv().await["result"]["action"], "decline");
    // Neither a line that is no JSON nor another thread's event gets through.
    fake.to.write_all(b"not json\n").await.unwrap();
    fake.send(&json!({"method": "thread/name/updated",
        "params": {"threadId": "another", "threadName": "x"}}))
        .await;
    assert!(settle(&mut events, &mut fake).await.is_empty());
}

#[tokio::test]
async fn a_closed_stream_fails_the_calls_and_ends_the_sessions() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    let server = async {
        fake.expect("thread/compact/start").await;
        drop(fake);
    };
    let (compacted, ()) = tokio::join!(session.compact(), server);
    assert!(matches!(compacted, Err(Error::Rpc(RpcError::Closed))));
    assert!(matches!(next(&mut events).await, Event::Closed { .. }));
    assert!(app.is_closed());
    assert!(events.recv().await.is_none());
    assert!(matches!(
        app.limits().await,
        Err(Error::Rpc(RpcError::Closed))
    ));
}

#[tokio::test]
async fn closing_a_session_and_the_server() {
    let (app, mut fake) = connect().await;
    let (session, mut events) = start(&app, &mut fake).await;
    let server = async {
        let request = fake.expect("thread/unsubscribe").await;
        fake.replay(&request, SESSION, 135).await;
    };
    let (closed, ()) = tokio::join!(session.close(), server);
    closed.unwrap();
    assert!(events.recv().await.is_none());
    assert!(!app.is_closed());
    app.shutdown().await;
    assert!(app.is_closed());
    fake.closed().await;

    // The last clone dropped closes the stream as well.
    let (app, mut fake) = connect().await;
    let (session, events) = start(&app, &mut fake).await;
    drop((app, events));
    drop(session);
    fake.closed().await;
}

#[tokio::test]
async fn a_spawned_server_that_says_nothing_is_an_error() {
    let config = ServerConfig {
        program: "true".into(),
        args: Vec::new(),
    };
    let spawned = AppServer::spawn(&config).await;
    assert!(matches!(spawned, Err(Error::Rpc(RpcError::Closed))));
}

#[tokio::test]
async fn a_server_that_cannot_start_says_why() {
    let config = |script: &str| ServerConfig {
        program: "sh".to_string(),
        args: vec!["-c".to_string(), script.to_string()],
    };
    let failed = AppServer::spawn(&config("echo 'Error: a bad setting' >&2; exit 1")).await;
    let Err(Error::Exited(said)) = failed else {
        panic!("not an early end");
    };
    assert_eq!(said, "Error: a bad setting");
    let silent = AppServer::spawn(&config("exit 1")).await;
    assert!(matches!(silent, Err(Error::Rpc(RpcError::Closed))));
}
