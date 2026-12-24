//! The app's hub connections against a real hub on loopback.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use claude_app_lib::hubs::{
    BoardView, Choice, Hubs, ItemOut, Status, TranscriptDelta, TranscriptKey,
};
use claude_app_lib::locks::{LocksView, MachineLocks, ResourceView};
use claude_app_lib::notifications::{Change, Post};
use claude_app_lib::usage::{Role, UsageView};
use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_TELL_AFTER, Handle, serve_with_projects,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

struct Hub {
    handle: Handle,
    socket: PathBuf,
}

/// A hub whose transcripts are under `dir/projects`, so nothing of the machine's own is read.
async fn start_hub(dir: &Path, listen: SocketAddr) -> Hub {
    let config = hub_config(dir, listen, "testbox");
    let handle = serve_with_projects(config, Some(dir.join("projects")))
        .await
        .unwrap();
    Hub {
        handle,
        socket: dir.join("mod.sock"),
    }
}

fn hub_config(dir: &Path, listen: SocketAddr, machine: &str) -> Config {
    Config {
        socket: dir.join("mod.sock"),
        listen,
        machine: machine.into(),
        poll_hold: Duration::from_secs(1),
        state_dir: dir.join("state"),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
        tell_after: DEFAULT_TELL_AFTER,
    }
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
            start.elapsed() < Duration::from_secs(60),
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

    assert!(hubs.pair("not a payload", None).await.is_err());
    let machine = hubs.pair(&payload(&hub).await, None).await.unwrap();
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
        v.sessions.len() == 1
            && !v.sessions[0].busy
            && v.sessions[0].agents.is_empty()
            && !v.sessions[0].tree[0].running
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
async fn an_unreachable_hub_is_marked_and_its_sessions_go_stale() {
    let dir = tempfile::tempdir().unwrap();
    let (dir_a, dir_b) = (dir.path().join("a"), dir.path().join("b"));
    let hub_a = start_hub(&dir_a, "127.0.0.1:0".parse().unwrap()).await;
    let hub_b = start_hub(&dir_b, "127.0.0.1:0".parse().unwrap()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub_a).await, None).await.unwrap();
    hubs.pair(&payload(&hub_b).await, None).await.unwrap();
    post(&hub_a.socket, "/mod/hello", hello("sa")).await;
    post(&hub_b.socket, "/mod/hello", hello("sb")).await;
    let id_a = hub_a.handle.hub_id.clone();
    let id_b = hub_b.handle.hub_id.clone();
    let state = |v: &BoardView, id: &str| {
        let hub = v.hubs.iter().find(|h| h.hub_id == id).unwrap();
        let live: Vec<bool> = v
            .sessions
            .iter()
            .filter(|s| s.hub_id == id)
            .map(|s| s.live)
            .collect();
        (hub.down_since_ms, live)
    };
    wait_for(&hubs, "both hubs and their sessions", |v| {
        v.hubs.len() == 2
            && v.hubs
                .iter()
                .all(|h| matches!(h.status, Status::Connected { .. }))
            && v.sessions.len() == 2
    })
    .await;
    assert_eq!(state(&hubs.view(), &id_a), (None, vec![true]));

    let addr = hub_a.handle.addr;
    hub_a.handle.stop().await;
    hubs.reconnect();
    let view = wait_for(&hubs, "hub a to be unreachable", |v| {
        state(v, &id_a).0.is_some() && state(v, &id_a).1 == [false]
    })
    .await;
    let down = state(&view, &id_a).0.unwrap();
    assert_eq!(state(&view, &id_b), (None, vec![true]), "{view:#?}");

    // Retries keep the first time. The wait before the next one doubles when one fails.
    let retry_in = |v: &BoardView| {
        let hub = v.hubs.iter().find(|h| h.hub_id == id_a).unwrap();
        match hub.status {
            Status::Disconnected { retry_in_s, .. } => Some(retry_in_s),
            _ => None,
        }
    };
    let first = retry_in(&view);
    hubs.reconnect();
    let view = wait_for(&hubs, "a retry to fail", |v| retry_in(v) > first).await;
    assert_eq!(state(&view, &id_a).0, Some(down));

    let hub_a = start_hub(&dir_a, addr).await;
    post(&hub_a.socket, "/mod/hello", hello("sa")).await;
    hubs.reconnect();
    let view = wait_for(&hubs, "hub a back", |v| {
        state(v, &id_a) == (None, vec![true])
    })
    .await;
    assert_eq!(state(&view, &id_b), (None, vec![true]), "{view:#?}");
    hub_a.handle.stop().await;
    hub_b.handle.stop().await;
}

/// Waits for a transcript delta that passes `test`, and returns it.
async fn wait_delta(
    hubs: &Hubs,
    what: &str,
    test: impl Fn(&TranscriptDelta) -> bool,
) -> TranscriptDelta {
    let start = Instant::now();
    loop {
        if let Some(delta) = hubs.transcript_delta()
            && test(&delta)
        {
            return delta;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn kind(item: &ItemOut) -> String {
    serde_json::to_value(item).unwrap()["kind"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transcript_and_an_answer_through_the_hub() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs: Arc<Hubs> = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    wait_for(&hubs, "connected", connected).await;

    let question = json!({"question": "Which?", "header": "Pick", "multiSelect": false,
                          "options": [{"label": "A", "description": "first"}, {"label": "B"}]});
    post(&hub.socket, "/mod/hello", hello("s1")).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "s1", "events": [
            {"type": "row", "uuid": "u1", "role": "user", "door": "prompt",
             "blocks": [{"type": "text", "text": "Ask me **something**"}]},
            {"type": "row", "uuid": "u2", "role": "assistant", "door": "response",
             "blocks": [{"type": "text", "text": "Sure, *asking*."},
                        {"type": "tool_use", "id": "q1", "name": "AskUserQuestion",
                         "input": {"questions": [question]}}]},
        ]}),
    )
    .await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let hub_id = hub.handle.hub_id.clone();
    // The session can show before its rows: open again until the whole transcript has them, since
    // a later delta would only carry the change.
    let whole = loop {
        hubs.open_transcript(TranscriptKey {
            hub_id: hub_id.clone(),
            session_id: "s1".into(),
            agent_id: None,
        });
        let delta = wait_delta(&hubs, "the whole transcript", |_| true).await;
        if delta.len == 3 {
            break delta;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!((whole.base, whole.from, whole.items.len()), (0, 0, 3));
    let kinds: Vec<String> = whole.items.iter().map(kind).collect();
    assert_eq!(kinds, ["prompt", "reply", "question"]);
    assert_eq!(
        whole.items[1].html.as_deref(),
        Some("<p>Sure, <em>asking</em>.</p>\n")
    );
    assert!(whole.items[0].html.is_none());
    assert!(hubs.transcript_delta().is_none(), "nothing changed since");

    // The mod asks the hub, as its `tool.call` hook does, until an answer comes.
    let socket = hub.socket.clone();
    let asking = tokio::spawn(async move {
        loop {
            let reply = post(
                &socket,
                "/mod/ask",
                json!({"session_id": "s1", "question_id": "q1", "questions": [
                    {"question": "Which?", "header": "Pick", "multi_select": false,
                     "options": [{"label": "A", "description": "first"}, {"label": "B"}]}]}),
            )
            .await;
            if reply["status"] != "open" {
                return reply;
            }
        }
    });
    let view = wait_for(&hubs, "the question in the inbox", |v| v.inbox.len() == 1).await;
    assert_eq!(view.inbox[0].question, "Which?");
    let open = wait_delta(&hubs, "the question open", |d| {
        d.items
            .iter()
            .any(|i| serde_json::to_value(i).unwrap()["state"] == "open")
    })
    .await;
    // Only the question changed.
    assert_eq!((open.base, open.from, open.len), (whole.rev, 2, 3));

    let answers = |a: &str| claude_hub::protocol::Answers::from([("Which?".into(), a.into())]);
    assert!(hubs.answer(&hub_id, "s1", "q1", answers(" ")).is_err());
    assert!(hubs.answer(&hub_id, "s1", "nope", answers("A")).is_err());
    hubs.answer(&hub_id, "s1", "q1", answers("B, but later"))
        .unwrap();
    let reply = asking.await.unwrap();
    assert_eq!(reply["status"], "answered");
    assert_eq!(reply["answers"]["Which?"], "B, but later");
    let done = wait_delta(&hubs, "the answer accepted", |d| {
        d.items.last().is_some_and(|i| {
            let v = serde_json::to_value(i).unwrap();
            v["state"] == "answered" && v["sent"]["state"] == "accepted"
        })
    })
    .await;
    assert_eq!(done.len, 3);
    wait_for(&hubs, "the inbox empty", |v| v.inbox.is_empty()).await;
    // It is closed now: the app refuses to send again.
    assert!(hubs.answer(&hub_id, "s1", "q1", answers("A")).is_err());

    // Another transcript: the next delta is all of it.
    hubs.open_transcript(TranscriptKey {
        hub_id,
        session_id: "s1".into(),
        agent_id: Some("a9".into()),
    });
    let other = wait_delta(&hubs, "the agent's transcript", |_| true).await;
    assert_eq!((other.base, other.len), (0, 0));
    assert!(other.head.unwrap().agent.is_none());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_device_shows_refused() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs: Arc<Hubs> = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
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

#[tokio::test(flavor = "multi_thread")]
async fn pairing_lists_the_device_under_the_given_name() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs: Arc<Hubs> = Hubs::new(dir.path().join("app"), "default-name".into());
    hubs.pair(&payload(&hub).await, Some("  my tablet  "))
        .await
        .unwrap();
    wait_for(&hubs, "connected", connected).await;
    let clients = request_clients(&hub.socket).await;
    assert_eq!(clients["clients"][0]["name"], "my tablet");

    // An empty name falls back to the default; reconnecting one hub keeps it connected.
    let id = hub.handle.hub_id.clone();
    hubs.reconnect_one(&id);
    hubs.reconnect_one("no such hub");
    wait_for(&hubs, "connected again", connected).await;
    let again = Hubs::new(dir.path().join("app2"), "default-name".into());
    again.pair(&payload(&hub).await, Some(" ")).await.unwrap();
    let names: Vec<String> = request_clients(&hub.socket).await["clients"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect();
    assert!(names.contains(&"default-name".to_string()), "{names:?}");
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

/// The command items of a delta: (action, state, reason).
fn commands_of(delta: &TranscriptDelta) -> Vec<(String, String, Option<String>)> {
    delta
        .items
        .iter()
        .map(|i| serde_json::to_value(i).unwrap())
        .filter(|v| v["kind"] == "command")
        .map(|v| {
            (
                v["action"].as_str().unwrap().to_string(),
                v["state"].as_str().unwrap().to_string(),
                v["reason"].as_str().map(str::to_string),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_through_the_hub_and_after_a_reconnect() {
    use claude_hub::protocol::Action;

    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs: Arc<Hubs> = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    wait_for(&hubs, "connected", connected).await;
    let mut runs = hello("s1");
    runs["commands"] = json!(true);
    post(&hub.socket, "/mod/hello", runs).await;
    post(&hub.socket, "/mod/hello", hello("old")).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "s1", "events": [
            {"type": "agent", "id": "a1", "agent_type": "Explore", "description": "look",
             "status": "running"},
        ]}),
    )
    .await;
    wait_for(&hubs, "the sessions", |v| {
        v.sessions.len() == 2 && v.sessions.iter().any(|s| s.agents.len() == 1)
    })
    .await;
    let hub_id = hub.handle.hub_id.clone();
    hubs.open_transcript(TranscriptKey {
        hub_id: hub_id.clone(),
        session_id: "s1".into(),
        agent_id: None,
    });
    wait_delta(&hubs, "the transcript", |_| true).await;

    // Refused here before anything is sent.
    let prompt = |t: &str| Action::Prompt {
        text: t.into(),
        images: Vec::new(),
    };
    assert!(hubs.command(&hub_id, "s1", prompt("  ")).is_err());
    assert!(hubs.command(&hub_id, "nope", prompt("hi")).is_err());
    let note = |agent: &str| Action::Note {
        agent_id: agent.into(),
        text: "also the tests".into(),
    };
    assert!(hubs.command(&hub_id, "s1", note("a9")).is_err());

    // A prompt: the mod takes it from its poll and reports it queued, then done.
    let id = hubs.command(&hub_id, "s1", prompt("go on")).unwrap();
    let reply = post(&hub.socket, "/mod/poll", json!({"session_id": "s1"})).await;
    assert_eq!(reply["commands"][0]["command_id"], id.as_str());
    assert_eq!(reply["commands"][0]["text"], "go on");
    let result = |status: &str| {
        json!({"session_id": "s1", "events": [
            {"type": "command_result", "command_id": id, "status": status}]})
    };
    post(&hub.socket, "/mod/events", result("queued")).await;
    let queued = wait_delta(&hubs, "queued", |d| {
        commands_of(d).iter().any(|c| c.1 == "queued")
    })
    .await;
    assert_eq!(queued.head.unwrap().waiting_prompts, 1);

    // The connection drops and comes back: the hub's catch-up brings the command again.
    hubs.reconnect();
    post(&hub.socket, "/mod/events", result("done")).await;
    wait_for(&hubs, "connected again", connected).await;
    let done = wait_delta(&hubs, "done", |d| {
        commands_of(d) == [("prompt".into(), "done".into(), None)]
    })
    .await;
    assert_eq!(done.head.unwrap().waiting_prompts, 0);

    // A note shows in its agent's transcript.
    hubs.open_transcript(TranscriptKey {
        hub_id: hub_id.clone(),
        session_id: "s1".into(),
        agent_id: Some("a1".into()),
    });
    hubs.command(&hub_id, "s1", note("a1")).unwrap();
    wait_delta(&hubs, "the note pending", |d| {
        commands_of(d) == [("note".into(), "pending".into(), None)]
    })
    .await;

    // A session whose mod can't run commands: the hub refuses with its reason.
    hubs.open_transcript(TranscriptKey {
        hub_id: hub_id.clone(),
        session_id: "old".into(),
        agent_id: None,
    });
    hubs.command(&hub_id, "old", Action::Abort).unwrap();
    wait_delta(&hubs, "the refusal", |d| {
        commands_of(d) == [("abort".into(), "refused".into(), Some("unsupported".into()))]
    })
    .await;
    hub.handle.stop().await;
}

/// A transcript file of `n` rows, a prompt and a reply by turns, `u000` first.
fn write_transcript(dir: &Path, session_id: &str, n: usize) {
    let folder = dir.join("projects").join("-work-project");
    std::fs::create_dir_all(&folder).unwrap();
    let mut out = String::new();
    for i in 0..n {
        let role = if i % 2 == 0 { "user" } else { "assistant" };
        let content = if role == "user" {
            json!(format!("line {i}"))
        } else {
            json!([{"type": "text", "text": format!("line {i}")}])
        };
        let line = json!({"type": role, "uuid": format!("u{i:03}"), "sessionId": session_id,
                          "timestamp": "2026-12-03T10:00:00.000Z",
                          "message": {"role": role, "content": content}});
        out.push_str(&format!("{line}\n"));
    }
    std::fs::write(folder.join(format!("{session_id}.jsonl")), out).unwrap();
}

fn texts(items: &[ItemOut]) -> Vec<String> {
    items
        .iter()
        .map(|i| {
            serde_json::to_value(i).unwrap()["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn older_pages_through_the_hub() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    write_transcript(dir.path(), "s1", 250);
    let hubs: Arc<Hubs> = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    wait_for(&hubs, "connected", connected).await;

    // Live: a queued message (in no transcript file) and the last two rows of the file.
    post(&hub.socket, "/mod/hello", hello("s1")).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "s1", "events": [
            {"type": "row", "uuid": "q1", "role": "user", "door": "queue",
             "blocks": [{"type": "text", "text": "queued"}]},
            {"type": "row", "uuid": "u248", "role": "user", "door": "prompt",
             "blocks": [{"type": "text", "text": "line 248"}]},
            {"type": "row", "uuid": "u249", "role": "assistant", "door": "response",
             "blocks": [{"type": "text", "text": "line 249"}]},
        ]}),
    )
    .await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let key = TranscriptKey {
        hub_id: hub.handle.hub_id.clone(),
        session_id: "s1".into(),
        agent_id: None,
    };
    let whole = loop {
        hubs.open_transcript(key.clone());
        let delta = wait_delta(&hubs, "the whole transcript", |_| true).await;
        if delta.len == 3 {
            break delta;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(whole.head.unwrap().older.state, "more");

    // Page back to the start: each page adds rows above and leaves the items below alone.
    let mut pages = 0;
    loop {
        hubs.load_older(&key).unwrap();
        let delta = wait_delta(&hubs, "a page", |d| {
            d.head.as_ref().is_some_and(|h| h.older.state != "loading")
        })
        .await;
        pages += 1;
        assert_eq!(delta.from, 0);
        assert!(delta.tail >= 3, "{}", delta.tail);
        assert_eq!(delta.items.len(), delta.len - delta.tail);
        if delta.head.unwrap().older.state == "start" {
            break;
        }
        assert!(pages < 10);
    }
    assert_eq!(pages, 3);
    hubs.open_transcript(key.clone());
    let all = wait_delta(&hubs, "the whole transcript", |d| d.base == 0).await;
    let mut want: Vec<String> = (0..248).map(|i| format!("line {i}")).collect();
    want.extend(["queued", "line 248", "line 249"].map(String::from));
    assert_eq!(texts(&all.items), want);
    // Nothing more to ask for.
    hubs.load_older(&key).unwrap();
    assert!(hubs.transcript_delta().is_none());

    // A conversation the hub has no file for says so.
    let agent = TranscriptKey {
        agent_id: Some("nobody".into()),
        ..key.clone()
    };
    hubs.open_transcript(agent.clone());
    hubs.load_older(&agent).unwrap();
    let refused = wait_delta(&hubs, "the refusal", |d| {
        d.head.as_ref().is_some_and(|h| h.older.state == "refused")
    })
    .await;
    assert_eq!(
        refused.head.unwrap().older.reason.as_deref(),
        Some("unknown_agent")
    );
    hub.handle.stop().await;
}

/// A stand-in for tmux, as in the hub's own tests: logs each call and answers as tmux would.
const FAKE_TMUX: &str = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$*" >> "$dir/tmux.log"
case "$1" in
  has-session) test -e "$dir/has-session" ;;
  new-session) touch "$dir/has-session"; echo '%7' ;;
  new-window) echo '%8' ;;
  send-keys) exit 0 ;;
  capture-pane) printf '$ \n' ;;
  *) echo "unknown command $1" >&2; exit 1 ;;
esac
"#;

/// A hub with a root to start sessions under (`proj`, a git repo with an agent) and the fake tmux.
async fn start_hub_with_root(dir: &Path) -> (Hub, PathBuf, PathBuf) {
    start_hub_with(dir, false).await
}

/// `start_hub_with_root`, with `orchestrator` also offering one in `dir`'s `orchestrator`.
async fn start_hub_with(dir: &Path, orchestrator: bool) -> (Hub, PathBuf, PathBuf) {
    use claude_hub::server::start::StartConfig;
    use claude_hub::server::{Options, serve_with};
    use std::os::unix::fs::PermissionsExt;

    let root = dir.join("root");
    std::fs::create_dir_all(root.join("proj/.git")).unwrap();
    std::fs::write(root.join("proj/.git/HEAD"), "ref: refs/heads/dev\n").unwrap();
    std::fs::create_dir_all(root.join("proj/.claude/agents")).unwrap();
    std::fs::write(
        root.join("proj/.claude/agents/helper.md"),
        "---\nname: helper\ndescription: Helps.\n---\n",
    )
    .unwrap();
    let tools = dir.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let tmux = tools.join("tmux");
    std::fs::write(&tmux, FAKE_TMUX).unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();

    let socket = dir.join("mod.sock");
    let config = Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: "testbox".into(),
        poll_hold: Duration::from_secs(1),
        state_dir: dir.join("state"),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
        tell_after: DEFAULT_TELL_AFTER,
    };
    let mut start = StartConfig {
        roots: vec![root.clone()],
        models: vec!["opus".into(), "haiku".into()],
        default_model: Some("haiku".into()),
        tmux: tmux.display().to_string(),
        tmux_session: "app-test".into(),
        hello_timeout: Duration::from_secs(60),
        ..StartConfig::default()
    };
    if orchestrator {
        let agents = dir.join("agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(
            agents.join("orchestrator.md"),
            "---\nname: orchestrator\ndescription: Orchestrates.\n---\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        start.orchestrator_dir = Some(dir.join("orchestrator"));
        start.sessions_dir = Some(dir.join("sessions"));
        start.user_agents = Some(agents);
    }
    let handle = serve_with(
        config,
        Options {
            projects_dir: Some(dir.join("projects")),
            start,
            usage: Default::default(),
            locks: Default::default(),
            images_dir: None,
            backends: Vec::new(),
        },
    )
    .await
    .unwrap();
    let root = root.canonicalize().unwrap();
    (Hub { handle, socket }, root, tools)
}

#[tokio::test(flavor = "multi_thread")]
async fn browse_create_and_start_a_session() {
    use claude_app_lib::starts::StartState;

    let dir = tempfile::tempdir().unwrap();
    let (hub, root, tools) = start_hub_with_root(dir.path()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let hub_id = hub.handle.hub_id.clone();

    let options = hubs.start_options(&hub_id).await.unwrap();
    assert_eq!(options.models, ["opus", "haiku"]);
    assert_eq!(options.default_model.as_deref(), Some("haiku"));
    let given = options.roots[0].clone();

    // Two listings out at once each get their own answer.
    let (top, proj) = tokio::join!(
        hubs.list_folder(&hub_id, &given, ""),
        hubs.list_folder(&hub_id, &given, "proj"),
    );
    let (top, proj) = (top.unwrap(), proj.unwrap());
    assert_eq!(top.path, "");
    assert_eq!(top.folders[0].name, "proj");
    assert_eq!(top.folders[0].branch.as_deref(), Some("dev"));
    assert_eq!(proj.path, "proj");
    assert_eq!(proj.agents[0].name, "helper");
    let outside = hubs.list_folder(&hub_id, &given, "../x").await.unwrap();
    assert_eq!(outside.reason.as_deref(), Some("bad_path"));

    let made = hubs
        .create_folder(&hub_id, &given, "", "fresh")
        .await
        .unwrap();
    assert_eq!(made.reason, None);
    assert!(root.join("fresh").is_dir());
    let again = hubs
        .create_folder(&hub_id, &given, "", "fresh")
        .await
        .unwrap();
    assert_eq!(again.reason.as_deref(), Some("exists"));
    let bad = hubs
        .create_folder(&hub_id, &given, "", "../x")
        .await
        .unwrap();
    assert_eq!(bad.reason.as_deref(), Some("bad_name"));

    // A start goes from launched to ready on the session's hello, and its session is on the board.
    let id = hubs
        .start_session(
            &hub_id,
            &given,
            "proj",
            Some("opus".into()),
            Some("helper".into()),
            None,
        )
        .unwrap();
    let view = wait_for(&hubs, "the start to launch", |v| {
        v.starts.len() == 1 && v.starts[0].state == StartState::Launched
    })
    .await;
    let start = &view.starts[0];
    assert_eq!(start.start_id, id);
    assert_eq!(start.tmux_pane.as_deref(), Some("%7"));
    assert!(!start.on_board);
    let session_id = start.session_id.clone().unwrap();

    // A reconnect while it waits sends the start again; the hub answers and starts nothing more.
    hubs.reconnect();
    wait_for(&hubs, "connected again", connected).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tmux_calls = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    assert_eq!(tmux_calls.matches("new-session").count(), 1, "{tmux_calls}");
    assert_eq!(tmux_calls.matches("new-window").count(), 0, "{tmux_calls}");

    let mut said_hello = hello(&session_id);
    said_hello["tmux_pane"] = json!("%7");
    post(&hub.socket, "/mod/hello", said_hello).await;
    let view = wait_for(&hubs, "the start to be ready", |v| {
        v.starts[0].state == StartState::Ready && v.starts[0].on_board
    })
    .await;
    assert!(view.sessions.iter().any(|s| s.session_id == session_id));

    // A refused start says why and starts nothing.
    hubs.start_session(&hub_id, &given, "proj", Some("sonnet".into()), None, None)
        .unwrap();
    let view = wait_for(&hubs, "the refusal", |v| {
        v.starts.len() == 2 && v.starts[1].state == StartState::Failed
    })
    .await;
    assert_eq!(view.starts[1].reason.as_deref(), Some("unknown_model"));
    hub.handle.stop().await;
}

/// The hello of a session running as the orchestrator, in its directory.
fn orchestrator_hello(dir: &Path, session_id: &str) -> Value {
    let cwd = dir.join("orchestrator");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut said = hello(session_id);
    said["cwd"] = json!(cwd.canonicalize().unwrap());
    said["repo_root"] = Value::Null;
    said["agent_type"] = json!("orchestrator");
    said["tmux_pane"] = json!("%7");
    said
}

#[tokio::test(flavor = "multi_thread")]
async fn the_orchestrator_is_started_and_a_second_start_names_the_one_that_runs() {
    use claude_app_lib::starts::StartState;

    let dir = tempfile::tempdir().unwrap();
    let (hub, _root, tools) = start_hub_with(dir.path(), true).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let hub_id = hub.handle.hub_id.clone();

    let view = wait_for(&hubs, "the row", |v| {
        connected(v) && v.orchestrators.len() == 1
    })
    .await;
    let row = &view.orchestrators[0];
    assert_eq!(
        (row.hub_id.as_str(), row.machine.as_str()),
        (hub_id.as_str(), "testbox")
    );
    assert!(row.live);
    assert_eq!(row.session_id, None);

    let id = hubs.start_orchestrator(&hub_id).unwrap();
    let view = wait_for(&hubs, "the start to launch", |v| {
        v.starts.len() == 1 && v.starts[0].state == StartState::Launched
    })
    .await;
    let start = &view.starts[0];
    assert!(start.orchestrator);
    assert_eq!(start.start_id, id);
    assert!(start.root.ends_with("orchestrator"), "{}", start.root);
    let session_id = start.session_id.clone().unwrap();
    let tmux = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    assert!(tmux.contains("--agent orchestrator"), "{tmux}");

    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(dir.path(), &session_id),
    )
    .await;
    let view = wait_for(&hubs, "the orchestrator to run", |v| {
        v.orchestrators[0].session_id.is_some() && v.starts[0].state == StartState::Ready
    })
    .await;
    assert_eq!(
        view.orchestrators[0].session_id.as_deref(),
        Some(session_id.as_str())
    );
    assert!(
        view.sessions
            .iter()
            .any(|s| s.session_id == session_id && s.orchestrator)
    );

    hubs.start_orchestrator(&hub_id).unwrap();
    let view = wait_for(&hubs, "the second start's answer", |v| {
        v.starts.len() == 2 && v.starts[1].state == StartState::Failed
    })
    .await;
    assert_eq!(view.starts[1].reason.as_deref(), Some("running"));
    assert_eq!(
        view.starts[1].session_id.as_deref(),
        Some(session_id.as_str())
    );
    assert!(view.starts[1].on_board);
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_without_an_orchestrator_has_no_row_for_a_marked_session() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, _root, _tools) = start_hub_with_root(dir.path()).await;
    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(dir.path(), "orch-1"),
    )
    .await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let view = wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    assert!(view.orchestrators.is_empty());
    assert!(!view.sessions[0].orchestrator);
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_resume_slash_commands_and_images_go_through_the_app() {
    use claude_app_lib::starts::StartState;
    use claude_hub::protocol::{Action, PromptImage};

    let dir = tempfile::tempdir().unwrap();
    let (hub, root, tools) = start_hub_with_root(dir.path()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let hub_id = hub.handle.hub_id.clone();
    let given = root.display().to_string();

    let projects_dir = dir.path().join("projects/-p");
    std::fs::create_dir_all(&projects_dir).unwrap();
    let cwd = root.join("proj").display().to_string();
    std::fs::write(
        projects_dir.join("res-1.jsonl"),
        format!(
            "{{\"type\":\"mode\"}}\n{{\"type\":\"attachment\",\"cwd\":{cwd:?}}}\n{{\"type\":\"user\",\"message\":{{\"content\":\"Earlier work\"}}}}\n"
        ),
    )
    .unwrap();

    // Two requests out at once each get their own answer.
    let (list, past) = tokio::join!(
        hubs.projects(&hub_id),
        hubs.project_sessions(&hub_id, &given, "proj"),
    );
    let (list, past) = (list.unwrap(), past.unwrap());
    assert_eq!(list.projects.len(), 1);
    assert_eq!(
        (list.projects[0].path.as_str(), list.projects[0].sessions),
        ("proj", 1)
    );
    assert_eq!(past.sessions[0].session_id, "res-1");
    assert_eq!(past.sessions[0].title, "Earlier work");

    // A resume start types `--resume` and turns ready on the hello with that id.
    hubs.start_session(&hub_id, &given, "proj", None, None, Some("res-1".into()))
        .unwrap();
    let view = wait_for(&hubs, "the resume to launch", |v| {
        v.starts.len() == 1 && v.starts[0].state == StartState::Launched
    })
    .await;
    assert_eq!(view.starts[0].resume.as_deref(), Some("res-1"));
    assert_eq!(view.starts[0].session_id.as_deref(), Some("res-1"));
    let calls = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    assert!(
        calls.contains("claude --resume res-1 --model haiku"),
        "{calls}"
    );
    let mut said = hello("res-1");
    said["cwd"] = json!(cwd);
    said["commands"] = json!(true);
    post(&hub.socket, "/mod/hello", said).await;
    wait_for(&hubs, "the resume to be ready", |v| {
        v.starts[0].state == StartState::Ready && v.starts[0].on_board
    })
    .await;

    // The slash list the mod sent.
    let unsupported = hubs.slash_commands(&hub_id, "res-1").await.unwrap();
    assert_eq!(unsupported.reason.as_deref(), Some("unsupported"));
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "res-1", "events": [{"type": "slash_commands", "commands": [
            {"name": "ping", "description": "Pings", "source": "user"}]}]}),
    )
    .await;
    let slash = hubs.slash_commands(&hub_id, "res-1").await.unwrap();
    assert_eq!(slash.reason, None);
    assert_eq!(slash.commands[0].name, "ping");

    // A prompt with an image reaches the mod's poll with the stored path.
    let sent = Action::Prompt {
        text: "look".into(),
        images: vec![PromptImage {
            media_type: "image/png".into(),
            data: Some("aGk=".into()),
            path: None,
        }],
    };
    hubs.command(&hub_id, "res-1", sent).unwrap();
    let reply = post(&hub.socket, "/mod/poll", json!({"session_id": "res-1"})).await;
    let path = reply["commands"][0]["images"][0]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(std::fs::read(&path).unwrap(), b"hi");
    assert_eq!(
        reply["commands"][0]["text"],
        json!(format!("look\n[Image: {path}]"))
    );
    // The app fetches the stored image back as a data URL; other paths are refused.
    assert_eq!(
        hubs.prompt_image(&hub_id, &path).await.unwrap(),
        "data:image/png;base64,aGk="
    );
    let refusal = hubs.prompt_image(&hub_id, "/etc/passwd").await.unwrap_err();
    assert!(format!("{refusal:#}").contains("bad_path"), "{refusal:#}");
    // A tool call's image comes from the session's transcript, by the call's id.
    let line = json!({"type": "user", "message": {"content": [{
        "type": "tool_result", "tool_use_id": "toolu_img",
        "content": [{"type": "image", "source": {"type": "base64",
                     "media_type": "image/png", "data": "aGk="}}]}]}});
    let transcript = projects_dir.join("res-1.jsonl");
    let mut text = std::fs::read_to_string(&transcript).unwrap();
    text.push_str(&format!("{line}\n"));
    std::fs::write(&transcript, text).unwrap();
    let tool = |id: &str| claude_hub::protocol::ToolImageRef {
        session_id: "res-1".into(),
        agent_id: None,
        tool_use_id: id.into(),
        index: 0,
    };
    assert_eq!(
        hubs.tool_image(&hub_id, tool("toolu_img")).await.unwrap(),
        "data:image/png;base64,aGk="
    );
    let gone = hubs
        .tool_image(&hub_id, tool("toolu_none"))
        .await
        .unwrap_err();
    assert!(format!("{gone:#}").contains("not_found"), "{gone:#}");
    // One too large is refused by the app before it is sent.
    let big = Action::Prompt {
        text: String::new(),
        images: vec![PromptImage {
            media_type: "image/svg+xml".into(),
            data: Some("aGk=".into()),
            path: None,
        }],
    };
    assert!(hubs.command(&hub_id, "res-1", big).is_err());
    hub.handle.stop().await;
}

/// The daemon's `state.json` as it writes it: a temp file renamed over the old one.
fn write_usage_state(dir: &Path, percent: f64) {
    let state = json!({
        "version": 2, "status": "ok", "message": null,
        "fetched_at": "2026-12-03T20:29:36Z",
        "last_attempt_at": "2026-12-03T20:29:36Z",
        "next_poll_at": "2026-12-03T20:34:50Z",
        "snapshot": {
            "fetched_at": "2026-12-03T20:29:36Z",
            "limits": [{"kind": "weekly_all", "group": "weekly", "label": "Weekly, all models",
                        "model": null, "percent": percent,
                        "resets_at": "2099-12-09T23:00:00Z", "severity": "normal",
                        "active": true}],
            "breakdown": null
        },
        "forecasts": {"weekly_all": null},
        "ingest": null
    });
    let tmp = dir.join("state.json.tmp");
    std::fs::write(&tmp, state.to_string()).unwrap();
    std::fs::rename(&tmp, dir.join("state.json")).unwrap();
}

async fn wait_usage(hubs: &Hubs, what: &str, test: impl Fn(&UsageView) -> bool) -> UsageView {
    let start = Instant::now();
    loop {
        let view = hubs.usage();
        if test(&view) {
            return view;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}: {:#?}",
            view.entries
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn shown_percent(view: &UsageView) -> Option<f64> {
    view.shown.first()?.view["state"]["snapshot"]["limits"][0]["percent"].as_f64()
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_is_kept_per_hub_and_the_reading_is_shown_once() {
    use claude_hub::server::usage::UsageConfig;
    use claude_hub::server::{Options, serve_with};

    let dir = tempfile::tempdir().unwrap();
    let off_dir = dir.path().join("off");
    let with_dir = dir.path().join("with");
    let usage_dir = dir.path().join("usage");
    std::fs::create_dir_all(&usage_dir).unwrap();
    let any: SocketAddr = "127.0.0.1:0".parse().unwrap();
    // A hub reading no usage, and one watching a daemon's directory that is empty for now.
    let off = serve_with_projects(hub_config(&off_dir, any, "alpha"), None)
        .await
        .unwrap();
    let with = serve_with(
        hub_config(&with_dir, any, "beta"),
        Options {
            projects_dir: None,
            start: Default::default(),
            images_dir: None,
            backends: Vec::new(),
            locks: Default::default(),
            usage: UsageConfig {
                dir: Some(usage_dir.clone()),
                quiet: Duration::from_millis(50),
                max_wait: Duration::from_millis(500),
                ..UsageConfig::default()
            },
        },
    )
    .await
    .unwrap();
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    assert!(hubs.take_usage_change());
    for socket in [off_dir.join("mod.sock"), with_dir.join("mod.sock")] {
        let reply = post(&socket, "/admin/pair", json!({})).await;
        hubs.pair(reply["payload"].as_str().unwrap(), None)
            .await
            .unwrap();
    }

    let view = wait_usage(&hubs, "both hubs unavailable", |v| {
        v.entries.len() == 2 && v.entries.iter().all(|e| e.role == Role::Unavailable)
    })
    .await;
    assert_eq!(
        view.entries
            .iter()
            .map(|e| (e.machine.as_str(), e.reason.as_deref()))
            .collect::<Vec<_>>(),
        [("alpha", Some("off")), ("beta", Some("no_daemon"))]
    );
    assert!(view.shown.is_empty());

    // The daemon starts: its store, then its state.
    claude_usage::store::Store::open(&usage_dir.join("usage.db")).unwrap();
    hubs.take_usage_change();
    write_usage_state(&usage_dir, 19.0);
    let view = wait_usage(&hubs, "the first reading", |v| {
        shown_percent(v) == Some(19.0)
    })
    .await;
    assert!(hubs.take_usage_change());
    assert_eq!(
        view.entries.iter().map(|e| e.role).collect::<Vec<_>>(),
        [Role::Unavailable, Role::Shown]
    );
    assert_eq!(view.shown.len(), 1);
    assert_eq!(view.shown[0].machine, "beta");
    assert_eq!(
        view.shown[0].view["history"]["windows"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    write_usage_state(&usage_dir, 25.0);
    wait_usage(&hubs, "the change", |v| shown_percent(v) == Some(25.0)).await;
    assert!(hubs.take_usage_change());

    // The reading stays while its hub is away, and goes with the hub.
    with.stop().await;
    hubs.reconnect();
    wait_for(&hubs, "beta offline", |v| {
        v.hubs
            .iter()
            .any(|h| h.machine == "beta" && matches!(h.status, Status::Disconnected { .. }))
    })
    .await;
    assert_eq!(shown_percent(&hubs.usage()), Some(25.0));
    let beta = hubs.usage().entries[1].hub_id.clone();
    hubs.remove(&beta).unwrap();
    assert!(hubs.take_usage_change());
    let view = hubs.usage();
    assert!(view.shown.is_empty());
    assert_eq!(view.entries.len(), 1);
    off.stop().await;
}

/// Collects the queued notification changes until `done` is satisfied by what came so far.
async fn wait_changes(hubs: &Hubs, what: &str, done: impl Fn(&[Change]) -> bool) -> Vec<Change> {
    let start = Instant::now();
    let mut all = Vec::new();
    loop {
        all.extend(hubs.take_notification_changes());
        if done(&all) {
            return all;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}: {all:#?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn posts(changes: &[Change]) -> Vec<&Post> {
    changes
        .iter()
        .filter_map(|c| match c {
            Change::Post(p) => Some(p),
            Change::Cancel { .. } => None,
        })
        .collect()
}

fn cancels(changes: &[Change]) -> Vec<&str> {
    changes
        .iter()
        .filter_map(|c| match c {
            Change::Cancel { tag } => Some(tag.as_str()),
            Change::Post(_) => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notify_is_posted_and_opening_the_session_cancels_it() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    wait_for(&hubs, "connected", connected).await;
    post(&hub.socket, "/mod/hello", hello("s1")).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;

    let reply = post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "s1", "title": "Done", "text": "all of it"}),
    )
    .await;
    let id = reply["notification_id"].as_str().unwrap().to_string();
    let tag = format!("{}/{id}", hub.handle.hub_id);
    let changes = wait_changes(&hubs, "the post", |c| !posts(c).is_empty()).await;
    let p = posts(&changes)[0];
    assert_eq!(
        (p.tag.as_str(), p.kind.as_str(), p.title.as_str()),
        (tag.as_str(), "notify", "Done")
    );
    assert_eq!(p.sub_text, "testbox");
    assert_eq!(p.link, "claude-app://session/s1");

    // Opening the session tells the hub, which withdraws the notification.
    hubs.open_transcript(TranscriptKey {
        hub_id: hub.handle.hub_id.clone(),
        session_id: "s1".into(),
        agent_id: None,
    });
    let changes = wait_changes(&hubs, "the cancel", |c| !cancels(c).is_empty()).await;
    assert_eq!(cancels(&changes), [tag.as_str()]);

    // With the transcript open and the app in front, a new one isn't posted.
    post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "s1", "title": "Again", "text": "x"}),
    )
    .await;
    let changes = wait_changes(&hubs, "the cancel of the unposted one", |c| {
        !cancels(c).is_empty()
    })
    .await;
    assert!(posts(&changes).is_empty(), "{changes:#?}");
    // Backgrounded, it is posted.
    hubs.set_foreground(false);
    post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "s1", "title": "Third", "text": "x"}),
    )
    .await;
    let changes = wait_changes(&hubs, "the post", |c| !posts(c).is_empty()).await;
    assert_eq!(posts(&changes)[0].title, "Third");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn watching_a_session_shows_in_its_view() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let id = hub.handle.hub_id.clone();
    wait_for(&hubs, "connected", connected).await;
    post(&hub.socket, "/mod/hello", hello("s1")).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    assert!(!hubs.view().sessions[0].watched);
    assert!(hubs.watch("nope", "s1", true).is_err());

    hubs.watch(&id, "s1", true).unwrap();
    wait_for(&hubs, "watched", |v| v.sessions[0].watched).await;
    hubs.watch(&id, "s1", false).unwrap();
    wait_for(&hubs, "not watched", |v| !v.sessions[0].watched).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_posted_with_buttons_and_answered_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let hub_id = hub.handle.hub_id.clone();
    wait_for(&hubs, "connected", connected).await;
    post(&hub.socket, "/mod/hello", hello("s1")).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;

    let socket = hub.socket.clone();
    let asking = tokio::spawn(async move {
        loop {
            let reply = post(
                &socket,
                "/mod/ask",
                json!({"session_id": "s1", "question_id": "q1", "questions": [
                    {"question": "Which?", "header": "Pick", "multi_select": false,
                     "options": [{"label": "A"}, {"label": "B"}]}]}),
            )
            .await;
            if reply["status"] != "open" {
                return reply;
            }
        }
    });
    let changes = wait_changes(&hubs, "the question's post", |c| !posts(c).is_empty()).await;
    let p = posts(&changes)[0];
    assert_eq!(p.kind, "question");
    assert_eq!(p.buttons, ["A", "B"]);
    assert!(p.reply);
    assert_eq!(p.link, "claude-app://session/s1?q=q1");
    assert_eq!(p.question_id.as_deref(), Some("q1"));
    let tag = p.tag.clone();

    assert!(
        hubs.answer_choice(&hub_id, "s1", "nope", Choice::Label("A".into()))
            .is_err()
    );
    hubs.answer_choice(&hub_id, "s1", "q1", Choice::Text("something else".into()))
        .unwrap();
    let reply = asking.await.unwrap();
    assert_eq!(reply["status"], "answered");
    assert_eq!(reply["answers"]["Which?"], "something else");
    let changes = wait_changes(&hubs, "the cancel", |c| !cancels(c).is_empty()).await;
    assert_eq!(cancels(&changes), [tag.as_str()]);
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_the_hub_refuses_puts_the_notification_back_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let hub = start_hub(dir.path(), "127.0.0.1:0".parse().unwrap()).await;
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let hub_id = hub.handle.hub_id.clone();
    wait_for(&hubs, "connected", connected).await;
    // This session doesn't run commands, so the hub can't take an answer to a detached question.
    post(&hub.socket, "/mod/hello", hello("s1")).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let reply = post(
        &hub.socket,
        "/mod/question",
        json!({"session_id": "s1", "question_id": "ask-1-abc", "question": "Ship it?",
               "options": ["Yes", "No"]}),
    )
    .await;
    assert_eq!(reply["status"], "open");
    let changes = wait_changes(&hubs, "the question's post", |c| !posts(c).is_empty()).await;
    let tag = posts(&changes)[0].tag.clone();
    assert_eq!(posts(&changes)[0].buttons, ["Yes", "No"]);

    hubs.answer_choice(&hub_id, "s1", "ask-1-abc", Choice::Label("Yes".into()))
        .unwrap();
    let changes = wait_changes(&hubs, "the repost", |c| !posts(c).is_empty()).await;
    let p = posts(&changes)[0];
    assert_eq!(p.tag, tag);
    assert_eq!(p.error.as_deref(), Some("no_session"));
    assert!(cancels(&changes).is_empty());
    hub.handle.stop().await;
}

fn queue_hello(id: &str, remote: &str) -> Value {
    json!({"session_id": id, "cwd": "/work/project", "repo_root": "/work/project",
           "repo_remote": remote, "branch": "main", "mod_version": "0.1.0", "started_ms": 1,
           "commands": true})
}

const REMOTE: &str = "ssh://host/u/proj.git";

/// Posts a review item as the session; returns the item's id.
async fn post_item(hub: &Hub, session: &str, key: &str, kind: &str) -> String {
    let reply = post(
        &hub.socket,
        "/mod/review",
        json!({"session_id": session, "action": "post", "key": key, "kind": kind,
               "title": format!("title {key}"), "text": "some text"}),
    )
    .await;
    reply["item"]["id"].as_str().unwrap().to_string()
}

async fn paired_with_queue(dir: &Path) -> (Hub, Arc<Hubs>, String) {
    let hub = start_hub(dir, "127.0.0.1:0".parse().unwrap()).await;
    let hubs = Hubs::new(dir.join("app"), "test".into());
    hubs.pair(&payload(&hub).await, None).await.unwrap();
    let hub_id = hub.handle.hub_id.clone();
    wait_for(&hubs, "connected", connected).await;
    (hub, hubs, hub_id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decision_is_answered_and_greys_out_when_its_session_ends() {
    use claude_hub::protocol::QueueMark;
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;

    hubs.set_clock(Some(12 * 60));
    let d1 = post_item(&hub, "s1", "d1", "decision").await;
    let view = wait_for(&hubs, "the item", |v| v.queue.unseen.len() == 1).await;
    let item = &view.queue.unseen[0];
    assert_eq!(item.item.id, d1);
    assert_eq!(item.project_name, "project");
    assert_eq!(item.hub_id, hub_id);
    assert_eq!(item.hub_machine, "testbox");
    assert!(item.can_answer);

    assert!(hubs.queue_answer(&hub_id, &d1, "   ").is_err());
    assert!(hubs.queue_answer(&hub_id, &d1, &"x".repeat(4001)).is_err());
    assert!(hubs.queue_answer(&hub_id, "nope", "yes").is_err());
    assert!(hubs.queue_answer("nope", &d1, "yes").is_err());
    assert!(hubs.queue_mark(&hub_id, "nope", QueueMark::Seen).is_err());

    hubs.queue_answer(&hub_id, &d1, "  yes  ").unwrap();
    let start = Instant::now();
    let prompt = loop {
        let reply = post(&hub.socket, "/mod/poll", json!({"session_id": "s1"})).await;
        if let Some(c) = reply["commands"].as_array().and_then(|c| c.first()) {
            break c["text"].as_str().unwrap().to_string();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no prompt");
    };
    assert_eq!(
        prompt,
        "The user answered your review item d1 (\"title d1\"): yes"
    );
    let view = wait_for(&hubs, "the answer in history", |v| {
        v.queue.unseen.is_empty() && v.queue.history.len() == 1
    })
    .await;
    let done = &view.queue.history[0];
    assert_eq!(done.item.answer.as_ref().unwrap().text, "yes");
    assert_eq!(done.pending, None);

    // The session ends: the next decision can't be answered, and the hub says so.
    let d2 = post_item(&hub, "s1", "d2", "decision").await;
    wait_for(&hubs, "the second item", |v| v.queue.unseen.len() == 1).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "s1", "events": [{"type": "end"}]}),
    )
    .await;
    let view = wait_for(&hubs, "the grey item", |v| {
        v.queue.unseen.len() == 1 && !v.queue.unseen[0].can_answer
    })
    .await;
    assert_eq!(view.queue.unseen[0].item.id, d2);
    hubs.queue_answer(&hub_id, &d2, "maybe").unwrap();
    let view = wait_for(&hubs, "the refusal", |v| {
        v.queue.unseen.first().is_some_and(|i| i.refused.is_some())
    })
    .await;
    let refused = &view.queue.unseen[0];
    assert_eq!(refused.refused.as_deref(), Some("refused: no_session"));
    assert_eq!(refused.pending, None);
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn marks_move_items_between_the_lists_and_opening_is_throttled() {
    use claude_hub::protocol::QueueMark;
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let note = post_item(&hub, "s1", "n", "done").await;
    let act = post_item(&hub, "s1", "a", "action").await;
    let other = post_item(&hub, "s1", "o", "done").await;
    let view = wait_for(&hubs, "three items", |v| v.queue.unseen.len() == 3).await;
    let ids: Vec<_> = view
        .queue
        .unseen
        .iter()
        .map(|i| i.item.id.clone())
        .collect();
    assert_eq!(ids, [note.clone(), act.clone(), other.clone()]);

    hubs.queue_mark(&hub_id, &note, QueueMark::Seen).unwrap();
    wait_for(&hubs, "the note in history", |v| {
        v.queue.history.len() == 1 && v.queue.unseen.len() == 2
    })
    .await;
    hubs.queue_mark(&hub_id, &act, QueueMark::Seen).unwrap();
    wait_for(&hubs, "the action open", |v| {
        v.queue.open.len() == 1 && v.queue.open[0].pending.is_none()
    })
    .await;
    hubs.queue_mark(&hub_id, &act, QueueMark::Done).unwrap();
    let view = wait_for(&hubs, "the action done", |v| {
        v.queue.open.is_empty()
            && v.queue.history.len() == 2
            && v.queue.history[0].pending.is_none()
    })
    .await;
    assert_eq!(view.queue.history[0].item.id, act);
    hubs.queue_mark(&hub_id, &other, QueueMark::Back).unwrap();
    wait_for(&hubs, "no pending marks", |v| {
        v.queue.unseen.len() == 1 && v.queue.unseen[0].pending.is_none()
    })
    .await;
    // A mark the hub refuses shows as a refusal.
    hubs.queue_mark(&hub_id, &other, QueueMark::Done).unwrap();
    let view = wait_for(&hubs, "the refusal", |v| {
        v.queue.unseen.first().is_some_and(|i| i.refused.is_some())
    })
    .await;
    assert_eq!(
        view.queue.unseen[0].refused.as_deref(),
        Some("refused: not_action")
    );

    assert_eq!(hubs.view().queue.last_opened_ms, None);
    hubs.queue_opened(1_000_000);
    let first = wait_for(&hubs, "opened", |v| v.queue.last_opened_ms.is_some())
        .await
        .queue
        .last_opened_ms;
    tokio::time::sleep(Duration::from_millis(30)).await;
    hubs.queue_opened(1_010_000);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(hubs.view().queue.last_opened_ms, first);
    hubs.queue_opened(1_070_000);
    wait_for(&hubs, "opened again", |v| v.queue.last_opened_ms != first).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn review_notifications_post_and_quiet_hours_hold_them() {
    use claude_app_lib::settings::{Quiet, Settings};
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let at = |h: u32, m: u32| h * 60 + m;

    let bad = Quiet {
        on: true,
        start: "25:00".into(),
        end: "06:00".into(),
    };
    assert!(hubs.set_settings(Settings { quiet: bad }).is_err());
    hubs.set_settings(Settings {
        quiet: Quiet::new(true, "22:00", "06:00").unwrap(),
    })
    .unwrap();
    assert_eq!(hubs.settings().quiet.start, "22:00");
    assert!(dir.path().join("settings.json").exists());

    // Outside the window the review notification is posted, opening its item.
    hubs.set_clock(Some(at(12, 0)));
    let p1 = post_item(&hub, "s1", "p1", "problem").await;
    let changes = wait_changes(&hubs, "the review post", |c| !posts(c).is_empty()).await;
    let p = posts(&changes)[0];
    assert_eq!(p.kind, "review");
    assert_eq!(p.link, format!("claude-app://queue/{hub_id}/{p1}"));

    // Inside it isn't posted: the notify after it is, and nothing else.
    hubs.set_clock(Some(at(23, 0)));
    post_item(&hub, "s1", "p2", "problem").await;
    post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "s1", "title": "after", "text": "x"}),
    )
    .await;
    let changes = wait_changes(&hubs, "the notify", |c| !posts(c).is_empty()).await;
    let posted: Vec<_> = posts(&changes)
        .iter()
        .map(|p| (p.kind.as_str(), p.title.as_str()))
        .collect();
    assert_eq!(posted, [("notify", "after")]);
    wait_for(&hubs, "two unseen", |v| v.queue.unseen.len() == 2).await;

    // At the end the one held notification is posted itself, once.
    hubs.quiet_tick(at(5, 59));
    assert!(hubs.take_notification_changes().is_empty());
    hubs.quiet_tick(at(6, 0));
    let changes = hubs.take_notification_changes();
    let [Change::Post(lone)] = changes.as_slice() else {
        panic!("{changes:#?}");
    };
    assert_eq!(lone.kind, "review");
    assert!(
        lone.link
            .starts_with(&format!("claude-app://queue/{hub_id}/"))
    );
    assert_ne!(lone.link, format!("claude-app://queue/{hub_id}/{p1}"));
    assert!(lone.at_ms > 0);
    hubs.quiet_tick(at(6, 1));
    assert!(hubs.take_notification_changes().is_empty());

    // Two held ones are counted in one notification, which opening the queue takes down.
    hubs.set_clock(Some(at(23, 0)));
    post_item(&hub, "s1", "p3", "problem").await;
    post_item(&hub, "s1", "p4", "problem").await;
    wait_for(&hubs, "four unseen", |v| v.queue.unseen.len() == 4).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(posts(&hubs.take_notification_changes()).is_empty());
    hubs.quiet_tick(at(6, 0));
    let changes = hubs.take_notification_changes();
    let [Change::Post(count)] = changes.as_slice() else {
        panic!("{changes:#?}");
    };
    assert_eq!(count.tag, "queue/quiet");
    assert_eq!(count.kind, "review");
    assert_eq!(count.title, "4 items to review");
    assert_eq!(count.link, "claude-app://queue");
    assert!(count.at_ms > 0);
    hubs.queue_opened(5_000_000);
    assert_eq!(cancels(&hubs.take_notification_changes()), ["queue/quiet"]);
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_restart_neither_reposts_nor_cancels_a_standing_review() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    hubs.set_clock(Some(12 * 60));
    let d1 = post_item(&hub, "s1", "d1", "decision").await;
    let changes = wait_changes(&hubs, "the review post", |c| !posts(c).is_empty()).await;
    assert_eq!(posts(&changes).len(), 1);
    let tag = posts(&changes)[0].tag.clone();
    assert_eq!(tag, format!("{hub_id}/review-{d1}-0"));
    wait_for(&hubs, "the item", |v| v.queue.unseen.len() == 1).await;

    let addr = hub.handle.addr;
    hub.handle.stop().await;
    hubs.reconnect();
    wait_for(&hubs, "the hub to be down", |v| {
        v.hubs.iter().all(|h| h.down_since_ms.is_some())
    })
    .await;
    let hub = start_hub(dir.path(), addr).await;
    hubs.reconnect();
    wait_for(&hubs, "the hub back", connected).await;
    wait_for(&hubs, "the queue again", |v| v.queue.unseen.len() == 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(hubs.take_notification_changes(), []);
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_count_survives_an_app_restart_and_waits_for_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, _) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    // Inside the default window (23:00 to 08:00): held, not posted.
    hubs.set_clock(Some(23 * 60));
    post_item(&hub, "s1", "d1", "decision").await;
    wait_for(&hubs, "the item", |v| v.queue.unseen.len() == 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(posts(&hubs.take_notification_changes()).is_empty());
    assert!(dir.path().join("held.json").is_file());

    drop(hubs);
    let again = Hubs::new(dir.path().join("app"), "test".into());
    // Past the window, but no queue has arrived: the count isn't spent.
    again.quiet_tick(9 * 60);
    assert!(again.take_notification_changes().is_empty());
    assert!(again.start_saved().is_empty());
    wait_for(&again, "the queue", |v| {
        connected(v) && v.queue.unseen.len() == 1
    })
    .await;
    again.quiet_tick(9 * 60);
    let changes = again.take_notification_changes();
    let [Change::Post(count)] = changes.as_slice() else {
        panic!("{changes:#?}");
    };
    assert_eq!(count.kind, "review");
    assert!(count.link.starts_with("claude-app://queue/"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_says_whether_the_repo_moved_since_its_first_page() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    make_repo(&repo);
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    let mut hi = hello("g1");
    hi["cwd"] = json!(repo.to_str().unwrap());
    hi["repo_root"] = json!(repo.to_str().unwrap());
    post(&hub.socket, "/mod/hello", hi).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let moved = |session: &'static str| {
        let hubs = hubs.clone();
        let hub_id = hub_id.clone();
        async move { hubs.git_log_moved(&hub_id, session, None).await.unwrap() }
    };

    hubs.git_log(&hub_id, "g1", None, false).await.unwrap();
    assert!(!moved("g1").await);

    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "c3"], 60);
    assert!(moved("g1").await);
    hubs.git_log(&hub_id, "g1", None, false).await.unwrap();
    assert!(!moved("g1").await);

    // A branch at the same commit changes nothing; checking it out moves HEAD.
    run_git(&repo, &["branch", "other"], 61);
    hubs.git_log(&hub_id, "g1", None, false).await.unwrap();
    assert!(!moved("g1").await, "the same tips and HEAD");
    run_git(&repo, &["checkout", "-q", "other"], 62);
    assert!(moved("g1").await);

    // A check leaves the open log alone: the next page still continues it.
    hubs.set_git_page(2);
    let first = hubs.git_log(&hub_id, "g1", None, false).await.unwrap();
    assert!(first.more);
    assert!(!moved("g1").await);
    let next = hubs.git_log(&hub_id, "g1", None, true).await.unwrap();
    assert!(!next.reset);
    assert_eq!((next.from, next.rows.len()), (2, 2));

    // A log that isn't the open one counts as moved.
    assert!(moved("nope").await);
    hub.handle.stop().await;
}

fn run_git(dir: &Path, args: &[&str], time: u64) {
    let date = format!("{} +0000", 1_600_000_000 + time);
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@x")
        .env("GIT_COMMITTER_NAME", "Cy")
        .env("GIT_COMMITTER_EMAIL", "cy@x")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// main: c1, c2 and a merge of `feat` (one commit off c1), tagged v1; then a staged, an
/// unstaged and an untracked change.
fn make_repo(repo: &Path) {
    std::fs::create_dir_all(repo).unwrap();
    let w = |name: &str, text: &str| std::fs::write(repo.join(name), text).unwrap();
    run_git(repo, &["init", "-q", "-b", "main"], 0);
    w("a.txt", "one\ntwo\n");
    run_git(repo, &["add", "."], 0);
    run_git(repo, &["commit", "-q", "-m", "c1"], 10);
    run_git(repo, &["checkout", "-q", "-b", "feat"], 11);
    w("b.txt", "bee\n");
    run_git(repo, &["add", "."], 11);
    run_git(repo, &["commit", "-q", "-m", "f1"], 20);
    run_git(repo, &["checkout", "-q", "main"], 21);
    w("a.txt", "one\ntwo\nthree\n");
    run_git(repo, &["commit", "-q", "-am", "c2"], 30);
    run_git(
        repo,
        &["merge", "-q", "--no-ff", "feat", "-m", "merge feat"],
        40,
    );
    run_git(repo, &["tag", "v1"], 41);
    w("s.txt", "staged\n");
    run_git(repo, &["add", "s.txt"], 50);
    w("a.txt", "one\nTWO\nthree\n");
    w("u.txt", "new\nfile\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_repo_log_commits_status_and_diffs_go_through_the_app() {
    use claude_app_lib::git::DiffKind;
    use claude_hub::protocol::{GitDiffRef, GitDiffSource, GitFile, GitRefKind};
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    make_repo(&repo);
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    let mut hi = hello("g1");
    hi["cwd"] = json!(repo.to_str().unwrap());
    hi["repo_root"] = json!(repo.to_str().unwrap());
    post(&hub.socket, "/mod/hello", hi).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    assert!(hubs.view().hubs[0].features.iter().any(|f| f == "git"));

    // Pages of three: the merge's lanes carry over the page boundary.
    hubs.set_git_page(3);
    let first = hubs.git_log(&hub_id, "g1", None, false).await.unwrap();
    assert_eq!(first.reason, None);
    assert_eq!(first.machine, "testbox");
    assert!(first.more && !first.reset);
    assert_eq!((first.from, first.rows.len()), (0, 3));
    assert_eq!(first.rows[0].subject, "merge feat");
    assert_eq!(first.rows[0].parents.len(), 2);
    assert_eq!(first.rows[0].down.len(), 2, "the merge opens a second lane");
    assert_eq!(first.head.as_ref().unwrap().branch.as_deref(), Some("main"));
    let labels = &first.rows[0].refs;
    assert!(
        labels
            .iter()
            .any(|l| l.name == "main" && l.kind == GitRefKind::Branch && l.current)
    );
    assert!(
        labels
            .iter()
            .any(|l| l.name == "v1" && l.kind == GitRefKind::Tag)
    );
    let second = hubs.git_log(&hub_id, "g1", None, true).await.unwrap();
    assert_eq!((second.from, second.rows.len()), (3, 1));
    assert!(!second.more && !second.reset);
    assert_eq!(second.rows[0].subject, "c1");
    let done = hubs.git_log(&hub_id, "g1", None, true).await.unwrap();
    assert!(done.rows.is_empty() && !done.more);
    let paged: Vec<_> = first.rows.iter().chain(&second.rows).cloned().collect();

    // The same log in one page has the same rows.
    hubs.set_git_page(200);
    let whole = hubs.git_log(&hub_id, "g1", None, false).await.unwrap();
    assert!(!whole.more);
    assert_eq!(whole.rows, paged);
    let subjects: Vec<_> = whole.rows.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects.len(), 4);
    assert_eq!((subjects[0], subjects[3]), ("merge feat", "c1"));

    // A `more` with nothing to continue starts over.
    hubs.git_log(&hub_id, "nope", None, false).await.unwrap();
    let again = hubs.git_log(&hub_id, "g1", None, true).await.unwrap();
    assert!(again.reset);
    assert_eq!((again.from, again.rows.len()), (0, 4));

    // A commit's files and a file's diff.
    let f1 = whole.rows.iter().find(|r| r.subject == "f1").unwrap();
    let commit = hubs.git_commit(&hub_id, "g1", None, &f1.oid).await.unwrap();
    assert_eq!(commit.reason, None);
    assert_eq!(commit.message.trim(), "f1");
    assert_eq!(commit.files.len(), 1);
    assert_eq!(
        (
            commit.files[0].path.as_str(),
            commit.files[0].status.as_str()
        ),
        ("b.txt", "A")
    );
    let diff = |source, oid: Option<&str>, path: &str| GitDiffRef {
        session_id: "g1".into(),
        agent_id: None,
        source,
        oid: oid.map(String::from),
        path: path.into(),
        old_path: None,
    };
    let view = hubs
        .git_diff(&hub_id, diff(GitDiffSource::Commit, Some(&f1.oid), "b.txt"))
        .await
        .unwrap();
    assert_eq!(view.reason, None);
    let added: Vec<_> = view
        .lines
        .iter()
        .filter(|l| l.kind == DiffKind::Add)
        .map(|l| (l.text.as_str(), l.new))
        .collect();
    assert_eq!(added, [("bee", Some(1))]);

    // The uncommitted changes.
    let status = hubs.git_status(&hub_id, "g1", None).await.unwrap();
    assert_eq!(status.reason, None);
    assert_eq!(status.branch.as_deref(), Some("main"));
    let paths =
        |files: &[GitFile]| -> Vec<String> { files.iter().map(|f| f.path.clone()).collect() };
    assert_eq!(paths(&status.staged), ["s.txt"]);
    assert_eq!(paths(&status.unstaged), ["a.txt"]);
    assert_eq!(paths(&status.untracked), ["u.txt"]);
    let untracked = hubs
        .git_diff(&hub_id, diff(GitDiffSource::Untracked, None, "u.txt"))
        .await
        .unwrap();
    let texts: Vec<_> = untracked
        .lines
        .iter()
        .filter(|l| l.kind == DiffKind::Add)
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts, ["new", "file"]);

    // A refusal comes in `reason`, not as an error.
    let refused = hubs.git_log(&hub_id, "nope", None, false).await.unwrap();
    assert_eq!(refused.reason.as_deref(), Some("unknown_session"));
    assert!(refused.rows.is_empty());
    let refused = hubs.git_status(&hub_id, "nope", None).await.unwrap();
    assert_eq!(refused.reason.as_deref(), Some("unknown_session"));
}

struct Sleepers(Vec<std::process::Child>);

impl Sleepers {
    fn spawn(&mut self) -> u32 {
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

/// A `workflow-lock` record for a live pid, written by a rename as the script does; `extra` are
/// the lines after the command.
fn write_lock_record(
    dir: &Path,
    name: &str,
    pid: u32,
    session: &str,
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
    let mut text = format!("{pid}\n{ticks}\nclaude\n{session}\n2026-12-14 10:00:00\n{command}\n");
    for line in extra {
        text.push_str(line);
        text.push('\n');
    }
    let tmp = dir.join(format!(".{name}.tmp"));
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, dir.join(name)).unwrap();
}

async fn wait_locks(hubs: &Hubs, what: &str, test: impl Fn(&LocksView) -> bool) -> LocksView {
    let start = Instant::now();
    loop {
        let view = hubs.locks();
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

fn resource<'a>(m: &'a MachineLocks, name: &str) -> Option<&'a ResourceView> {
    m.resources.iter().find(|r| r.name == name)
}

#[tokio::test(flavor = "multi_thread")]
async fn locks_from_two_hubs_reach_the_view() {
    use claude_hub::server::locks::LocksConfig;
    use claude_hub::server::{Options, serve_with};

    let dir = tempfile::tempdir().unwrap();
    let off_dir = dir.path().join("off");
    let with_dir = dir.path().join("with");
    let locks = dir.path().join("locks");
    let sessions = dir.path().join("sessions");
    std::fs::create_dir_all(&locks).unwrap();
    std::fs::create_dir_all(&sessions).unwrap();
    let any: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let off = serve_with_projects(hub_config(&off_dir, any, "alpha"), None)
        .await
        .unwrap();
    let with = serve_with(
        hub_config(&with_dir, any, "beta"),
        Options {
            projects_dir: None,
            start: Default::default(),
            images_dir: None,
            backends: Vec::new(),
            usage: Default::default(),
            locks: LocksConfig {
                dir: Some(locks.clone()),
                sessions_dir: Some(sessions),
                tick: Duration::from_millis(200),
                quiet: Duration::from_millis(50),
                max_wait: Duration::from_millis(300),
            },
        },
    )
    .await
    .unwrap();
    let hubs = Hubs::new(dir.path().join("app"), "test".into());
    assert!(hubs.take_locks_change());
    let beta_socket = with_dir.join("mod.sock");
    for socket in [off_dir.join("mod.sock"), beta_socket.clone()] {
        let reply = post(&socket, "/admin/pair", json!({})).await;
        hubs.pair(reply["payload"].as_str().unwrap(), None)
            .await
            .unwrap();
    }

    let view = wait_locks(&hubs, "beta's first reading", |v| {
        v.machines.first().is_some_and(|m| m.updated_ms.is_some())
    })
    .await;
    assert!(hubs.take_locks_change());
    assert_eq!(view.machines.len(), 1);
    let m = &view.machines[0];
    assert_eq!(m.machine, "beta");
    assert!(m.reachable);
    let machine = resource(m, "machine").unwrap();
    assert!(machine.holders.is_empty() && machine.waiters.is_empty());

    let mut kids = Sleepers(vec![]);
    let (a, b, c) = (kids.spawn(), kids.spawn(), kids.spawn());

    write_lock_record(
        &locks,
        &format!("machine.lock.{a}.holder"),
        a,
        "w1",
        "--build cargo test",
        &[],
    );
    let view = wait_locks(&hubs, "the build holder", |v| {
        resource(&v.machines[0], "machine").is_some_and(|r| !r.holders.is_empty())
    })
    .await;
    assert!(hubs.take_locks_change());
    let holder = &resource(&view.machines[0], "machine").unwrap().holders[0];
    assert_eq!((holder.pid, holder.mode.as_deref()), (a, Some("build")));
    assert_eq!(holder.long_at_ms, Some(holder.since_ms + 30 * 60 * 1000));

    write_lock_record(
        &locks,
        &format!("need-note20.lock.{b}.waiter"),
        b,
        "w2",
        "adb install",
        &["2026-12-14 10:00:05"],
    );
    let view = wait_locks(&hubs, "the waiter", |v| {
        resource(&v.machines[0], "need-note20").is_some_and(|r| !r.waiters.is_empty())
    })
    .await;
    assert!(hubs.take_locks_change());
    let note20 = resource(&view.machines[0], "need-note20").unwrap();
    assert_eq!(note20.label, "note20");
    assert_eq!(note20.waiters[0].pid, b);
    assert_eq!(note20.waiters[0].long_at_ms, None);

    let own = std::process::id();
    write_lock_record(
        &locks,
        &format!("land.{own}.run"),
        own,
        "lead",
        "workflow-land worktree-x",
        &["2026-12-14 10:01:00", "worktree-x", "checking"],
    );
    let view = wait_locks(&hubs, "the landing", |v| !v.machines[0].landings.is_empty()).await;
    assert!(hubs.take_locks_change());
    let landing = &view.machines[0].landings[0];
    assert_eq!(landing.branch.as_deref(), Some("worktree-x"));
    assert_eq!(landing.step.as_deref(), Some("checking"));

    let reply = post(&beta_socket, "/mod/hello", hello("s-link")).await;
    assert_eq!(reply["known"], json!(true));
    write_lock_record(
        &locks,
        &format!("machine.lock.{c}.holder"),
        c,
        "s-link",
        "--quiet sleep 3",
        &[],
    );
    wait_locks(&hubs, "the holder linked to a session", |v| {
        resource(&v.machines[0], "machine").is_some_and(|r| {
            r.holders
                .iter()
                .any(|h| h.pid == c && h.session_id.as_deref() == Some("s-link"))
        })
    })
    .await;
    assert!(hubs.take_locks_change());

    // The reading stays while its hub is away, and goes with the hub.
    with.stop().await;
    hubs.reconnect();
    let view = wait_locks(&hubs, "beta unreachable", |v| {
        v.machines.first().is_some_and(|m| !m.reachable)
    })
    .await;
    assert!(hubs.take_locks_change());
    assert!(resource(&view.machines[0], "machine").is_some_and(|r| r.holders.len() == 2));
    let beta = view.machines[0].hub_id.clone();
    hubs.remove(&beta).unwrap();
    assert!(hubs.take_locks_change());
    assert!(hubs.locks().machines.is_empty());
    off.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_of_a_queue_item_are_fetched_in_chunks_and_cached() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;

    let src = tempfile::tempdir().unwrap();
    let big: Vec<u8> = (0..2_500_000).map(|i| (i % 251) as u8).collect();
    std::fs::write(src.path().join("big.bin"), &big).unwrap();
    std::fs::write(src.path().join("pic.png"), b"\x89PNG tiny").unwrap();
    let reply = post(
        &hub.socket,
        "/mod/review",
        json!({"session_id": "s1", "action": "post", "key": "f", "kind": "done", "title": "files",
               "files": [{"path": src.path().join("big.bin")}, {"path": src.path().join("pic.png")}]}),
    )
    .await;
    let item_id = reply["item"]["id"].as_str().unwrap().to_string();
    wait_for(&hubs, "the item", |v| v.queue.unseen.len() == 1).await;

    let out = tempfile::tempdir().unwrap();
    let told = std::sync::Mutex::new(Vec::new());
    let first = hubs
        .queue_file(&hub_id, &item_id, 0, out.path(), &|bytes| {
            told.lock().unwrap().push(bytes);
        })
        .await
        .unwrap();
    let told = told.into_inner().unwrap();
    assert!(told.len() > 1);
    assert!(told.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(told.last(), Some(&(big.len() as u64)));
    assert_eq!(
        (first.name.as_str(), first.size),
        ("big.bin", big.len() as u64)
    );
    assert_eq!(std::fs::read(&first.path).unwrap(), big);
    let png = hubs
        .queue_file(&hub_id, &item_id, 1, out.path(), &|_| ())
        .await
        .unwrap();
    assert_eq!(png.media_type, "image/png");
    assert_eq!(std::fs::read(&png.path).unwrap(), b"\x89PNG tiny");
    let parts: Vec<_> = std::fs::read_dir(out.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
        .collect();
    assert!(parts.is_empty());

    // Other bytes of the same length show that the cached file isn't fetched again.
    let other = vec![7u8; big.len()];
    std::fs::write(&first.path, &other).unwrap();
    let hour = Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&first.path)
        .unwrap()
        .set_modified(SystemTime::now() - hour)
        .unwrap();
    let again = hubs
        .queue_file(&hub_id, &item_id, 0, out.path(), &|_| ())
        .await
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(std::fs::read(&again.path).unwrap(), other);
    let used = std::fs::metadata(&again.path).unwrap().modified().unwrap();
    assert!(used.elapsed().unwrap_or_default() < hour / 2);

    assert!(
        hubs.queue_file(&hub_id, &item_id, 2, out.path(), &|_| ())
            .await
            .is_err()
    );
    assert!(
        hubs.queue_file(&hub_id, "nope", 0, out.path(), &|_| ())
            .await
            .is_err()
    );
    assert!(
        hubs.queue_file("nope", &item_id, 0, out.path(), &|_| ())
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_goes_on_after_its_connection_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, hubs, hub_id) = paired_with_queue(dir.path()).await;
    post(&hub.socket, "/mod/hello", queue_hello("s1", REMOTE)).await;
    wait_for(&hubs, "the session", |v| v.sessions.len() == 1).await;
    let src = tempfile::tempdir().unwrap();
    let big: Vec<u8> = (0..2_500_000).map(|i| (i % 251) as u8).collect();
    std::fs::write(src.path().join("big.bin"), &big).unwrap();
    let reply = post(
        &hub.socket,
        "/mod/review",
        json!({"session_id": "s1", "action": "post", "key": "f", "kind": "done", "title": "files",
               "files": [{"path": src.path().join("big.bin")}]}),
    )
    .await;
    let item_id = reply["item"]["id"].as_str().unwrap().to_string();
    wait_for(&hubs, "the item", |v| v.queue.unseen.len() == 1).await;

    // The app returning to the foreground, after every part.
    let out = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let saved = hubs
        .queue_file(&hub_id, &item_id, 0, out.path(), &|_| hubs.reconnect())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&saved.path).unwrap(), big);
    assert!(start.elapsed() < Duration::from_secs(15));
    wait_for(&hubs, "connected again", connected).await;

    // The hub going away after the first part, and coming back.
    let addr = hub.handle.addr;
    let hub = std::sync::Mutex::new(Some(hub));
    let (gone, was_gone) = tokio::sync::oneshot::channel();
    let gone = std::sync::Mutex::new(Some(gone));
    let stop_hub = |_| {
        let Some(hub) = hub.lock().unwrap().take() else {
            return;
        };
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                hub.handle.stop().await;
                hubs.reconnect();
                wait_for(&hubs, "the drop", |v| {
                    matches!(v.hubs[0].status, Status::Disconnected { .. })
                })
                .await;
            });
        });
        let _ = gone.lock().unwrap().take().unwrap().send(());
    };
    let out = tempfile::tempdir().unwrap();
    let (saved, _hub) = tokio::join!(
        hubs.queue_file(&hub_id, &item_id, 0, out.path(), &stop_hub),
        async {
            was_gone.await.unwrap();
            start_hub(dir.path(), addr).await
        }
    );
    assert_eq!(std::fs::read(saved.unwrap().path).unwrap(), big);
}
