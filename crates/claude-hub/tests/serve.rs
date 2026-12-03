use std::path::Path;
use std::time::{Duration, Instant};

use claude_hub::protocol::{Event, ServerMsg};
use claude_hub::server::{Config, Handle, serve};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Hub {
    handle: Handle,
    socket: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

async fn start(poll_hold: Duration) -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("mod.sock");
    let handle = serve(Config {
        socket: socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: "testbox".into(),
        poll_hold,
    })
    .await
    .unwrap();
    Hub {
        handle,
        socket,
        _dir: dir,
    }
}

/// One request with `Connection: close`; `content_type` false leaves the header out.
async fn post(socket: &Path, path: &str, body: Value, content_type: bool) -> (u16, Value) {
    let body = body.to_string();
    let ct = if content_type {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: hub\r\n{ct}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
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

async fn connect(hub: &Hub) -> Ws {
    let url = format!("ws://{}/ws", hub.handle.addr);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

async fn next_msg(ws: &mut Ws) -> ServerMsg {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("no message in 5 s")
            .expect("socket closed")
            .unwrap();
        if let Message::Text(text) = frame {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

async fn next_event(ws: &mut Ws) -> (u64, Event) {
    match next_msg(ws).await {
        ServerMsg::Event { seq, event } => (seq, event),
        other => panic!("expected an event, got {other:?}"),
    }
}

fn hello(id: &str) -> Value {
    json!({"session_id": id, "cwd": "/work/x", "branch": "main", "mod_version": "0.1.0",
           "started_ms": 1})
}

fn batch(id: &str) -> Value {
    json!({"session_id": id, "events": [
        {"type": "agent", "id": "a1", "agent_type": "Explore", "description": "look",
         "status": "running"},
        {"type": "row", "uuid": "u1", "at_ms": 1, "role": "user", "door": "prompt",
         "blocks": [{"type": "text", "text": "hi"}]},
        {"type": "row", "uuid": "u2", "agent_id": "a1", "at_ms": 2, "role": "assistant",
         "door": "transcript", "blocks": [{"type": "text", "text": "yo"}]}
    ]})
}

#[tokio::test]
async fn a_new_client_gets_a_snapshot() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = connect(&hub).await;
    let ServerMsg::Snapshot {
        hub: info,
        seq,
        sessions,
    } = next_msg(&mut ws).await
    else {
        panic!("not a snapshot");
    };
    assert_eq!(info.machine, "testbox");
    assert_eq!(info.hub_id.len(), 16);
    assert_eq!(seq, 0);
    assert!(sessions.is_empty());
    hub.handle.stop().await;
}

#[tokio::test]
async fn hello_and_a_batch_arrive_as_events_in_order() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = connect(&hub).await;
    next_msg(&mut ws).await;

    let (status, reply) = post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    assert_eq!((status, &reply["known"]), (200, &json!(true)));
    let (seq, event) = next_event(&mut ws).await;
    assert_eq!(seq, 1);
    let Event::SessionUpdated(info) = event else {
        panic!("not a session update");
    };
    assert_eq!((info.machine.as_str(), info.hellos), ("testbox", 1));

    // No Content-Type header: the body is still read as JSON.
    let (_, reply) = post(&hub.socket, "/mod/events", batch("sess-1"), false).await;
    assert_eq!(reply["known"], json!(true));
    let (s2, e2) = next_event(&mut ws).await;
    let (s3, e3) = next_event(&mut ws).await;
    let (s4, e4) = next_event(&mut ws).await;
    assert_eq!((s2, s3, s4), (2, 3, 4));
    assert!(matches!(e2, Event::AgentUpdated { agent, .. } if agent.info.id == "a1"));
    assert!(matches!(&e3, Event::Row { row, .. } if row.uuid == "u1"));
    assert!(matches!(&e4, Event::Row { row, .. } if row.uuid == "u2"));
    hub.handle.stop().await;
}

#[tokio::test]
async fn events_for_an_unknown_session_say_so_and_apply_nothing() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = connect(&hub).await;
    next_msg(&mut ws).await;

    let (_, reply) = post(&hub.socket, "/mod/events", batch("nobody"), true).await;
    assert_eq!(reply["known"], json!(false));
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "nobody"}),
        true,
    )
    .await;
    assert_eq!(reply["known"], json!(false));
    let (status, _) = post(&hub.socket, "/mod/hello", json!({"nope": 1}), true).await;
    assert_eq!(status, 400);

    // Nothing was broadcast: the next event is this hello's, number 1.
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    assert_eq!(next_event(&mut ws).await.0, 1);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_poll_is_held_for_about_poll_hold() {
    let hub = start(Duration::from_secs(1)).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    let started = Instant::now();
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    let held = started.elapsed();
    assert_eq!(reply, json!({"known": true, "commands": []}));
    assert!(
        held >= Duration::from_millis(900),
        "answered after {held:?}"
    );
    assert!(held < Duration::from_secs(3), "answered after {held:?}");
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_second_hello_keeps_the_agent_and_rows() {
    let hub = start(Duration::from_secs(1)).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    post(&hub.socket, "/mod/events", batch("sess-1"), true).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;

    let mut ws = connect(&hub).await;
    let ServerMsg::Snapshot { seq, sessions, .. } = next_msg(&mut ws).await else {
        panic!("not a snapshot");
    };
    assert_eq!(seq, 5);
    assert_eq!(sessions.len(), 1);
    let s = &sessions[0];
    assert_eq!(s.info.hellos, 2);
    assert_eq!(s.agents.len(), 1);
    assert_eq!(s.rows.len(), 2);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_second_hub_on_the_same_socket_is_refused_and_a_stale_file_is_replaced() {
    let hub = start(Duration::from_secs(1)).await;
    let second = serve(Config {
        socket: hub.socket.clone(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: "x".into(),
        poll_hold: Duration::from_secs(1),
    })
    .await;
    let err = second.err().expect("second hub started").to_string();
    assert!(err.contains("already answers"), "{err}");

    // A socket file nobody listens on is stale.
    let stale = hub.socket.with_file_name("stale.sock");
    drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
    let third = serve(Config {
        socket: stale,
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: "x".into(),
        poll_hold: Duration::from_secs(1),
    })
    .await
    .unwrap();
    third.stop().await;
    hub.handle.stop().await;
}
