//! The connection and the session against a fake pi that plays the recorded lines.

use std::collections::VecDeque;
use std::future::Future;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::pin::pin;
use std::time::Duration;

use agent_pi::pi::{Config, Pi, StartOptions};
use agent_pi::rpc::RpcError;
use agent_pi::session::{
    Answer, Approval, Decision, Error, Event, Interrupted, Level, Prompted, Session, When,
};
use claude_hub::protocol::{Answers, ModEvent, Row};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};
use tokio::sync::mpsc::UnboundedReceiver;

const WAIT: Duration = Duration::from_secs(5);
const MAIN: &str = "main.jsonl";
const STEER: &str = "steer.jsonl";
const STOP: &str = "stop.jsonl";
const DIALOGS: &str = "dialogs.jsonl";

fn lines(fixture: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The message on line `n` of a recording, counted from 1.
fn line(fixture: &str, n: usize) -> Value {
    lines(fixture)[n - 1]["msg"].take()
}

/// A recorded response's data.
fn data(fixture: &str, n: usize) -> Value {
    line(fixture, n)["data"].take()
}

struct Fake {
    from: Lines<BufReader<ReadHalf<DuplexStream>>>,
    to: WriteHalf<DuplexStream>,
    /// Read while waiting for something else.
    inbox: VecDeque<Value>,
    header: Value,
    /// The session's entries, of which pi has stored the first `stored`.
    entries: Vec<Value>,
    stored: usize,
    stats: Value,
    dir: TempDir,
}

impl Fake {
    fn file(&self) -> PathBuf {
        self.dir.path().join("session.jsonl")
    }

    fn store(&mut self, stored: usize) {
        self.stored = stored;
        let text: String = std::iter::once(&self.header)
            .chain(&self.entries[..stored])
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(self.file(), text).unwrap();
    }

    /// Stores up to the next entry that a message or a compaction makes.
    fn store_next(&mut self) {
        let made = ["message", "custom_message", "compaction"];
        let next = self.entries[self.stored..]
            .iter()
            .position(|e| made.iter().any(|t| e["type"] == *t));
        if let Some(next) = next {
            self.store(self.stored + next + 1);
        }
    }

    async fn write(&mut self, line: &str) {
        self.to
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn send(&mut self, message: &Value) {
        self.write(&message.to_string()).await;
    }

    async fn reply(&mut self, command: &Value, data: Value) {
        self.send(&json!({
            "id": command["id"], "type": "response", "command": command["type"],
            "success": true, "data": data,
        }))
        .await;
    }

    async fn refuse(&mut self, command: &Value, error: &str) {
        self.send(&json!({
            "id": command["id"], "type": "response", "command": command["type"],
            "success": false, "error": error,
        }))
        .await;
    }

    /// Answers the commands the fake can answer itself; keeps the others.
    async fn take(&mut self, line: Option<String>) {
        let message: Value = serde_json::from_str(&line.expect("the client closed")).unwrap();
        match message["type"].as_str() {
            Some("get_entries") => {
                let stored = &self.entries[..self.stored];
                let from = match message["since"].as_str() {
                    Some(since) => stored.iter().position(|e| e["id"] == since).map(|i| i + 1),
                    None => Some(0),
                };
                let Some(from) = from else {
                    return self.refuse(&message, "Entry not found").await;
                };
                let data = json!({
                    "entries": stored[from..],
                    "leafId": stored.last().map(|e| e["id"].clone()),
                });
                self.reply(&message, data).await;
            }
            Some("get_session_stats") => {
                let stats = self.stats.clone();
                self.reply(&message, stats).await;
            }
            _ => self.inbox.push_back(message),
        }
    }

    /// The next message that the fake doesn't answer itself.
    async fn recv(&mut self) -> Value {
        loop {
            if let Some(message) = self.inbox.pop_front() {
                return message;
            }
            let line = tokio::time::timeout(WAIT, self.from.next_line())
                .await
                .expect("nothing from the client")
                .unwrap();
            self.take(line).await;
        }
    }

    async fn expect(&mut self, command: &str) -> Value {
        let message = self.recv().await;
        assert_eq!(message["type"], command, "{message}");
        message
    }

    /// Waits for a command and answers none. The order of a call's command and those that events
    /// cause isn't fixed, so others are kept.
    async fn expect_raw(&mut self, command: &str) {
        loop {
            if let Some(at) = self.inbox.iter().position(|m| m["type"] == command) {
                self.inbox.remove(at);
                return;
            }
            let line = tokio::time::timeout(WAIT, self.from.next_line())
                .await
                .expect("nothing from the client")
                .unwrap()
                .expect("the client closed");
            self.inbox.push_back(serde_json::from_str(&line).unwrap());
        }
    }

    /// Runs `work`, answering meanwhile.
    async fn serving<T>(&mut self, work: impl Future<Output = T>) -> T {
        let mut work = pin!(work);
        let deadline = tokio::time::sleep(WAIT);
        let mut deadline = pin!(deadline);
        loop {
            tokio::select! {
                done = &mut work => return done,
                line = self.from.next_line() => self.take(line.unwrap()).await,
                () = &mut deadline => panic!("nothing happened"),
            }
        }
    }

    /// The events up to the first that `last` picks.
    async fn until(
        &mut self,
        events: &mut UnboundedReceiver<Event>,
        last: impl Fn(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = self.serving(events.recv()).await.expect("the events ended");
            let done = last(&event);
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    /// Sends the events pi wrote among the lines, storing each message's entry after it.
    async fn play(&mut self, fixture: &str, range: RangeInclusive<usize>) {
        let all = lines(fixture);
        for n in range {
            let line = &all[n - 1];
            let message = &line["msg"];
            if line["dir"] != "out" || message["type"] == "response" {
                continue;
            }
            self.send(message).await;
            if message["type"] == "message_end" || message["type"] == "compaction_end" {
                self.store_next();
            }
        }
    }
}

fn pair(fixture: &str, stored: usize) -> (Fake, DuplexStream) {
    let (client, server) = tokio::io::duplex(1 << 20);
    let (from, to) = tokio::io::split(server);
    let mut file = lines(fixture);
    let header = file.remove(0);
    let mut fake = Fake {
        from: BufReader::new(from).lines(),
        to,
        inbox: VecDeque::new(),
        header,
        entries: file,
        stored: 0,
        stats: data(MAIN, 52),
        dir: TempDir::new().unwrap(),
    };
    fake.store(stored);
    (fake, client)
}

fn state(fake: &Fake) -> Value {
    let mut state = data(MAIN, 8);
    state["sessionFile"] = json!(fake.file());
    state
}

/// Connects to a fake that holds the first `stored` entries of the session file, and takes the
/// opening events.
async fn open(fixture: &str, stored: usize) -> (Session, UnboundedReceiver<Event>, Fake) {
    let (mut fake, client) = pair(fixture, stored);
    let (reader, writer) = tokio::io::split(client);
    let handshake = async {
        let get_state = fake.expect("get_state").await;
        let state = state(&fake);
        fake.reply(&get_state, state).await;
        let commands = fake.expect("get_commands").await;
        fake.reply(&commands, data(DIALOGS, 14)).await;
        let line = fake.from.next_line().await.unwrap();
        fake.take(line).await;
    };
    let (connected, ()) = tokio::join!(Session::connect(reader, writer), handshake);
    let (session, mut events) = connected.unwrap();
    let opening = fake.until(&mut events, is_commands).await;
    assert_eq!(opening.len(), 2);
    (session, events, fake)
}

fn is_commands(event: &Event) -> bool {
    matches!(event, Event::Hub(ModEvent::SlashCommands { .. }))
}

fn is_turn_end(event: &Event) -> bool {
    matches!(event, Event::Hub(ModEvent::TurnEnd { .. }))
}

fn is_approval(event: &Event) -> bool {
    matches!(event, Event::Approval(_))
}

fn is_question(event: &Event) -> bool {
    matches!(event, Event::Question { .. })
}

fn is_closed_request(event: &Event) -> bool {
    matches!(event, Event::RequestClosed { .. })
}

/// What an event is, in a word.
fn kind(event: &Event) -> String {
    match event {
        Event::Hub(ModEvent::Row(row)) => format!("row {}", row.uuid),
        Event::Hub(ModEvent::TurnStart { .. }) => "start".into(),
        Event::Hub(ModEvent::TurnEnd { reason, .. }) => {
            format!("end {}", reason.as_deref().unwrap_or_default())
        }
        Event::Hub(ModEvent::SlashCommands { .. }) => "commands".into(),
        Event::Context(context) => format!("context {}", context.tokens),
        Event::Settings { .. } => "settings".into(),
        Event::Name(_) => "name".into(),
        Event::Approval(_) => "approval".into(),
        Event::Question { .. } => "question".into(),
        Event::RequestClosed { .. } => "closed request".into(),
        Event::Queue { .. } => "queue".into(),
        Event::Notice { .. } => "notice".into(),
        Event::Replaced { .. } => "replaced".into(),
        Event::Closed { .. } => "closed".into(),
        other => format!("{other:?}"),
    }
}

/// The events' kinds, without the notices.
fn kinds(events: &[Event]) -> Vec<String> {
    events.iter().map(kind).filter(|k| k != "notice").collect()
}

fn rows(events: &[Event]) -> Vec<Row> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Hub(ModEvent::Row(row)) => Some(row.clone()),
            _ => None,
        })
        .collect()
}

fn in_history(mut rows: Vec<Row>) -> Vec<Row> {
    for row in &mut rows {
        row.door = "history".into();
    }
    rows
}

fn approval(events: &[Event]) -> &Approval {
    match events.last() {
        Some(Event::Approval(approval)) => approval,
        other => panic!("no approval: {other:?}"),
    }
}

fn answers(question: &str, answer: &str) -> Answer {
    Answer::Answers(Answers::from([(question.into(), answer.into())]))
}

/// A prompt that the fake takes: the lines before the response, the response, the rest.
async fn prompt(
    session: &Session,
    fake: &mut Fake,
    fixture: &str,
    before: RangeInclusive<usize>,
    disposition: &str,
    after: RangeInclusive<usize>,
) -> Prompted {
    let send = session.prompt("go", &[], When::Steer);
    let take = async {
        let command = fake.expect("prompt").await;
        assert_eq!(command["message"], "go");
        assert_eq!(command["streamingBehavior"], "steer");
        fake.play(fixture, before).await;
        fake.reply(&command, json!({ "disposition": disposition }))
            .await;
        fake.play(fixture, after).await;
    };
    tokio::join!(send, take).0.unwrap()
}

#[tokio::test]
async fn the_opening_events_come_first() {
    let (mut fake, client) = pair("session-main.jsonl", 2);
    let (reader, writer) = tokio::io::split(client);
    let handshake = async {
        let get_state = fake.expect("get_state").await;
        // The `pi` wrapper's lines, and what pi says while it loads.
        fake.write("/nix/store/abc-pi/bin/pi\n1.4.0").await;
        fake.play(MAIN, 2..=7).await;
        let mut state = state(&fake);
        state["sessionName"] = json!("named");
        fake.reply(&get_state, state).await;
        let commands = fake.expect("get_commands").await;
        fake.reply(&commands, data(DIALOGS, 14)).await;
        let line = fake.from.next_line().await.unwrap();
        fake.take(line).await;
    };
    let (connected, ()) = tokio::join!(Session::connect(reader, writer), handshake);
    let (session, mut events) = connected.unwrap();
    assert_eq!(session.session_id(), "01a2a0bf-1edf-757e-9844-84c7d954d659");

    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(fake.serving(events.recv()).await.unwrap());
    }
    let [settings, name, commands, notice] = seen.as_slice() else {
        panic!("{seen:?}");
    };
    assert!(
        matches!(settings, Event::Settings { model, effort }
            if model.starts_with("llamacpp//models/") && effort.as_deref() == Some("low")),
        "{settings:?}"
    );
    assert!(matches!(name, Event::Name(Some(n)) if n == "named"));
    assert!(is_commands(commands));
    assert!(matches!(
        notice,
        Event::Notice { level: Level::Info, message } if message == "little-coder scaffold loaded"
    ));
}

#[tokio::test]
async fn two_prompts_with_their_approvals() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    let mut all = Vec::new();

    let started = prompt(&session, &mut fake, MAIN, 10..=10, "started", 12..=25).await;
    assert_eq!(started, Prompted::Started);
    let seen = fake.until(&mut events, is_question).await;
    // The call's row comes before its dialog.
    assert_eq!(
        kinds(&seen),
        ["start", "row 286b917d", "row 933b8a68", "question"]
    );
    let Some(Event::Question { id, question }) = seen.last() else {
        unreachable!();
    };
    assert_eq!(
        question.question,
        "About to write /work/notes.txt. Apply this change?"
    );
    assert_eq!(question.options.len(), 3);
    assert_eq!(question.extra["kind"], "select");
    all.extend(seen.clone());
    session
        .answer(id, answers(&question.question, "Apply"))
        .await
        .unwrap();
    let response = fake.expect("extension_ui_response").await;
    assert_eq!(response["id"], json!(id));
    assert_eq!(response["value"], "Apply");

    fake.play(MAIN, 27..=35).await;
    let seen = fake.until(&mut events, is_approval).await;
    // The reply for the result's message comes late here, so it brings the call's row too.
    assert_eq!(
        kinds(&seen),
        ["row cd6b246e", "row 6d36623c", "context 7324", "approval"]
    );
    let asked = approval(&seen);
    assert_eq!(
        asked.item_id.as_deref(),
        Some("G4QkAwSwoo61nsTY2Nfcj2tJWvONPd89")
    );
    assert_eq!(asked.message, "Execute this command?");
    assert_eq!(
        asked.decisions,
        [Decision::Accept, Decision::Decline, Decision::Cancel]
    );
    session
        .answer(&asked.id, Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    assert_eq!(
        fake.expect("extension_ui_response").await["confirmed"],
        true
    );
    all.extend(seen);

    fake.play(MAIN, 37..=48).await;
    let seen = fake.until(&mut events, is_turn_end).await;
    assert_eq!(
        kinds(&seen),
        [
            "row 3bbb8075",
            "row 6406915b",
            "context 7324",
            "context 7324",
            "end completed"
        ]
    );
    all.extend(seen);

    prompt(&session, &mut fake, MAIN, 54..=54, "started", 55..=63).await;
    let seen = fake.until(&mut events, is_approval).await;
    session
        .answer(&approval(&seen).id, Answer::Decision(Decision::Decline))
        .await
        .unwrap();
    assert_eq!(
        fake.expect("extension_ui_response").await["confirmed"],
        false
    );
    all.extend(seen);
    fake.play(MAIN, 64..=73).await;
    all.extend(fake.until(&mut events, is_turn_end).await);

    let live = rows(&all);
    assert_eq!(live.len(), 10);
    assert!(live.iter().all(|r| r.door == "little-coder"));
    let page = fake.serving(session.history(None, 100)).await.unwrap();
    assert!(page.start);
    assert_eq!(page.rows, in_history(live.clone()));

    // Without the file, the entries give the same.
    std::fs::remove_file(fake.file()).unwrap();
    let page = fake.serving(session.history(None, 100)).await.unwrap();
    assert_eq!(page.rows, in_history(live.clone()));
    let before = live[4].uuid.clone();
    let page = fake
        .serving(session.history(Some(&before), 2))
        .await
        .unwrap();
    assert_eq!(page.rows, in_history(live[2..4].to_vec()));
    assert!(!page.start);
    let unknown = fake.serving(session.history(Some("nothing"), 2)).await;
    assert!(matches!(unknown, Err(Error::History(_))), "{unknown:?}");
}

#[tokio::test]
async fn queued_prompts_share_the_turn() {
    // `steer.jsonl` resumes the session, whose first 19 entries are older.
    let (session, mut events, mut fake) = open("session-main.jsonl", 19).await;
    prompt(&session, &mut fake, STEER, 10..=10, "started", 12..=23).await;
    let mut all = fake.until(&mut events, is_approval).await;
    session
        .answer(&approval(&all).id, Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    fake.expect("extension_ui_response").await;
    fake.play(STEER, 25..=25).await;
    let queued = prompt(&session, &mut fake, STEER, 28..=28, "queued", 29..=29).await;
    assert_eq!(queued, Prompted::Queued);
    prompt(&session, &mut fake, STEER, 30..=30, "queued", 32..=52).await;
    all.extend(fake.until(&mut events, is_turn_end).await);

    let queues: Vec<(usize, usize)> = all
        .iter()
        .filter_map(|e| match e {
            Event::Queue {
                steering,
                follow_up,
            } => Some((steering.len(), follow_up.len())),
            _ => None,
        })
        .collect();
    assert_eq!(queues, [(1, 0), (1, 1), (0, 1), (0, 0)]);
    let kinds = kinds(&all);
    assert_eq!(kinds.iter().filter(|k| *k == "start").count(), 1);
    assert_eq!(kinds.iter().filter(|k| k.starts_with("end")).count(), 1);
    let ids: Vec<String> = rows(&all).iter().map(|r| r.uuid.clone()).collect();
    assert_eq!(
        ids,
        [
            "9bc98c90", "6e2eaf60", "a831e3de", "47441e43", "eae4f243", "7a9bb47d", "ce474afc"
        ]
    );
}

/// Takes an `interrupt`'s two commands, with nothing queued.
async fn take_interrupt(fake: &mut Fake) -> Value {
    let clear = fake.expect("clear_queue").await;
    fake.reply(&clear, json!({ "steering": [], "followUp": [] }))
        .await;
    fake.expect("abort").await
}

fn stopped() -> Interrupted {
    Interrupted::Stopped {
        dropped: Vec::new(),
    }
}

#[tokio::test]
async fn interrupts_and_a_compaction() {
    let (session, mut events, mut fake) = open("session-stop.jsonl", 2).await;
    assert_eq!(session.interrupt().await.unwrap(), Interrupted::NotBusy);
    // No usage yet: a context comes from the compaction alone.
    fake.stats = data(STOP, 93);
    let mut all = Vec::new();

    // A running command.
    prompt(&session, &mut fake, STOP, 10..=10, "started", 12..=25).await;
    let seen = fake.until(&mut events, is_approval).await;
    session
        .answer(&approval(&seen).id, Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    fake.expect("extension_ui_response").await;
    all.extend(seen);
    let take = async {
        let abort = take_interrupt(&mut fake).await;
        fake.play(STOP, 35..=47).await;
        fake.reply(&abort, Value::Null).await;
    };
    let (interrupted, ()) = tokio::join!(session.interrupt(), take);
    assert_eq!(interrupted.unwrap(), stopped());
    let seen = fake.until(&mut events, is_turn_end).await;
    assert_eq!(kinds(&seen).last().unwrap(), "end aborted");
    all.extend(seen);

    // An open dialog: pi answers `abort` only once it is cancelled.
    prompt(&session, &mut fake, STOP, 52..=52, "started", 53..=60).await;
    all.extend(fake.until(&mut events, is_approval).await);
    let take = async {
        let abort = take_interrupt(&mut fake).await;
        let response = fake.expect("extension_ui_response").await;
        assert_eq!(response["cancelled"], true);
        fake.play(STOP, 63..=72).await;
        fake.reply(&abort, Value::Null).await;
    };
    let (interrupted, ()) = tokio::join!(session.interrupt(), take);
    assert_eq!(interrupted.unwrap(), stopped());
    let seen = fake.until(&mut events, is_turn_end).await;
    assert_eq!(kinds(&seen)[0], "closed request");
    assert_eq!(kinds(&seen).last().unwrap(), "end aborted");
    all.extend(seen);

    // A response under way.
    prompt(&session, &mut fake, STOP, 75..=75, "started", 76..=80).await;
    all.extend(fake.until(&mut events, |e| kind(e) == "row 69e3afad").await);
    let take = async {
        let abort = take_interrupt(&mut fake).await;
        fake.play(STOP, 82..=85).await;
        fake.reply(&abort, Value::Null).await;
    };
    let (interrupted, ()) = tokio::join!(session.interrupt(), take);
    assert_eq!(interrupted.unwrap(), stopped());
    all.extend(fake.until(&mut events, is_turn_end).await);

    let take = async {
        let compact = fake.expect("compact").await;
        fake.play(STOP, 88..=90).await;
        fake.reply(&compact, data(STOP, 91)).await;
    };
    let (compacted, ()) = tokio::join!(session.compact(), take);
    compacted.unwrap();
    let seen = fake.until(&mut events, is_turn_end).await;
    assert_eq!(
        kinds(&seen),
        ["start", "row 084f4296", "context 5680", "end completed"]
    );
    assert!(seen.iter().any(|e| matches!(
        e,
        Event::Notice { level: Level::Error, message } if message.contains("compaction is in progress")
    )));
    all.extend(seen);

    prompt(&session, &mut fake, STOP, 95..=95, "started", 96..=104).await;
    all.extend(fake.until(&mut events, is_turn_end).await);

    let page = fake.serving(session.history(None, 100)).await.unwrap();
    assert_eq!(page.rows, in_history(rows(&all)));
    assert_eq!(page.rows.len(), 15);
}

/// Queues `text`, which pi takes into its list as `queued`.
async fn queue(
    session: &Session,
    fake: &mut Fake,
    text: &str,
    when: When,
    steering: &[&str],
    follow_up: &[&str],
) {
    let take = async {
        let command = fake.expect("prompt").await;
        fake.send(&json!({
            "type": "queue_update", "steering": steering, "followUp": follow_up,
        }))
        .await;
        fake.reply(&command, json!({ "disposition": "queued" }))
            .await;
    };
    let (queued, ()) = tokio::join!(session.prompt(text, &[], when), take);
    assert_eq!(queued.unwrap(), Prompted::Queued);
}

#[tokio::test]
async fn an_interrupt_gives_back_the_prompts_as_they_were_given() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    fake.send(&json!({ "type": "agent_start" })).await;
    fake.until(&mut events, |e| kind(e) == "start").await;
    queue(
        &session,
        &mut fake,
        "/skill x",
        When::Steer,
        &["expanded x"],
        &[],
    )
    .await;
    queue(
        &session,
        &mut fake,
        "same",
        When::FollowUp,
        &["expanded x"],
        &["same"],
    )
    .await;
    queue(
        &session,
        &mut fake,
        "same",
        When::FollowUp,
        &["expanded x"],
        &["same", "same"],
    )
    .await;

    let take = async {
        let clear = fake.expect("clear_queue").await;
        fake.send(&json!({ "type": "queue_update", "steering": [], "followUp": [] }))
            .await;
        let dropped = json!({
            "steering": ["expanded x"],
            "followUp": ["same", "same", "an extension's own"],
        });
        fake.reply(&clear, dropped).await;
        let abort = fake.expect("abort").await;
        // A dialog that opens before the reply is cancelled too.
        fake.send(&line(DIALOGS, 55)).await;
        let response = fake.expect("extension_ui_response").await;
        assert_eq!(response["cancelled"], true);
        fake.reply(&abort, Value::Null).await;
    };
    let (interrupted, ()) = tokio::join!(session.interrupt(), take);
    assert_eq!(
        interrupted.unwrap(),
        Interrupted::Stopped {
            dropped: vec!["/skill x".into(), "same".into(), "same".into()]
        }
    );
    let seen = fake.until(&mut events, is_closed_request).await;
    assert!(kinds(&seen).ends_with(&["approval".into(), "closed request".into()]));
    // After the reply, a dialog waits again.
    fake.send(&line(DIALOGS, 55)).await;
    let seen = fake.until(&mut events, is_approval).await;
    session
        .answer(&approval(&seen).id, Answer::Decision(Decision::Accept))
        .await
        .unwrap();
    assert_eq!(
        fake.expect("extension_ui_response").await["confirmed"],
        true
    );

    // The pairs go when the run settles.
    queue(&session, &mut fake, "/old", When::Steer, &["old"], &[]).await;
    fake.send(&json!({ "type": "agent_settled" })).await;
    fake.send(&json!({ "type": "agent_start" })).await;
    fake.until(&mut events, |e| kind(e) == "start").await;
    let take = async {
        let clear = fake.expect("clear_queue").await;
        fake.reply(&clear, json!({ "steering": ["old"], "followUp": [] }))
            .await;
        let abort = fake.expect("abort").await;
        fake.reply(&abort, Value::Null).await;
    };
    let (interrupted, ()) = tokio::join!(session.interrupt(), take);
    assert_eq!(interrupted.unwrap(), stopped());
}

#[tokio::test]
async fn an_interrupt_cancels_a_dialog_of_an_idle_session() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    fake.send(&line(DIALOGS, 55)).await;
    fake.until(&mut events, is_approval).await;
    let take = async {
        let abort = take_interrupt(&mut fake).await;
        let response = fake.expect("extension_ui_response").await;
        assert_eq!(response["cancelled"], true);
        fake.reply(&abort, Value::Null).await;
    };
    let (interrupted, ()) = tokio::join!(session.interrupt(), take);
    assert_eq!(interrupted.unwrap(), stopped());
    fake.until(&mut events, is_closed_request).await;
    assert_eq!(session.interrupt().await.unwrap(), Interrupted::NotBusy);
}

#[tokio::test]
async fn an_interrupt_its_caller_gave_up_still_aborts() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    fake.send(&json!({ "type": "agent_start" })).await;
    fake.until(&mut events, |e| kind(e) == "start").await;
    let clear = tokio::select! {
        _ = session.interrupt() => panic!("no reply was sent"),
        clear = fake.expect("clear_queue") => clear,
    };
    fake.reply(&clear, json!({ "steering": [], "followUp": [] }))
        .await;
    let abort = fake.expect("abort").await;
    fake.reply(&abort, Value::Null).await;
}

#[tokio::test]
async fn dialogs_and_their_answers() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;

    // A select: a wrong answer leaves it open.
    fake.send(&line(DIALOGS, 40)).await;
    let seen = fake.until(&mut events, is_question).await;
    let Some(Event::Question { id, question }) = seen.last() else {
        unreachable!();
    };
    assert_eq!(question.question, "Which one?");
    let labels: Vec<&str> = question.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(labels, ["Red", "Blue"]);
    let wrong = session.answer(id, answers("Which one?", "Green")).await;
    assert!(matches!(wrong, Err(Error::WrongAnswer)), "{wrong:?}");
    let wrong = session.answer(id, Answer::Decision(Decision::Accept)).await;
    assert!(matches!(wrong, Err(Error::WrongAnswer)), "{wrong:?}");
    session
        .answer(id, answers("Which one?", "Blue"))
        .await
        .unwrap();
    assert_eq!(
        fake.expect("extension_ui_response").await,
        line(DIALOGS, 41)
    );
    let again = session.answer(id, answers("Which one?", "Blue")).await;
    assert!(matches!(again, Err(Error::UnknownRequest)), "{again:?}");
    fake.send(&line(DIALOGS, 42)).await;

    // An input and an editor take any text.
    for (asked, answered, key, value) in [
        (45, 46, "placeholder", "type here"),
        (50, 51, "prefill", "one\ntwo"),
    ] {
        fake.send(&line(DIALOGS, asked)).await;
        let seen = fake.until(&mut events, is_question).await;
        let Some(Event::Question { id, question }) = seen.last() else {
            unreachable!();
        };
        assert_eq!(question.extra[key], value);
        assert!(question.options.is_empty());
        let response = line(DIALOGS, answered);
        let text = response["value"].as_str().unwrap();
        session
            .answer(id, answers(&question.question, text))
            .await
            .unwrap();
        assert_eq!(fake.expect("extension_ui_response").await, response);
    }

    // No answer cancels.
    fake.send(&line(DIALOGS, 60)).await;
    let seen = fake.until(&mut events, is_question).await;
    let Some(Event::Question { id, .. }) = seen.last() else {
        unreachable!();
    };
    session
        .answer(id, Answer::Answers(Answers::new()))
        .await
        .unwrap();
    assert_eq!(
        fake.expect("extension_ui_response").await,
        line(DIALOGS, 61)
    );

    // A confirm.
    for (decision, confirmed) in [(Decision::Accept, true), (Decision::Decline, false)] {
        fake.send(&line(DIALOGS, 55)).await;
        let seen = fake.until(&mut events, is_approval).await;
        let asked = approval(&seen);
        assert_eq!(asked.title, "Sure?");
        assert_eq!(asked.item_id, None);
        let wrong = session.answer(&asked.id, answers("Sure?", "yes")).await;
        assert!(matches!(wrong, Err(Error::WrongAnswer)), "{wrong:?}");
        session
            .answer(&asked.id, Answer::Decision(decision))
            .await
            .unwrap();
        let response = fake.expect("extension_ui_response").await;
        assert_eq!(response["confirmed"], confirmed);
    }

    // Cancel declines and stops the turn.
    fake.send(&json!({ "type": "agent_start" })).await;
    fake.send(&line(DIALOGS, 55)).await;
    let seen = fake.until(&mut events, is_approval).await;
    let cancel = session.answer(&approval(&seen).id, Answer::Decision(Decision::Cancel));
    let take = async {
        let response = fake.expect("extension_ui_response").await;
        assert_eq!(response["confirmed"], false);
        let abort = take_interrupt(&mut fake).await;
        fake.reply(&abort, Value::Null).await;
    };
    let (cancelled, ()) = tokio::join!(cancel, take);
    cancelled.unwrap();

    // Pi gives a dialog up without a word.
    let mut timed = line(DIALOGS, 65);
    timed["timeout"] = json!(20);
    fake.send(&timed).await;
    let seen = fake.until(&mut events, is_closed_request).await;
    assert_eq!(kinds(&seen), ["question", "closed request"]);
    let id = timed["id"].as_str().unwrap();
    let late = session.answer(id, answers("Quick?", "Yes")).await;
    assert!(matches!(late, Err(Error::UnknownRequest)), "{late:?}");

    fake.send(&line(MAIN, 3)).await;
    fake.send(&json!({
        "type": "extension_error", "extensionPath": "x", "event": "e", "error": "boom",
    }))
    .await;
    let seen = fake
        .until(&mut events, |e| matches!(e, Event::Notice { .. }))
        .await;
    assert!(matches!(
        seen.as_slice(),
        [Event::Notice { level: Level::Error, message }] if message == "boom"
    ));
}

#[tokio::test]
async fn clear_replaces_the_session() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    let old = session.session_id();

    // A command that leaves the session as it is.
    let take = async {
        let command = fake.expect("prompt").await;
        fake.reply(&command, json!({ "disposition": "handled" }))
            .await;
        let get_state = fake.expect("get_state").await;
        let state = state(&fake);
        fake.reply(&get_state, state).await;
    };
    let (handled, ()) = tokio::join!(session.prompt("/x", &[], When::Steer), take);
    assert_eq!(handled.unwrap(), Prompted::Handled);

    fake.send(&line(DIALOGS, 55)).await;
    fake.until(&mut events, is_approval).await;
    // The caller gives up before the reply.
    let command = tokio::select! {
        _ = session.prompt("/clear", &[], When::Steer) => panic!("no reply was sent"),
        command = fake.expect("prompt") => command,
    };
    fake.play(DIALOGS, 72..=72).await;
    fake.reply(&command, json!({ "disposition": "handled" }))
        .await;
    let get_state = fake.expect("get_state").await;
    fake.entries = lines("session-stop.jsonl")[1..].to_vec();
    fake.stored = 4;
    let new = data(DIALOGS, 75);
    let new_id = new["sessionId"].as_str().unwrap().to_string();
    assert_ne!(new_id, old);
    fake.reply(&get_state, new).await;
    let response = fake.expect("extension_ui_response").await;
    assert_eq!(response["cancelled"], true);
    let commands = fake.expect("get_commands").await;
    fake.reply(&commands, data(DIALOGS, 14)).await;

    let seen = fake.until(&mut events, |e| kind(e) == "row 83ffcbb9").await;
    let mut got = kinds(&seen);
    // The new session's name, when the recording's state has one.
    got.retain(|k| k != "name");
    assert_eq!(
        got,
        [
            "closed request",
            "replaced",
            "settings",
            "commands",
            "settings",
            "row 83ffcbb9"
        ]
    );
    assert_eq!(session.session_id(), new_id);
}

#[tokio::test]
async fn an_unknown_model_or_effort_sets_nothing() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    for name in ["llamacpp/nope", "nope"] {
        let take = async {
            let models = fake.expect("get_available_models").await;
            fake.reply(&models, data(DIALOGS, 10)).await;
        };
        let (set, ()) = tokio::join!(session.set_model(name), take);
        let Err(Error::UnknownModel { known, .. }) = set else {
            panic!("{set:?}");
        };
        assert!(known.contains(&"ollama/qwen3.5".to_string()));
    }
    let take = async {
        let levels = fake.expect("get_available_thinking_levels").await;
        fake.reply(&levels, data(DIALOGS, 12)).await;
    };
    let (set, ()) = tokio::join!(session.set_effort("medium"), take);
    let Err(Error::UnknownEffort { known, .. }) = set else {
        panic!("{set:?}");
    };
    assert_eq!(known, ["off", "low", "high", "xhigh"]);

    // Nothing was set: the next command is the next call's.
    let take = async {
        let levels = fake.expect("get_available_thinking_levels").await;
        fake.reply(&levels, data(DIALOGS, 12)).await;
        let set = fake.expect("set_thinking_level").await;
        assert_eq!(set["level"], "high");
        fake.send(&json!({ "type": "thinking_level_changed", "level": "high" }))
            .await;
        fake.reply(&set, Value::Null).await;
    };
    let (set, ()) = tokio::join!(session.set_effort("high"), take);
    set.unwrap();
    let take = async {
        let models = fake.expect("get_available_models").await;
        fake.reply(&models, data(DIALOGS, 10)).await;
        let set = fake.expect("set_model").await;
        assert_eq!(set["provider"], "ollama");
        assert_eq!(set["modelId"], "qwen3.5");
        fake.entries.truncate(2);
        fake.entries.push(json!({
            "type": "model_change", "id": "m", "parentId": "336c7d51",
            "provider": "ollama", "modelId": "qwen3.5",
        }));
        fake.stored = 3;
        fake.reply(&set, json!({ "contextWindow": 32768 })).await;
    };
    let (set, ()) = tokio::join!(session.set_model("ollama/qwen3.5"), take);
    set.unwrap();
    let seen = fake
        .until(
            &mut events,
            |e| matches!(e, Event::Settings { model, .. } if model == "ollama/qwen3.5"),
        )
        .await;
    assert!(matches!(
        seen.last(),
        Some(Event::Settings { effort, .. }) if effort.as_deref() == Some("high")
    ));
}

#[tokio::test]
async fn a_turn_and_a_compaction_keep_each_other_out() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    fake.send(&json!({ "type": "agent_start" })).await;
    fake.until(&mut events, |e| kind(e) == "start").await;
    let busy = session.compact().await;
    assert!(matches!(busy, Err(Error::Busy)), "{busy:?}");
    fake.send(&json!({ "type": "agent_settled", "aborted": false }))
        .await;
    fake.until(&mut events, is_turn_end).await;

    fake.send(&json!({ "type": "compaction_start", "reason": "manual" }))
        .await;
    fake.until(&mut events, |e| kind(e) == "start").await;
    let refused = session.prompt("go", &[], When::Steer).await;
    assert!(matches!(refused, Err(Error::Compacting)), "{refused:?}");
    fake.send(&line(DIALOGS, 31)).await;
    let seen = fake.until(&mut events, is_turn_end).await;
    assert_eq!(kinds(&seen), ["end failed"]);
    assert!(seen.iter().any(|e| matches!(
        e,
        Event::Notice { level: Level::Error, message } if message.contains("Nothing to compact")
    )));

    // Pi's refusal, when it compacts before its event says so.
    let take = async {
        let command = fake.expect("prompt").await;
        let error = "Cannot submit a prompt while compaction is in progress.";
        fake.refuse(&command, error).await;
    };
    let (refused, ()) = tokio::join!(session.prompt("go", &[], When::Steer), take);
    assert!(matches!(refused, Err(Error::Compacting)), "{refused:?}");
}

#[tokio::test]
async fn an_error_ends_the_turn_as_failed() {
    let (_session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    fake.send(&json!({ "type": "agent_start" })).await;
    let message = json!({ "role": "assistant", "content": [], "stopReason": "error" });
    fake.send(&json!({ "type": "message_end", "message": message }))
        .await;
    fake.send(&json!({ "type": "agent_settled", "aborted": false }))
        .await;
    let seen = fake.until(&mut events, is_turn_end).await;
    assert_eq!(kinds(&seen), ["start", "end failed"]);
}

#[tokio::test]
async fn a_refused_get_entries_holds_nothing_back() {
    let (_session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    fake.stored = 0;
    fake.send(&json!({ "type": "entry_appended" })).await;
    fake.send(&line(MAIN, 6)).await;
    let get_state = fake.expect("get_state").await;
    let state = state(&fake);
    fake.reply(&get_state, state).await;
    let seen = fake
        .until(&mut events, |e| matches!(e, Event::Notice { .. }))
        .await;
    assert_eq!(seen.len(), 1);
}

#[tokio::test]
async fn the_stream_closing_ends_what_waits() {
    let (session, mut events, mut fake) = open("session-main.jsonl", 2).await;
    let take = async move {
        fake.send(&json!({ "type": "agent_start" })).await;
        // Its `get_entries` is never answered.
        fake.send(&json!({ "type": "agent_settled" })).await;
        fake.expect_raw("get_entries").await;
        fake.expect_raw("set_session_name").await;
    };
    let (renamed, ()) = tokio::join!(session.rename("x"), take);
    assert!(
        matches!(renamed, Err(Error::Rpc(RpcError::Closed))),
        "{renamed:?}"
    );
    let mut seen = Vec::new();
    while let Some(event) = events.recv().await {
        let done = matches!(event, Event::Closed { .. });
        seen.push(event);
        if done {
            break;
        }
    }
    assert_eq!(kinds(&seen), ["start", "end completed", "closed"]);
    assert!(matches!(
        session.stats().await,
        Err(Error::Rpc(RpcError::Closed))
    ));
}

#[tokio::test]
async fn a_resumed_session_gives_no_old_rows() {
    let (_session, mut events, mut fake) = open("session-main.jsonl", 19).await;
    fake.send(&json!({ "type": "message_end", "message": { "role": "user" } }))
        .await;
    fake.store_next();
    let seen = fake
        .until(&mut events, |e| !rows(std::slice::from_ref(e)).is_empty())
        .await;
    assert_eq!(kinds(&seen), ["row 9bc98c90"]);
}

#[tokio::test]
async fn images_go_as_base64() {
    let (session, _events, mut fake) = open("session-main.jsonl", 2).await;
    let image = fake.dir.path().join("a.JPG");
    std::fs::write(&image, b"one").unwrap();
    let take = async {
        let command = fake.expect("prompt").await;
        assert_eq!(
            command["images"],
            json!([{ "type": "image", "data": "b25l", "mimeType": "image/jpeg" }])
        );
        fake.reply(&command, json!({ "disposition": "started" }))
            .await;
    };
    let images = [image];
    let (sent, ()) = tokio::join!(session.prompt("", &images, When::FollowUp), take);
    assert_eq!(sent.unwrap(), Prompted::Started);
    let other = [PathBuf::from("a.bmp")];
    let refused = session.prompt("", &other, When::Steer).await;
    assert!(
        matches!(refused, Err(Error::UnknownImage(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_process_that_ends_early_says_why() {
    let dir = TempDir::new().unwrap();
    let work = dir.path().join("work");
    let folder = dir.path().join("sessions/--w--");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let header = json!({ "type": "session", "version": 3, "id": "abc", "cwd": work });
    let file = folder.join("2026-01-01T00-00-00-000Z_abc.jsonl");
    std::fs::write(&file, format!("{header}\n")).unwrap();

    let script = "echo \"$@\" \"$PI_CODING_AGENT_DIR\" >&2; pwd >&2; exit 3";
    let pi = Pi::new(Config {
        program: "sh".into(),
        args: ["-c", script, "sh"].map(String::from).to_vec(),
        env: Vec::new(),
        agent_dir: Some(dir.path().into()),
    });
    let reason = |result: Result<_, Error>| match result {
        Err(Error::Exited(reason)) => reason,
        Err(e) => panic!("{e}"),
        Ok((_, _)) => panic!("it started"),
    };

    let options = StartOptions {
        cwd: Some(work.clone()),
        session_id: Some("new".into()),
        model: Some("p/m".into()),
        effort: Some("low".into()),
        name: Some("n".into()),
    };
    let started = reason(pi.start(options.clone()).await);
    let args = "--model p/m --thinking low --name n --session-id new";
    assert!(started.contains(args), "{started}");

    // A resume opens the file, in its directory.
    let options = StartOptions {
        cwd: None,
        ..options
    };
    let resumed = reason(pi.resume("abc", options).await);
    let args = format!(
        "--name n --session {} {}",
        file.display(),
        dir.path().display()
    );
    assert!(resumed.contains(&args), "{resumed}");
    assert!(resumed.ends_with("/work"), "{resumed}");

    let unknown = pi.resume("nothing", StartOptions::default()).await;
    assert!(matches!(unknown, Err(Error::UnknownSession(_))));
}
