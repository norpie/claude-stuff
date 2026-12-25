//! The little-coder backend against a fake pi over a duplex stream, with a temporary directory for
//! its session files. No test starts a `little-coder` or a `pi`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_pi::pi::Config as PiConfig;
use agent_pi::session::Session;
use claude_hub::client::{self, Ws};
use claude_hub::pairing::Pairing;
use claude_hub::protocol::{
    Action, Answers, ClientMsg, CommandInfo, CommandStatus, Event, OpenQuestion, QuestionOutcome,
    ServerMsg, SessionInfo, StartInfo, StartStatus, ToolImageRef,
};
use claude_hub::server::backend::little_coder::{LittleCoder, Open};
use claude_hub::server::backend::{
    AgentEvent, Backend, Held, Interrupted, Launch, LaunchError, Launched, Progress, SessionError,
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
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

const OLD: &str = "01a2a000-0000-7000-8000-000000000001";
const NEW: &str = "01a2a000-0000-7000-8000-000000000002";
const MODEL: &str = "local/qwen";
const WAIT: Duration = Duration::from_secs(10);
/// What the fake says when its input ends, as pi exits then.
const EOF: &str = "eof";

/// One fake pi. Dropping it closes its end of the stream.
struct Server {
    open: Open,
    push: UnboundedSender<Value>,
    got: UnboundedReceiver<Value>,
}

impl Server {
    fn send(&self, message: Value) {
        self.push.send(message).unwrap();
    }

    fn dialog(&self, id: &str, method: &str, title: &str) {
        let mut request = json!({"type": "extension_ui_request", "id": id, "method": method,
            "title": title});
        match method {
            "confirm" => request["message"] = json!("ls"),
            "select" => request["options"] = json!(["Apply", "Deny", "Apply all (this session)"]),
            _ => {}
        }
        self.send(request);
    }

    async fn recv(&mut self) -> Value {
        tokio::time::timeout(WAIT, self.got.recv())
            .await
            .expect("nothing from the hub")
            .expect("the server is gone")
    }

    /// The next message of the type `kind`, those before it skipped.
    async fn expect(&mut self, kind: &str) -> Value {
        loop {
            let message = self.recv().await;
            if message["type"] == kind {
                return message;
            }
        }
    }

    /// The next message, the questions about the session's state skipped.
    async fn next(&mut self) -> Value {
        loop {
            let message = self.recv().await;
            let kind = message["type"].as_str().unwrap_or_default();
            if !kind.starts_with("get_") {
                return message;
            }
        }
    }
}

async fn serve(
    stream: DuplexStream,
    mut session_id: String,
    got: UnboundedSender<Value>,
    mut push: UnboundedReceiver<Value>,
    mut gate: Option<watch::Receiver<bool>>,
) {
    let (from, mut to) = tokio::io::split(stream);
    let mut lines = BufReader::new(from).lines();
    let mut effort = "low".to_string();
    loop {
        let out = tokio::select! {
            read = lines.next_line() => {
                let Ok(Some(text)) = read else {
                    let _ = got.send(json!({"type": EOF}));
                    return;
                };
                let message: Value = serde_json::from_str(&text).unwrap();
                let _ = got.send(message.clone());
                if message["type"] == "get_state"
                    && let Some(gate) = &mut gate
                {
                    gate.wait_for(|open| *open).await.unwrap();
                }
                let data = match message["type"].as_str().unwrap() {
                    "extension_ui_response" => continue,
                    "get_state" => json!({
                        "sessionId": session_id, "thinkingLevel": effort,
                        "model": {"provider": "local", "id": "qwen", "contextWindow": 1000},
                    }),
                    "get_commands" => json!({"commands": [
                        {"name": "clear", "description": "Start over", "source": "extension"},
                    ]}),
                    "get_entries" => json!({"entries": [
                        {"type": "message", "id": "live", "parentId": null,
                         "timestamp": "2026-12-01T10:00:00.000Z",
                         "message": {"role": "user", "content": "in memory"}},
                    ], "leafId": "live"}),
                    "get_available_models" => json!({"models": [
                        {"provider": "local", "id": "qwen"}, {"provider": "local", "id": "other"},
                    ]}),
                    "get_available_thinking_levels" => json!({"levels": ["off", effort]}),
                    "set_thinking_level" => {
                        effort = message["level"].as_str().unwrap().to_string();
                        let changed = json!({"type": "thinking_level_changed", "level": effort});
                        to.write_all(format!("{changed}\n").as_bytes()).await.unwrap();
                        json!({})
                    }
                    "prompt" if message["message"] == "/clear" => {
                        session_id = NEW.to_string();
                        json!({"disposition": "handled"})
                    }
                    "prompt" => json!({"disposition": "started"}),
                    "clear_queue" => json!({"steering": [], "followUp": []}),
                    _ => json!({}),
                };
                json!({"id": message["id"], "type": "response", "command": message["type"],
                    "success": true, "data": data})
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

/// A backend whose every process is a fake, handed out on the channel.
fn little_coder(agent_dir: &Path) -> (LittleCoder, UnboundedReceiver<Server>) {
    gated_little_coder(agent_dir, None)
}

/// With a gate, a resumed session's fake holds back its state until the gate holds true.
fn gated_little_coder(
    agent_dir: &Path,
    gate: Option<watch::Receiver<bool>>,
) -> (LittleCoder, UnboundedReceiver<Server>) {
    let (servers, connected) = mpsc::unbounded_channel();
    let backend = LittleCoder::with_connect(agent_dir.to_path_buf(), move |open| {
        let session_id = match &open {
            Open::Models => String::new(),
            Open::New(options) => options.session_id.clone().unwrap(),
            Open::Resume(id, _) => id.clone(),
        };
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let (push, pushed) = mpsc::unbounded_channel();
        let (got_tx, got) = mpsc::unbounded_channel();
        let gate = gate.clone().filter(|_| matches!(open, Open::Resume(..)));
        tokio::spawn(serve(theirs, session_id, got_tx, pushed, gate));
        let _ = servers.send(Server { open, push, got });
        let (reader, writer) = tokio::io::split(ours);
        Session::connect(reader, writer)
    });
    (backend, connected)
}

/// The next fake that holds a session, the one asked for the models skipped.
async fn session_server(servers: &mut UnboundedReceiver<Server>) -> Server {
    loop {
        let server = tokio::time::timeout(WAIT, servers.recv())
            .await
            .expect("no process")
            .unwrap();
        if !matches!(server.open, Open::Models) {
            return server;
        }
    }
}

/// A session file of the folder `/somewhere` with a prompt and an image a tool gave.
fn past_session(agent_dir: &Path) {
    past_session_in(agent_dir, Path::new("/somewhere"));
}

/// The same, of the folder `cwd`.
fn past_session_in(agent_dir: &Path, cwd: &Path) {
    let cwd = cwd.to_str().unwrap();
    let name = cwd.trim_start_matches('/').replace('/', "-");
    let folder = agent_dir.join(format!("sessions/--{name}--"));
    std::fs::create_dir_all(&folder).unwrap();
    let entry = |id: &str, parent: Option<&str>, message: Value| {
        json!({"type": "message", "id": id, "parentId": parent,
            "timestamp": "2026-12-01T10:00:00.000Z", "message": message})
    };
    let lines = [
        json!({"type": "session", "version": 3, "id": OLD,
            "timestamp": "2026-12-01T10:00:00.000Z", "cwd": cwd}),
        entry(
            "a",
            None,
            json!({"role": "user", "content": "Fix the thing\nand more"}),
        ),
        entry(
            "b",
            Some("a"),
            json!({"role": "toolResult", "toolCallId": "c1", "toolName": "read",
                "content": [{"type": "image", "data": "aGk=", "mimeType": "image/png"}]}),
        ),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let file = folder.join(format!("2026-12-01T10-00-00-000Z_{OLD}.jsonl"));
    std::fs::write(file, text).unwrap();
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

async fn held(backend: &LittleCoder, launch: Launch) -> Held {
    match backend.launch(launch, &Quiet).await {
        Ok(Launched::Held(held)) => *held,
        Ok(Launched::Announced) => panic!("announced"),
        Err(e) => panic!("{e:?}"),
    }
}

async fn refusal(backend: &LittleCoder, launch: Launch) -> &'static str {
    match backend.launch(launch, &Quiet).await {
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

fn answers(question: &str, text: &str) -> Answers {
    Answers::from([(question.to_string(), text.to_string())])
}

/// Sends a rename, so that what the answer to a dialog sent is all that comes before it.
async fn sent_after_the_response(held: &Held, server: &mut Server) -> Vec<Value> {
    held.session.rename("mark").await.unwrap();
    let mut sent = Vec::new();
    loop {
        let message = server.next().await;
        if message["type"] == "set_session_name" {
            return sent;
        }
        sent.push(message);
    }
}

fn prompts(sent: &[Value]) -> Vec<&str> {
    sent.iter()
        .filter(|m| m["type"] == "prompt")
        .map(|m| m["message"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn only_the_exact_label_of_an_approval_accepts() {
    let dir = tempfile::tempdir().unwrap();
    let (backend, mut servers) = little_coder(dir.path());
    let mut held = held(&backend, a_launch(None)).await;
    let mut server = session_server(&mut servers).await;

    let cases: [(Option<&str>, bool, Option<&str>); 7] = [
        (Some("Allow"), true, None),
        (Some("Refuse"), false, None),
        (Some("allow"), false, Some("allow")),
        (Some("Allow "), false, Some("Allow ")),
        // Not offered by pi.
        (
            Some("Allow for this session"),
            false,
            Some("Allow for this session"),
        ),
        (Some(""), false, None),
        (None, false, None),
    ];
    for (n, (answer, confirmed, said)) in cases.into_iter().enumerate() {
        server.dialog(&format!("d{n}"), "confirm", "Run this?");
        let (id, question, labels) = asked(&mut held).await;
        assert_eq!(question, "Run this?\n\nls");
        assert_eq!(labels, ["Allow", "Refuse", "Refuse and stop"]);
        let given = answer.map(|a| answers(&question, a)).unwrap_or_default();
        held.session.answer(&id, &given).await.unwrap();
        assert_eq!(
            server.next().await,
            json!({"type": "extension_ui_response", "id": id, "confirmed": confirmed}),
            "{answer:?}"
        );
        let sent = sent_after_the_response(&held, &mut server).await;
        assert_eq!(prompts(&sent), Vec::from_iter(said), "{answer:?}");

        let again = held.session.answer(&id, &given).await;
        assert!(matches!(again, Err(SessionError::Failed(_))), "{again:?}");
    }

    server.send(json!({"type": "agent_start"}));
    server.dialog("stop", "confirm", "Run this?");
    let (id, question, _) = asked(&mut held).await;
    let given = answers(&question, "Refuse and stop");
    held.session.answer(&id, &given).await.unwrap();
    assert_eq!(server.next().await["confirmed"], false);
    assert_eq!(server.next().await["type"], "clear_queue");
    assert_eq!(server.next().await["type"], "abort");
    backend.shutdown().await;
}

#[tokio::test]
async fn a_select_takes_only_its_options_and_an_input_any_text() {
    let dir = tempfile::tempdir().unwrap();
    let (backend, mut servers) = little_coder(dir.path());
    let mut held = held(&backend, a_launch(None)).await;
    let mut server = session_server(&mut servers).await;

    let cases: [(&str, &str, Value, Option<&str>); 7] = [
        ("select", "Apply", json!({"value": "Apply"}), None),
        (
            "select",
            "Apply all (this session)",
            json!({"value": "Apply all (this session)"}),
            None,
        ),
        ("select", "apply", json!({"cancelled": true}), Some("apply")),
        (
            "select",
            "write it elsewhere",
            json!({"cancelled": true}),
            Some("write it elsewhere"),
        ),
        ("select", "  ", json!({"cancelled": true}), None),
        (
            "input",
            "anything at all",
            json!({"value": "anything at all"}),
            None,
        ),
        ("editor", "two\nlines", json!({"value": "two\nlines"}), None),
    ];
    for (n, (method, answer, response, said)) in cases.into_iter().enumerate() {
        server.dialog(&format!("d{n}"), method, "Write notes.txt?");
        let (id, question, labels) = asked(&mut held).await;
        assert_eq!(question, "Write notes.txt?");
        if method == "select" {
            assert_eq!(labels, ["Apply", "Deny", "Apply all (this session)"]);
        }
        held.session
            .answer(&id, &answers(&question, answer))
            .await
            .unwrap();
        let mut expected = response;
        expected["type"] = json!("extension_ui_response");
        expected["id"] = json!(id);
        assert_eq!(server.next().await, expected, "{answer:?}");
        let sent = sent_after_the_response(&held, &mut server).await;
        assert_eq!(prompts(&sent), Vec::from_iter(said), "{answer:?}");
    }
    backend.shutdown().await;
}

#[tokio::test]
async fn a_launch_says_what_little_coder_has_and_refuses_what_it_has_not() {
    let dir = tempfile::tempdir().unwrap();
    past_session(dir.path());
    let (backend, mut servers) = little_coder(dir.path());
    let choices = backend.choices().await.unwrap();
    assert_eq!(choices.models, [MODEL, "local/other"]);
    assert_eq!(choices.default_model, None);
    let mut asked_models = servers.recv().await.unwrap();
    assert!(matches!(asked_models.open, Open::Models));
    asked_models.expect(EOF).await;

    let agent = Launch {
        agent: Some("reader".into()),
        ..a_launch(None)
    };
    assert_eq!(refusal(&backend, agent).await, "bad_start");
    let live = Launch {
        live: true,
        ..a_launch(Some(OLD))
    };
    assert_eq!(refusal(&backend, live).await, "live");
    let unknown = Launch {
        model: Some("local/no".into()),
        ..a_launch(None)
    };
    assert_eq!(refusal(&backend, unknown).await, "unknown_model");
    assert_eq!(refusal(&backend, a_launch(Some(NEW))).await, "bad_resume");
    // Kept, so none of these started a process.
    assert!(servers.try_recv().is_err());

    let mut resumed = held(&backend, a_launch(Some(OLD))).await;
    assert_eq!(resumed.session_id, OLD);
    assert_eq!(resumed.name.as_deref(), Some("Fix the thing"));
    assert_eq!(resumed.model.as_deref(), Some(MODEL));
    assert_eq!(resumed.effort.as_deref(), Some("low"));
    assert!(resumed.capabilities.tool_images);
    assert!(!resumed.capabilities.notes && !resumed.capabilities.spend);
    assert!(resumed.limits.is_empty());
    let controls = resumed.controls.clone().unwrap();
    assert_eq!(controls.models, choices.models);
    assert_eq!(controls.efforts, ["off", "low"]);
    let server = session_server(&mut servers).await;
    assert!(matches!(&server.open, Open::Resume(id, options)
        if id == OLD && options.cwd.as_deref() == Some(Path::new("/somewhere"))));

    resumed.session.set_effort("off").await.unwrap();
    let controls = event(&mut resumed, |e| match e {
        AgentEvent::Settings {
            effort, controls, ..
        } if effort.as_deref() == Some("off") => controls,
        _ => None,
    })
    .await;
    assert_eq!(controls.efforts, ["off", "off"]);

    assert!(matches!(
        resumed.session.set_model("local/no").await,
        Err(SessionError::UnknownModel)
    ));
    assert!(matches!(
        resumed.session.set_effort("max").await,
        Err(SessionError::NoEffort)
    ));
    assert_eq!(
        resumed.session.interrupt().await.unwrap(),
        Interrupted::NotBusy
    );
    server.send(json!({"type": "compaction_start"}));
    event(&mut resumed, |e| {
        matches!(e, AgentEvent::Hub(_)).then_some(())
    })
    .await;
    let refused = resumed.session.prompt("go", &[]).await;
    assert!(
        matches!(&refused, Err(SessionError::Failed(why)) if why.contains("compacted")),
        "{refused:?}"
    );
    backend.shutdown().await;
    assert_eq!(refusal(&backend, a_launch(None)).await, "launch_failed");
}

#[tokio::test]
async fn past_history_and_images_come_from_the_files_and_a_live_session() {
    let dir = tempfile::tempdir().unwrap();
    past_session(dir.path());
    let (backend, mut servers) = little_coder(dir.path());

    let past = backend.past().await.unwrap();
    assert_eq!(
        (
            past.len(),
            past[0].session_id.as_str(),
            past[0].cwd.as_str()
        ),
        (1, OLD, "/somewhere")
    );
    assert_eq!(past[0].title, "Fix the thing");
    assert!(past[0].last_ms > 0);

    let page = backend.history(OLD, None, None, 10).await.unwrap();
    assert_eq!(page.rows[0].uuid, "a");
    assert!(page.start);
    let image = ToolImageRef {
        session_id: OLD.into(),
        agent_id: None,
        tool_use_id: "c1".into(),
        index: 0,
    };
    assert_eq!(
        backend.tool_image(&image).await.unwrap(),
        ("image/png".to_string(), b"hi".to_vec())
    );
    let other = ToolImageRef {
        index: 1,
        ..image.clone()
    };
    assert_eq!(backend.tool_image(&other).await, Err("not_found"));

    let reason = |read: Result<claude_hub::history::Page, &'static str>| read.err();
    assert_eq!(
        reason(backend.history(NEW, None, None, 10).await),
        Some("unknown_session")
    );
    assert_eq!(
        reason(backend.history(OLD, None, Some("no"), 10).await),
        Some("unknown_row")
    );
    assert_eq!(
        reason(backend.history(OLD, Some("a"), None, 10).await),
        Some("unknown_agent")
    );
    assert_eq!(
        reason(backend.history("../x", None, None, 10).await),
        Some("bad_request")
    );
    assert!(servers.try_recv().is_err(), "reading started a process");

    // A session without a file has its rows in the process.
    let held = held(&backend, a_launch(None)).await;
    let page = backend
        .history(&held.session_id, None, None, 10)
        .await
        .unwrap();
    assert_eq!(page.rows[0].uuid, "live");
    backend.shutdown().await;
}

struct Hub {
    handle: Handle,
    servers: UnboundedReceiver<Server>,
    socket: PathBuf,
    root: String,
    _dir: tempfile::TempDir,
}

async fn hub() -> Hub {
    gated_hub(None).await
}

async fn gated_hub(gate: Option<watch::Receiver<bool>>) -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("proj")).unwrap();
    let (backend, servers) = gated_little_coder(&dir.path().join("agent"), gate);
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
        backends: vec![Arc::new(backend)],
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

    async fn start(&mut self, hub: &Hub, id: &str) -> StartInfo {
        self.ask_start(hub, id, None).await;
        self.started(id, StartStatus::Ready).await
    }

    async fn ask_start(&mut self, hub: &Hub, id: &str, resume: Option<&str>) {
        self.send(&ClientMsg::Start {
            start_id: id.into(),
            root: hub.root.clone(),
            path: "proj".into(),
            model: None,
            agent: None,
            resume: resume.map(Into::into),
            backend: Some("little-coder".into()),
        })
        .await;
    }

    async fn started(&mut self, id: &str, status: StartStatus) -> StartInfo {
        self.wait(|m| match m {
            ServerMsg::Start(s) if s.start_id == id && s.status == status => Some(s.clone()),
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

fn prompt(text: &str) -> Action {
    Action::Prompt {
        text: text.into(),
        images: Vec::new(),
    }
}

#[tokio::test]
async fn a_session_is_replaced_stopped_and_the_rest_closed_with_the_hub() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    let start = client.start(&hub, "a").await;
    let first = start.session_id.unwrap();
    assert_eq!(start.backend.as_deref(), Some("little-coder"));
    assert_eq!(first.len(), 36);
    let info = client.session(|i| i.session_id == first).await;
    assert_eq!(info.backend, "little-coder");
    assert_eq!(info.model.as_deref(), Some(MODEL));
    let mut server = session_server(&mut hub.servers).await;

    client.run(&first, "p1", prompt("go")).await;
    assert_eq!(server.expect("prompt").await["streamingBehavior"], "steer");
    server.dialog("w", "select", "Write notes.txt?");
    let write = client.question().await;
    client.answer(&write, "Apply").await;
    assert_eq!(
        server.expect("extension_ui_response").await["value"],
        "Apply"
    );

    server.dialog("old", "confirm", "Run this?");
    let open = client.question().await;
    client.run(&first, "p2", prompt("/clear")).await;
    assert_eq!(
        client.closed(&open.question_id).await,
        QuestionOutcome::Aborted
    );
    client
        .session(|i| i.session_id == first && i.ended.is_some())
        .await;
    client.session(|i| i.session_id == NEW).await;
    assert_eq!(
        server.expect("extension_ui_response").await,
        json!({"type": "extension_ui_response", "id": "old", "cancelled": true})
    );
    client.run(NEW, "p3", prompt("again")).await;
    assert_eq!(server.expect("prompt").await["message"], "again");
    server.dialog("new", "confirm", "Run this?");
    let again = client.question().await;
    assert_eq!(again.session_id, NEW);
    client.answer(&again, "Allow").await;
    assert_eq!(
        server.expect("extension_ui_response").await["confirmed"],
        true
    );

    let second = client.start(&hub, "b").await.session_id.unwrap();
    let mut other = session_server(&mut hub.servers).await;
    client.run(NEW, "s", Action::Stop).await;
    server.expect(EOF).await;
    client
        .session(|i| i.session_id == NEW && i.ended.is_some())
        .await;
    assert_ne!(second, NEW);
    assert!(other.got.try_recv().is_ok_and(|m| m["type"] != EOF));
    hub.handle.stop().await;
    other.expect(EOF).await;
}

#[tokio::test]
async fn of_two_resumes_of_a_past_session_only_the_first_starts_a_process() {
    let (release, gate) = watch::channel(false);
    let mut hub = gated_hub(Some(gate)).await;
    let cwd = Path::new(&hub.root).join("proj").canonicalize().unwrap();
    past_session_in(&hub._dir.path().join("agent"), &cwd);
    let mut client = Client::new(&hub).await;

    client.ask_start(&hub, "a", Some(OLD)).await;
    client.ask_start(&hub, "b", Some(OLD)).await;
    let refused = client.started("b", StartStatus::Failed).await;
    assert_eq!(refused.reason.as_deref(), Some("live"));

    release.send(true).unwrap();
    let first = client.started("a", StartStatus::Ready).await;
    assert_eq!(first.session_id.as_deref(), Some(OLD));
    let resumed = session_server(&mut hub.servers).await;
    assert!(matches!(resumed.open, Open::Resume(..)));
    assert!(hub.servers.try_recv().is_err(), "a second process");
    hub.handle.stop().await;
}

#[tokio::test]
async fn shutdown_ends_processes_that_ignore_their_input_closing() {
    let dir = tempfile::tempdir().unwrap();
    let pids = dir.path().join("pids");
    // Answers enough for a launch, then outlives its input.
    let script = dir.path().join("fake.sh");
    let text = r#"
echo $$ >> "$PIDS"
while read -r line; do
  id=${line#*\"id\":\"}; id=${id%%\"*}
  case $line in
    *'"get_available_models"'*) data='{"models":[]}' ;;
    *'"get_available_thinking_levels"'*) data='{"levels":[]}' ;;
    *'"get_commands"'*) data='{"commands":[]}' ;;
    *'"get_entries"'*) data='{"entries":[]}' ;;
    *) data='{"sessionId":"s'$$'"}' ;;
  esac
  printf '{"id":"%s","type":"response","success":true,"data":%s}\n' "$id" "$data"
done
case "$*" in *--no-session*) exit 0 ;; esac
exec sleep 60
"#;
    std::fs::write(&script, text).unwrap();
    let backend = LittleCoder::new(PiConfig {
        program: "sh".into(),
        args: vec![script.display().to_string()],
        env: vec![("PIDS".into(), pids.display().to_string())],
        agent_dir: Some(dir.path().join("agent")),
    });
    let launch = Launch {
        folder: dir.path().to_path_buf(),
        ..a_launch(None)
    };
    // The first launch also starts a process for the models, which the script lets end.
    let sessions = [
        held(&backend, launch.clone()).await,
        held(&backend, launch).await,
    ];
    assert_ne!(sessions[0].session_id, sessions[1].session_id);
    let started = std::fs::read_to_string(&pids).unwrap();
    let running = |pid: &&str| {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| !stat.contains(") Z "))
    };
    let left: Vec<&str> = started.lines().filter(running).collect();
    assert_eq!(left.len(), 2, "{started}");

    tokio::time::timeout(Duration::from_secs(5), backend.shutdown())
        .await
        .expect("shutdown took more than the hub gives it");
    for _ in 0..100 {
        if !left.iter().any(running) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still running: {left:?}");
}
