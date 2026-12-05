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
