//! The Codex backend against a fake app server over a duplex stream, which plays the lines of
//! `agent-codex`'s fixtures. No test starts a `codex`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_codex::server::AppServer;
use claude_hub::client::{self, Ws};
use claude_hub::pairing::Pairing;
use claude_hub::protocol::{
    Action, Answers, ClientMsg, CommandInfo, CommandStatus, Event, OpenQuestion, QuestionOutcome,
    ServerMsg, SessionInfo, StartInfo, StartStatus,
};
use claude_hub::server::backend::codex::Codex;
use claude_hub::server::backend::{
    AgentEvent, Backend, Held, Interrupted, Launch, LaunchError, Launched, Progress,
};
use claude_hub::server::start::StartConfig;
use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_TELL_AFTER, Handle, Options, serve_with,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::net::UnixStream;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::tungstenite::Message;

const THREAD: &str = "01a2a089-d249-7fd1-93ea-3ca30782add4";
const CHILD: &str = "01a2a08b-20fd-7a01-8bf1-74b314aba38b";
const OLD: &str = "01a2a000-0000-7000-8000-000000000001";
const WAIT: Duration = Duration::from_secs(10);

/// The message on line `n` of the session fixture, counted from 1.
fn line(n: usize) -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../agent-codex/tests/fixtures/session.jsonl"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let line = text.lines().nth(n - 1).unwrap();
    serde_json::from_str::<Value>(line).unwrap()["msg"].take()
}

/// One fake app server. Dropping it closes its end of the stream.
struct Server {
    push: UnboundedSender<Value>,
    got: UnboundedReceiver<Value>,
}

impl Server {
    fn send(&self, message: Value) {
        self.push.send(message).unwrap();
    }

    fn play(&self, lines: &[usize]) {
        for n in lines {
            self.send(line(*n));
        }
    }

    async fn recv(&mut self) -> Value {
        tokio::time::timeout(WAIT, self.got.recv())
            .await
            .expect("nothing from the hub")
            .expect("the server is gone")
    }

    /// The next message with the method `method`, those before it skipped.
    async fn expect(&mut self, method: &str) -> Value {
        loop {
            let message = self.recv().await;
            if message["method"] == method {
                return message;
            }
        }
    }

    /// The next message that answers a request of the server's.
    async fn response(&mut self) -> Value {
        loop {
            let message = self.recv().await;
            if message["method"].is_null() {
                return message;
            }
        }
    }
}

fn reply_to(method: &str, params: &Value, started: &mut usize) -> Value {
    let turn = |text: &str| {
        json!({"id": "t1", "status": "completed", "items": [
            {"type": "agentMessage", "id": "m", "text": text, "startedAtMs": 1, "completedAtMs": 2},
        ]})
    };
    let mut reply = match method {
        "initialize" => line(2),
        "model/list" => {
            let mut reply = line(5);
            let mut hidden = reply["result"]["data"][0].clone();
            hidden["model"] = json!("secret");
            hidden["hidden"] = json!(true);
            reply["result"]["data"].as_array_mut().unwrap().push(hidden);
            reply
        }
        "account/rateLimits/read" => line(7),
        "thread/start" | "thread/resume" => {
            let mut reply = line(9);
            *started += 1;
            let id = match params["threadId"].as_str() {
                Some(id) => id.to_string(),
                None if *started == 1 => THREAD.to_string(),
                None => format!("thread-{started}"),
            };
            reply["result"]["thread"]["id"] = json!(id);
            reply
        }
        "turn/start" => line(13),
        "thread/list" => json!({"result": {"data": [{
            "id": OLD, "name": null, "preview": "Fix the thing\nand more", "cwd": "/somewhere",
            "createdAt": 4, "updatedAt": 5,
        }], "nextCursor": null}}),
        "thread/turns/list" => match params["threadId"].as_str().unwrap() {
            "missing" => json!({"error": {"code": -32600, "message": "no such thread"}}),
            thread => json!({"result": {"data": [turn(thread)], "nextCursor": null}}),
        },
        _ => json!({"result": {}}),
    };
    reply.as_object_mut().unwrap().remove("id");
    reply
}

async fn serve(
    stream: DuplexStream,
    got: UnboundedSender<Value>,
    mut push: UnboundedReceiver<Value>,
) {
    let (from, mut to) = tokio::io::split(stream);
    let mut lines = BufReader::new(from).lines();
    let mut started = 0;
    loop {
        let out = tokio::select! {
            read = lines.next_line() => {
                let Ok(Some(text)) = read else { return };
                let message: Value = serde_json::from_str(&text).unwrap();
                let _ = got.send(message.clone());
                let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
                    continue;
                };
                let mut reply = reply_to(method, &message["params"], &mut started);
                reply["id"] = id.clone();
                reply
            }
            pushed = push.recv() => {
                let Some(message) = pushed else { return };
                message
            }
        };
        if to.write_all(format!("{out}\n").as_bytes()).await.is_err() {
            return;
        }
    }
}

/// A backend whose every connection gives a fake server, handed out on the channel.
fn codex() -> (Codex, UnboundedReceiver<Server>) {
    let (servers, connected) = mpsc::unbounded_channel();
    let codex = Codex::with_connect(move || {
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let (push, pushed) = mpsc::unbounded_channel();
        let (got_tx, got) = mpsc::unbounded_channel();
        tokio::spawn(serve(theirs, got_tx, pushed));
        let _ = servers.send(Server { push, got });
        let (reader, writer) = tokio::io::split(ours);
        AppServer::connect(reader, writer)
    });
    (codex, connected)
}

struct Quiet;

impl Progress for Quiet {
    fn session(&self, _id: &str) {}
    fn pane(&self, _pane: &str) {}
    fn trusted(&self) {}
    fn waiting(&self) -> bool {
        true
    }
}

fn a_launch(resume: Option<&str>) -> Launch {
    Launch {
        start_id: "s".into(),
        folder: PathBuf::from("/somewhere"),
        root: PathBuf::from("/somewhere"),
        model: None,
        agent: None,
        agent_model: false,
        resume: resume.map(Into::into),
        live: false,
    }
}

async fn held(codex: &Codex, launch: Launch) -> Held {
    match codex.launch(launch, &Quiet).await {
        Ok(Launched::Held(held)) => *held,
        Ok(Launched::Announced) => panic!("announced"),
        Err(e) => panic!("{e:?}"),
    }
}

async fn refusal(codex: &Codex, launch: Launch) -> &'static str {
    match codex.launch(launch, &Quiet).await {
        Err(LaunchError { reason, .. }) => reason,
        Ok(_) => panic!("launched"),
    }
}

async fn event<T>(held: &mut Held, mut pick: impl FnMut(AgentEvent) -> Option<T>) -> T {
    loop {
        let event = tokio::time::timeout(WAIT, held.events.next())
            .await
            .expect("no event")
            .expect("the events ended");
        if let Some(found) = pick(event) {
            return found;
        }
    }
}

async fn asked(held: &mut Held) -> (String, String, Vec<String>) {
    event(held, |e| match e {
        AgentEvent::Ask { id, questions, .. } => {
            let q = &questions[0];
            let labels = q.options.iter().map(|o| o.label.clone()).collect();
            Some((id, q.question.clone(), labels))
        }
        _ => None,
    })
    .await
}

fn command_request(id: u64, thread: &str) -> Value {
    json!({"id": id, "method": "item/commandExecution/requestApproval", "params": {
        "threadId": thread, "turnId": "t", "itemId": "i", "command": "ls", "cwd": "/somewhere",
        "reason": "to look",
    }})
}

fn answers(question: &str, text: &str) -> Answers {
    Answers::from([(question.to_string(), text.to_string())])
}

#[tokio::test]
async fn only_the_exact_label_of_an_offered_decision_accepts() {
    let (codex, mut servers) = codex();
    let mut held = held(&codex, a_launch(None)).await;
    let mut server = servers.recv().await.unwrap();

    let cases: [(Option<&str>, &str, Option<&str>); 8] = [
        (Some("Allow"), "accept", None),
        (Some("Refuse"), "decline", None),
        (Some("Refuse and stop"), "cancel", None),
        (Some("allow"), "decline", Some("allow")),
        (Some("Allow "), "decline", Some("Allow ")),
        // Not offered for this command.
        (
            Some("Allow for this session"),
            "decline",
            Some("Allow for this session"),
        ),
        (Some(""), "decline", None),
        (None, "decline", None),
    ];
    for (n, (answer, decision, said)) in cases.into_iter().enumerate() {
        let n = n as u64 + 10;
        server.send(command_request(n, THREAD));
        let (id, question, labels) = asked(&mut held).await;
        assert_eq!(
            question,
            "Run this command?\n\nls\n\nin /somewhere\n\nReason: to look"
        );
        assert_eq!(labels, ["Allow", "Refuse", "Refuse and stop"]);
        let given = answer.map(|a| answers(&question, a)).unwrap_or_default();
        held.session.answer(&id, &given).await.unwrap();
        assert_eq!(
            server.response().await,
            json!({"id": n, "result": {"decision": decision}}),
            "{answer:?}"
        );
        held.session.compact().await.unwrap();
        let next = server.recv().await;
        match said {
            Some(text) => {
                assert_eq!(next["method"], "turn/start", "{answer:?}");
                assert_eq!(next["params"]["input"][0]["text"], text);
                server.expect("thread/compact/start").await;
            }
            None => assert_eq!(next["method"], "thread/compact/start", "{answer:?}"),
        }
    }
}

#[tokio::test]
async fn an_agents_refusal_is_no_prompt_and_codexs_questions_keep_their_answers() {
    let (codex, mut servers) = codex();
    let mut held = held(&codex, a_launch(None)).await;
    let mut server = servers.recv().await.unwrap();

    server.send(
        json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "t",
        "item": {"type": "subAgentActivity", "id": "a", "kind": "started",
                 "agentThreadId": CHILD, "agentPath": "/root/c"}}}),
    );
    server.send(command_request(1, CHILD));
    let (id, question, _) = asked(&mut held).await;
    let given = answers(&question, "do something else");
    held.session.answer(&id, &given).await.unwrap();
    assert_eq!(server.response().await["result"]["decision"], "decline");
    held.session.compact().await.unwrap();
    assert_eq!(server.recv().await["method"], "thread/compact/start");

    server.send(
        json!({"id": "q", "method": "item/tool/requestUserInput", "params": {
        "threadId": THREAD, "turnId": "t", "itemId": "i", "questions": [
            {"id": "colour", "header": "H", "question": "Which?",
             "options": [{"label": "red", "description": "warm"}]},
        ]}}),
    );
    let (id, question, labels) = asked(&mut held).await;
    assert_eq!((question.as_str(), labels), ("Which?", vec!["red".into()]));
    held.session
        .answer(&id, &answers("Which?", "Allow"))
        .await
        .unwrap();
    assert_eq!(
        server.response().await,
        json!({"id": "q", "result": {"answers": {"colour": {"answers": ["Allow"]}}}})
    );

    assert_eq!(
        held.session.interrupt().await.unwrap(),
        Interrupted::NotBusy
    );
    codex.shutdown().await;
}

#[tokio::test]
async fn a_launch_says_what_codex_has_and_refuses_what_it_has_not() {
    let (codex, mut servers) = codex();
    let choices = codex.choices().await.unwrap();
    assert_eq!(choices.default_model, None);
    assert!(choices.models.contains(&"gpt-6-luna".to_string()));
    assert!(!choices.models.contains(&"secret".to_string()));

    let agent = Launch {
        agent: Some("reader".into()),
        ..a_launch(None)
    };
    assert_eq!(refusal(&codex, agent).await, "bad_start");
    let live = Launch {
        live: true,
        ..a_launch(Some(OLD))
    };
    assert_eq!(refusal(&codex, live).await, "live");
    let unknown = Launch {
        model: Some("secret".into()),
        ..a_launch(None)
    };
    assert_eq!(refusal(&codex, unknown).await, "unknown_model");
    assert_eq!(
        refusal(&codex, a_launch(Some("thread-9"))).await,
        "bad_resume"
    );

    let resumed = held(&codex, a_launch(Some(OLD))).await;
    assert_eq!(resumed.session_id, OLD);
    assert_eq!(resumed.name.as_deref(), Some("Fix the thing"));
    assert_eq!(resumed.model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(resumed.effort.as_deref(), Some("xhigh"));
    let controls = resumed.controls.unwrap();
    assert_eq!(controls.models, choices.models);
    assert!(controls.efforts.contains(&"low".to_string()));
    let limits: Vec<(&str, Option<u64>)> = resumed
        .limits
        .iter()
        .map(|l| (l.label.as_str(), l.resets_ms))
        .collect();
    assert_eq!(
        limits,
        [
            ("5h", Some(1_798_007_716_000)),
            ("weekly", Some(1_798_594_516_000))
        ]
    );

    // One server for all of it, and approvals and sandbox left to Codex's config.
    let mut server = servers.recv().await.unwrap();
    assert!(servers.try_recv().is_err());
    let request = server.expect("thread/resume").await;
    assert_eq!(
        request["params"],
        json!({"cwd": "/somewhere", "threadId": OLD, "excludeTurns": true})
    );
    codex.shutdown().await;
}

#[tokio::test]
async fn history_reads_closed_threads_and_agents() {
    let (codex, _servers) = codex();
    let past = codex.past().await.unwrap();
    assert_eq!(past[0].session_id, OLD);
    assert_eq!(
        (
            past[0].title.as_str(),
            past[0].cwd.as_str(),
            past[0].last_ms
        ),
        ("Fix the thing", "/somewhere", 5000)
    );

    let page = codex.history(OLD, None, None, 10).await.unwrap();
    assert_eq!(page.rows[0].uuid, "t1/m");
    assert_eq!(page.rows[0].agent_id, None);
    assert!(page.start);
    let page = codex.history(OLD, Some(CHILD), None, 10).await.unwrap();
    assert_eq!(page.rows[0].agent_id.as_deref(), Some(CHILD));
    assert_eq!(
        serde_json::to_value(&page.rows[0].blocks[0]).unwrap()["text"],
        CHILD
    );

    let reason = |read: Result<claude_hub::history::Page, &'static str>| read.err();
    assert_eq!(
        reason(codex.history("missing", None, None, 10).await),
        Some("unknown_session")
    );
    assert_eq!(
        reason(codex.history(OLD, None, Some("t1/no"), 10).await),
        Some("unknown_row")
    );
    for (session, agent) in [("../x", None), (OLD, Some("a/b"))] {
        assert_eq!(
            reason(codex.history(session, agent, None, 10).await),
            Some("bad_request")
        );
    }
    codex.shutdown().await;
    assert_eq!(
        reason(codex.history(OLD, None, None, 10).await),
        Some("read_failed")
    );
}

struct Hub {
    handle: Handle,
    servers: UnboundedReceiver<Server>,
    socket: PathBuf,
    root: String,
    _dir: tempfile::TempDir,
}

async fn hub() -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("proj")).unwrap();
    let (codex, servers) = codex();
    let socket = dir.path().join("mod.sock");
    let config = Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: "testbox".into(),
        poll_hold: Duration::from_secs(1),
        state_dir: dir.path().join("state"),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
        tell_after: DEFAULT_TELL_AFTER,
    };
    let options = Options {
        projects_dir: Some(dir.path().join("projects")),
        start: StartConfig {
            roots: vec![root.clone()],
            ..StartConfig::default()
        },
        usage: Default::default(),
        locks: Default::default(),
        images_dir: None,
        backends: vec![Arc::new(codex)],
    };
    Hub {
        handle: serve_with(config, options).await.unwrap(),
        servers,
        socket,
        root: root.display().to_string(),
        _dir: dir,
    }
}

async fn pairing(socket: &Path) -> Pairing {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let request = "POST /admin/pair HTTP/1.1\r\nHost: hub\r\nContent-Type: application/json\r\n\
                   Content-Length: 2\r\nConnection: close\r\n\r\n{}";
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    let reply: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
    Pairing::parse(reply["payload"].as_str().unwrap()).unwrap()
}

/// A client that keeps what it wasn't asking for, so messages can be waited for in any order.
struct Client {
    ws: Ws,
    kept: Vec<ServerMsg>,
}

impl Client {
    async fn new(hub: &Hub) -> Client {
        let pairing = pairing(&hub.socket).await;
        let (_, connection) = client::pair(&pairing, "test").await.unwrap();
        Client {
            ws: connection.ws,
            kept: Vec::new(),
        }
    }

    async fn send(&mut self, msg: &ClientMsg) {
        let text = serde_json::to_string(msg).unwrap();
        self.ws.send(Message::text(text)).await.unwrap();
    }

    async fn wait<T>(&mut self, mut pick: impl FnMut(&ServerMsg) -> Option<T>) -> T {
        for i in 0..self.kept.len() {
            if let Some(found) = pick(&self.kept[i]) {
                self.kept.remove(i);
                return found;
            }
        }
        loop {
            let frame = tokio::time::timeout(WAIT, self.ws.next())
                .await
                .unwrap_or_else(|_| panic!("nothing wanted; got {:#?}", self.kept))
                .expect("socket closed")
                .unwrap();
            let Message::Text(text) = frame else { continue };
            let msg: ServerMsg = serde_json::from_str(text.as_str()).unwrap();
            match pick(&msg) {
                Some(found) => return found,
                None => self.kept.push(msg),
            }
        }
    }

    async fn event<T>(&mut self, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        self.wait(|m| match m {
            ServerMsg::Event { event, .. } => pick(event),
            _ => None,
        })
        .await
    }

    async fn session(&mut self, pick: impl Fn(&SessionInfo) -> bool) -> SessionInfo {
        self.event(|e| match e {
            Event::SessionUpdated(info) if pick(info) => Some(info.clone()),
            _ => None,
        })
        .await
    }

    async fn ask_start(&mut self, hub: &Hub, id: &str) {
        self.send(&ClientMsg::Start {
            start_id: id.into(),
            root: hub.root.clone(),
            path: "proj".into(),
            model: None,
            agent: None,
            resume: None,
            backend: Some("codex".into()),
        })
        .await;
    }

    async fn ready(&mut self, id: &str) -> StartInfo {
        self.wait(|m| match m {
            ServerMsg::Start(s) if s.start_id == id && s.status == StartStatus::Ready => {
                Some(s.clone())
            }
            _ => None,
        })
        .await
    }

    async fn run(&mut self, session: &str, id: &str, action: Action) -> CommandInfo {
        self.send(&ClientMsg::Command {
            session_id: session.into(),
            command_id: id.into(),
            action,
        })
        .await;
        self.wait(|m| match m {
            ServerMsg::Command(c) if c.command_id == id && c.status == CommandStatus::Done => {
                Some(c.clone())
            }
            _ => None,
        })
        .await
    }

    async fn question(&mut self) -> OpenQuestion {
        self.event(|e| match e {
            Event::QuestionOpened(q) => Some(q.clone()),
            _ => None,
        })
        .await
    }

    async fn closed(&mut self, question_id: &str) -> QuestionOutcome {
        self.event(|e| match e {
            Event::QuestionClosed {
                question_id: id,
                outcome,
                ..
            } if id == question_id => Some(*outcome),
            _ => None,
        })
        .await
    }

    async fn answer(&mut self, question: &OpenQuestion, text: &str) {
        self.send(&ClientMsg::Answer {
            session_id: question.session_id.clone(),
            question_id: question.question_id.clone(),
            answers: answers(&question.questions[0].question, text),
        })
        .await;
    }
}

#[tokio::test]
async fn a_session_runs_from_its_start_to_a_closed_approval() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.ask_start(&hub, "s").await;
    let start = client.ready("s").await;
    assert_eq!(start.backend.as_deref(), Some("codex"));
    assert_eq!(start.session_id.as_deref(), Some(THREAD));
    let info = client.session(|i| !i.limits.is_empty()).await;
    assert_eq!(info.backend, "codex");
    assert_eq!(info.model.as_deref(), Some("gpt-6-luna"));
    assert!(!info.capabilities.notes && !info.capabilities.tool_images);
    let mut server = hub.servers.recv().await.unwrap();

    let prompt = Action::Prompt {
        text: "go".into(),
        images: Vec::new(),
    };
    client.run(THREAD, "p1", prompt).await;
    server.expect("turn/start").await;
    server.play(&[12, 14, 15, 16, 17, 18, 19, 20]);
    client
        .event(|e| matches!(e, Event::Row { .. }).then_some(()))
        .await;

    let command = client.question().await;
    assert!(
        command.questions[0]
            .question
            .starts_with("Run this command?\n\ntouch made-by-shell && ls\n\nin /tmp/scratch")
    );
    client.answer(&command, "Allow").await;
    assert_eq!(
        server.response().await,
        json!({"id": 0, "result": {"decision": "accept"}})
    );

    server.play(&[22, 24, 25, 27, 29]);
    let change = client.question().await;
    assert!(
        change.questions[0]
            .question
            .starts_with("Change these files?\n\n/tmp/scratch/notes.txt")
    );
    assert_eq!(change.questions[0].options.len(), 4);
    client.answer(&change, "put it elsewhere").await;
    assert_eq!(
        server.response().await,
        json!({"id": 1, "result": {"decision": "decline"}})
    );
    let steer = server.expect("turn/start").await;
    assert_eq!(steer["params"]["input"][0]["text"], "put it elsewhere");

    server.send(command_request(7, THREAD));
    let open = client.question().await;
    server.send(json!({"method": "serverRequest/resolved",
        "params": {"threadId": THREAD, "requestId": 7}}));
    assert_eq!(
        client.closed(&open.question_id).await,
        QuestionOutcome::Aborted
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn starts_share_a_server_and_a_gone_one_is_replaced() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.ask_start(&hub, "a").await;
    client.ask_start(&hub, "b").await;
    let first = client.ready("a").await.session_id.unwrap();
    let second = client.ready("b").await.session_id.unwrap();
    assert_ne!(first, second);
    let server = hub.servers.recv().await.unwrap();
    assert!(hub.servers.try_recv().is_err());

    drop(server);
    for _ in 0..2 {
        client.session(|i| i.ended.is_some()).await;
    }

    client.ask_start(&hub, "c").await;
    client.ready("c").await;
    assert!(hub.servers.try_recv().is_ok());
    hub.handle.stop().await;
}
