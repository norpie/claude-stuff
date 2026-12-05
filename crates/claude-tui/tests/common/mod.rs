//! A temp hub for the tests: the hub's own server on a loopback port and its unix socket.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use claude_hub::server::{Config, Handle, serve_with_projects};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

pub struct TempHub {
    pub handle: Handle,
    pub socket: PathBuf,
    pub dir: PathBuf,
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
        first_message_timeout: Duration::from_millis(300),
    };
    let handle = serve_with_projects(config, Some(projects)).await.unwrap();
    TempHub {
        handle,
        socket,
        dir: dir.path().to_path_buf(),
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
