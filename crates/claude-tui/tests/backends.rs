//! The screens with a hub that has a backend beside Claude, which the test scripts.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use claude_hub::history::Page;
use claude_hub::protocol::{Answers, Capabilities, LimitInfo, ModEvent, ToolImageRef};
use claude_hub::server::backend::{
    AgentEvent, AgentSession, Backend, Choices, Held, Interrupted, Launch, LaunchError, Launched,
    Past, Progress, SessionError,
};
use claude_tui::{hubs, ui};
use futures_util::stream::{self, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::terminal::{Graphics, TerminalInfo};
use tuidom_ui::testing::Harness;

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xde, 0, 0, 0, 0x0c, b'I', b'D', b'A', b'T', 8,
    0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0, 0, 3, 1, 1, 0, 0x18, 0xdd, 0x8d, 0xb0, 0, 0, 0, 0, b'I', b'E',
    b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

/// What the test and the fake backend share.
#[derive(Default)]
struct Script {
    /// Whether its sessions take notes and serve tool images.
    able: bool,
    /// Its models after `gpt-a` and `gpt-b`.
    more_models: Mutex<Vec<String>>,
    /// The folder of its past session.
    cwd: Mutex<String>,
    launches: Mutex<Vec<Launch>>,
    events: Mutex<Option<mpsc::UnboundedSender<AgentEvent>>>,
    images: AtomicUsize,
}

impl Script {
    fn say(&self, event: AgentEvent) {
        let events = self.events.lock().unwrap();
        events.as_ref().expect("no session").send(event).unwrap();
    }

    fn event(&self, event: Value) {
        let event: ModEvent = serde_json::from_value(event).unwrap();
        self.say(AgentEvent::Hub(event));
    }

    fn launched(&self) -> Vec<Launch> {
        self.launches.lock().unwrap().clone()
    }
}

struct Fake(Arc<Script>);

struct FakeSession;

#[async_trait]
impl AgentSession for FakeSession {
    async fn prompt(&self, _text: &str, _images: &[PathBuf]) -> Result<(), SessionError> {
        Err(SessionError::Unsupported)
    }
    async fn interrupt(&self) -> Result<Interrupted, SessionError> {
        Ok(Interrupted::NotBusy)
    }
    async fn set_model(&self, _model: &str) -> Result<(), SessionError> {
        Ok(())
    }
    async fn set_effort(&self, _effort: &str) -> Result<(), SessionError> {
        Ok(())
    }
    async fn compact(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn rename(&self, _name: &str) -> Result<(), SessionError> {
        Ok(())
    }
    async fn answer(&self, _id: &str, _answers: &Answers) -> Result<(), SessionError> {
        Ok(())
    }
    async fn close(&self) -> Result<(), SessionError> {
        Ok(())
    }
}

#[async_trait]
impl Backend for Fake {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn name(&self) -> &'static str {
        "Codex"
    }

    async fn choices(&self) -> Result<Choices, String> {
        Ok(Choices {
            models: ["gpt-a", "gpt-b"]
                .map(String::from)
                .into_iter()
                .chain(self.0.more_models.lock().unwrap().clone())
                .collect(),
            default_model: None,
        })
    }

    async fn launch(
        &self,
        launch: Launch,
        _progress: &dyn Progress,
    ) -> Result<Launched, LaunchError> {
        self.0.launches.lock().unwrap().push(launch.clone());
        if launch.resume.as_deref() == Some("broken") {
            return Err(LaunchError {
                reason: "launch_failed",
                output: Some("first\nno such luck".into()),
            });
        }
        let (tx, rx) = mpsc::unbounded_channel();
        *self.0.events.lock().unwrap() = Some(tx);
        let events = stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        });
        let limit = |label: &str, percent| LimitInfo {
            label: label.into(),
            percent,
            resets_ms: None,
        };
        Ok(Launched::Held(Box::new(Held {
            session_id: launch.resume.unwrap_or_else(|| "codex-1".into()),
            name: None,
            model: Some("gpt-a".into()),
            effort: None,
            controls: None,
            capabilities: Capabilities {
                notes: self.0.able,
                tool_images: self.0.able,
                spend: false,
            },
            limits: vec![limit("5h", 12.0), limit("weekly", 3.0)],
            session: Arc::new(FakeSession),
            events: events.boxed(),
        })))
    }

    async fn past(&self) -> Result<Vec<Past>, String> {
        let cwd = self.0.cwd.lock().unwrap().clone();
        let past = |id: &str, title: &str, last_ms| Past {
            session_id: id.into(),
            cwd: cwd.clone(),
            title: title.into(),
            last_ms,
        };
        Ok(vec![
            past("codex-old", "old codex work", 2000),
            past("broken", "broken codex work", 1000),
        ])
    }

    async fn history(
        &self,
        _session_id: &str,
        _agent_id: Option<&str>,
        _before: Option<&str>,
        _limit: usize,
    ) -> Result<Page, &'static str> {
        Ok(Page {
            rows: Vec::new(),
            start: true,
        })
    }

    async fn tool_image(&self, _image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str> {
        self.0.images.fetch_add(1, Ordering::SeqCst);
        Ok(("image/png".into(), PNG.to_vec()))
    }
}

async fn wait_for(h: &mut Harness, needle: &str, present: bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let screen = h.screen();
        if screen.contains(needle) == present {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {needle:?} to be {}:\n{screen}",
            if present { "shown" } else { "gone" }
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A paired hub with the fake backend, and the screen on its board.
async fn board(able: bool) -> (common::TempHub, Arc<Script>, tempfile::TempDir, Harness) {
    let script = Arc::new(Script {
        able,
        ..Script::default()
    });
    let hub = common::start_with_backends("testbox", vec![Arc::new(Fake(script.clone()))]).await;
    *script.cwd.lock().unwrap() = hub.root.join("proj").display().to_string();
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path: &Path = dir.path();
    let path = path.to_path_buf();
    let mut h = Harness::new(120, 36, move || ui::root(path));
    wait_for(&mut h, "testbox connected", true).await;
    (hub, script, dir, h)
}

/// The start form in the hub's root.
async fn form(h: &mut Harness) {
    h.type_text("n");
    wait_for(h, "proj/  dev", true).await;
    h.type_text("s");
    wait_for(h, "Backend", true).await;
}

/// The past sessions of the only project.
async fn pasts(h: &mut Harness) {
    h.type_text("P");
    wait_for(h, "1 project", true).await;
    h.press(KeyCode::Enter);
    wait_for(h, "Codex · old codex work", true).await;
}

/// A Codex session, started from the form and opened.
async fn session(able: bool) -> (common::TempHub, Arc<Script>, tempfile::TempDir, Harness) {
    let (hub, script, dir, mut h) = board(able).await;
    form(&mut h).await;
    h.press(KeyCode::Right);
    wait_for(&mut h, "gpt-a", true).await;
    h.press_with(KeyCode::Char('s'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Message the session", true).await;
    (hub, script, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_form_offers_what_the_chosen_backend_has() {
    let (hub, script, _dir, mut h) = board(false).await;
    form(&mut h).await;
    let screen = h.screen();
    for word in ["Claude", "Codex", "opus", "haiku", "Agent"] {
        assert!(screen.contains(word), "{word}:\n{screen}");
    }

    // The backend is the first control; a model Codex hasn't is let go of.
    h.press(KeyCode::Tab);
    h.press(KeyCode::Right);
    h.press(KeyCode::BackTab);
    h.press(KeyCode::Right);
    wait_for(&mut h, "gpt-a", true).await;
    wait_for(&mut h, "haiku", false).await;
    assert!(!h.screen().contains("Agent"), "{}", h.screen());
    h.press_with(KeyCode::Char('s'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Message the session", true).await;
    let launched = script.launched();
    assert_eq!((&launched[0].model, &launched[0].agent), (&None, &None));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn more_models_than_fit_are_a_list() {
    let (hub, script, _dir, mut h) = board(false).await;
    *script.more_models.lock().unwrap() = (1..9).map(|n| format!("gpt-long-{n}")).collect();
    form(&mut h).await;
    h.press(KeyCode::Right);
    wait_for(&mut h, "haiku", false).await;
    assert!(!h.screen().contains("gpt-a"), "{}", h.screen());
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    h.type_text("long-7");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "gpt-long-7", true).await;
    h.press_with(KeyCode::Char('s'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Message the session", true).await;
    assert_eq!(script.launched()[0].model.as_deref(), Some("gpt-long-7"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_session_is_resumed_on_codex_with_its_own_model() {
    let (hub, script, _dir, mut h) = board(false).await;
    pasts(&mut h).await;
    wait_for(&mut h, "model default", true).await;
    h.type_text("m");
    wait_for(&mut h, "model gpt-a", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    let launched = script.launched();
    assert_eq!(launched[0].resume.as_deref(), Some("codex-old"));
    assert_eq!(launched[0].model.as_deref(), Some("gpt-a"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_launch_says_what_the_backend_said() {
    let (hub, _script, _dir, mut h) = board(false).await;
    pasts(&mut h).await;
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    common::wait_toast(&mut h, "Start failed").await;
    common::wait_toast(&mut h, "no such luck").await;
    // The starts in the modal keep the words and the whole output.
    h.type_text("n");
    wait_for(&mut h, "proj/  dev", true).await;
    h.type_text("s");
    wait_for(&mut h, "The session couldn't be started.", true).await;
    wait_for(&mut h, "first", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_shows_its_backend_limits_refusals_and_end() {
    let (hub, script, _dir, mut h) = session(false).await;
    wait_for(&mut h, "Codex · gpt-a", true).await;
    wait_for(&mut h, "5h 12% · weekly 3%", true).await;

    h.type_text("i");
    h.type_text("go");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Codex can't do that", true).await;

    script.say(AgentEvent::Closed {
        reason: "closed".into(),
    });
    wait_for(&mut h, "closed by", true).await;
    hub.handle.stop().await;
}

/// Opens the one agent of the session.
async fn agent(h: &mut Harness, script: &Script) {
    script.event(json!({"type": "agent", "id": "a1", "agent_type": "Explore",
                        "description": "look around", "status": "running"}));
    script.event(
        json!({"type": "row", "uuid": "r1", "agent_id": "a1", "at_ms": 1,
                        "role": "assistant", "door": "stream",
                        "blocks": [{"type": "text", "text": "agent found it"}]}),
    );
    wait_for(h, "Explore  look", true).await;
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    h.type_text("l");
    h.type_text("j");
    wait_for(h, "agent found it", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_has_a_box_with_notes() {
    let (hub, script, _dir, mut h) = session(true).await;
    agent(&mut h, &script).await;
    wait_for(&mut h, "Note to this agent", true).await;
    hub.handle.stop().await;
}

// One screen per test: a second one in the same process loses the form's focus at times.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_has_no_box_without_notes() {
    let (hub, script, _dir, mut h) = session(false).await;
    agent(&mut h, &script).await;
    wait_for(&mut h, "Message the session", false).await;
    let screen = h.screen();
    assert!(!screen.contains("Note to this agent"), "{screen}");
    assert!(!screen.contains("Agents take no messages"), "{screen}");
    // The main conversation's box comes back.
    h.type_text("k");
    wait_for(&mut h, "Message the session", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tools_image_is_asked_for_with_tool_images() {
    tools_image(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tools_image_is_not_asked_for_without_tool_images() {
    tools_image(false).await;
}

async fn tools_image(able: bool) {
    let (hub, script, _dir, mut h) = session(able).await;
    h.runtime().set_terminal_info(TerminalInfo {
        graphics: Graphics {
            sixel: true,
            ..Default::default()
        },
        ..Default::default()
    });
    script.event(
        json!({"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant",
            "door": "stream", "blocks": [{"type": "tool_use", "id": "toolu_read", "name": "Read",
                                          "input": {"file_path": "/work/shot.png"}}]}),
    );
    script.event(
        json!({"type": "row", "uuid": "t2", "at_ms": 4, "role": "user",
            "door": "stream", "blocks": [{"type": "tool_result", "tool_use_id": "toolu_read",
                "is_error": false, "text": "",
                "images": [{"media_type": "image/png", "bytes": PNG.len()}]}]}),
    );
    if able {
        let deadline = Instant::now() + Duration::from_secs(30);
        while script.images.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "not asked:\n{}", h.screen());
            h.screen();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    } else {
        wait_for(&mut h, "▣", true).await;
        for _ in 0..10 {
            h.screen();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(script.images.load(Ordering::SeqCst), 0);
    }
    hub.handle.stop().await;
}
