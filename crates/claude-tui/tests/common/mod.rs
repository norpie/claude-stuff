//! A temp hub for the tests: the hub's own server on a loopback port and its unix socket.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_TELL_AFTER, Handle, serve_with_projects,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tuidom_ui::testing::Harness;

pub struct TempHub {
    pub handle: Handle,
    pub socket: PathBuf,
    pub dir: PathBuf,
    /// The folder a start-capable hub starts sessions under (empty for a plain one).
    pub root: PathBuf,
    /// Where the fake tmux logs its calls (empty for a plain hub).
    pub tools: PathBuf,
    _dir: tempfile::TempDir,
}

/// Starts a hub that calls itself `machine`.
pub async fn start(machine: &str) -> TempHub {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("mod.sock");
    let projects = dir.path().join("projects");
    let config = Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: machine.into(),
        poll_hold: Duration::from_millis(200),
        state_dir: dir.path().join("state"),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
        tell_after: DEFAULT_TELL_AFTER,
    };
    let handle = serve_with_projects(config, Some(projects)).await.unwrap();
    TempHub {
        handle,
        socket,
        dir: dir.path().to_path_buf(),
        root: PathBuf::new(),
        tools: PathBuf::new(),
        _dir: dir,
    }
}

/// One request over the hub's unix socket; the status and the JSON body.
pub async fn request(socket: &Path, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: hub\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = UnixStream::connect(socket).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8(raw).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

pub async fn post(socket: &Path, path: &str, body: Value) -> (u16, Value) {
    request(socket, "POST", path, Some(body)).await
}

impl TempHub {
    /// A fresh pairing payload, as `claude-hub pair` prints it.
    pub async fn payload(&self) -> String {
        let (status, reply) = post(&self.socket, "/admin/pair", json!({})).await;
        assert_eq!(status, 200, "{reply}");
        reply["payload"].as_str().unwrap().to_string()
    }

    /// A session's first request, as the mod sends it.
    pub async fn hello(&self, id: &str, cwd: &str, branch: &str) {
        let body = json!({"session_id": id, "cwd": cwd, "branch": branch,
                          "mod_version": "0.1.0", "started_ms": 1});
        let (status, reply) = post(&self.socket, "/mod/hello", body).await;
        assert_eq!((status, &reply["known"]), (200, &json!(true)));
        // The board orders idle sessions by their last hello, so each one gets its own millisecond.
        tokio::time::sleep(Duration::from_millis(3)).await;
    }

    /// A batch of mod events for a session that has said hello.
    pub async fn events(&self, id: &str, events: Value) {
        let body = json!({"session_id": id, "events": events});
        let (_, reply) = post(&self.socket, "/mod/events", body).await;
        assert_eq!(reply["known"], json!(true));
    }
}

/// The session the hub's history fixtures record (its main transcript is `<id>.jsonl`).
pub const FIXTURE_SESSION: &str = "b974c87d-cfc5-4df4-988b-4dca0231eef1";

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

impl TempHub {
    /// Copies the hub's recorded session files under this hub's directory; returns the main
    /// transcript's path.
    pub fn place_history_fixture(&self) -> PathBuf {
        let from =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../claude-hub/tests/fixtures/history");
        let to = self.dir.join("history");
        copy_dir(&from, &to);
        to.join(format!("{FIXTURE_SESSION}.jsonl"))
    }

    /// A session's first request naming its transcript file, as the mod sends it.
    pub async fn hello_with_transcript(&self, id: &str, cwd: &str, transcript: &Path) {
        let body = json!({"session_id": id, "cwd": cwd, "branch": "main",
                          "mod_version": "0.1.0", "started_ms": 1,
                          "transcript_path": transcript});
        let (status, reply) = post(&self.socket, "/mod/hello", body).await;
        assert_eq!((status, &reply["known"]), (200, &json!(true)));
    }

    /// A text row of the main conversation (or of `agent`'s).
    pub async fn say(&self, id: &str, uuid: &str, agent: Option<&str>, role: &str, text: &str) {
        self.events(
            id,
            json!([{"type": "row", "uuid": uuid, "agent_id": agent, "at_ms": 1, "role": role,
                    "door": if role == "user" { "prompt" } else { "response" },
                    "blocks": [{"type": "text", "text": text}]}]),
        )
        .await;
    }

    /// Opens a question the way the mod does and keeps asking until the hub says it is answered
    /// or closed (the hub holds each ask a little, then reports it still open). The reply is the
    /// last one: `{"status": "answered", "answers": {...}}` or `{"status": "closed"}`. Every
    /// request and the whole wait are bounded.
    pub fn ask(
        &self,
        session: &str,
        question_id: &str,
        questions: Value,
    ) -> tokio::task::JoinHandle<Value> {
        let socket = self.socket.clone();
        let body = json!({"session_id": session, "question_id": question_id,
                          "agent_id": null, "questions": questions});
        tokio::spawn(async move {
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            loop {
                let (_, reply) = tokio::time::timeout(
                    Duration::from_secs(10),
                    post(&socket, "/mod/ask", body.clone()),
                )
                .await
                .expect("a held /mod/ask never returned");
                if reply["status"] != "open" {
                    return reply;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the question was never settled"
                );
            }
        })
    }

    /// The mod's word that a question was answered in the terminal.
    pub async fn answered_in_terminal(&self, session: &str, question_id: &str, answers: Value) {
        self.events(
            session,
            json!([{"type": "question_done", "question_id": question_id, "by": "terminal",
                    "answers": answers}]),
        )
        .await;
    }
}

impl TempHub {
    /// A session's first request from a mod that runs commands (`"commands": true`).
    pub async fn hello_runs_commands(&self, id: &str, cwd: &str, branch: &str) {
        let body = json!({"session_id": id, "cwd": cwd, "branch": branch,
                          "mod_version": "0.1.0", "started_ms": 1, "commands": true});
        let (status, reply) = post(&self.socket, "/mod/hello", body).await;
        assert_eq!((status, &reply["known"]), (200, &json!(true)));
    }

    /// The commands the mod's poll returns next, waiting through empty holds. Every request and
    /// the whole wait are bounded; the reply's `commands` array.
    pub async fn poll_commands(&self, session: &str) -> Vec<Value> {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let (_, reply) = tokio::time::timeout(
                Duration::from_secs(10),
                post(&self.socket, "/mod/poll", json!({"session_id": session})),
            )
            .await
            .expect("a held /mod/poll never returned");
            let commands = reply["commands"].as_array().cloned().unwrap_or_default();
            if !commands.is_empty() {
                return commands;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no command reached the poll"
            );
        }
    }

    /// One poll that is expected to come back empty after its hold.
    pub async fn poll_empty(&self, session: &str) {
        let (_, reply) = tokio::time::timeout(
            Duration::from_secs(10),
            post(&self.socket, "/mod/poll", json!({"session_id": session})),
        )
        .await
        .expect("a held /mod/poll never returned");
        assert_eq!(reply["commands"], json!([]), "a command arrived");
    }

    /// The mod's word on a command: `queued`, `done`, `refused` or `failed`.
    pub async fn command_result(
        &self,
        session: &str,
        command_id: &str,
        status: &str,
        reason: Option<&str>,
    ) {
        self.events(
            session,
            json!([{"type": "command_result", "command_id": command_id, "status": status,
                    "reason": reason}]),
        )
        .await;
    }

    /// The mod's list of slash commands: `(name, description, skill)`.
    pub async fn slash_commands(&self, session: &str, commands: &[(&str, &str, bool)]) {
        let list: Vec<Value> = commands
            .iter()
            .map(|(name, description, skill)| {
                json!({"name": name, "description": description, "source": "user", "skill": skill})
            })
            .collect();
        self.events(
            session,
            json!([{"type": "slash_commands", "commands": list}]),
        )
        .await;
    }
}

/// A stand-in for tmux: logs each call's arguments, a line each, and answers as tmux would.
const FAKE_TMUX: &str = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$*" >> "$dir/tmux.log"
case "$1" in
  has-session) test -e "$dir/has-session" ;;
  new-session) touch "$dir/has-session"; echo '%7' ;;
  new-window) echo '%8' ;;
  send-keys) ;;
  capture-pane) printf 'fish: Unknown command: claude\n\n$ \n' ;;
  *) echo "unknown command $1" >&2; exit 1 ;;
esac
"#;

/// Starts a hub that can start sessions: one root holding `proj` (a git repo on `dev` with a
/// project agent `helper`) and `plain`, the models `opus` and `haiku`, the fake tmux, and a
/// session that doesn't say hello within `hello_timeout` fails its start.
pub async fn start_with_starts(machine: &str, hello_timeout: Duration) -> TempHub {
    starts_hub(machine, hello_timeout, Extra::default()).await
}

/// What `starts_hub` adds to the plain start-capable hub.
#[derive(Default)]
struct Extra {
    two_roots: bool,
    backends: Vec<std::sync::Arc<dyn claude_hub::server::backend::Backend>>,
    /// An orchestrator in `orchestrator` under the hub's directory, its agent among the user's.
    orchestrator: bool,
}

/// `start_with_starts` on a hub that offers an orchestrator.
pub async fn start_with_orchestrator(machine: &str) -> TempHub {
    let extra = Extra {
        orchestrator: true,
        ..Extra::default()
    };
    starts_hub(machine, Duration::from_secs(60), extra).await
}

/// `start_with_starts` with backends beside Claude.
pub async fn start_with_backends(
    machine: &str,
    backends: Vec<std::sync::Arc<dyn claude_hub::server::backend::Backend>>,
) -> TempHub {
    let extra = Extra {
        backends,
        ..Extra::default()
    };
    starts_hub(machine, Duration::from_secs(60), extra).await
}

/// `start_with_starts` with a second root, `second`, beside the first.
pub async fn start_with_two_roots(machine: &str) -> TempHub {
    let extra = Extra {
        two_roots: true,
        ..Extra::default()
    };
    starts_hub(machine, Duration::from_secs(60), extra).await
}

async fn starts_hub(machine: &str, hello_timeout: Duration, extra: Extra) -> TempHub {
    let Extra {
        two_roots,
        backends,
        orchestrator,
    } = extra;
    use claude_hub::server::start::StartConfig;
    use claude_hub::server::{Options, serve_with};
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("proj/.git")).unwrap();
    std::fs::write(root.join("proj/.git/HEAD"), "ref: refs/heads/dev\n").unwrap();
    std::fs::create_dir_all(root.join("proj/.claude/agents")).unwrap();
    std::fs::write(
        root.join("proj/.claude/agents/helper.md"),
        "---\nname: helper\ndescription: Helps.\n---\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("plain")).unwrap();
    let tools = dir.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let tmux = tools.join("tmux");
    std::fs::write(&tmux, FAKE_TMUX).unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();

    let socket = dir.path().join("mod.sock");
    let config = Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: machine.into(),
        poll_hold: Duration::from_millis(200),
        state_dir: dir.path().join("state"),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
        tell_after: DEFAULT_TELL_AFTER,
    };
    let mut start = StartConfig {
        roots: if two_roots {
            let second = dir.path().join("second");
            std::fs::create_dir_all(second.join("other")).unwrap();
            vec![root.clone(), second]
        } else {
            vec![root.clone()]
        },
        models: vec!["opus".into(), "haiku".into()],
        tmux: tmux.display().to_string(),
        tmux_session: "hub-test".into(),
        hello_timeout,
        ..StartConfig::default()
    };
    if orchestrator {
        let agents = dir.path().join("agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(
            agents.join("orchestrator.md"),
            "---\nname: orchestrator\ndescription: Orchestrates.\n---\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("sessions")).unwrap();
        start.orchestrator_dir = Some(dir.path().join("orchestrator"));
        start.sessions_dir = Some(dir.path().join("sessions"));
        start.user_agents = Some(agents);
    }
    let handle = serve_with(
        config,
        Options {
            projects_dir: Some(dir.path().join("projects")),
            start,
            usage: Default::default(),
            images_dir: None,
            backends,
            locks: Default::default(),
        },
    )
    .await
    .unwrap();
    TempHub {
        handle,
        socket,
        dir: dir.path().to_path_buf(),
        root: root.canonicalize().unwrap(),
        tools,
        _dir: dir,
    }
}

impl TempHub {
    /// The tmux calls the hub made so far, a line each.
    pub fn tmux_log(&self) -> Vec<String> {
        std::fs::read_to_string(self.tools.join("tmux.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The session id the hub gave a start, from the `claude` command it typed (`--session-id`
    /// for a new session, `--resume` for a resumed one). Waits for it, bounded.
    pub async fn started_session_id(&self) -> String {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            for line in self.tmux_log() {
                for flag in ["--session-id ", "--resume "] {
                    if let Some((_, rest)) = line.split_once(flag) {
                        return rest.split(' ').next().unwrap().to_string();
                    }
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no claude was typed into tmux"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The hello of the session a start launched: its id and folder.
    pub async fn hello_started(&self, session_id: &str, cwd: &Path) {
        let body = json!({"session_id": session_id, "cwd": cwd, "branch": "dev",
                          "mod_version": "0.1.0", "started_ms": 1, "tmux_pane": "%7"});
        let (status, reply) = post(&self.socket, "/mod/hello", body).await;
        assert_eq!((status, &reply["known"]), (200, &json!(true)));
    }

    /// The hello of a session running as the orchestrator, in the orchestrator's directory.
    pub async fn hello_orchestrator(&self, session_id: &str) {
        let cwd = self.dir.join("orchestrator");
        std::fs::create_dir_all(&cwd).unwrap();
        let body = json!({"session_id": session_id, "cwd": cwd.canonicalize().unwrap(),
                          "agent_type": "orchestrator", "mod_version": "0.1.0",
                          "started_ms": 1, "tmux_pane": "%7"});
        let (status, reply) = post(&self.socket, "/mod/hello", body).await;
        assert_eq!((status, &reply["known"]), (200, &json!(true)));
    }

    /// `<projects>/-p/<id>.jsonl`: a past session in `cwd` with a first prompt.
    pub fn past_session(&self, id: &str, cwd: &Path, prompt: &str, age_secs: u64) {
        let dir = self.dir.join("projects/-p");
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!(
            "{{\"type\":\"mode\",\"mode\":\"normal\"}}\n{{\"type\":\"attachment\",\"cwd\":{:?}}}\n{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{prompt:?}}}}}\n",
            cwd.display().to_string()
        );
        let path = dir.join(format!("{id}.jsonl"));
        std::fs::write(&path, text).unwrap();
        let at = std::time::SystemTime::now() - Duration::from_secs(age_secs);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
}

impl TempHub {
    /// A session's use of the review queue (`POST /mod/review`); the reply.
    pub async fn review(&self, session: &str, mut body: Value) -> Value {
        body["session_id"] = json!(session);
        let (status, reply) = post(&self.socket, "/mod/review", body).await;
        assert_eq!(status, 200, "{reply}");
        reply
    }

    /// Posts a review item: `kind` is `done`, `problem`, `action` or `decision`; `extra`'s fields
    /// (`options`, `default`, ...) join the request.
    pub async fn review_post(
        &self,
        session: &str,
        key: &str,
        kind: &str,
        title: &str,
        extra: Value,
    ) -> Value {
        let mut body = json!({"action": "post", "key": key, "kind": kind, "title": title,
                              "text": "first line\nsecond line"});
        if let Value::Object(extra) = extra {
            for (k, v) in extra {
                body[k] = v;
            }
        }
        self.review(session, body).await
    }
}

impl TempHub {
    /// A session's own notification (`POST /mod/notify`); the notification's id.
    pub async fn notify(&self, session: &str, title: &str, text: &str) -> String {
        let (status, reply) = post(
            &self.socket,
            "/mod/notify",
            json!({"session_id": session, "title": title, "text": text}),
        )
        .await;
        assert_eq!((status, &reply["known"]), (200, &json!(true)), "{reply}");
        reply["notification_id"].as_str().unwrap().to_string()
    }

    /// A main-conversation turn that ends: the hub notifies the devices watching the session.
    pub async fn turn_ended(&self, session: &str, text: &str) {
        self.events(
            session,
            json!([
                {"type": "turn_start", "at_ms": 1},
                {"type": "row", "uuid": "turn-row", "at_ms": 2, "role": "assistant",
                 "door": "transcript", "blocks": [{"type": "text", "text": text}]},
                {"type": "turn_end", "reason": "stop", "at_ms": 3}
            ]),
        )
        .await;
    }
}

/// Waits until a toast shows `needle`. The headless clock is frozen, so each round moves it on a
/// little: a toast slides in over 400 ms and stays 4 s.
pub async fn wait_toast(h: &mut Harness, needle: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        h.advance(Duration::from_millis(50));
        let screen = h.screen();
        if screen.contains(needle) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "waiting for a toast with {needle:?}:\n{screen}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The usage fixtures of the usage crate: a session's transcript and the daemon's `state.json`.
fn spend_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../claude-usage/tests/fixtures/spend")
}

/// The fixture's weekly reset; its transcripts' rows sit in the week before it, one just outside.
const FIXTURE_RESET: &str = "2026-12-09T23:00:00Z";

/// Hours from now to the reset that `fixture_state` sets.
const RESET_IN_HOURS: i64 = 3 * 24 + 21;

/// The fixture's `state.json` read at `now`: its times moved to now (the reset three days on),
/// and the scales raised so the fixture session's share is above the hub's rounding.
fn fixture_state(now: jiff::Timestamp) -> Value {
    use jiff::SignedDuration;
    let mut state: Value =
        serde_json::from_slice(&std::fs::read(spend_fixtures().join("state.json")).unwrap())
            .unwrap();
    let at = |hours: i64| {
        Value::String(
            now.checked_add(SignedDuration::from_hours(hours))
                .unwrap()
                .to_string(),
        )
    };
    for key in ["fetched_at", "last_attempt_at", "next_poll_at"] {
        state[key] = at(0);
    }
    state["snapshot"]["fetched_at"] = at(0);
    for limit in state["snapshot"]["limits"].as_array_mut().unwrap() {
        limit["resets_at"] = at(RESET_IN_HOURS);
    }
    for key in ["weekly_all", "weekly_scoped:Fable"] {
        state["forecasts"][key]["resets_at"] = at(RESET_IN_HOURS);
    }
    for (key, scale) in [("weekly_all", 100.0), ("weekly_scoped:Fable", 50.0)] {
        state["forecasts"][key]["scale"] = scale.into();
    }
    state
}

/// Copies a fixture transcript with each row's `timestamp` moved by `shift`, so the rows keep
/// their place in the week `fixture_state` sets, whatever the date.
fn copy_shifted(from: &Path, to: &Path, shift: jiff::SignedDuration) {
    let mut out = String::new();
    for line in std::fs::read_to_string(from).unwrap().lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        if let Some(at) = row["timestamp"].as_str() {
            let at: jiff::Timestamp = at.parse().unwrap();
            row["timestamp"] = Value::String(at.checked_add(shift).unwrap().to_string());
        }
        out.push_str(&row.to_string());
        out.push('\n');
    }
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(to, out).unwrap();
}

/// A hub that reads the usage of a daemon directory holding the fixture's `state.json`, and
/// the transcript of the fixture session `session` to work its spend out from. Returns the
/// transcript's path for the session's hello.
pub async fn start_with_usage(machine: &str) -> (TempHub, PathBuf) {
    start_usage(machine, false, |_| {}).await
}

/// Like [`start_with_usage`], with a store that holds the fixture transcripts' usage and three
/// readings (two days, one day and an hour ago), and `edit` applied to `state.json` first.
pub async fn start_with_usage_history(
    machine: &str,
    edit: impl FnOnce(&mut Value),
) -> (TempHub, PathBuf) {
    start_usage(machine, true, edit).await
}

async fn start_usage(
    machine: &str,
    history: bool,
    edit: impl FnOnce(&mut Value),
) -> (TempHub, PathBuf) {
    use claude_hub::server::usage::UsageConfig;
    use claude_hub::server::{Options, serve_with};

    let dir = tempfile::tempdir().unwrap();
    let usage = dir.path().join("usage");
    std::fs::create_dir_all(&usage).unwrap();
    let mut store = claude_usage::store::Store::open(&usage.join("usage.db")).unwrap();
    let now = jiff::Timestamp::now();
    let mut state = fixture_state(now);
    edit(&mut state);
    std::fs::write(usage.join("state.json"), state.to_string()).unwrap();
    let reset = now
        .checked_add(jiff::SignedDuration::from_hours(RESET_IN_HOURS))
        .unwrap()
        // The view rounds the reset to the minute to place its windows; the rows keep their place
        // against that edge whatever second the test runs in.
        .round(jiff::Unit::Minute)
        .unwrap();
    let shift = reset.duration_since(FIXTURE_RESET.parse().unwrap());
    let project = dir.path().join("projects/p");
    for file in [
        "session.jsonl",
        "session/subagents/agent-a1.jsonl",
        "session/subagents/agent-a2.jsonl",
    ] {
        copy_shifted(&spend_fixtures().join(file), &project.join(file), shift);
    }
    if history {
        let mut ingester = store.load_ingester().unwrap();
        store
            .ingest(&mut ingester, &dir.path().join("projects"))
            .unwrap();
        for (hours, percent) in [(48, 10.0), (24, 16.0), (1, 21.0)] {
            let mut snapshot = state["snapshot"].clone();
            snapshot["fetched_at"] = Value::String(
                now.checked_sub(jiff::SignedDuration::from_hours(hours))
                    .unwrap()
                    .to_string(),
            );
            for limit in snapshot["limits"].as_array_mut().unwrap() {
                limit["percent"] = percent.into();
            }
            store
                .insert(&serde_json::from_value(snapshot).unwrap())
                .unwrap();
        }
    }
    drop(store);

    let socket = dir.path().join("mod.sock");
    let config = Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: machine.into(),
        poll_hold: Duration::from_millis(200),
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
            start: Default::default(),
            usage: UsageConfig {
                dir: Some(usage),
                spend_every: Duration::from_millis(100),
                ..UsageConfig::default()
            },
            images_dir: None,
            backends: Vec::new(),
            locks: Default::default(),
        },
    )
    .await
    .unwrap();
    let transcript = project.join("session.jsonl");
    (
        TempHub {
            handle,
            socket,
            dir: dir.path().to_path_buf(),
            root: PathBuf::new(),
            tools: PathBuf::new(),
            _dir: dir,
        },
        transcript,
    )
}

impl TempHub {
    /// Sets a session's context, as the mod's batch does.
    pub async fn context(&self, id: &str, tokens: u64, window: u64, autocompact_at: Option<u64>) {
        let mut ctx = json!({"tokens": tokens, "window": window});
        if let Some(at) = autocompact_at {
            ctx["autocompact_at"] = json!(at);
        }
        let body = json!({"session_id": id, "events": [], "context": ctx});
        let (_, reply) = post(&self.socket, "/mod/events", body).await;
        assert_eq!(reply["known"], json!(true));
    }
}

/// A hub that reads `workflow-lock` records from a temp folder and claude's session files from
/// another. Returns the hub, the records' folder and the session files' folder.
pub async fn start_with_locks(machine: &str) -> (TempHub, PathBuf, PathBuf) {
    use claude_hub::server::locks::LocksConfig;
    use claude_hub::server::{Options, serve_with};

    let dir = tempfile::tempdir().unwrap();
    let locks = dir.path().join("locks");
    let sessions = dir.path().join("sessions");
    std::fs::create_dir(&locks).unwrap();
    std::fs::create_dir(&sessions).unwrap();
    let socket = dir.path().join("mod.sock");
    let config = Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: machine.into(),
        poll_hold: Duration::from_millis(200),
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
            start: Default::default(),
            usage: Default::default(),
            images_dir: None,
            backends: Vec::new(),
            locks: LocksConfig {
                dir: Some(locks.clone()),
                sessions_dir: Some(sessions.clone()),
                tick: Duration::from_millis(200),
                quiet: Duration::from_millis(50),
                max_wait: Duration::from_millis(300),
            },
        },
    )
    .await
    .unwrap();
    (
        TempHub {
            handle,
            socket,
            dir: dir.path().to_path_buf(),
            root: PathBuf::new(),
            tools: PathBuf::new(),
            _dir: dir,
        },
        locks,
        sessions,
    )
}

/// Child processes that stay alive for a minute, so lock records can name live pids.
pub struct Sleepers(Vec<std::process::Child>);

impl Sleepers {
    pub fn new() -> Sleepers {
        Sleepers(Vec::new())
    }

    pub fn spawn(&mut self) -> u32 {
        let child = std::process::Command::new("sleep")
            .arg("60")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        self.0.push(child);
        pid
    }
}

impl Drop for Sleepers {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// `age_secs` ago, as the records write their start: local time, `%Y-%m-%d %H:%M:%S`.
pub fn local_ago(age_secs: i64) -> String {
    jiff::Zoned::now()
        .checked_sub(jiff::SignedDuration::from_secs(age_secs))
        .unwrap()
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// A `workflow-lock` record for a live pid, written by a rename as the script does: its pid, the
/// process's start ticks, `claude`, `session`, the start time `started`, `command`, then `extra`
/// lines.
pub fn write_lock_record(
    dir: &Path,
    name: &str,
    pid: u32,
    session: &str,
    started: &str,
    command: &str,
    extra: &[&str],
) {
    let ticks = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let ticks = ticks
        .rsplit_once(") ")
        .unwrap()
        .1
        .split_whitespace()
        .nth(19)
        .unwrap();
    let mut text = format!("{pid}\n{ticks}\nclaude\n{session}\n{started}\n{command}\n");
    for line in extra {
        text.push_str(line);
        text.push('\n');
    }
    let tmp = dir.join(format!(".{name}.tmp"));
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, dir.join(name)).unwrap();
}
