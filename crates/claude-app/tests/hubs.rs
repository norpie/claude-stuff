//! The app's hub connections against a real hub on loopback.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use claude_app_lib::hubs::{BoardView, Hubs, Status};
use claude_hub::server::{Config, Handle, serve};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

struct Hub {
    handle: Handle,
    socket: PathBuf,
}

async fn start_hub(dir: &Path, listen: SocketAddr) -> Hub {
    let socket = dir.join("mod.sock");
    let handle = serve(Config {
        socket: socket.clone(),
        listen,
        machine: "testbox".into(),
        poll_hold: Duration::from_secs(1),
        state_dir: dir.join("state"),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: Duration::from_millis(500),
    })
    .await
    .unwrap();
    Hub { handle, socket }
}

async fn post(socket: &Path, path: &str, body: Value) -> Value {
    let body = body.to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: hub\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = UnixStream::connect(socket).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8(raw).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    serde_json::from_str(body).unwrap_or(Value::Null)
}

async fn payload(hub: &Hub) -> String {
    let reply = post(&hub.socket, "/admin/pair", json!({})).await;
    reply["payload"].as_str().unwrap().to_string()
}

fn hello(id: &str) -> Value {
    json!({"session_id": id, "cwd": "/work/project/sub", "repo_root": "/work/project",
           "branch": "main", "mod_version": "0.1.0", "started_ms": 1})
}

async fn wait_for(hubs: &Hubs, what: &str, test: impl Fn(&BoardView) -> bool) -> BoardView {
    let start = Instant::now();
    loop {
        let view = hubs.view();
        if test(&view) {
            return view;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}: {view:#?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn connected(view: &BoardView) -> bool {
    view.hubs.len() == 1 && matches!(view.hubs[0].status, Status::Connected { .. })
}

#[tokio::test(flavor = "multi_thread")]
async fn pair_see_sessions_and_reconnect() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let app_dir = dir.path().join("app");
    let hubs = Hubs::new(app_dir.clone(), "test".into());

    assert!(hubs.pair("not a payload").await.is_err());
    let machine = hubs.pair(&payload(&hub).await).await.unwrap();
    assert_eq!(machine, "testbox");
    let file = app_dir.join(format!("{}.json", hub.handle.hub_id));
    assert!(file.exists());

    post(&hub.socket, "/mod/hello", hello("s1")).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "s1", "events": [
            {"type": "turn_start"},
            {"type": "agent", "id": "a1", "agent_type": "Explore", "description": "look",
             "status": "running"},
        ]}),
    )
    .await;
    let view = wait_for(&hubs, "the session and its agent", |v| {
        v.sessions.len() == 1 && v.sessions[0].busy && v.sessions[0].agents.len() == 1
    })
    .await;
    let s = &view.sessions[0];
    assert_eq!(
        (s.project.as_str(), s.machine.as_str()),
        ("project", "testbox")
    );
    assert!(s.live && s.connected);
    assert_eq!(s.agents[0].agent_type, "Explore");

    // A forced reconnect resumes: the board stays, and later events still arrive.
    let token_before = std::fs::read_to_string(&file).unwrap();
    hubs.reconnect();
    wait_for(&hubs, "the token to rotate", |_| {
        std::fs::read_to_string(&file).unwrap() != token_before
    })
    .await;
    wait_for(&hubs, "connected again", connected).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "s1", "events": [
            {"type": "agent_report", "agent_id": "a1", "status": "completed"},
            {"type": "turn_end"},
        ]}),
    )
    .await;
    wait_for(&hubs, "the agent to finish", |v| {
        v.sessions.len() == 1 && !v.sessions[0].busy && !v.sessions[0].agents[0].running
    })
    .await;

    // The hub restarts on the same port: the app reconnects by itself with its saved token.
    let addr = hub.handle.addr;
    hub.handle.stop().await;
    // `Handle::stop` ends the listener but not the open connections (a real hub's exit ends
    // both), so the app drops its own.
    hubs.reconnect();
    wait_for(&hubs, "the drop", |v| {
        matches!(v.hubs[0].status, Status::Disconnected { .. }) && !v.sessions[0].live
    })
    .await;
    let hub = start_hub(dir.path(), addr).await;
    hubs.reconnect();
    // A restarted hub has a new run: a fresh snapshot, in which s1 is gone.
    wait_for(&hubs, "reconnect after the restart", |v| {
        connected(v) && v.sessions.is_empty()
    })
    .await;

    // A second app instance on the same directory starts from the saved credentials.
    drop(hubs);
    let again = Hubs::new(app_dir.clone(), "test".into());
    assert!(again.start_saved().is_empty());
    post(&hub.socket, "/mod/hello", hello("s2")).await;
    wait_for(&again, "s2 from saved credentials", |v| {
        connected(v) && v.sessions.len() == 1
    })
    .await;

    assert!(again.remove(&hub.handle.hub_id).unwrap());
    assert!(!file.exists());
    assert!(again.view().hubs.is_empty());
    assert!(again.remove("../escape").is_err());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_device_shows_refused() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs: Arc<Hubs> = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await).await.unwrap();
    wait_for(&hubs, "connected", connected).await;

    let clients = request_clients(&hub.socket).await;
    let id = clients["clients"][0]["id"].as_str().unwrap().to_string();
    post(&hub.socket, "/admin/revoke", json!({ "id": id })).await;
    wait_for(
        &hubs,
        "refused",
        |v| matches!(&v.hubs[0].status, Status::Refused { reason } if reason == "revoked"),
    )
    .await;
    hub.handle.stop().await;
}

async fn request_clients(socket: &Path) -> Value {
    let request = "GET /admin/clients HTTP/1.1\r\nHost: hub\r\nConnection: close\r\n\r\n";
    let mut stream = UnixStream::connect(socket).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8(raw).unwrap();
    serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap()
}
