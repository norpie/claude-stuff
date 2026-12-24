//! The hub's driver for held sessions, against a backend the test scripts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use claude_hub::client::{self, Ws};
use claude_hub::history::Page;
use claude_hub::pairing::Pairing;
use claude_hub::protocol::{
    Action, Answers, Capabilities, ClientMsg, CommandInfo, CommandStatus, Controls, Event,
    HistoryPage, LimitInfo, ModEvent, NotificationKind, OpenQuestion, PromptImage, Question,
    QuestionOutcome, Row, ServerMsg, SessionInfo, SlashCommand, StartInfo, StartOptions,
    StartStatus, ToolImageRef,
};
use claude_hub::server::backend::{
    AgentEvent, AgentSession, Backend, Choices, Held, Interrupted, Launch, LaunchError, Launched,
    Past, Progress, SessionError,
};
use claude_hub::server::start::StartConfig;
use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_TELL_AFTER, Handle, Options, serve_with,
};
use futures_util::SinkExt;
use futures_util::stream::{self, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;

/// What the test and the fake backend share.
struct Script {
    /// The calls made to sessions, as `<session> <call>`.
    calls: mpsc::UnboundedSender<String>,
    /// Each session's event sender, by its id.
    events: Mutex<HashMap<String, mpsc::UnboundedSender<AgentEvent>>>,
    launched: AtomicUsize,
    /// What a resumed session's history holds.
    history: Mutex<Vec<Row>>,
    past: Mutex<Vec<Past>>,
    /// Ends a prompt "hang" or "/clear".
    release: Notify,
    interrupted: Mutex<Interrupted>,
}

struct Fake(Arc<Script>);

struct FakeSession {
    id: String,
    script: Arc<Script>,
}

impl FakeSession {
    fn called(&self, what: impl std::fmt::Display) {
        let _ = self.script.calls.send(format!("{} {what}", self.id));
    }
}

#[async_trait]
impl AgentSession for FakeSession {
    async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<(), SessionError> {
        let exist = images.iter().filter(|p| p.is_file()).count();
        self.called(format_args!("prompt {text:?} images {exist}"));
        match text {
            "hang" | "/clear" => self.script.release.notified().await,
            "fail" => return Err(SessionError::Failed("it broke".into())),
            _ => {}
        }
        Ok(())
    }

    async fn interrupt(&self) -> Result<Interrupted, SessionError> {
        self.called("interrupt");
        Ok(self.script.interrupted.lock().unwrap().clone())
    }

    async fn set_model(&self, model: &str) -> Result<(), SessionError> {
        self.called(format_args!("model {model}"));
        match model {
            "nope" => Err(SessionError::UnknownModel),
            _ => Ok(()),
        }
    }

    async fn set_effort(&self, effort: &str) -> Result<(), SessionError> {
        self.called(format_args!("effort {effort}"));
        match effort {
            "max" => Err(SessionError::NoEffort),
            _ => Ok(()),
        }
    }

    async fn compact(&self) -> Result<(), SessionError> {
        self.called("compact");
        Ok(())
    }

    async fn rename(&self, name: &str) -> Result<(), SessionError> {
        self.called(format_args!("rename {name}"));
        Ok(())
    }

    async fn answer(&self, id: &str, answers: &Answers) -> Result<(), SessionError> {
        let given: Vec<&str> = answers.values().map(String::as_str).collect();
        self.called(format_args!("answer {id} {}", given.join(",")));
        Ok(())
    }

    async fn close(&self) -> Result<(), SessionError> {
        self.called("close");
        // The events end before the call does, as Codex's do.
        self.script.events.lock().unwrap().remove(&self.id);
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(())
    }
}

fn limit(percent: f64) -> LimitInfo {
    LimitInfo {
        label: "5h".into(),
        percent,
        resets_ms: None,
    }
}

#[async_trait]
impl Backend for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn name(&self) -> &'static str {
        "Fake"
    }

    async fn choices(&self) -> Result<Choices, String> {
        Ok(Choices {
            models: vec!["f1".into(), "f2".into()],
            default_model: Some("f1".into()),
        })
    }

    async fn launch(
        &self,
        launch: Launch,
        _progress: &dyn Progress,
    ) -> Result<Launched, LaunchError> {
        let n = self.0.launched.fetch_add(1, Ordering::SeqCst) + 1;
        let session_id = launch.resume.unwrap_or_else(|| format!("fake-{n}"));
        let (tx, rx) = mpsc::unbounded_channel();
        self.0.events.lock().unwrap().insert(session_id.clone(), tx);
        let events = stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        });
        Ok(Launched::Held(Box::new(Held {
            session: Arc::new(FakeSession {
                id: session_id.clone(),
                script: self.0.clone(),
            }),
            session_id,
            name: None,
            model: Some("f1".into()),
            effort: Some("low".into()),
            controls: Some(Controls {
                models: vec!["f1".into(), "f2".into()],
                efforts: vec!["low".into(), "high".into()],
            }),
            capabilities: Capabilities {
                notes: false,
                tool_images: false,
                spend: false,
            },
            limits: vec![limit(10.0)],
            events: events.boxed(),
        })))
    }

    async fn past(&self) -> Result<Vec<Past>, String> {
        Ok(self.0.past.lock().unwrap().clone())
    }

    async fn history(
        &self,
        session_id: &str,
        _agent_id: Option<&str>,
        _before: Option<&str>,
        _limit: usize,
    ) -> Result<Page, &'static str> {
        if session_id == "slow" {
            std::future::pending::<()>().await;
        }
        if session_id == "nowhere" {
            return Err("unknown_session");
        }
        Ok(Page {
            rows: self.0.history.lock().unwrap().clone(),
            start: true,
        })
    }

    async fn tool_image(&self, _image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str> {
        Err("unsupported")
    }
}

struct Hub {
    handle: Handle,
    script: Arc<Script>,
    calls: mpsc::UnboundedReceiver<String>,
    socket: PathBuf,
    root: String,
    _dir: tempfile::TempDir,
}

async fn hub() -> Hub {
    hub_with(true).await
}

async fn hub_with(fake: bool) -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("proj")).unwrap();
    let (calls_tx, calls) = mpsc::unbounded_channel();
    let script = Arc::new(Script {
        calls: calls_tx,
        events: Mutex::new(HashMap::new()),
        launched: AtomicUsize::new(0),
        history: Mutex::new(Vec::new()),
        past: Mutex::new(Vec::new()),
        release: Notify::new(),
        interrupted: Mutex::new(Interrupted::NotBusy),
    });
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
    let handle = serve_with(
        config,
        Options {
            projects_dir: Some(dir.path().join("projects")),
            start: StartConfig {
                roots: vec![root.clone()],
                ..StartConfig::default()
            },
            usage: Default::default(),
            locks: Default::default(),
            images_dir: None,
            backends: match fake {
                true => vec![Arc::new(Fake(script.clone()))],
                false => Vec::new(),
            },
        },
    )
    .await
    .unwrap();
    Hub {
        handle,
        script,
        calls,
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
            let frame = tokio::time::timeout(Duration::from_secs(10), self.ws.next())
                .await
                .unwrap_or_else(|_| panic!("nothing wanted in 10 s; got {:#?}", self.kept))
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

    async fn start(&mut self, hub: &Hub, id: &str, resume: Option<&str>) -> StartInfo {
        self.send(&start_msg(hub, id, Some("fake"), resume)).await;
        self.start_state(id, StartStatus::Ready).await
    }

    async fn start_state(&mut self, id: &str, status: StartStatus) -> StartInfo {
        self.wait(|m| match m {
            ServerMsg::Start(s) if s.start_id == id && s.status == status => Some(s.clone()),
            _ => None,
        })
        .await
    }

    async fn command(&mut self, session: &str, id: &str, action: Action) {
        self.send(&ClientMsg::Command {
            session_id: session.into(),
            command_id: id.into(),
            action,
        })
        .await;
    }

    async fn status(&mut self, id: &str, status: CommandStatus) -> CommandInfo {
        self.wait(|m| match m {
            ServerMsg::Command(c) if c.command_id == id && c.status == status => Some(c.clone()),
            _ => None,
        })
        .await
    }

    async fn refused(&mut self, id: &str) -> String {
        self.status(id, CommandStatus::Refused)
            .await
            .reason
            .unwrap()
    }

    async fn run(&mut self, session: &str, id: &str, action: Action) -> CommandInfo {
        self.command(session, id, action).await;
        self.status(id, CommandStatus::Done).await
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

    async fn slash(&mut self, session: &str) -> Vec<String> {
        self.send(&ClientMsg::SlashCommands {
            session_id: session.into(),
        })
        .await;
        self.wait(|m| match m {
            ServerMsg::SlashCommands(list) => {
                Some(list.commands.iter().map(|c| c.name.clone()).collect())
            }
            _ => None,
        })
        .await
    }

    async fn row(&mut self) -> String {
        self.event(|e| match e {
            Event::Row { row, .. } => Some(row.uuid.clone()),
            _ => None,
        })
        .await
    }
}

fn start_msg(hub: &Hub, id: &str, backend: Option<&str>, resume: Option<&str>) -> ClientMsg {
    ClientMsg::Start {
        start_id: id.into(),
        root: hub.root.clone(),
        path: "proj".into(),
        model: None,
        agent: None,
        resume: resume.map(Into::into),
        backend: backend.map(Into::into),
    }
}

impl Hub {
    fn say(&self, session: &str, event: AgentEvent) {
        let events = self.script.events.lock().unwrap();
        events[session].send(event).unwrap();
    }

    async fn called(&mut self) -> String {
        tokio::time::timeout(Duration::from_secs(10), self.calls.recv())
            .await
            .expect("no call in 10 s")
            .unwrap()
    }
}

fn prompt(text: &str) -> Action {
    Action::Prompt {
        text: text.into(),
        images: Vec::new(),
    }
}

fn set_model(model: Option<&str>, effort: Option<&str>) -> Action {
    Action::SetModel {
        model: model.map(Into::into),
        effort: effort.map(Into::into),
    }
}

fn row(uuid: &str, role: &str) -> Row {
    serde_json::from_value(json!({
        "uuid": uuid, "role": role, "door": "stream",
        "blocks": [{"type": "text", "text": format!("text of {uuid}")}]
    }))
    .unwrap()
}

fn turn(busy: bool) -> AgentEvent {
    AgentEvent::Hub(if busy {
        ModEvent::TurnStart {
            agent_id: None,
            at_ms: 0,
        }
    } else {
        ModEvent::TurnEnd {
            agent_id: None,
            reason: None,
            at_ms: 0,
        }
    })
}

fn ask(id: &str) -> AgentEvent {
    let question: Question = serde_json::from_value(json!({
        "question": "Run it?", "options": [{"label": "Allow"}, {"label": "Refuse"}]
    }))
    .unwrap();
    AgentEvent::Ask {
        id: id.into(),
        agent_id: None,
        questions: vec![question],
    }
}

async fn answer(client: &mut Client, question: &OpenQuestion, text: &str) {
    client
        .send(&ClientMsg::Answer {
            session_id: question.session_id.clone(),
            question_id: question.question_id.clone(),
            answers: [("Run it?".to_string(), text.to_string())].into(),
        })
        .await;
}

#[tokio::test]
async fn a_start_turns_ready_with_what_the_backend_says() {
    let hub = hub().await;
    let mut client = Client::new(&hub).await;
    let start = client.start(&hub, "s", None).await;
    assert_eq!(start.backend.as_deref(), Some("fake"));
    assert_eq!(start.session_id.as_deref(), Some("fake-1"));
    let info = client.session(|i| !i.limits.is_empty()).await;
    assert_eq!(info.backend, "fake");
    assert_eq!(info.model.as_deref(), Some("f1"));
    assert_eq!(info.effort.as_deref(), Some("low"));
    assert_eq!(info.controls.unwrap().models, ["f1", "f2"]);
    assert!(!info.capabilities.notes && !info.capabilities.spend);
    assert_eq!(info.limits, [limit(10.0)]);
    assert!(info.cwd.ends_with("/proj"));
    assert!(info.connected);
    assert_eq!(client.slash("fake-1").await, ["compact", "rename"]);

    hub.say("fake-1", AgentEvent::Limits(vec![limit(20.0)]));
    client.session(|i| i.limits == [limit(20.0)]).await;
    hub.say(
        "fake-1",
        AgentEvent::Settings {
            model: "f2".into(),
            effort: None,
            controls: None,
        },
    );
    let info = client.session(|i| i.model.as_deref() == Some("f2")).await;
    assert_eq!((info.effort, info.controls), (None, None));
    hub.say("fake-1", AgentEvent::Name(Some("Named".into())));
    client.session(|i| i.name.as_deref() == Some("Named")).await;
    hub.handle.stop().await;
}

#[tokio::test]
async fn rows_and_a_turn_arrive_and_the_turns_end_notifies() {
    let hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    client
        .send(&ClientMsg::Watch {
            session_id: "fake-1".into(),
            watch: true,
        })
        .await;
    client
        .wait(|m| match m {
            ServerMsg::Watching { session_ids } if !session_ids.is_empty() => Some(()),
            _ => None,
        })
        .await;
    hub.say("fake-1", turn(true));
    hub.say(
        "fake-1",
        AgentEvent::Hub(ModEvent::Row(row("r1", "assistant"))),
    );
    hub.say("fake-1", turn(false));
    assert_eq!(client.row().await, "r1");
    let text = client
        .event(|e| match e {
            Event::Notification(n) if n.kind == NotificationKind::Turn => Some(n.text.clone()),
            _ => None,
        })
        .await;
    assert_eq!(text, "text of r1");
    hub.handle.stop().await;
}

#[tokio::test]
async fn prompts_aborts_and_switches_reach_the_session() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    let id = "fake-1";

    client.run(id, "p1", prompt("Fix it\nplease")).await;
    assert_eq!(
        hub.called().await,
        "fake-1 prompt \"Fix it\\nplease\" images 0"
    );
    client
        .session(|i| i.name.as_deref() == Some("Fix it"))
        .await;

    let image = Action::Prompt {
        text: "look".into(),
        images: vec![PromptImage {
            media_type: "image/png".into(),
            data: Some("iVBORw0KGgo=".into()),
            path: None,
        }],
    };
    client.run(id, "p2", image).await;
    assert_eq!(hub.called().await, "fake-1 prompt \"look\" images 1");

    client.command(id, "p3", prompt("fail")).await;
    assert_eq!(client.refused("p3").await, "it broke");
    hub.called().await;

    client.command(id, "a1", Action::Abort).await;
    assert_eq!(client.refused("a1").await, "not_busy");
    assert_eq!(hub.called().await, "fake-1 interrupt");
    *hub.script.interrupted.lock().unwrap() = Interrupted::Stopped {
        dropped: Vec::new(),
    };
    client.run(id, "a2", Action::Abort).await;
    hub.called().await;

    client
        .run(id, "m1", set_model(Some("f2"), Some("high")))
        .await;
    assert_eq!(hub.called().await, "fake-1 model f2");
    assert_eq!(hub.called().await, "fake-1 effort high");
    client
        .command(id, "m2", set_model(Some("nope"), None))
        .await;
    assert_eq!(client.refused("m2").await, "unknown_model");
    client.command(id, "m3", set_model(None, Some("max"))).await;
    assert_eq!(client.refused("m3").await, "no_effort");
    hub.called().await;
    hub.called().await;

    let note = Action::Note {
        agent_id: "x".into(),
        text: "hi".into(),
    };
    client.command(id, "n", note).await;
    assert_eq!(client.refused("n").await, "unsupported");
    hub.handle.stop().await;
}

#[tokio::test]
async fn slash_commands_are_calls_prompts_or_unknown() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    let id = "fake-1";

    client.run(id, "c", prompt("/compact")).await;
    assert_eq!(hub.called().await, "fake-1 compact");
    client.run(id, "r", prompt("/rename The name")).await;
    assert_eq!(hub.called().await, "fake-1 rename The name");
    client.command(id, "u", prompt("/review")).await;
    assert_eq!(client.refused("u").await, "unknown_command");

    let listed = |name: &str, source: &str| SlashCommand {
        name: name.into(),
        description: String::new(),
        source: source.into(),
        plugin: None,
        skill: false,
    };
    let commands = vec![listed("review", "user"), listed("compact", "user")];
    hub.say(id, AgentEvent::Hub(ModEvent::SlashCommands { commands }));
    hub.say(id, AgentEvent::Name(Some("seen".into())));
    client.session(|i| i.name.as_deref() == Some("seen")).await;
    assert_eq!(client.slash(id).await, ["review", "compact", "rename"]);
    client.run(id, "v", prompt("/review")).await;
    assert_eq!(hub.called().await, "fake-1 prompt \"/review\" images 0");
    client.run(id, "p", prompt("/review this")).await;
    assert_eq!(
        hub.called().await,
        "fake-1 prompt \"/review this\" images 0"
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_stop_closes_the_session_after_interrupting_a_turn() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    hub.say("fake-1", turn(true));
    client
        .event(|e| matches!(e, Event::Turn { busy: true, .. }).then_some(()))
        .await;
    client.run("fake-1", "stop", Action::Stop).await;
    assert_eq!(hub.called().await, "fake-1 interrupt");
    assert_eq!(hub.called().await, "fake-1 close");
    let info = client.session(|i| i.ended.is_some()).await;
    assert_eq!(info.ended.unwrap().reason.as_deref(), Some("exit"));
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_question_is_answered_closed_and_asked_anew_after_a_relaunch() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;

    hub.say("fake-1", ask("1"));
    let first = client.question().await;
    answer(&mut client, &first, "Allow").await;
    assert_eq!(
        client.closed(&first.question_id).await,
        QuestionOutcome::Answered
    );
    assert_eq!(hub.called().await, "fake-1 answer 1 Allow");

    hub.say("fake-1", ask("2"));
    let second = client.question().await;
    hub.say("fake-1", AgentEvent::AskClosed { id: "2".into() });
    assert_eq!(
        client.closed(&second.question_id).await,
        QuestionOutcome::Aborted
    );

    client.run("fake-1", "stop", Action::Stop).await;
    client.session(|i| i.ended.is_some()).await;
    assert_eq!(hub.called().await, "fake-1 close");
    client.start(&hub, "again", Some("fake-1")).await;

    // The new process counts its asks from the start again.
    hub.say("fake-1", ask("1"));
    let anew = client.question().await;
    assert_ne!(anew.question_id, first.question_id);
    // The old answer settles nothing.
    answer(&mut client, &first, "Allow").await;
    let reason = client
        .wait(|m| match m {
            ServerMsg::AnswerResult {
                accepted: false,
                reason,
                ..
            } => reason.clone(),
            _ => None,
        })
        .await;
    assert_eq!(reason, "stale");
    answer(&mut client, &anew, "Refuse").await;
    assert_eq!(hub.called().await, "fake-1 answer 1 Refuse");
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_resume_starts_with_its_rows_without_repeating_them() {
    let hub = hub().await;
    *hub.script.history.lock().unwrap() = vec![row("u1", "user"), row("u2", "assistant")];
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", Some("old")).await;
    for (uuid, role) in [("u2", "assistant"), ("u3", "user")] {
        hub.say("old", AgentEvent::Hub(ModEvent::Row(row(uuid, role))));
    }
    assert_eq!(client.row().await, "u1");
    assert_eq!(client.row().await, "u2");
    assert_eq!(client.row().await, "u3");
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_history_that_never_answers_does_not_hold_the_commands_back() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", Some("slow")).await;
    client.command("slow", "p1", prompt("go")).await;
    client
        .wait(|m| matches!(m, ServerMsg::Command(c) if c.command_id == "p1").then_some(()))
        .await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(10)).await;
    tokio::time::resume();
    assert_eq!(hub.called().await, r#"slow prompt "go" images 0"#);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_closed_session_ends_with_its_reason() {
    let hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    hub.say(
        "fake-1",
        AgentEvent::Closed {
            reason: "crashed".into(),
        },
    );
    let info = client.session(|i| i.ended.is_some()).await;
    assert_eq!(info.ended.unwrap().reason.as_deref(), Some("crashed"));
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_replaced_session_goes_on_under_its_new_id() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    let commands = vec![SlashCommand {
        name: "clear".into(),
        description: String::new(),
        source: "builtin".into(),
        plugin: None,
        skill: false,
    }];
    hub.say(
        "fake-1",
        AgentEvent::Hub(ModEvent::SlashCommands { commands }),
    );
    hub.say("fake-1", AgentEvent::Name(Some("Old".into())));
    client.session(|i| i.name.as_deref() == Some("Old")).await;
    client.command("fake-1", "clear", prompt("/clear")).await;
    assert_eq!(hub.called().await, "fake-1 prompt \"/clear\" images 0");

    hub.say(
        "fake-1",
        AgentEvent::Replaced {
            session_id: "next".into(),
        },
    );
    client.status("clear", CommandStatus::Done).await;
    let old = client
        .session(|i| i.session_id == "fake-1" && i.ended.is_some())
        .await;
    assert_eq!(old.ended.unwrap().reason.as_deref(), Some("clear"));
    let new = client
        .session(|i| i.session_id == "next" && !i.limits.is_empty())
        .await;
    assert_eq!(new.cleared_from.as_deref(), Some("fake-1"));
    assert_eq!(new.name, None);
    assert_eq!(new.model.as_deref(), Some("f1"));
    assert!(new.controls.is_some());
    assert_eq!(client.slash("next").await, ["clear", "compact", "rename"]);
    hub.script.release.notify_one();

    // The same events and handle serve the new id.
    client.run("next", "p", prompt("hello")).await;
    assert_eq!(hub.called().await, "fake-1 prompt \"hello\" images 0");
    hub.say(
        "fake-1",
        AgentEvent::Hub(ModEvent::Row(row("r", "assistant"))),
    );
    let session = client
        .event(|e| match e {
            Event::Row { session_id, .. } => Some(session_id.clone()),
            _ => None,
        })
        .await;
    assert_eq!(session, "next");
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_abort_and_an_answer_do_not_wait_for_a_prompt() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    let id = "fake-1";
    client.run(id, "taken", prompt("second")).await;
    hub.called().await;

    client.command(id, "hang", prompt("hang")).await;
    assert_eq!(hub.called().await, "fake-1 prompt \"hang\" images 0");
    client.command(id, "behind", prompt("third")).await;
    client.status("behind", CommandStatus::Queued).await;
    client.status("hang", CommandStatus::Queued).await;

    hub.say(id, ask("1"));
    let question = client.question().await;
    answer(&mut client, &question, "Allow").await;
    assert_eq!(hub.called().await, "fake-1 answer 1 Allow");

    *hub.script.interrupted.lock().unwrap() = Interrupted::Stopped {
        dropped: vec!["second".into()],
    };
    client.run(id, "abort", Action::Abort).await;
    assert_eq!(hub.called().await, "fake-1 interrupt");
    // Taken and done before, dropped from the session's queue.
    assert_eq!(client.refused("taken").await, "dropped");

    hub.script.release.notify_one();
    client.status("hang", CommandStatus::Done).await;
    client.status("behind", CommandStatus::Done).await;
    assert_eq!(hub.called().await, "fake-1 prompt \"third\" images 0");
    hub.handle.stop().await;
}

#[tokio::test]
async fn stopping_the_hub_does_not_wait_for_a_hung_call() {
    let mut hub = hub().await;
    let mut client = Client::new(&hub).await;
    client.start(&hub, "s", None).await;
    client.command("fake-1", "hang", prompt("hang")).await;
    hub.called().await;
    let began = std::time::Instant::now();
    hub.handle.stop().await;
    assert!(began.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn a_start_names_a_backend_the_hub_has() {
    let hub = hub().await;
    let mut client = Client::new(&hub).await;
    client
        .send(&start_msg(&hub, "s", Some("other"), None))
        .await;
    let failed = client.start_state("s", StartStatus::Failed).await;
    assert_eq!(failed.reason.as_deref(), Some("unknown_backend"));
    hub.handle.stop().await;
}

/// A Claude transcript under the hub's projects folder, of a session in `proj`.
fn transcript(hub: &Hub, id: &str) {
    let folder = hub._dir.path().join("projects/-proj");
    std::fs::create_dir_all(&folder).unwrap();
    let cwd = format!("{}/proj", hub.root);
    let line = json!({
        "type": "user", "uuid": "c1", "cwd": cwd, "timestamp": "2026-01-01T00:00:00Z",
        "message": {"role": "user", "content": "from claude"}
    });
    std::fs::write(folder.join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
}

async fn roots(client: &mut Client) -> StartOptions {
    client.send(&ClientMsg::Roots).await;
    client
        .wait(|m| match m {
            ServerMsg::Roots(options) => Some(options.clone()),
            _ => None,
        })
        .await
}

async fn history(client: &mut Client, session: &str) -> HistoryPage {
    client
        .send(&ClientMsg::History {
            session_id: session.into(),
            agent_id: None,
            before: None,
            limit: None,
        })
        .await;
    client
        .wait(|m| match m {
            ServerMsg::History(page) if page.session_id == session => Some(page.clone()),
            _ => None,
        })
        .await
}

#[tokio::test]
async fn roots_offer_every_backend() {
    let hub = hub().await;
    let mut client = Client::new(&hub).await;
    let options = roots(&mut client).await;
    assert_eq!(options.models, ["opus", "sonnet", "haiku"]);
    let offered: Vec<_> = options
        .backends
        .iter()
        .map(|b| (b.id.as_str(), b.name.as_str(), b.agents))
        .collect();
    assert_eq!(
        offered,
        [("claude", "Claude", true), ("fake", "Fake", false)]
    );
    assert_eq!(options.backends[0].models, options.models);
    assert_eq!(options.backends[1].models, ["f1", "f2"]);
    assert_eq!(options.backends[1].default_model.as_deref(), Some("f1"));
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_hub_with_claude_alone_sends_the_roots_it_did() {
    let hub = hub_with(false).await;
    let mut client = Client::new(&hub).await;
    let options = roots(&mut client).await;
    assert_eq!(
        serde_json::to_value(&options).unwrap(),
        json!({"roots": [hub.root], "models": ["opus", "sonnet", "haiku"], "default_model": null})
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn projects_and_history_go_over_both_backends() {
    let hub = hub().await;
    transcript(&hub, "theirs");
    *hub.script.past.lock().unwrap() = vec![Past {
        session_id: "ours".into(),
        cwd: format!("{}/proj", hub.root),
        title: "from the fake".into(),
        last_ms: 1,
    }];
    *hub.script.history.lock().unwrap() = vec![row("f1", "user")];
    let mut client = Client::new(&hub).await;

    client.send(&ClientMsg::Projects).await;
    let list = client
        .wait(|m| match m {
            ServerMsg::Projects(list) => Some(list.clone()),
            _ => None,
        })
        .await;
    assert_eq!(list.projects.len(), 1);
    assert_eq!(list.projects[0].sessions, 2);

    client
        .send(&ClientMsg::ProjectSessions {
            root: hub.root.clone(),
            path: "proj".into(),
        })
        .await;
    let sessions = client
        .wait(|m| match m {
            ServerMsg::ProjectSessions(list) => Some(list.sessions.clone()),
            _ => None,
        })
        .await;
    let listed: Vec<_> = sessions
        .iter()
        .map(|s| (s.session_id.as_str(), s.backend.as_deref()))
        .collect();
    assert_eq!(listed, [("theirs", None), ("ours", Some("fake"))]);

    let uuids = |page: HistoryPage| page.rows.into_iter().map(|r| r.uuid).collect::<Vec<_>>();
    // Claude's first, then the next while it doesn't know the session.
    assert_eq!(uuids(history(&mut client, "theirs").await), ["c1"]);
    assert_eq!(uuids(history(&mut client, "ours").await), ["f1"]);
    let none = history(&mut client, "nowhere").await;
    assert_eq!(none.reason.as_deref(), Some("unknown_session"));
    hub.handle.stop().await;
}
