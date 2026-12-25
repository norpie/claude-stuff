use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use claude_hub::client::{self, Client, Credentials, Update, Ws};
use claude_hub::pairing::{Fingerprint, Pairing};
use claude_hub::protocol::{
    Action, ClientMsg, CommandInfo, CommandStatus, Event, FolderListing, GitDiffRef, GitDiffSource,
    HistoryPage, PeerFrame, PromptImage, QuestionOutcome, Resume, ServerMsg, SessionRole,
    StartInfo, StartStatus,
};
use claude_hub::server::start::StartConfig;
use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_TELL_AFTER, Handle, Options, serve, serve_with,
    serve_with_projects,
};
use claude_hub::state::COMMAND_TEXT_MAX;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use tokio_tungstenite::tungstenite::Message;

struct Hub {
    handle: Handle,
    socket: PathBuf,
    state_dir: PathBuf,
    _dir: tempfile::TempDir,
}

impl Hub {
    fn addr(&self) -> String {
        self.handle.addr.to_string()
    }

    fn fingerprint(&self) -> Fingerprint {
        self.handle.fingerprint
    }
}

fn config(socket: &Path, state_dir: &Path, poll_hold: Duration) -> Config {
    Config {
        socket: socket.to_path_buf(),
        listen: "127.0.0.1:0".parse().unwrap(),
        machine: "testbox".into(),
        poll_hold,
        state_dir: state_dir.to_path_buf(),
        addresses: vec!["127.0.0.1".into()],
        pair_ttl: Duration::from_secs(300),
        refuse_delay: Duration::from_millis(20),
        first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
        tell_after: DEFAULT_TELL_AFTER,
    }
}

async fn start(poll_hold: Duration) -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    start_in(dir, state_dir, poll_hold).await
}

async fn start_in(dir: tempfile::TempDir, state_dir: PathBuf, poll_hold: Duration) -> Hub {
    let config = config(&dir.path().join("mod.sock"), &state_dir, poll_hold);
    start_with(dir, config).await
}

async fn start_with(dir: tempfile::TempDir, config: Config) -> Hub {
    let (socket, state_dir) = (config.socket.clone(), config.state_dir.clone());
    let projects = dir.path().join("projects");
    let handle = serve_with_projects(config, Some(projects)).await.unwrap();
    Hub {
        handle,
        socket,
        state_dir,
        _dir: dir,
    }
}

/// One request with `Connection: close`; `content_type` false leaves the header out.
async fn request(
    socket: &Path,
    method: &str,
    path: &str,
    body: Option<Value>,
    content_type: bool,
) -> (u16, Value) {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let ct = if content_type {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: hub\r\n{ct}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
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

async fn post(socket: &Path, path: &str, body: Value, content_type: bool) -> (u16, Value) {
    request(socket, "POST", path, Some(body), content_type).await
}

async fn pairing(hub: &Hub, ttl_s: Option<u64>) -> Pairing {
    let body = match ttl_s {
        Some(ttl) => json!({ "ttl_s": ttl }),
        None => json!({}),
    };
    let (status, reply) = post(&hub.socket, "/admin/pair", body, true).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["code"].as_str().unwrap().len(), 16);
    Pairing::parse(reply["payload"].as_str().unwrap()).unwrap()
}

/// Pairs a new device and returns its credentials and the open connection (Welcome already read).
async fn pair_device(hub: &Hub, name: &str) -> (Credentials, client::Connection) {
    client::pair(&pairing(hub, None).await, name).await.unwrap()
}

/// A device that logs in by hand, keeping the token the hub last gave it.
struct Device {
    id: String,
    token: String,
    fingerprint: Fingerprint,
}

impl Device {
    async fn new(hub: &Hub) -> Device {
        let (creds, _connection) = pair_device(hub, "raw").await;
        Device {
            id: creds.device_id,
            token: creds.token,
            fingerprint: hub.fingerprint(),
        }
    }

    /// Logs in with the token held and `resume`; returns the open socket and the hub's answer.
    async fn login(&mut self, hub: &Hub, resume: Option<Resume>) -> (Ws, ServerMsg) {
        let token = self.token.clone();
        self.login_with(hub, token, resume).await
    }

    async fn login_with(
        &mut self,
        hub: &Hub,
        token: String,
        resume: Option<Resume>,
    ) -> (Ws, ServerMsg) {
        let mut ws = client::connect_one(&hub.addr(), self.fingerprint)
            .await
            .unwrap();
        send(&mut ws, &ClientMsg::Auth { token, resume }).await;
        let answer = next_msg(&mut ws).await;
        if let ServerMsg::Welcome { token, .. } = &answer {
            self.token = token.clone();
        }
        (ws, answer)
    }
}

async fn send(ws: &mut Ws, msg: &ClientMsg) {
    ws.send(Message::text(serde_json::to_string(msg).unwrap()))
        .await
        .unwrap();
}

async fn connect(hub: &Hub) -> Ws {
    pair_device(hub, "test").await.1.ws
}

/// The next message other than `Usage`, `Watching` and `Queue`, which every client gets after its
/// login.
async fn next_msg(ws: &mut Ws) -> ServerMsg {
    loop {
        match next_any(ws).await {
            ServerMsg::Usage(_)
            | ServerMsg::Locks(_)
            | ServerMsg::Watching { .. }
            | ServerMsg::Queue(_) => {}
            msg => return msg,
        }
    }
}

async fn next_any(ws: &mut Ws) -> ServerMsg {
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

fn refused(msg: &ServerMsg) -> &str {
    match msg {
        ServerMsg::Refused { reason } => reason,
        other => panic!("expected a refusal, got {other:?}"),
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
async fn a_new_client_gets_welcome_then_a_snapshot() {
    let hub = start(Duration::from_secs(1)).await;
    let (creds, connection) = pair_device(&hub, "phone").await;
    assert_eq!(creds.hub_id, hub.handle.hub_id);
    assert_eq!(creds.fingerprint, hub.fingerprint());
    assert_eq!(creds.addresses, [hub.addr()]);
    assert_eq!(connection.hub.hub_id, hub.handle.hub_id);

    let mut client = Client::with_connection(creds, connection, |_| Ok(()));
    assert!(matches!(client.next().await, Update::Connected { .. }));
    let Update::Message(ServerMsg::Snapshot {
        hub: info,
        seq,
        sessions,
        ..
    }) = client.next().await
    else {
        panic!("not a snapshot");
    };
    assert_eq!(info.machine, "testbox");
    assert_eq!(info.hub_id.len(), 16);
    assert_ne!(info.run_id, info.hub_id);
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
    let other_state = hub.state_dir.with_file_name("state2");
    let second = serve(config(&hub.socket, &other_state, Duration::from_secs(1))).await;
    let err = second.err().expect("second hub started").to_string();
    assert!(err.contains("already answers"), "{err}");

    // A socket file nobody listens on is stale.
    let stale = hub.socket.with_file_name("stale.sock");
    drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
    let third = serve(config(&stale, &other_state, Duration::from_secs(1)))
        .await
        .unwrap();
    third.stop().await;
    hub.handle.stop().await;
}

#[tokio::test]
async fn three_reconnects_save_three_tokens_and_the_old_one_dies() {
    let hub = start(Duration::from_secs(1)).await;
    let (creds, connection) = pair_device(&hub, "phone").await;
    drop(connection);
    let first_token = creds.token.clone();

    let saved: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let log = saved.clone();
    let mut client = Client::new(creds, move |c| {
        log.lock().unwrap().push(c.token.clone());
        Ok(())
    });
    for _ in 0..3 {
        assert!(matches!(client.next().await, Update::Connected { .. }));
        assert!(matches!(
            client.next().await,
            Update::Message(ServerMsg::Welcome { .. })
        ));
        // The first connect has nothing to resume from; later ones resume at seq 0.
        assert!(matches!(
            client.next().await,
            Update::Message(ServerMsg::Snapshot { .. } | ServerMsg::Resumed { .. })
        ));
        client.disconnect();
    }
    let tokens = saved.lock().unwrap().clone();
    assert_eq!(tokens.len(), 3);
    let mut unique = tokens.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 3);
    assert!(!tokens.contains(&first_token));

    let mut device = Device {
        id: String::new(),
        token: first_token.clone(),
        fingerprint: hub.fingerprint(),
    };
    let (_, answer) = device.login(&hub, None).await;
    assert_eq!(refused(&answer), "bad_token");

    let mut device = Device {
        id: String::new(),
        token: tokens[2].clone(),
        fingerprint: hub.fingerprint(),
    };
    let (_, answer) = device.login(&hub, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }));
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_lost_welcome_does_not_lock_the_client_out() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    let t0 = device.token.clone();

    // Log in with t0 and drop the connection as if the reply was never saved.
    let (ws, answer) = device.login_with(&hub, t0.clone(), None).await;
    let ServerMsg::Welcome { token: lost, .. } = answer else {
        panic!("no welcome");
    };
    drop(ws);

    let (_, answer) = device.login_with(&hub, t0.clone(), None).await;
    let ServerMsg::Welcome { token: kept, .. } = answer else {
        panic!("t0 no longer works");
    };
    assert_ne!(lost, kept);

    let (_, answer) = device.login_with(&hub, lost, None).await;
    assert_eq!(
        refused(&answer),
        "bad_token",
        "only the last pending counts"
    );
    let (_, answer) = device.login_with(&hub, kept, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }));
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_code_works_once_and_not_after_its_ttl() {
    let hub = start(Duration::from_secs(1)).await;
    let payload = pairing(&hub, None).await;
    client::pair(&payload, "one").await.unwrap();
    let error = client::pair(&payload, "two").await.err().unwrap();
    assert!(format!("{error:#}").contains("bad_code"), "{error:#}");

    let short = pairing(&hub, Some(1)).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let error = client::pair(&short, "late").await.err().unwrap();
    assert!(format!("{error:#}").contains("bad_code"), "{error:#}");

    let (_, list) = request(&hub.socket, "GET", "/admin/clients", None, false).await;
    assert_eq!(list["clients"].as_array().unwrap().len(), 1);
    hub.handle.stop().await;
}

#[tokio::test]
async fn revoking_closes_the_open_connection_and_the_next_connect_fails() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    let (mut ws, answer) = device.login(&hub, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }));
    assert!(matches!(
        next_msg(&mut ws).await,
        ServerMsg::Snapshot { .. }
    ));

    let (status, reply) = post(&hub.socket, "/admin/revoke", json!({"id": device.id}), true).await;
    assert_eq!((status, &reply["revoked"]), (200, &json!(true)));
    assert_eq!(refused(&next_msg(&mut ws).await), "revoked");
    assert!(
        ws.next()
            .await
            .is_none_or(|f| f.is_err() || matches!(f, Ok(Message::Close(_))))
    );

    let (_, answer) = device.login(&hub, None).await;
    assert_eq!(refused(&answer), "bad_token");
    let (_, reply) = post(&hub.socket, "/admin/revoke", json!({"id": device.id}), true).await;
    assert_eq!(reply["revoked"], json!(false));
    let (_, list) = request(&hub.socket, "GET", "/admin/clients", None, false).await;
    assert!(list["clients"].as_array().unwrap().is_empty());

    // The file agrees.
    let saved = std::fs::read_to_string(hub.state_dir.join("clients.json")).unwrap();
    assert!(!saved.contains(&device.id));
    hub.handle.stop().await;
}

#[tokio::test]
async fn resuming_replays_exactly_the_missed_events() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;

    let (ws, answer) = device.login(&hub, None).await;
    let ServerMsg::Welcome { hub: info, .. } = answer else {
        panic!("no welcome");
    };
    drop(ws);

    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    post(&hub.socket, "/mod/events", batch("sess-1"), true).await;

    let resume = Resume {
        run_id: info.run_id.clone(),
        seq: 1,
    };
    let (mut ws, answer) = device.login(&hub, Some(resume)).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }));
    assert_eq!(
        next_msg(&mut ws).await,
        ServerMsg::Resumed {
            from_seq: 1,
            seq: 4
        }
    );
    let seqs = [
        next_event(&mut ws).await.0,
        next_event(&mut ws).await.0,
        next_event(&mut ws).await.0,
    ];
    assert_eq!(seqs, [2, 3, 4]);

    // Live events follow without a repeat.
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    assert_eq!(next_event(&mut ws).await.0, 5);

    // Up to date: nothing to replay.
    let resume = Resume {
        run_id: info.run_id.clone(),
        seq: 5,
    };
    let (mut ws, _) = device.login(&hub, Some(resume)).await;
    assert_eq!(
        next_msg(&mut ws).await,
        ServerMsg::Resumed {
            from_seq: 5,
            seq: 5
        }
    );

    // Another run id, or a number the hub never reached, gets a snapshot.
    for resume in [
        Resume {
            run_id: "some-other-run".into(),
            seq: 1,
        },
        Resume {
            run_id: info.run_id.clone(),
            seq: 999,
        },
    ] {
        let (mut ws, answer) = device.login(&hub, Some(resume)).await;
        assert!(matches!(answer, ServerMsg::Welcome { .. }));
        let ServerMsg::Snapshot { seq, .. } = next_msg(&mut ws).await else {
            panic!("expected a snapshot");
        };
        assert_eq!(seq, 5);
    }
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_client_pinned_to_another_certificate_cannot_connect() {
    let hub = start(Duration::from_secs(1)).await;
    let mut wrong = hub.fingerprint();
    wrong.0[0] ^= 1;
    assert!(client::connect_one(&hub.addr(), wrong).await.is_err());

    let mut payload = pairing(&hub, None).await;
    payload.fingerprint = wrong;
    assert!(client::pair(&payload, "x").await.is_err());
    hub.handle.stop().await;
}

/// The hub ends the connection without having sent a message.
async fn closed_unanswered(ws: &mut Ws) {
    let end = tokio::time::timeout(Duration::from_secs(60), ws.next())
        .await
        .expect("the hub kept the connection open");
    assert!(
        end.as_ref()
            .is_none_or(|f| f.is_err() || matches!(f, Ok(Message::Close(_)))),
        "{end:?}"
    );
}

#[tokio::test]
async fn silence_and_garbage_get_no_data_and_a_close() {
    let dir = tempfile::tempdir().unwrap();
    let mut short = config(
        &dir.path().join("mod.sock"),
        &dir.path().join("state"),
        Duration::from_secs(1),
    );
    short.first_message_timeout = Duration::from_millis(300);
    let hub = start_with(dir, short).await;
    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    closed_unanswered(&mut ws).await;
    hub.handle.stop().await;

    let hub = start(Duration::from_secs(1)).await;

    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    ws.send(Message::text("not json")).await.unwrap();
    assert_eq!(refused(&next_msg(&mut ws).await), "bad_message");

    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    send(
        &mut ws,
        &ClientMsg::Auth {
            token: "made-up".into(),
            resume: None,
        },
    )
    .await;
    assert_eq!(refused(&next_msg(&mut ws).await), "bad_token");
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_login_handled_after_its_retry_leaves_the_retrys_token() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    let held = device.token.clone();
    let mut given_up = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    let (_retry, answer) = device.login(&hub, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }));

    let late = ClientMsg::Auth {
        token: held,
        resume: None,
    };
    send(&mut given_up, &late).await;
    closed_unanswered(&mut given_up).await;

    let (_ws, answer) = device.login(&hub, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }), "{answer:?}");
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_login_that_cannot_be_saved_leaves_the_device_paired() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    let in_the_way = hub.state_dir.join(".clients.json.tmp");
    std::fs::create_dir(&in_the_way).unwrap();
    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    let auth = ClientMsg::Auth {
        token: device.token.clone(),
        resume: None,
    };
    send(&mut ws, &auth).await;
    closed_unanswered(&mut ws).await;

    std::fs::remove_dir(&in_the_way).unwrap();
    let (_ws, answer) = device.login(&hub, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }), "{answer:?}");
    hub.handle.stop().await;
}

/// A pipe in place of the temp file holds the hub's write until it is read, as a slow disk would.
/// The held write blocks one of the hub's runtime threads, which can stall that runtime's timers, so
/// the stop runs on a runtime of its own.
#[tokio::test(flavor = "multi_thread")]
async fn stop_waits_for_a_write_of_the_client_list_that_is_under_way() {
    let hub = start(Duration::from_secs(1)).await;
    let ws = connect(&hub).await;
    let pipe = hub.state_dir.join(".clients.json.tmp");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(made.success());
    drop(ws);
    let handle = hub.handle;
    let stop = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(handle.stop());
    });
    // Longer than the stop waits for connections to close.
    std::thread::sleep(Duration::from_secs(3));
    let returned = stop.is_finished();
    let written = std::fs::read(pipe).unwrap();
    assert!(written.starts_with(b"{"));
    assert!(!returned, "the stop left a write under way");
    stop.join().unwrap();
}

#[tokio::test]
async fn plain_text_connections_get_nothing() {
    let hub = start(Duration::from_secs(1)).await;
    let mut tcp = TcpStream::connect(hub.handle.addr).await.unwrap();
    tcp.write_all(
        b"GET /ws HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
    )
    .await
    .unwrap();
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), tcp.read_to_end(&mut buf)).await;
    assert!(
        !String::from_utf8_lossy(&buf).contains("HTTP/1.1 101"),
        "plain text reached the hub"
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_admin_list_shows_the_device_and_its_last_address() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    let (ws, _) = device.login(&hub, None).await;

    let (_, list) = request(&hub.socket, "GET", "/admin/clients", None, false).await;
    let clients = list["clients"].as_array().unwrap();
    assert_eq!(clients.len(), 1);
    let entry = &clients[0];
    assert_eq!(entry["id"], json!(device.id));
    assert_eq!(entry["name"], json!("raw"));
    assert_eq!(entry["connected"], json!(1));
    assert!(
        entry["last_addr"]
            .as_str()
            .unwrap()
            .starts_with("127.0.0.1:")
    );
    assert!(entry["paired_ms"].as_u64().unwrap() > 0);
    assert!(entry.get("current").is_none() && entry.get("token").is_none());

    drop(ws);
    for _ in 0..50 {
        let (_, list) = request(&hub.socket, "GET", "/admin/clients", None, false).await;
        if list["clients"][0]["connected"] == json!(0) {
            hub.handle.stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the connection was never counted as gone");
}

#[tokio::test]
async fn the_identity_and_the_devices_survive_a_restart() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    let (hub_id, fingerprint) = (hub.handle.hub_id.clone(), hub.fingerprint());
    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;

    let hub = start_in(_dir, state_dir, Duration::from_secs(1)).await;
    assert_eq!(hub.handle.hub_id, hub_id);
    assert_eq!(hub.fingerprint(), fingerprint);
    let (_, answer) = device.login(&hub, None).await;
    assert!(matches!(answer, ServerMsg::Welcome { .. }));
    hub.handle.stop().await;
}

fn ask(session: &str, question: &str) -> Value {
    json!({"session_id": session, "question_id": question, "agent_id": null, "questions": [
        {"question": "Which colour?", "header": "Colour", "multi_select": false,
         "options": [{"label": "Red", "description": "warm"}, {"label": "Blue"}]}
    ]})
}

fn answer_msg(question: &str, answer: &str) -> ClientMsg {
    ClientMsg::Answer {
        session_id: "sess-1".into(),
        question_id: question.into(),
        answers: [("Which colour?".to_string(), answer.to_string())].into(),
    }
}

fn is_question_msg(msg: &ServerMsg) -> bool {
    matches!(
        msg,
        ServerMsg::Event {
            event: Event::QuestionOpened(_) | Event::QuestionClosed { .. },
            ..
        } | ServerMsg::AnswerResult { .. }
    )
}

/// Reads past other messages to the next one about questions or answers.
async fn next_question_msg(ws: &mut Ws) -> ServerMsg {
    loop {
        let msg = next_msg(ws).await;
        if is_question_msg(&msg) {
            return msg;
        }
    }
}

async fn next_question_update(client: &mut Client) -> ServerMsg {
    loop {
        let update = tokio::time::timeout(Duration::from_secs(5), client.next())
            .await
            .expect("no update in 5 s");
        if let Update::Message(msg) = update
            && is_question_msg(&msg)
        {
            return msg;
        }
    }
}

fn outcome_of(msg: &ServerMsg) -> QuestionOutcome {
    match msg {
        ServerMsg::Event {
            event: Event::QuestionClosed { outcome, .. },
            ..
        } => *outcome,
        other => panic!("expected a closed question, got {other:?}"),
    }
}

fn accepted(msg: &ServerMsg) -> (bool, Option<String>) {
    match msg {
        ServerMsg::AnswerResult {
            accepted, reason, ..
        } => (*accepted, reason.clone()),
        other => panic!("expected an answer result, got {other:?}"),
    }
}

#[tokio::test]
async fn a_client_answer_reaches_the_held_ask_and_a_second_one_is_stale() {
    let hub = start(Duration::from_secs(5)).await;
    let (creds, connection) = pair_device(&hub, "phone").await;
    let mut phone = Client::with_connection(creds, connection, |_: &Credentials| Ok(()));
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;

    let socket = hub.socket.clone();
    let started = Instant::now();
    let held =
        tokio::spawn(async move { post(&socket, "/mod/ask", ask("sess-1", "q1"), true).await });
    let ServerMsg::Event {
        event: Event::QuestionOpened(open),
        ..
    } = next_question_update(&mut phone).await
    else {
        panic!("expected the question to open");
    };
    assert_eq!(open.questions[0].options[1].label, "Blue");

    // Another client sees it in its snapshot.
    let mut tablet = connect(&hub).await;
    let ServerMsg::Snapshot { sessions, .. } = next_msg(&mut tablet).await else {
        panic!("expected a snapshot");
    };
    assert_eq!(sessions[0].questions.len(), 1);

    phone.outbox().send(answer_msg("q1", "Blue")).unwrap();
    let mut got = [
        next_question_update(&mut phone).await,
        next_question_update(&mut phone).await,
    ];
    got.sort_by_key(|m| matches!(m, ServerMsg::AnswerResult { .. }));
    assert_eq!(outcome_of(&got[0]), QuestionOutcome::Answered);
    assert_eq!(accepted(&got[1]), (true, None));

    let (status, reply) = held.await.unwrap();
    assert_eq!(status, 200);
    assert_eq!(
        reply,
        json!({"known": true, "status": "answered", "answers": {"Which colour?": "Blue"}})
    );
    assert!(started.elapsed() < Duration::from_secs(3));

    send(&mut tablet, &answer_msg("q1", "Red")).await;
    let msg = next_question_msg(&mut tablet).await;
    assert_eq!(outcome_of(&msg), QuestionOutcome::Answered);
    let msg = next_question_msg(&mut tablet).await;
    assert_eq!(accepted(&msg), (false, Some("stale".into())));

    // The mod's next ask, had it missed the answer, gets it at once.
    let (_, reply) = post(&hub.socket, "/mod/ask", ask("sess-1", "q1"), true).await;
    assert_eq!(reply["status"], "answered");
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_answer_in_the_terminal_ends_the_ask_and_a_late_client_is_stale() {
    let hub = start(Duration::from_secs(5)).await;
    let mut ws = connect(&hub).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    let socket = hub.socket.clone();
    let started = Instant::now();
    let held =
        tokio::spawn(async move { post(&socket, "/mod/ask", ask("sess-1", "q1"), true).await });
    next_question_msg(&mut ws).await;

    let done = json!({"session_id": "sess-1", "events": [
        {"type": "question_done", "question_id": "q1", "by": "terminal",
         "answers": {"Which colour?": "Red"}}
    ]});
    post(&hub.socket, "/mod/events", done, true).await;
    let msg = next_question_msg(&mut ws).await;
    assert_eq!(outcome_of(&msg), QuestionOutcome::AnsweredInTerminal);
    let (_, reply) = held.await.unwrap();
    assert_eq!(reply["status"], "closed");
    assert!(started.elapsed() < Duration::from_secs(3));

    send(&mut ws, &answer_msg("q1", "Blue")).await;
    assert_eq!(
        accepted(&next_question_msg(&mut ws).await),
        (false, Some("stale".into()))
    );
    send(&mut ws, &answer_msg("q9", "Blue")).await;
    assert_eq!(
        accepted(&next_question_msg(&mut ws).await),
        (false, Some("unknown_question".into()))
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_ask_dropped_by_the_mod_abandons_the_question() {
    let hub = start(Duration::from_secs(5)).await;
    let mut ws = connect(&hub).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;

    let body = ask("sess-1", "q1").to_string();
    let request = format!(
        "POST /mod/ask HTTP/1.1\r\nHost: hub\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut stream = UnixStream::connect(&hub.socket).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    next_question_msg(&mut ws).await;
    let dropped = Instant::now();
    drop(stream);
    let msg = next_question_msg(&mut ws).await;
    assert_eq!(outcome_of(&msg), QuestionOutcome::Gone);
    assert!(dropped.elapsed() < Duration::from_secs(2));
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_answer_as_the_first_message_is_refused() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    send(&mut ws, &answer_msg("q1", "Red")).await;
    assert_eq!(refused(&next_msg(&mut ws).await), "bad_message");
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_welcome_carries_the_addresses_and_the_client_saves_them() {
    let hub = start(Duration::from_secs(1)).await;
    let (mut creds, connection) = pair_device(&hub, "phone").await;
    drop(connection);
    creds.addresses = vec![hub.addr(), "127.0.0.1:9".into()];

    let saved: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>> = Default::default();
    let log = saved.clone();
    let mut client = Client::new(creds, move |c| {
        log.lock().unwrap().push(c.addresses.clone());
        Ok(())
    });
    assert!(matches!(client.next().await, Update::Connected { .. }));
    let Update::Message(ServerMsg::Welcome { addresses, .. }) = client.next().await else {
        panic!("not a welcome");
    };
    assert_eq!(addresses, [hub.addr()]);
    assert_eq!(*saved.lock().unwrap(), [vec![hub.addr()]]);
    assert_eq!(client.credentials().addresses, [hub.addr()]);
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_hub_answers_pings_so_a_quiet_client_stays_connected() {
    let hub = start(Duration::from_secs(1)).await;
    let (creds, connection) = pair_device(&hub, "phone").await;
    let mut client = Client::with_connection(creds, connection, |_| Ok(()));
    client.set_keepalive(Duration::from_millis(100), Duration::from_millis(200));
    assert!(matches!(client.next().await, Update::Connected { .. }));
    assert!(matches!(
        client.next().await,
        Update::Message(ServerMsg::Snapshot { .. })
    ));
    assert!(matches!(
        client.next().await,
        Update::Message(ServerMsg::Watching { .. })
    ));
    assert!(matches!(
        client.next().await,
        Update::Message(ServerMsg::Queue(_))
    ));
    assert!(matches!(
        client.next().await,
        Update::Message(ServerMsg::Usage(_))
    ));
    let quiet = tokio::time::timeout(Duration::from_secs(1), client.next()).await;
    assert!(quiet.is_err(), "the connection was dropped: {quiet:?}");
    hub.handle.stop().await;
}

#[tokio::test]
async fn stopping_the_hub_closes_open_client_connections() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(
        &dir.path().join("mod.sock"),
        &dir.path().join("state"),
        Duration::from_secs(1),
    );
    // Only the stop can close the connection that hasn't logged in.
    config.first_message_timeout = Duration::from_secs(3600);
    let hub = start_with(dir, config).await;
    let mut ws = connect(&hub).await;
    assert!(matches!(
        next_msg(&mut ws).await,
        ServerMsg::Snapshot { .. }
    ));
    // A connection that hasn't logged in yet is closed too.
    let mut silent = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();

    // On the paused clock a timeout that runs out counts in full and a slow machine doesn't.
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    hub.handle.stop().await;
    let took = start.elapsed();
    tokio::time::resume();
    assert!(took < Duration::from_secs(1), "{took:?}");
    for ws in [&mut ws, &mut silent] {
        let end = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                match ws.next().await {
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                    Some(Ok(_)) => {}
                }
            }
        })
        .await;
        assert!(end.is_ok(), "the connection stayed open");
    }
}

fn hello_runs_commands(id: &str) -> Value {
    let mut hello = hello(id);
    hello["commands"] = json!(true);
    hello
}

fn command_msg(session: &str, id: &str, action: Action) -> ClientMsg {
    ClientMsg::Command {
        session_id: session.into(),
        command_id: id.into(),
        action,
    }
}

/// Reads past other messages to the next command update.
async fn next_command(ws: &mut Ws) -> CommandInfo {
    loop {
        if let ServerMsg::Command(c) = next_msg(ws).await {
            return c;
        }
    }
}

fn status_of(c: &CommandInfo) -> (&str, CommandStatus, Option<&str>) {
    (c.command_id.as_str(), c.status, c.reason.as_deref())
}

async fn command_result(hub: &Hub, id: &str, status: &str, reason: Option<&str>) {
    let (code, reply) = post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "sess-1", "events": [
            {"type": "command_result", "command_id": id, "status": status, "reason": reason}
        ]}),
        true,
    )
    .await;
    assert_eq!((code, reply["known"].as_bool()), (200, Some(true)));
}

#[tokio::test]
async fn a_detached_question_is_answered_by_a_client_and_reaches_the_session_as_a_prompt() {
    let hub = start(Duration::from_secs(2)).await;
    let mut phone = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;
    let body = json!({"session_id": "sess-1", "question_id": "ask-1-abc",
                      "question": "Ship it?", "options": ["Yes", "No"]});
    let (code, reply) = post(&hub.socket, "/mod/question", body.clone(), true).await;
    assert_eq!(code, 200);
    assert_eq!(reply["known"], true);
    assert_eq!(reply["status"], "open");
    let ServerMsg::Event {
        event: Event::QuestionOpened(open),
        ..
    } = next_question_msg(&mut phone).await
    else {
        panic!("expected the question to open");
    };
    assert_eq!(open.questions[0].options[0].label, "Yes");
    let (_, again) = post(&hub.socket, "/mod/question", body, true).await;
    assert_eq!(again["status"], "open");

    let (_, unknown) = post(
        &hub.socket,
        "/mod/question",
        json!({"session_id": "nope", "question_id": "ask-1", "question": "q"}),
        true,
    )
    .await;
    assert_eq!(unknown["known"], false);

    send(
        &mut phone,
        &ClientMsg::Answer {
            session_id: "sess-1".into(),
            question_id: "ask-1-abc".into(),
            answers: [("Ship it?".to_string(), "Yes".to_string())].into(),
        },
    )
    .await;
    let mut got = [
        next_question_msg(&mut phone).await,
        next_question_msg(&mut phone).await,
    ];
    got.sort_by_key(|m| matches!(m, ServerMsg::AnswerResult { .. }));
    assert_eq!(outcome_of(&got[0]), QuestionOutcome::Answered);
    assert_eq!(accepted(&got[1]), (true, None));

    let (_, polled) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(
        polled["commands"],
        json!([{"command_id": "answer-ask-1-abc", "type": "prompt",
                "text": "The user answered your question \"Ship it?\": Yes"}])
    );
    let (_, settled) = post(
        &hub.socket,
        "/mod/question",
        json!({"session_id": "sess-1", "question_id": "ask-1-abc", "question": "Ship it?"}),
        true,
    )
    .await;
    assert_eq!(settled["status"], "answered");
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_command_wakes_the_held_poll_and_every_client_follows_it() {
    let hub = start(Duration::from_secs(2)).await;
    let mut phone = connect(&hub).await;
    let mut tablet = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;

    let socket = hub.socket.clone();
    let poll = tokio::spawn(async move {
        let started = Instant::now();
        let reply = post(&socket, "/mod/poll", json!({"session_id": "sess-1"}), true).await;
        (reply, started.elapsed())
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let prompt = Action::Prompt {
        text: "go on".into(),
        images: Vec::new(),
    };
    send(&mut phone, &command_msg("sess-1", "c1", prompt.clone())).await;

    let ((code, reply), held) = poll.await.unwrap();
    assert_eq!(code, 200);
    assert_eq!(
        reply,
        json!({"known": true, "commands": [{"command_id": "c1", "type": "prompt", "text": "go on"}]})
    );
    assert!(
        held < Duration::from_millis(1500),
        "answered after {held:?}"
    );

    command_result(&hub, "c1", "queued", None).await;
    command_result(&hub, "c1", "done", None).await;
    for ws in [&mut phone, &mut tablet] {
        let mut seen = Vec::new();
        for _ in 0..4 {
            let c = next_command(ws).await;
            assert_eq!(
                (c.action.clone(), c.by.as_deref()),
                (prompt.clone(), Some("test"))
            );
            seen.push(c.status);
        }
        assert_eq!(
            seen,
            [
                CommandStatus::Pending,
                CommandStatus::Delivered,
                CommandStatus::Queued,
                CommandStatus::Done
            ]
        );
    }

    // The next poll has nothing more.
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(reply["commands"], json!([]));
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_largest_prompt_the_tui_sends_is_taken_on_the_same_connection() {
    let hub = start(Duration::from_millis(300)).await;
    let mut phone = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;

    // Four images of 5 MiB each, as base64 of zero bytes, and the longest text a prompt may have,
    // in a character JSON writes as six.
    let data = "A".repeat((5 << 20) / 3 * 4 + 3) + "=";
    let image = PromptImage {
        media_type: "image/png".into(),
        data: Some(data),
        path: None,
    };
    let prompt = Action::Prompt {
        text: "\u{1}".repeat(COMMAND_TEXT_MAX),
        images: vec![image; 4],
    };
    send(&mut phone, &command_msg("sess-1", "big", prompt)).await;

    let c = next_command(&mut phone).await;
    assert_eq!(status_of(&c), ("big", CommandStatus::Pending, None));
    let Action::Prompt { images, .. } = c.action else {
        panic!("expected a prompt");
    };
    assert_eq!(images.len(), 4);
    hub.handle.stop().await;
}

#[tokio::test]
async fn refusals_and_repeats_answer_the_sender_alone() {
    let hub = start(Duration::from_millis(300)).await;
    let mut phone = connect(&hub).await;
    let mut tablet = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;
    post(&hub.socket, "/mod/hello", hello("old-mod"), true).await;

    send(&mut phone, &command_msg("nope", "c1", Action::Abort)).await;
    let c = next_command(&mut phone).await;
    assert_eq!(
        status_of(&c),
        ("c1", CommandStatus::Refused, Some("unknown_session"))
    );
    let empty = Action::Prompt {
        text: " ".into(),
        images: Vec::new(),
    };
    send(&mut phone, &command_msg("sess-1", "c2", empty)).await;
    let c = next_command(&mut phone).await;
    assert_eq!(
        status_of(&c),
        ("c2", CommandStatus::Refused, Some("bad_command"))
    );

    // A session whose mod doesn't run commands: kept as refused, and every client is told.
    send(&mut phone, &command_msg("old-mod", "c3", Action::Abort)).await;
    for ws in [&mut phone, &mut tablet] {
        let c = next_command(ws).await;
        assert_eq!(
            status_of(&c),
            ("c3", CommandStatus::Refused, Some("unsupported"))
        );
    }

    send(&mut phone, &command_msg("sess-1", "c4", Action::Abort)).await;
    let first = next_command(&mut phone).await;
    assert_eq!(status_of(&first), ("c4", CommandStatus::Pending, None));
    assert_eq!(next_command(&mut tablet).await, first);
    send(&mut phone, &command_msg("sess-1", "c4", Action::Abort)).await;
    assert_eq!(next_command(&mut phone).await, first);
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(reply["commands"].as_array().unwrap().len(), 1);
    command_result(&hub, "c4", "refused", Some("not_busy")).await;
    // The tablet heard nothing of the repeat: its next updates are the delivery and the result.
    let c = next_command(&mut tablet).await;
    assert_eq!(status_of(&c), ("c4", CommandStatus::Delivered, None));
    let c = next_command(&mut tablet).await;
    assert_eq!(
        status_of(&c),
        ("c4", CommandStatus::Refused, Some("not_busy"))
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_set_model_reaches_the_mod_and_is_refused_where_it_cannot_switch() {
    let hub = start(Duration::from_millis(300)).await;
    let (_, connection) = pair_device(&hub, "laptop").await;
    assert!(connection.hub.features.iter().any(|f| f == "set_model"));
    let mut phone = connect(&hub).await;
    let mut switcher = hello_runs_commands("sess-1");
    switcher["set_model"] = json!(true);
    switcher["tmux_pane"] = json!("%1");
    switcher["effort"] = json!("low");
    // No tmux server there: the hub's look at the pane finds nothing to drive.
    switcher["tmux"] = json!("/nonexistent/tmux.sock,1,0");
    post(&hub.socket, "/mod/hello", switcher, true).await;
    let mut no_pane = hello_runs_commands("no-pane");
    no_pane["set_model"] = json!(true);
    post(&hub.socket, "/mod/hello", no_pane, true).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("old-mod"),
        true,
    )
    .await;

    let info = next_where(&mut phone, |m| match m {
        ServerMsg::Event {
            event: Event::SessionUpdated(info),
            ..
        } => Some(info),
        _ => None,
    })
    .await;
    let info = serde_json::to_value(info).unwrap();
    assert_eq!(info["effort"], "low");
    assert_eq!(info["controls"]["models"][0], "claude-opus-5-6");
    assert_eq!(
        info["controls"]["efforts"],
        json!(["low", "medium", "high", "xhigh", "max"])
    );

    let switch = |model: Option<&str>, effort: Option<&str>| Action::SetModel {
        model: model.map(str::to_string),
        effort: effort.map(str::to_string),
    };
    for (session, id, action, reason) in [
        ("sess-1", "c1", switch(None, None), "bad_command"),
        ("no-pane", "c2", switch(None, Some("max")), "no_terminal"),
        ("old-mod", "c3", switch(None, Some("max")), "unsupported"),
    ] {
        send(&mut phone, &command_msg(session, id, action)).await;
        let c = next_command(&mut phone).await;
        assert_eq!(status_of(&c), (id, CommandStatus::Refused, Some(reason)));
    }

    let asked = switch(Some("claude-sonnet-5-6"), None);
    send(&mut phone, &command_msg("sess-1", "c4", asked)).await;
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(
        reply["commands"],
        json!([{"command_id": "c4", "type": "set_model", "model": "claude-sonnet-5-6"}])
    );
    let (code, _) = post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "sess-1", "events": [
            {"type": "model", "model": "claude-sonnet-5-6", "at_ms": 1}
        ]}),
        true,
    )
    .await;
    assert_eq!(code, 200);
    let model = loop {
        if let ServerMsg::Event {
            event: Event::SessionUpdated(info),
            ..
        } = next_msg(&mut phone).await
            && info.session_id == "sess-1"
            && info.model.as_deref() == Some("claude-sonnet-5-6")
        {
            break info;
        }
    };
    assert_eq!(model.effort, None, "the old model's effort");
    command_result(&hub, "c4", "done", None).await;
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_client_logging_in_gets_the_recent_commands_after_its_catch_up() {
    let hub = start(Duration::from_millis(300)).await;
    let mut device = Device::new(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;
    let (mut ws, _) = device.login(&hub, None).await;
    let ServerMsg::Snapshot { hub: info, .. } = next_msg(&mut ws).await else {
        panic!("expected a snapshot");
    };
    let note = Action::Note {
        agent_id: "a1".into(),
        text: "stop after this file".into(),
    };
    send(&mut ws, &command_msg("sess-1", "n1", note)).await;
    next_command(&mut ws).await;
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(reply["commands"][0]["agent_id"], "a1");
    command_result(&hub, "n1", "done", None).await;
    let mut last_seq = 0;
    loop {
        match next_msg(&mut ws).await {
            ServerMsg::Event { seq, .. } => last_seq = seq,
            ServerMsg::Command(c) if c.status == CommandStatus::Done => break,
            _ => {}
        }
    }
    drop(ws);

    let resume = Resume {
        run_id: info.run_id,
        seq: last_seq,
    };
    let (mut ws, welcome) = device.login(&hub, Some(resume)).await;
    assert!(matches!(welcome, ServerMsg::Welcome { .. }));
    assert!(matches!(next_msg(&mut ws).await, ServerMsg::Resumed { .. }));
    let c = next_command(&mut ws).await;
    assert_eq!(status_of(&c), ("n1", CommandStatus::Done, None));
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_end_of_the_session_settles_its_commands() {
    let hub = start(Duration::from_millis(300)).await;
    let mut ws = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;
    send(&mut ws, &command_msg("sess-1", "c1", Action::Abort)).await;
    next_command(&mut ws).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "sess-1", "events": [{"type": "end", "reason": "exit"}]}),
        true,
    )
    .await;
    let c = next_command(&mut ws).await;
    assert_eq!(
        status_of(&c),
        ("c1", CommandStatus::Refused, Some("session_ended"))
    );
    hub.handle.stop().await;
}

const FIXTURE_SESSION: &str = "b974c87d-cfc5-4df4-988b-4dca0231eef1";
const FIXTURE_AGENT: &str = "aaa1a3a1a0bd75893";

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

/// The recorded session's files under `<dir>/<folder>`; returns the main transcript's path.
fn place_fixture(dir: &Path, folder: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history");
    let to = dir.join(folder);
    copy_dir(&fixtures, &to);
    to.join(format!("{FIXTURE_SESSION}.jsonl"))
}

async fn history(
    ws: &mut Ws,
    session: &str,
    agent: Option<&str>,
    before: Option<&str>,
    limit: Option<u32>,
) -> HistoryPage {
    let ask = ClientMsg::History {
        session_id: session.into(),
        agent_id: agent.map(String::from),
        before: before.map(String::from),
        limit,
    };
    send(ws, &ask).await;
    loop {
        if let ServerMsg::History(page) = next_msg(ws).await {
            return page;
        }
    }
}

#[tokio::test]
async fn history_pages_come_from_the_transcript_files() {
    let hub = start(Duration::from_secs(1)).await;
    let projects = hub.socket.parent().unwrap().join("projects");
    place_fixture(&projects, "-tmp-hub-s6-scratch");
    let mut ws = connect(&hub).await;
    next_msg(&mut ws).await;

    // A session the hub never saw: its file is found under the projects folder.
    let page = history(&mut ws, FIXTURE_SESSION, None, None, None).await;
    assert_eq!((page.rows.len(), page.start, page.reason), (19, true, None));
    assert!(
        page.rows
            .iter()
            .all(|r| r.door == "history" && r.agent_id.is_none())
    );
    let page = history(&mut ws, FIXTURE_SESSION, Some(FIXTURE_AGENT), None, Some(2)).await;
    assert_eq!((page.rows.len(), page.start), (2, false));
    assert_eq!(page.agent_id.as_deref(), Some(FIXTURE_AGENT));
    assert!(
        page.rows
            .iter()
            .all(|r| r.agent_id.as_deref() == Some(FIXTURE_AGENT))
    );
    let older = history(
        &mut ws,
        FIXTURE_SESSION,
        Some(FIXTURE_AGENT),
        Some(&page.rows[0].uuid),
        Some(10),
    )
    .await;
    assert_eq!((older.rows.len(), older.start), (3, true));

    // A session whose hello named its transcript, outside the projects folder.
    let elsewhere = place_fixture(&hub.socket.parent().unwrap().join("elsewhere"), "p");
    let mut hello = hello("sess-h");
    hello["transcript_path"] = json!(elsewhere);
    post(&hub.socket, "/mod/hello", hello, true).await;
    let newest = history(&mut ws, "sess-h", None, None, Some(5)).await;
    assert_eq!((newest.rows.len(), newest.start), (5, false));
    let next = history(
        &mut ws,
        "sess-h",
        None,
        Some(&newest.rows[0].uuid),
        Some(500),
    )
    .await;
    assert_eq!((next.rows.len(), next.start), (14, true));
    assert_eq!(next.before.as_deref(), Some(newest.rows[0].uuid.as_str()));

    let reason = |page: HistoryPage| page.reason.unwrap_or_default();
    assert_eq!(
        reason(history(&mut ws, "sess-none", None, None, None).await),
        "unknown_session"
    );
    assert_eq!(
        reason(history(&mut ws, "sess-h", Some("a0"), None, None).await),
        "unknown_agent"
    );
    assert_eq!(
        reason(history(&mut ws, "sess-h", None, Some("u-none"), None).await),
        "unknown_row"
    );
    assert_eq!(
        reason(history(&mut ws, "../sess-h", None, None, None).await),
        "bad_request"
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn summaries_missing_from_a_backfill_come_from_the_transcript() {
    let hub = start(Duration::from_secs(1)).await;
    let transcript = hub.socket.parent().unwrap().join("sess-b.jsonl");
    let line = json!({"type": "assistant", "uuid": "b1", "message": {"role": "assistant", "content": [
        {"type": "thinking", "thinking": "It builds.", "signature": "CAQSDwoNCBRCCW5hcnJhdGlvbg=="}]}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    let mut hello = hello("sess-b");
    hello["transcript_path"] = json!(transcript);
    post(&hub.socket, "/mod/hello", hello, true).await;
    let mut ws = connect(&hub).await;
    next_msg(&mut ws).await;
    let bare = |uuid: &str| {
        json!({"type": "row", "uuid": uuid, "at_ms": 1, "role": "assistant",
               "door": "backfill", "blocks": []})
    };
    let batch = json!({"session_id": "sess-b", "events": [bare("b1"), bare("b2")]});
    post(&hub.socket, "/mod/events", batch, true).await;
    let mut rows = Vec::new();
    while rows.len() < 2 {
        if let ServerMsg::Event {
            event: Event::Row { row, .. },
            ..
        } = next_msg(&mut ws).await
        {
            rows.push(row);
        }
    }
    let summary = claude_hub::protocol::Block::Thinking {
        summary: Some("It builds.".into()),
    };
    assert_eq!(rows[0].blocks, [summary]);
    assert!(rows[1].blocks.is_empty());
    hub.handle.stop().await;
}

fn midturn_transcript() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history/midturn.jsonl")
}

/// The rows a mod reads back from `transcript`: its user and assistant lines, without the folded
/// prompts.
fn read_back(transcript: &Path, at_ms: u64) -> Vec<Value> {
    std::fs::read_to_string(transcript)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["type"] == "user" || line["type"] == "assistant")
        .map(|line| {
            json!({"type": "row", "uuid": line["uuid"], "at_ms": at_ms, "role": line["type"],
                   "door": "backfill", "blocks": [{"type": "text", "text": "read back"}]})
        })
        .collect()
}

/// The uuids of the session's rows as a new client gets them.
async fn snapshot_uuids(hub: &Hub, device: &str, session: &str) -> Vec<String> {
    let mut ws = pair_device(hub, device).await.1.ws;
    let ServerMsg::Snapshot { sessions, .. } = next_msg(&mut ws).await else {
        panic!("not a snapshot");
    };
    let found = sessions.iter().find(|s| s.info.session_id == session);
    found.unwrap().rows.iter().map(|r| r.uuid.clone()).collect()
}

#[tokio::test]
async fn folded_prompts_missing_from_a_backfill_come_from_the_transcript() {
    let hub = start(Duration::from_secs(1)).await;
    let transcript = midturn_transcript();
    for session in ["sess-m", "sess-l"] {
        let mut hello = hello(session);
        hello["transcript_path"] = json!(transcript);
        post(&hub.socket, "/mod/hello", hello, true).await;
    }
    let mut ws = connect(&hub).await;
    next_msg(&mut ws).await;
    let all = history(&mut ws, "sess-m", None, None, Some(500)).await.rows;
    let all: Vec<String> = all.into_iter().map(|r| r.uuid).collect();

    let sent = read_back(&transcript, claude_hub::server::now_ms());
    assert_eq!(sent.len() + 5, all.len());
    let batch = json!({"session_id": "sess-m", "events": sent});
    post(&hub.socket, "/mod/events", batch.clone(), true).await;
    let mut rows = Vec::new();
    while rows.len() < all.len() {
        if let ServerMsg::Event {
            event: Event::Row { row, .. },
            ..
        } = next_msg(&mut ws).await
        {
            rows.push(row.uuid);
        }
    }
    assert_eq!(rows, all);
    assert_eq!(snapshot_uuids(&hub, "second", "sess-m").await, all);

    post(&hub.socket, "/mod/events", batch, true).await;
    assert_eq!(snapshot_uuids(&hub, "third", "sess-m").await, all);

    // A mod that read back only the later rows: a page before them holds none of them.
    let late = json!({"session_id": "sess-l", "events": sent[5..]});
    post(&hub.socket, "/mod/events", late, true).await;
    let held = snapshot_uuids(&hub, "fourth", "sess-l").await;
    let older = history(&mut ws, "sess-l", None, Some(&held[0]), Some(500)).await;
    let mut joined: Vec<String> = older.rows.into_iter().map(|r| r.uuid).collect();
    joined.extend(held);
    assert_eq!(joined, all);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_backfill_without_a_transcript_stays_as_sent() {
    let hub = start(Duration::from_secs(1)).await;
    let mut hello = hello("sess-n");
    hello["transcript_path"] = json!("/nowhere/sess-n.jsonl");
    post(&hub.socket, "/mod/hello", hello, true).await;
    let sent = read_back(&midturn_transcript(), 1);
    let batch = json!({"session_id": "sess-n", "events": sent});
    post(&hub.socket, "/mod/events", batch, true).await;
    let uuids: Vec<&str> = sent.iter().map(|r| r["uuid"].as_str().unwrap()).collect();
    assert_eq!(snapshot_uuids(&hub, "first", "sess-n").await, uuids);
    hub.handle.stop().await;
}

#[tokio::test]
async fn tool_images_are_fetched_from_the_transcript() {
    use claude_hub::protocol::{ImageData, ToolImageRef};
    let hub = start(Duration::from_secs(1)).await;
    let projects = hub.socket.parent().unwrap().join("projects");
    let folder = projects.join("-tmp-tool-images");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("delivered.png");
    std::fs::write(&file, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let lines = [
        json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "toolu_send", "name": "SendUserFile",
             "input": {"files": [file]}},
            {"type": "tool_use", "id": "toolu_read", "name": "Read", "input": {}}]}}),
        json!({"type": "user", "message": {"content": [{
            "type": "tool_result", "tool_use_id": "toolu_read",
            "content": [{"type": "image", "source": {"type": "base64",
                         "media_type": "image/png", "data": "aGk="}}]}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(folder.join("sess-img.jsonl"), text).unwrap();
    let mut ws = connect(&hub).await;
    let ServerMsg::Snapshot { hub: info, .. } = next_msg(&mut ws).await else {
        panic!("not a snapshot");
    };
    assert!(info.features.contains(&"tool_image".to_string()));

    async fn fetch(ws: &mut Ws, id: &str, index: u32) -> ImageData {
        let tool = ToolImageRef {
            session_id: "sess-img".into(),
            agent_id: None,
            tool_use_id: id.into(),
            index,
        };
        send(ws, &ClientMsg::ToolImage(tool.clone())).await;
        loop {
            if let ServerMsg::Image(image) = next_msg(ws).await {
                assert_eq!(image.tool.as_ref(), Some(&tool));
                assert_eq!(image.path, "");
                return image;
            }
        }
    }
    let read = fetch(&mut ws, "toolu_read", 0).await;
    assert_eq!(read.media_type.as_deref(), Some("image/png"));
    assert_eq!(read.data.as_deref(), Some("aGk="));
    let sent = fetch(&mut ws, "toolu_send", 0).await;
    assert_eq!(sent.media_type.as_deref(), Some("image/png"));
    assert_eq!(sent.data.as_deref().map(str::len), Some(16));
    let missing = fetch(&mut ws, "toolu_none", 0).await;
    assert_eq!(
        (missing.data, missing.reason.as_deref()),
        (None, Some("not_found"))
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn history_before_the_login_is_refused() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    send(
        &mut ws,
        &ClientMsg::History {
            session_id: "s".into(),
            agent_id: None,
            before: None,
            limit: None,
        },
    )
    .await;
    assert_eq!(refused(&next_msg(&mut ws).await), "bad_message");
    hub.handle.stop().await;
}

/// A stand-in for tmux: logs each call's arguments, a line each, and answers as tmux would. The
/// session exists once `new-session` ran. With a file `untrusted` the pane shows claude's trust
/// dialog once it has been looked at, its cursor on "No" until a `Down` (ignored while a file `stuck` is there); Enter on
/// "Yes" closes the dialog and writes `trusted`, Enter on "No" writes `exited`. With a file
/// `exit-dialog` holding the cursor's place (0 to 2) the pane shows claude's exit dialog; `Up` moves
/// the cursor, Enter on "Exit and stop tasks" closes it and writes `exit-chosen`, elsewhere `stayed`.
/// A leading `-S <socket>` is logged and skipped.
const FAKE_TMUX: &str = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$*" >> "$dir/tmux.log"
if test "$1" = -S; then shift 2; fi
if test -e "$dir/exit-dialog"; then
  at=$(cat "$dir/exit-dialog")
  case "$1 $4" in
    "send-keys Up") test "$at" -gt 0 && echo $((at - 1)) > "$dir/exit-dialog"; exit 0 ;;
    "send-keys Enter") if test "$at" = 0; then rm "$dir/exit-dialog"; touch "$dir/exit-chosen"
                       else touch "$dir/stayed"; fi; exit 0 ;;
    "capture-pane "*)
      m0='  '; m1='  '; m2='  '
      case "$at" in 0) m0='❯ ' ;; 1) m1='❯ ' ;; 2) m2='❯ ' ;; esac
      printf '● started\n  Background work is running\n  shell · Sleep\n  %s1. Exit and stop tasks\n  %s2. Move to background and exit\n  %s3. Stay\n  Enter to confirm · Esc to cancel\n' "$m0" "$m1" "$m2"
      exit 0 ;;
  esac
fi
case "$1" in
  has-session) test -e "$dir/has-session" ;;
  new-session) touch "$dir/has-session"; echo '%7' ;;
  new-window) echo '%8' ;;
  send-keys)
    if test -e "$dir/untrusted" && test -e "$dir/shown"; then
      case "$4" in
        Down) test -e "$dir/stuck" || touch "$dir/on-yes" ;;
        Enter) if test -e "$dir/on-yes"; then rm -f "$dir/untrusted" "$dir/on-yes"; touch "$dir/trusted"
               else touch "$dir/exited"; fi ;;
      esac
    fi ;;
  capture-pane)
    if test -e "$dir/untrusted"; then
      touch "$dir/shown"
      if test -e "$dir/on-yes"; then no='  '; yes='❯ '; else no='❯ '; yes='  '; fi
      printf ' Quick safety check: Is this a project you created or one you trust?\n %sNo, exit\n %sYes, I trust this folder\n Enter to confirm\n' "$no" "$yes"
    else printf 'fish: Unknown command: claude\n\n$ \n'; fi ;;
  *) echo "unknown command $1" >&2; exit 1 ;;
esac
"#;

struct StartHub {
    hub: Hub,
    root: PathBuf,
    tools: PathBuf,
}

async fn start_hub() -> StartHub {
    start_hub_with(false, Duration::from_millis(500)).await
}

async fn start_hub_with(auto_trust: bool, hello_timeout: Duration) -> StartHub {
    start_hub_from(auto_trust, hello_timeout, |_, _| {}).await.0
}

/// [`start_hub_with`] with `edit` changing the start config, given the test's folder; also returns
/// that config, for a restart.
async fn start_hub_from(
    auto_trust: bool,
    hello_timeout: Duration,
    edit: impl FnOnce(&mut StartConfig, &Path),
) -> (StartHub, StartConfig) {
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
    std::fs::create_dir_all(dir.path().join("outside")).unwrap();
    let tools = dir.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let tmux = tools.join("tmux");
    std::fs::write(&tmux, FAKE_TMUX).unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();

    let socket = dir.path().join("mod.sock");
    let state_dir = dir.path().join("state");
    let mut start = StartConfig {
        roots: vec![root.clone()],
        models: vec!["opus".into(), "haiku".into()],
        tmux: tmux.display().to_string(),
        tmux_session: "hub-test".into(),
        claude_args: vec!["--settings".into(), r#"{"x":false}"#.into()],
        hello_timeout,
        auto_trust,
        ..StartConfig::default()
    };
    edit(&mut start, dir.path());
    let handle = serve_start(dir.path(), &socket, &state_dir, start.clone()).await;
    let hub = StartHub {
        hub: Hub {
            handle,
            socket,
            state_dir,
            _dir: dir,
        },
        root: root.canonicalize().unwrap(),
        tools,
    };
    (hub, start)
}

async fn serve_start(dir: &Path, socket: &Path, state_dir: &Path, start: StartConfig) -> Handle {
    let options = Options {
        projects_dir: Some(dir.join("projects")),
        start,
        usage: Default::default(),
        locks: Default::default(),
        images_dir: None,
        backends: Vec::new(),
    };
    serve_with(config(socket, state_dir, Duration::from_secs(1)), options)
        .await
        .unwrap()
}

/// An orchestrator in `orchestrator` under the test's folder, its agent among the user's, and a
/// `default_model` that it must not get.
fn orchestrator_config(start: &mut StartConfig, dir: &Path) {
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
    start.default_model = Some("opus".into());
}

async fn orchestrator_hub(hello_timeout: Duration) -> (StartHub, StartConfig) {
    start_hub_from(false, hello_timeout, orchestrator_config).await
}

fn orchestrator_msg(id: &str) -> ClientMsg {
    ClientMsg::StartOrchestrator {
        start_id: id.into(),
    }
}

/// The hello of the orchestrator's session in the hub's test folder.
fn orchestrator_hello(start: &StartConfig, session_id: &str) -> Value {
    let dir = start.orchestrator_dir.as_ref().unwrap();
    let mut said = hello(session_id);
    said["cwd"] = json!(dir.canonicalize().unwrap().display().to_string());
    said["agent_type"] = json!("orchestrator");
    said["tmux_pane"] = json!("%7");
    said
}

async fn next_status(ws: &mut Ws, id: &str, status: StartStatus) -> StartInfo {
    next_where(ws, |m| match m {
        ServerMsg::Start(s) if s.start_id == id && s.status == status => Some(s),
        _ => None,
    })
    .await
}

/// The pane's lines that typed a command.
fn typed(tools: &Path) -> Vec<String> {
    std::fs::read_to_string(tools.join("tmux.log"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("send-keys -t %7 -l ") || l.starts_with("send-keys -t %8 -l "))
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn the_orchestrator_starts_in_its_directory_once() {
    use std::os::unix::fs::PermissionsExt;

    let (StartHub { hub, tools, .. }, start) = orchestrator_hub(Duration::from_secs(10)).await;
    let mut ws = connect(&hub).await;
    let dir = start.orchestrator_dir.clone().unwrap();
    assert!(!dir.exists());

    send(&mut ws, &orchestrator_msg("o1")).await;
    let first = next_start(&mut ws, "o1").await;
    assert_eq!(first.status, StartStatus::Starting);
    assert_eq!(
        (first.root, first.path.as_str(), first.agent.as_deref()),
        (dir.display().to_string(), "", Some("orchestrator"))
    );
    assert_eq!(first.model, None);
    let launched = next_status(&mut ws, "o1", StartStatus::Launched).await;
    let session_id = launched.session_id.unwrap();
    assert_eq!(
        std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let folder = dir.canonicalize().unwrap().display().to_string();
    let log = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    assert!(log.contains(&format!("-s hub-test -c {folder} -n orchestrator\n")));
    assert_eq!(
        typed(&tools),
        [format!(
            "send-keys -t %7 -l claude --session-id {session_id} --agent orchestrator --settings '{{\"x\":false}}' && exit"
        )]
    );

    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(&start, &session_id),
        true,
    )
    .await;
    // The session's event and the start's change travel apart, in either order.
    let (mut role, mut ready) = (None, false);
    while role.is_none() || !ready {
        match next_msg(&mut ws).await {
            ServerMsg::Event {
                event: Event::SessionUpdated(info),
                ..
            } => role = info.role,
            ServerMsg::Start(s) => ready = s.status == StartStatus::Ready,
            _ => {}
        }
    }
    assert_eq!(role, Some(SessionRole::Orchestrator));

    send(&mut ws, &orchestrator_msg("o2")).await;
    let refused = failed_start(&mut ws, "o2").await;
    assert_eq!(refused.reason.as_deref(), Some("running"));
    assert_eq!(refused.session_id.as_deref(), Some(session_id.as_str()));
    // The running session's next hello must not turn the refused start ready.
    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(&start, &session_id),
        true,
    )
    .await;
    send(&mut ws, &orchestrator_msg("o2")).await;
    assert_eq!(next_start(&mut ws, "o2").await.status, StartStatus::Failed);
    assert_eq!(typed(&tools).len(), 1);

    let end = json!({"session_id": session_id, "events": [{"type": "end", "at_ms": 1}]});
    post(&hub.socket, "/mod/events", end, true).await;
    send(&mut ws, &orchestrator_msg("o3")).await;
    let again = next_status(&mut ws, "o3", StartStatus::Launched).await;
    assert_ne!(again.session_id.as_deref(), Some(session_id.as_str()));
    assert_eq!(typed(&tools).len(), 2);
    hub.handle.stop().await;
}

#[tokio::test]
async fn two_clients_asking_for_the_orchestrator_at_once_get_one_session() {
    let (StartHub { hub, tools, .. }, start) = orchestrator_hub(Duration::from_secs(10)).await;
    let mut first = connect(&hub).await;
    let mut second = connect(&hub).await;
    send(&mut first, &orchestrator_msg("o1")).await;
    send(&mut second, &orchestrator_msg("o2")).await;
    // Whichever the hub took first launches; the other waits for it.
    let launched = next_where(&mut first, |m| match m {
        ServerMsg::Start(s) if s.status == StartStatus::Launched => Some(s),
        _ => None,
    })
    .await;
    let waiting = if launched.start_id == "o1" {
        "o2"
    } else {
        "o1"
    };
    let session_id = launched.session_id.unwrap();
    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(&start, &session_id),
        true,
    )
    .await;
    let refused = failed_start(&mut second, waiting).await;
    assert_eq!(refused.reason.as_deref(), Some("running"));
    assert_eq!(refused.session_id, Some(session_id));
    assert_eq!(typed(&tools).len(), 1);
    let log = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    assert_eq!(log.lines().filter(|l| l.starts_with("new-")).count(), 1);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_waiting_orchestrator_start_launches_when_the_first_failed() {
    let (StartHub { hub, tools, .. }, _) = orchestrator_hub(Duration::from_millis(200)).await;
    let mut ws = connect(&hub).await;
    send(&mut ws, &orchestrator_msg("o1")).await;
    next_status(&mut ws, "o1", StartStatus::Launched).await;
    send(&mut ws, &orchestrator_msg("o2")).await;
    assert_eq!(
        next_start(&mut ws, "o2").await.status,
        StartStatus::Starting
    );
    let failed = failed_start(&mut ws, "o1").await;
    assert_eq!(failed.reason.as_deref(), Some("no_hello"));
    next_status(&mut ws, "o2", StartStatus::Launched).await;
    assert_eq!(typed(&tools).len(), 2);
    hub.handle.stop().await;
}

/// Kills and reaps the child, also when an assert fails.
struct Reaped(std::process::Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn a_restarted_hub_knows_the_orchestrator_by_its_hello_or_its_process() {
    let (StartHub { hub, tools, .. }, start) = orchestrator_hub(Duration::from_secs(10)).await;
    let dir = start.orchestrator_dir.clone().unwrap();
    std::fs::create_dir(&dir).unwrap();
    // Started by hand: the hub made no start for it.
    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(&start, "orch-1"),
        true,
    )
    .await;
    let Hub {
        handle,
        socket,
        state_dir,
        _dir,
    } = hub;
    handle.stop().await;
    let handle = serve_start(_dir.path(), &socket, &state_dir, start.clone()).await;
    let hub = Hub {
        handle,
        socket,
        state_dir,
        _dir,
    };

    // Before any hello, only the process shows it.
    let child = std::process::Command::new("sh")
        .args(["-c", "read x", "sh", "--agent", "orchestrator"])
        .current_dir(&dir)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let child = Reaped(child);
    let pid = child.0.id();
    let file = json!({
        "sessionId": "orch-1",
        "procStart": claude_hub::server::locks::start_ticks(pid).unwrap(),
    });
    let sessions = start.sessions_dir.clone().unwrap();
    std::fs::write(sessions.join(format!("{pid}.json")), file.to_string()).unwrap();
    let mut ws = connect(&hub).await;
    send(&mut ws, &orchestrator_msg("o1")).await;
    let refused = failed_start(&mut ws, "o1").await;
    assert_eq!(refused.reason.as_deref(), Some("running"));
    assert_eq!(refused.session_id.as_deref(), Some("orch-1"));
    assert!(typed(&tools).is_empty());

    post(
        &hub.socket,
        "/mod/hello",
        orchestrator_hello(&start, "orch-1"),
        true,
    )
    .await;
    let info = next_where(&mut ws, |m| match m {
        ServerMsg::Event {
            event: Event::SessionUpdated(info),
            ..
        } => Some(info),
        _ => None,
    })
    .await;
    assert_eq!(info.role, Some(SessionRole::Orchestrator));
    let end = json!({"session_id": "orch-1", "events": [{"type": "end", "at_ms": 1}]});
    post(&hub.socket, "/mod/events", end, true).await;
    // Ended on the board, so its process, still there, no longer counts.
    send(&mut ws, &orchestrator_msg("o2")).await;
    next_status(&mut ws, "o2", StartStatus::Launched).await;
    drop(child);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_hub_without_roots_has_no_orchestrator() {
    let (StartHub { hub, tools, .. }, _) =
        start_hub_from(false, Duration::from_millis(200), |start, dir| {
            orchestrator_config(start, dir);
            start.roots.clear();
        })
        .await;
    let (_, mut connection) = pair_device(&hub, "test").await;
    assert!(!connection.hub.features.iter().any(|f| f == "orchestrator"));
    send(&mut connection.ws, &orchestrator_msg("o1")).await;
    let failed = failed_start(&mut connection.ws, "o1").await;
    assert_eq!(failed.reason.as_deref(), Some("off"));
    assert!(typed(&tools).is_empty());
    hub.handle.stop().await;

    let (StartHub { hub, .. }, _) = orchestrator_hub(Duration::from_millis(200)).await;
    let (_, connection) = pair_device(&hub, "test").await;
    assert!(connection.hub.features.iter().any(|f| f == "orchestrator"));
    hub.handle.stop().await;
}

/// The next message that `pick` takes, skipping others.
async fn next_where<T>(ws: &mut Ws, mut pick: impl FnMut(ServerMsg) -> Option<T>) -> T {
    loop {
        if let Some(found) = pick(next_msg(ws).await) {
            return found;
        }
    }
}

async fn next_start(ws: &mut Ws, id: &str) -> StartInfo {
    next_where(ws, |m| match m {
        ServerMsg::Start(s) if s.start_id == id => Some(s),
        _ => None,
    })
    .await
}

async fn failed_start(ws: &mut Ws, id: &str) -> StartInfo {
    next_where(ws, |m| match m {
        ServerMsg::Start(s) if s.start_id == id && s.status == StartStatus::Failed => Some(s),
        _ => None,
    })
    .await
}

fn start_msg(id: &str, root: &str, path: &str, model: Option<&str>) -> ClientMsg {
    ClientMsg::Start {
        backend: None,
        start_id: id.into(),
        root: root.into(),
        path: path.into(),
        model: model.map(Into::into),
        agent: None,
        resume: None,
    }
}

async fn list(ws: &mut Ws, root: &str, path: &str) -> FolderListing {
    let msg = ClientMsg::Folder {
        root: root.into(),
        path: path.into(),
    };
    send(ws, &msg).await;
    next_where(ws, |m| match m {
        ServerMsg::Folder(f) => Some(f),
        _ => None,
    })
    .await
}

async fn mkdir(ws: &mut Ws, root: &str, path: &str, name: &str) -> Option<String> {
    let msg = ClientMsg::CreateFolder {
        root: root.into(),
        path: path.into(),
        name: name.into(),
    };
    send(ws, &msg).await;
    next_where(ws, |m| match m {
        ServerMsg::FolderCreated(c) => Some(c.reason),
        _ => None,
    })
    .await
}

#[tokio::test]
async fn folders_under_a_root_are_listed_and_created_and_nothing_outside() {
    let StartHub { hub, root, .. } = start_hub().await;
    let mut ws = connect(&hub).await;
    send(&mut ws, &ClientMsg::Roots).await;
    let options = next_where(&mut ws, |m| match m {
        ServerMsg::Roots(o) => Some(o),
        _ => None,
    })
    .await;
    assert_eq!(options.models, ["opus", "haiku"]);
    let given = options.roots[0].clone();

    let top = list(&mut ws, &given, "").await;
    assert_eq!(top.reason, None);
    assert_eq!(top.folders.len(), 1);
    assert_eq!(top.folders[0].name, "proj");
    assert_eq!(top.folders[0].branch.as_deref(), Some("dev"));
    let proj = list(&mut ws, &given, "proj").await;
    assert!(proj.git);
    assert_eq!(proj.agents[0].name, "helper");
    let reason = |l: FolderListing| l.reason.unwrap_or_default();
    assert_eq!(
        reason(list(&mut ws, &given, "../outside").await),
        "bad_path"
    );
    assert_eq!(reason(list(&mut ws, &given, "nope").await), "not_found");
    assert_eq!(reason(list(&mut ws, "/", "").await), "unknown_root");

    assert_eq!(mkdir(&mut ws, &given, "proj", "new").await, None);
    assert!(root.join("proj/new").is_dir());
    assert_eq!(
        mkdir(&mut ws, &given, "proj", "new").await.as_deref(),
        Some("exists")
    );
    assert_eq!(
        mkdir(&mut ws, &given, "", "../x").await.as_deref(),
        Some("bad_name")
    );
    assert_eq!(
        mkdir(&mut ws, &given, "..", "x").await.as_deref(),
        Some("bad_path")
    );
    assert_eq!(
        mkdir(&mut ws, "/tmp", "", "x").await.as_deref(),
        Some("unknown_root")
    );
    assert!(!root.parent().unwrap().join("x").exists());
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_start_types_claude_into_a_new_pane_and_turns_ready_on_its_hello() {
    let StartHub { hub, root, tools } = start_hub().await;
    let mut ws = connect(&hub).await;
    let given = root.display().to_string();
    let tmux_log = || std::fs::read_to_string(tools.join("tmux.log")).unwrap_or_default();

    send(&mut ws, &start_msg("s1", &given, "proj", Some("haiku"))).await;
    let first = next_start(&mut ws, "s1").await;
    assert_eq!(first.status, StartStatus::Starting);
    assert_eq!(first.by.as_deref(), Some("test"));
    let launched = next_where(&mut ws, |m| match m {
        ServerMsg::Start(s) if s.status == StartStatus::Launched => Some(s),
        _ => None,
    })
    .await;
    assert_eq!(launched.tmux_pane.as_deref(), Some("%7"));
    let session_id = launched.session_id.clone().unwrap();
    let dir = root.join("proj").display().to_string();
    assert_eq!(
        tmux_log().lines().collect::<Vec<_>>(),
        [
            "has-session -t =hub-test".to_string(),
            format!("new-session -d -P -F #{{pane_id}} -s hub-test -c {dir} -n proj"),
            format!(
                "send-keys -t %7 -l claude --session-id {session_id} --model haiku --settings '{{\"x\":false}}' && exit"
            ),
            "send-keys -t %7 Enter".to_string(),
        ]
    );

    let mut said_hello = hello(&session_id);
    said_hello["tmux_pane"] = json!("%7");
    post(&hub.socket, "/mod/hello", said_hello, true).await;
    // The session's event and the start's change travel apart, in either order.
    let (mut seen_session, mut ready) = (false, None);
    while !seen_session || ready.is_none() {
        match next_msg(&mut ws).await {
            ServerMsg::Event {
                event: Event::SessionUpdated(info),
                ..
            } => {
                assert_eq!(info.session_id, session_id);
                seen_session = true;
            }
            ServerMsg::Start(s) => ready = Some(s),
            _ => {}
        }
    }
    let ready = ready.unwrap();
    assert_eq!(ready.status, StartStatus::Ready);

    // The same id again starts nothing and comes back as it stands.
    send(&mut ws, &start_msg("s1", &given, "proj", Some("haiku"))).await;
    assert_eq!(next_start(&mut ws, "s1").await.status, StartStatus::Ready);

    send(&mut ws, &start_msg("s2", &given, "proj", Some("gpt"))).await;
    let reason = failed_start(&mut ws, "s2").await.reason;
    assert_eq!(reason.as_deref(), Some("unknown_model"));
    send(&mut ws, &start_msg("s3", &given, "..", None)).await;
    let reason = failed_start(&mut ws, "s3").await.reason;
    assert_eq!(reason.as_deref(), Some("bad_path"));
    send(&mut ws, &start_msg("s4", "/", "", None)).await;
    let reason = failed_start(&mut ws, "s4").await.reason;
    assert_eq!(reason.as_deref(), Some("unknown_root"));
    let agent = ClientMsg::Start {
        backend: None,
        start_id: "s5".into(),
        root: given.clone(),
        path: "proj".into(),
        model: None,
        agent: Some("nobody".into()),
        resume: None,
    };
    send(&mut ws, &agent).await;
    let reason = failed_start(&mut ws, "s5").await.reason;
    assert_eq!(reason.as_deref(), Some("unknown_agent"));
    assert_eq!(
        tmux_log().lines().count(),
        4,
        "a refused start runs no tmux"
    );

    // The tmux session exists now, so the next start gets a window of it; with no hello it fails
    // and says what the pane shows.
    send(&mut ws, &start_msg("s6", &given, "", None)).await;
    let failed = failed_start(&mut ws, "s6").await;
    assert_eq!(failed.reason.as_deref(), Some("no_hello"));
    assert_eq!(failed.tmux_pane.as_deref(), Some("%8"));
    assert_eq!(
        failed.output.as_deref(),
        Some("fish: Unknown command: claude\n$")
    );
    assert!(tmux_log().contains(&format!(
        "new-window -d -P -F #{{pane_id}} -t =hub-test: -c {} -n root",
        root.display()
    )));
    // A hello after the timeout still makes it ready.
    let late = failed.session_id.unwrap();
    post(&hub.socket, "/mod/hello", hello(&late), true).await;
    let ready = next_start(&mut ws, "s6").await;
    assert_eq!((ready.status, ready.reason), (StartStatus::Ready, None));

    // Claude asking whether to trust the folder is said at once, with the dialog.
    std::fs::write(tools.join("untrusted"), "").unwrap();
    send(&mut ws, &start_msg("s7", &given, "proj", None)).await;
    let untrusted = failed_start(&mut ws, "s7").await;
    assert_eq!(untrusted.reason.as_deref(), Some("untrusted"));
    assert!(
        untrusted
            .output
            .unwrap()
            .contains("Yes, I trust this folder")
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn with_no_roots_starting_is_off() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = connect(&hub).await;
    send(&mut ws, &ClientMsg::Roots).await;
    let options = next_where(&mut ws, |m| match m {
        ServerMsg::Roots(o) => Some(o),
        _ => None,
    })
    .await;
    assert!(options.roots.is_empty());
    send(&mut ws, &start_msg("s", "/tmp", "", None)).await;
    let reason = failed_start(&mut ws, "s").await.reason;
    assert_eq!(reason.as_deref(), Some("off"));
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_hub_answers_the_trust_dialog_of_its_own_start() {
    let StartHub { hub, root, tools } = start_hub_with(true, Duration::from_secs(10)).await;
    let mut ws = connect(&hub).await;
    let given = root.display().to_string();
    std::fs::write(tools.join("untrusted"), "").unwrap();
    send(&mut ws, &start_msg("t1", &given, "proj", None)).await;
    let trusted = next_where(&mut ws, |m| match m {
        ServerMsg::Start(s) if s.start_id == "t1" && s.trusted => Some(s),
        ServerMsg::Start(s) if s.status == StartStatus::Failed => panic!("{s:?}"),
        _ => None,
    })
    .await;
    assert_eq!(trusted.status, StartStatus::Launched);
    assert!(tools.join("trusted").exists());
    assert!(!tools.join("exited").exists());
    let log = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    let keys: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("send-keys") && !l.contains(" -l "))
        .collect();
    // The claude line's Enter, then the dialog: down to Yes, and Enter.
    assert_eq!(
        keys,
        [
            "send-keys -t %7 Enter",
            "send-keys -t %7 Down",
            "send-keys -t %7 Enter"
        ]
    );

    post(
        &hub.socket,
        "/mod/hello",
        hello(trusted.session_id.as_deref().unwrap()),
        true,
    )
    .await;
    let ready = next_where(&mut ws, |m| match m {
        ServerMsg::Start(s) if s.status == StartStatus::Ready => Some(s),
        _ => None,
    })
    .await;
    assert!(ready.trusted);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_trust_dialog_whose_cursor_wont_reach_yes_is_never_confirmed() {
    let StartHub { hub, root, tools } = start_hub_with(true, Duration::from_millis(500)).await;
    let mut ws = connect(&hub).await;
    let given = root.display().to_string();
    std::fs::write(tools.join("untrusted"), "").unwrap();
    std::fs::write(tools.join("stuck"), "").unwrap();
    send(&mut ws, &start_msg("t2", &given, "proj", None)).await;
    let failed = failed_start(&mut ws, "t2").await;
    assert_eq!(failed.reason.as_deref(), Some("untrusted"));
    assert!(!failed.trusted);
    assert!(!tools.join("exited").exists());
    let log = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    assert_eq!(log.matches("send-keys -t %7 Enter").count(), 1, "{log}");
    assert_eq!(log.matches("send-keys -t %7 Down").count(), 3, "{log}");

    // Nothing is started, so nothing is trusted, outside the roots.
    send(&mut ws, &start_msg("t3", &given, "../outside", None)).await;
    let reason = failed_start(&mut ws, "t3").await.reason;
    assert_eq!(reason.as_deref(), Some("bad_path"));
    hub.handle.stop().await;
}

/// A client ends a session in tmux pane `%9` whose claude shows the exit dialog with the cursor on
/// choice `cursor`; the tmux calls once the hub has answered.
async fn end_at_exit_dialog(cursor: &str) -> String {
    let StartHub { hub, tools, .. } = start_hub().await;
    let mut ws = connect(&hub).await;
    let socket = tools.join("tmux-sock");
    let mut said = hello_runs_commands("sess-1");
    said["tmux_pane"] = json!("%9");
    said["tmux"] = json!(format!("{},123,0", socket.display()));
    post(&hub.socket, "/mod/hello", said, true).await;
    std::fs::write(tools.join("exit-dialog"), cursor).unwrap();

    send(&mut ws, &command_msg("sess-1", "c1", Action::Stop)).await;
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(
        reply["commands"],
        json!([{"command_id": "c1", "type": "stop"}])
    );
    let chosen = tools.join("exit-chosen");
    let waited = Instant::now();
    while !chosen.exists() {
        assert!(
            waited.elapsed() < Duration::from_secs(8),
            "the dialog wasn't answered"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!tools.join("stayed").exists());

    // What the mod sends once claude has gone.
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "sess-1", "events": [
            {"type": "command_result", "command_id": "c1", "status": "done", "reason": null},
            {"type": "end", "reason": "prompt_input_exit", "at_ms": 0}
        ]}),
        true,
    )
    .await;
    let mut seen = Vec::new();
    while seen.last() != Some(&CommandStatus::Done) {
        seen.push(next_command(&mut ws).await.status);
    }
    assert_eq!(
        seen,
        [
            CommandStatus::Pending,
            CommandStatus::Delivered,
            CommandStatus::Done
        ]
    );
    let log = std::fs::read_to_string(tools.join("tmux.log")).unwrap();
    let prefix = format!("-S {} ", socket.display());
    assert!(log.lines().all(|l| l.starts_with(&prefix)), "{log}");
    hub.handle.stop().await;
    log
}

#[tokio::test]
async fn the_hub_answers_claudes_exit_dialog_when_a_client_ends_the_session() {
    let log = end_at_exit_dialog("0").await;
    let keys: Vec<&str> = log.lines().filter(|l| l.contains("send-keys")).collect();
    assert_eq!(keys.len(), 1, "{log}");
    assert!(keys[0].ends_with("send-keys -t %9 Enter"), "{log}");
}

#[tokio::test]
async fn the_exit_dialogs_cursor_is_moved_up_to_exit_before_enter() {
    let log = end_at_exit_dialog("2").await;
    let keys: Vec<&str> = log
        .lines()
        .filter_map(|l| l.split_once("send-keys -t %9 ").map(|(_, k)| k))
        .collect();
    assert_eq!(keys, ["Up", "Up", "Enter"], "{log}");
}

fn usage_state(percent: f64) -> String {
    json!({
        "version": 2, "status": "ok", "message": null,
        "fetched_at": "2026-12-03T20:29:36Z",
        "last_attempt_at": "2026-12-03T20:29:36Z",
        "next_poll_at": "2026-12-03T20:34:50Z",
        "snapshot": {
            "fetched_at": "2026-12-03T20:29:36Z",
            "limits": [{"kind": "weekly_all", "group": "weekly", "label": "Weekly, all models",
                        "model": null, "percent": percent,
                        "resets_at": "2026-12-09T23:00:00Z", "severity": "normal",
                        "active": true}],
            "breakdown": null
        },
        "forecasts": {"weekly_all": null},
        "ingest": null
    })
    .to_string()
}

/// As the daemon writes it: a temp file renamed over `state.json`.
fn write_usage_state(dir: &Path, percent: f64) {
    let tmp = dir.join("state.json.tmp");
    std::fs::write(&tmp, usage_state(percent)).unwrap();
    std::fs::rename(&tmp, dir.join("state.json")).unwrap();
}

async fn next_usage(ws: &mut Ws) -> claude_hub::protocol::UsageInfo {
    loop {
        if let ServerMsg::Usage(u) = next_any(ws).await {
            return u;
        }
    }
}

fn percent(u: &claude_hub::protocol::UsageInfo) -> f64 {
    assert!(u.available, "{u:?}");
    u.view.as_ref().unwrap()["state"]["snapshot"]["limits"][0]["percent"]
        .as_f64()
        .unwrap()
}

#[tokio::test]
async fn usage_reaches_clients_on_login_and_on_each_change_of_state_json() {
    use claude_hub::server::usage::UsageConfig;
    use claude_hub::server::{Options, serve_with};

    let dir = tempfile::tempdir().unwrap();
    let usage = dir.path().join("usage");
    std::fs::create_dir(&usage).unwrap();
    let socket = dir.path().join("mod.sock");
    let state_dir = dir.path().join("state");
    let handle = serve_with(
        config(&socket, &state_dir, Duration::from_secs(1)),
        Options {
            projects_dir: None,
            start: Default::default(),
            images_dir: None,
            backends: Vec::new(),
            locks: Default::default(),
            usage: UsageConfig {
                dir: Some(usage.clone()),
                quiet: Duration::from_millis(50),
                max_wait: Duration::from_millis(500),
                ..UsageConfig::default()
            },
        },
    )
    .await
    .unwrap();
    let hub = Hub {
        handle,
        socket,
        state_dir,
        _dir: dir,
    };
    let mut ws = connect(&hub).await;
    // No daemon yet.
    let none = next_usage(&mut ws).await;
    assert_eq!(
        (none.available, none.reason.as_deref()),
        (false, Some("no_daemon"))
    );

    // The daemon starts: its store, then its state.
    claude_usage::store::Store::open(&usage.join("usage.db")).unwrap();
    write_usage_state(&usage, 19.0);
    let first = next_usage(&mut ws).await;
    assert_eq!(percent(&first), 19.0);
    let history = &first.view.as_ref().unwrap()["history"];
    assert_eq!(history["windows"].as_array().unwrap().len(), 4);

    write_usage_state(&usage, 25.0);
    assert_eq!(percent(&next_usage(&mut ws).await), 25.0);

    // A client logging in now gets it at once, and anyone can ask again.
    let mut late = connect(&hub).await;
    assert_eq!(percent(&next_usage(&mut late).await), 25.0);
    send(&mut late, &ClientMsg::Usage).await;
    assert_eq!(percent(&next_usage(&mut late).await), 25.0);

    std::fs::remove_file(usage.join("state.json")).unwrap();
    let gone = next_usage(&mut ws).await;
    assert_eq!(gone.reason.as_deref(), Some("no_daemon"));
    write_usage_state(&usage, 30.0);
    assert_eq!(percent(&next_usage(&mut ws).await), 30.0);

    // The directory itself goes and comes back.
    std::fs::remove_dir_all(&usage).unwrap();
    assert!(!next_usage(&mut ws).await.available);
    std::fs::create_dir(&usage).unwrap();
    claude_usage::store::Store::open(&usage.join("usage.db")).unwrap();
    write_usage_state(&usage, 31.0);
    let back = tokio::time::timeout(Duration::from_secs(5), next_usage(&mut ws)).await;
    assert_eq!(
        percent(&back.expect("no usage after the directory came back")),
        31.0
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_hub_reading_no_usage_says_it_is_off() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = connect(&hub).await;
    let off = next_usage(&mut ws).await;
    assert_eq!((off.available, off.reason.as_deref()), (false, Some("off")));
    assert_eq!(off.view, None);
    hub.handle.stop().await;
}

/// `<projects>/-p/<id>.jsonl` with the meta rows, a row with `cwd`, `extra` and a first prompt
/// (none when `prompt` is empty), written `age_secs` ago.
fn past_session(hub: &Hub, id: &str, cwd: &Path, prompt: &str, extra: &str, age_secs: u64) {
    let dir = hub._dir.path().join("projects/-p");
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = format!(
        "{{\"type\":\"mode\",\"mode\":\"normal\"}}\n{{\"type\":\"attachment\",\"cwd\":{:?}}}\n",
        cwd.display().to_string()
    );
    if !prompt.is_empty() {
        text.push_str(&format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{prompt:?}}}}}\n"
        ));
    }
    text.push_str(extra);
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

async fn projects(ws: &mut Ws) -> claude_hub::protocol::ProjectList {
    send(ws, &ClientMsg::Projects).await;
    next_where(ws, |m| match m {
        ServerMsg::Projects(p) => Some(p),
        _ => None,
    })
    .await
}

async fn past_sessions(
    ws: &mut Ws,
    root: &str,
    path: &str,
) -> claude_hub::protocol::ProjectSessions {
    let msg = ClientMsg::ProjectSessions {
        root: root.into(),
        path: path.into(),
    };
    send(ws, &msg).await;
    next_where(ws, |m| match m {
        ServerMsg::ProjectSessions(p) => Some(p),
        _ => None,
    })
    .await
}

#[tokio::test]
async fn known_projects_and_past_sessions_come_from_the_transcripts_under_the_roots() {
    let StartHub { hub, root, .. } = start_hub().await;
    let given = root.display().to_string();
    std::fs::create_dir_all(root.join("other/.hidden")).unwrap();
    let outside = root.parent().unwrap().join("outside");
    let title = "{\"type\":\"ai-title\",\"aiTitle\":\"Tidy up\"}\n";
    past_session(
        &hub,
        "old-1",
        &root.join("proj"),
        "First prompt\nmore",
        "",
        300,
    );
    past_session(&hub, "new-2", &root.join("proj"), "Second", title, 100);
    past_session(&hub, "other-1", &root.join("other"), "Elsewhere", "", 50);
    past_session(&hub, "none-1", &root.join("proj"), "", "", 10);
    past_session(&hub, "out-1", &outside, "Outside", "", 5);
    past_session(&hub, "hid-1", &root.join("other/.hidden"), "Hidden", "", 5);

    let mut ws = connect(&hub).await;
    let list = projects(&mut ws).await;
    assert_eq!(list.reason, None);
    let names: Vec<(&str, &str, u32, u32)> = list
        .projects
        .iter()
        .map(|p| (p.name.as_str(), p.path.as_str(), p.sessions, p.live))
        .collect();
    assert_eq!(names, [("other", "other", 1, 0), ("proj", "proj", 2, 0)]);
    assert_eq!(list.projects[0].root, given);

    let past = past_sessions(&mut ws, &given, "proj").await;
    assert_eq!(past.reason, None);
    let rows: Vec<(&str, &str, bool)> = past
        .sessions
        .iter()
        .map(|s| (s.session_id.as_str(), s.title.as_str(), s.live))
        .collect();
    assert_eq!(
        rows,
        [
            ("new-2", "Tidy up", false),
            ("old-1", "First prompt", false)
        ]
    );

    // A session on the board shows as live, and so does its project.
    let mut said = hello("old-1");
    said["cwd"] = json!(root.join("proj").display().to_string());
    post(&hub.socket, "/mod/hello", said, true).await;
    let past = past_sessions(&mut ws, &given, "proj").await;
    assert!(
        past.sessions
            .iter()
            .any(|s| s.session_id == "old-1" && s.live)
    );
    assert_eq!(projects(&mut ws).await.projects[1].live, 1);

    let reason = |p: claude_hub::protocol::ProjectSessions| p.reason.unwrap_or_default();
    assert_eq!(
        reason(past_sessions(&mut ws, "/", "").await),
        "unknown_root"
    );
    assert_eq!(
        reason(past_sessions(&mut ws, &given, "..").await),
        "bad_path"
    );
    assert_eq!(
        reason(past_sessions(&mut ws, &given, "nope").await),
        "not_found"
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_resume_start_types_resume_and_turns_ready_on_the_hello_with_that_id() {
    let StartHub { hub, root, tools } = start_hub().await;
    let mut ws = connect(&hub).await;
    let given = root.display().to_string();
    let tmux_log = || std::fs::read_to_string(tools.join("tmux.log")).unwrap_or_default();
    past_session(&hub, "res-1", &root.join("proj"), "Earlier work", "", 60);
    past_session(&hub, "else-1", &root, "Root work", "", 60);
    let resume = |id: &str, start: &str, path: &str, agent: Option<&str>| ClientMsg::Start {
        backend: None,
        start_id: start.into(),
        root: given.clone(),
        path: path.into(),
        model: Some("haiku".into()),
        agent: agent.map(Into::into),
        resume: Some(id.into()),
    };

    send(&mut ws, &resume("res-1", "r1", "proj", None)).await;
    assert_eq!(
        next_start(&mut ws, "r1").await.resume.as_deref(),
        Some("res-1")
    );
    let launched = next_where(&mut ws, |m| match m {
        ServerMsg::Start(s) if s.status == StartStatus::Launched => Some(s),
        ServerMsg::Start(s) if s.status == StartStatus::Failed => panic!("{s:?}"),
        _ => None,
    })
    .await;
    assert_eq!(launched.session_id.as_deref(), Some("res-1"));
    assert!(tmux_log().contains(
        "send-keys -t %7 -l claude --resume res-1 --model haiku --settings '{\"x\":false}'"
    ));

    let mut said = hello("res-1");
    said["cwd"] = json!(root.join("proj").display().to_string());
    post(&hub.socket, "/mod/hello", said, true).await;
    let ready = next_where(&mut ws, |m| match m {
        ServerMsg::Start(s) if s.status == StartStatus::Ready => Some(s),
        _ => None,
    })
    .await;
    assert_eq!(ready.start_id, "r1");

    // On the board now: the client opens it instead.
    send(&mut ws, &resume("res-1", "r2", "proj", None)).await;
    assert_eq!(
        failed_start(&mut ws, "r2").await.reason.as_deref(),
        Some("live")
    );
    // Not a transcript of this folder, no transcript, not a plain id, an agent as well.
    for (id, start, path, agent, want) in [
        ("else-1", "r3", "proj", None, "bad_resume"),
        ("missing-1", "r4", "proj", None, "bad_resume"),
        ("../res-1", "r5", "proj", None, "bad_resume"),
        ("res-1", "r6", "proj", Some("helper"), "bad_start"),
    ] {
        send(&mut ws, &resume(id, start, path, agent)).await;
        assert_eq!(
            failed_start(&mut ws, start).await.reason.as_deref(),
            Some(want),
            "{id}"
        );
    }
    assert_eq!(
        tmux_log().lines().count(),
        4,
        "a refused resume runs no tmux"
    );
    hub.handle.stop().await;
}

async fn slash_answer(ws: &mut Ws) -> claude_hub::protocol::SlashCommandList {
    next_where(ws, |m| match m {
        ServerMsg::SlashCommands(l) => Some(l),
        _ => None,
    })
    .await
}

#[tokio::test]
async fn a_clients_request_for_slash_commands_is_answered_from_the_mods_list() {
    let hub = start(Duration::from_secs(1)).await;
    let mut ws = connect(&hub).await;
    let ask = |id: &str| ClientMsg::SlashCommands {
        session_id: id.into(),
    };

    send(&mut ws, &ask("nobody")).await;
    assert_eq!(
        slash_answer(&mut ws).await.reason.as_deref(),
        Some("unknown_session")
    );
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    send(&mut ws, &ask("sess-1")).await;
    assert_eq!(
        slash_answer(&mut ws).await.reason.as_deref(),
        Some("unsupported")
    );

    let list = json!({"session_id": "sess-1", "events": [{"type": "slash_commands", "commands": [
        {"name": "ping", "description": "Pings", "source": "user"},
        {"name": "dataviz", "source": "builtin", "skill": true},
        {"name": "diff", "source": "plugin", "plugin": "diffs"}]}]});
    let (_, reply) = post(&hub.socket, "/mod/events", list, true).await;
    assert_eq!(reply["known"], json!(true));
    send(&mut ws, &ask("sess-1")).await;
    let got = slash_answer(&mut ws).await;
    assert_eq!(got.reason, None);
    let names: Vec<(&str, bool, Option<&str>)> = got
        .commands
        .iter()
        .map(|c| (c.name.as_str(), c.skill, c.plugin.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            ("ping", false, None),
            ("dataviz", true, None),
            ("diff", false, Some("diffs"))
        ]
    );
    assert_eq!(got.commands[0].description, "Pings");

    let end = json!({"session_id": "sess-1", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    send(&mut ws, &ask("sess-1")).await;
    assert_eq!(
        slash_answer(&mut ws).await.reason.as_deref(),
        Some("unsupported")
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_prompt_with_an_image_is_stored_privately_and_reaches_the_mod_as_a_path() {
    use std::os::unix::fs::PermissionsExt;
    let hub = start(Duration::from_secs(2)).await;
    let mut phone = connect(&hub).await;
    let mut tablet = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;

    let image = |media: &str, data: &str| claude_hub::protocol::PromptImage {
        media_type: media.into(),
        data: Some(data.into()),
        path: Some("/etc/passwd".into()),
    };
    let prompt = |text: &str, images| Action::Prompt {
        text: text.into(),
        images,
    };
    // Refused before anything is stored: a type that isn't allowed, bytes that aren't base64.
    for (id, bad, reason) in [
        ("b1", image("image/svg+xml", "aGk="), "bad_image"),
        ("b2", image("image/png", "not base64!"), "bad_image"),
    ] {
        send(
            &mut phone,
            &command_msg("sess-1", id, prompt("x", vec![bad])),
        )
        .await;
        let refused = next_command(&mut phone).await;
        assert_eq!(refused.status, CommandStatus::Refused);
        assert_eq!(refused.reason.as_deref(), Some(reason));
    }
    assert!(!hub.state_dir.join("images").exists());

    // "aGk=" is "hi".
    let sent = prompt("what is this", vec![image("image/png", "aGk=")]);
    send(&mut phone, &command_msg("sess-1", "c1", sent)).await;
    let seen = next_command(&mut tablet).await;
    assert_eq!(seen.status, CommandStatus::Pending);
    let Action::Prompt { text, images } = &seen.action else {
        panic!("not a prompt");
    };
    assert_eq!(text, "what is this");
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].data, None);
    let path = images[0].path.clone().unwrap();
    assert_eq!(
        path,
        hub.state_dir.join("images/c1-1.png").display().to_string()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"hi");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(Path::new(&path)), 0o600);
    assert_eq!(mode(&hub.state_dir.join("images")), 0o700);

    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(
        reply["commands"],
        json!([{"command_id": "c1", "type": "prompt",
                "text": format!("what is this\n[Image: {path}]"), "images": [path]}])
    );

    // The stored image can be fetched by its path, and nothing else can.
    async fn fetch(ws: &mut Ws, path: &str) -> claude_hub::protocol::ImageData {
        send(ws, &ClientMsg::Image { path: path.into() }).await;
        loop {
            if let ServerMsg::Image(image) = next_msg(ws).await {
                return image;
            }
        }
    }
    let got = fetch(&mut tablet, &path).await;
    assert_eq!(got.path, path);
    assert_eq!(got.media_type.as_deref(), Some("image/png"));
    assert_eq!(got.data.as_deref(), Some("aGk="));
    assert_eq!(got.reason, None);
    let refused = fetch(&mut tablet, "/etc/passwd").await;
    assert_eq!(
        (refused.data, refused.reason.as_deref()),
        (None, Some("bad_path"))
    );
    let missing = hub.state_dir.join("images/c2-1.png").display().to_string();
    assert_eq!(
        fetch(&mut tablet, &missing).await.reason.as_deref(),
        Some("not_found")
    );
    hub.handle.stop().await;
}

/// The next notification event: its seq and the notification.
async fn next_notification(ws: &mut Ws) -> (u64, claude_hub::protocol::Notification) {
    next_where(ws, |msg| match msg {
        ServerMsg::Event {
            seq,
            event: Event::Notification(n),
        } => Some((seq, n)),
        _ => None,
    })
    .await
}

async fn next_withdrawn(ws: &mut Ws) -> (String, String) {
    next_where(ws, |msg| match msg {
        ServerMsg::Event {
            event:
                Event::NotificationWithdrawn {
                    notification_id,
                    reason,
                    ..
                },
            ..
        } => Some((notification_id, reason)),
        _ => None,
    })
    .await
}

async fn watching(ws: &mut Ws) -> Vec<String> {
    loop {
        if let ServerMsg::Watching { session_ids } = next_any(ws).await {
            return session_ids;
        }
    }
}

/// A turn that ends in the session, as the mod reports it.
async fn turn_ended(hub: &Hub, id: &str) {
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": id, "events": [
            {"type": "turn_start", "at_ms": 1},
            {"type": "row", "uuid": "t1", "at_ms": 2, "role": "assistant", "door": "transcript",
             "blocks": [{"type": "text", "text": "All done."}]},
            {"type": "turn_end", "reason": "stop", "at_ms": 3}
        ]}),
        true,
    )
    .await;
}

#[tokio::test]
async fn a_watching_device_gets_the_turn_notification_and_another_does_not() {
    let hub = start(Duration::from_secs(1)).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    let mut watcher = Device::new(&hub).await;
    let mut other = Device::new(&hub).await;
    let (mut ws1, _) = watcher.login(&hub, None).await;
    let (mut ws2, _) = other.login(&hub, None).await;
    assert!(watching(&mut ws1).await.is_empty());
    assert!(watching(&mut ws2).await.is_empty());

    send(
        &mut ws1,
        &ClientMsg::Watch {
            session_id: "sess-1".into(),
            watch: true,
        },
    )
    .await;
    assert_eq!(watching(&mut ws1).await, ["sess-1"]);
    // An unknown session is ignored and the list comes back as it is.
    send(
        &mut ws1,
        &ClientMsg::Watch {
            session_id: "nope".into(),
            watch: true,
        },
    )
    .await;
    assert_eq!(watching(&mut ws1).await, ["sess-1"]);

    turn_ended(&hub, "sess-1").await;
    let (_, turn) = next_notification(&mut ws1).await;
    assert_eq!(turn.kind, claude_hub::protocol::NotificationKind::Turn);
    assert_eq!(turn.text, "All done.");
    assert_eq!(turn.devices, [watcher.id.clone()]);

    // /mod/notify reaches both; the second device's first notification is that one.
    let (code, reply) = post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "sess-1", "title": "Blocked", "text": "need a key"}),
        true,
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(reply["known"], true);
    assert_eq!(reply["devices"], 2);
    let id = reply["notification_id"].as_str().unwrap().to_string();
    let (_, n1) = next_notification(&mut ws1).await;
    let (_, n2) = next_notification(&mut ws2).await;
    assert_eq!((n1.id.as_str(), n2.id.as_str()), (id.as_str(), id.as_str()));
    assert_eq!(n2.kind, claude_hub::protocol::NotificationKind::Notify);

    let (_, reply) = post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "nope", "title": "t", "text": "x"}),
        true,
    )
    .await;
    assert_eq!(reply["known"], false);

    // Opening the session withdraws the turn and notify notifications for everyone.
    send(
        &mut ws2,
        &ClientMsg::Opened {
            session_id: "sess-1".into(),
        },
    )
    .await;
    for ws in [&mut ws1, &mut ws2] {
        let first = next_withdrawn(ws).await;
        let second = next_withdrawn(ws).await;
        assert_eq!(first.1, "opened");
        assert_eq!(second.1, "opened");
        assert_ne!(first.0, second.0);
    }
    hub.handle.stop().await;
}

#[tokio::test]
async fn watches_survive_a_hub_restart_and_a_hello_confirms_them() {
    let hub = start(Duration::from_secs(1)).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    let mut device = Device::new(&hub).await;
    let (mut ws, _) = device.login(&hub, None).await;
    watching(&mut ws).await;
    send(
        &mut ws,
        &ClientMsg::Watch {
            session_id: "sess-1".into(),
            watch: true,
        },
    )
    .await;
    assert_eq!(watching(&mut ws).await, ["sess-1"]);
    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;
    assert!(state_dir.join("watches.json").is_file());

    let hub = start_in(_dir, state_dir, Duration::from_secs(1)).await;
    let (mut ws, _) = device.login(&hub, None).await;
    assert_eq!(watching(&mut ws).await, ["sess-1"]);
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    turn_ended(&hub, "sess-1").await;
    let (_, turn) = next_notification(&mut ws).await;
    assert_eq!(turn.kind, claude_hub::protocol::NotificationKind::Turn);
    assert_eq!(turn.devices, [device.id.clone()]);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_resume_gets_no_notification_again_and_a_fresh_login_finds_the_standing_ones() {
    let hub = start(Duration::from_secs(1)).await;
    post(&hub.socket, "/mod/hello", hello("sess-1"), true).await;
    let mut watcher = Device::new(&hub).await;
    let mut other = Device::new(&hub).await;
    let (mut ws, answer) = watcher.login(&hub, None).await;
    let ServerMsg::Welcome { hub: info, .. } = answer else {
        panic!("no welcome");
    };
    watching(&mut ws).await;
    send(
        &mut ws,
        &ClientMsg::Watch {
            session_id: "sess-1".into(),
            watch: true,
        },
    )
    .await;
    watching(&mut ws).await;
    turn_ended(&hub, "sess-1").await;
    let (seq, _) = next_notification(&mut ws).await;
    post(
        &hub.socket,
        "/mod/notify",
        json!({"session_id": "sess-1", "title": "t", "text": "x"}),
        true,
    )
    .await;
    let (last, _) = next_notification(&mut ws).await;
    drop(ws);

    // Resuming from the turn notification replays only the notify one.
    let resume = Resume {
        run_id: info.run_id.clone(),
        seq,
    };
    let (mut ws, _) = watcher.login(&hub, Some(resume)).await;
    assert!(matches!(next_msg(&mut ws).await, ServerMsg::Resumed { .. }));
    let (replayed, n) = next_notification(&mut ws).await;
    assert_eq!(replayed, last);
    assert_eq!(n.kind, claude_hub::protocol::NotificationKind::Notify);
    drop(ws);

    // Resuming from the last one replays nothing; the watch survived the reconnect.
    let resume = Resume {
        run_id: info.run_id.clone(),
        seq: last,
    };
    let (mut ws, _) = watcher.login(&hub, Some(resume)).await;
    assert!(matches!(next_msg(&mut ws).await, ServerMsg::Resumed { .. }));
    assert_eq!(watching(&mut ws).await, ["sess-1"]);
    drop(ws);

    // No resume: the standing notifications come in the snapshot, each device's own.
    let standing = |msg: ServerMsg| match msg {
        ServerMsg::Snapshot { sessions, .. } => sessions[0].notifications.len(),
        other => panic!("expected a snapshot, got {other:?}"),
    };
    let (mut ws, _) = watcher.login(&hub, None).await;
    assert_eq!(standing(next_msg(&mut ws).await), 2);
    let (mut ws, _) = other.login(&hub, None).await;
    assert_eq!(standing(next_msg(&mut ws).await), 1);
    hub.handle.stop().await;
}

fn queue_hello(id: &str, remote: &str) -> Value {
    let mut hello = hello_runs_commands(id);
    hello["repo_remote"] = json!(remote);
    hello
}

async fn review(hub: &Hub, session: &str, mut body: Value) -> Value {
    body["session_id"] = json!(session);
    let (code, reply) = post(&hub.socket, "/mod/review", body, true).await;
    assert_eq!(code, 200, "{reply}");
    reply
}

async fn post_item(hub: &Hub, session: &str, key: &str, kind: &str, text: &str) -> Value {
    review(
        hub,
        session,
        json!({"action": "post", "key": key, "kind": kind, "title": format!("title {key}"),
               "text": text}),
    )
    .await
}

/// The next `n` messages other than the ones every login brings.
async fn take(ws: &mut Ws, n: usize) -> Vec<ServerMsg> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.push(next_msg(ws).await);
    }
    out
}

/// The `QueueChanged` messages among `msgs`, as (item ids, removed, last opened).
fn changes(msgs: &[ServerMsg]) -> Vec<(Vec<String>, Vec<String>, Option<u64>)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::QueueChanged {
                items,
                removed,
                last_opened_ms,
            } => Some((
                items.iter().map(|i| i.id.clone()).collect(),
                removed.clone(),
                *last_opened_ms,
            )),
            _ => None,
        })
        .collect()
}

fn queue_results(msgs: &[ServerMsg]) -> Vec<(String, bool, Option<String>, Option<String>)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::QueueResult {
                item_id,
                accepted,
                reason,
                session_id,
            } => Some((
                item_id.clone(),
                *accepted,
                reason.clone(),
                session_id.clone(),
            )),
            _ => None,
        })
        .collect()
}

async fn next_queue_result(ws: &mut Ws) -> (String, bool, Option<String>, Option<String>) {
    loop {
        let msg = next_msg(ws).await;
        if let Some(r) = queue_results(&[msg]).pop() {
            return r;
        }
    }
}

/// The next `Queue` message, which follows the login's `Watching`.
async fn next_queue(ws: &mut Ws) -> claude_hub::protocol::QueueList {
    loop {
        if let ServerMsg::Queue(list) = next_any(ws).await {
            return list;
        }
    }
}

fn send_mark(item: &str, mark: claude_hub::protocol::QueueMark) -> ClientMsg {
    ClientMsg::QueueMark {
        item_id: item.into(),
        mark,
    }
}

#[tokio::test]
async fn a_posted_decision_reaches_clients_and_is_withdrawn_when_seen() {
    use claude_hub::protocol::{NotificationKind, QueueMark};
    let hub = start(Duration::from_secs(1)).await;
    let (_, mut phone) = pair_device(&hub, "phone").await;
    let mut tablet = connect(&hub).await;
    assert!(phone.hub.features.iter().any(|f| f == "queue"));
    let queue = next_queue(&mut phone.ws).await;
    assert!(queue.items.is_empty() && queue.last_opened_ms.is_none());

    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-1", "git@h:u/r.git"),
        true,
    )
    .await;
    take(&mut phone.ws, 1).await;
    take(&mut tablet, 2).await;
    let reply = post_item(&hub, "sess-1", "k", "decision", "one\ntwo").await;
    assert_eq!(reply["known"], json!(true));
    assert_eq!(reply["item"]["id"], json!("q1"));
    assert_eq!(reply["item"]["project"]["id"], json!("h/u/r"));
    assert_eq!(reply["item"]["updates"], json!(0));

    for ws in [&mut phone.ws, &mut tablet] {
        let msgs = take(ws, 2).await;
        let note = msgs
            .iter()
            .find_map(|m| match m {
                ServerMsg::Event {
                    event: Event::Notification(n),
                    ..
                } => Some(n.clone()),
                _ => None,
            })
            .expect("a notification");
        assert_eq!(note.kind, NotificationKind::Review);
        assert_eq!(note.item_id.as_deref(), Some("q1"));
        assert_eq!(note.title, "Decision: title k");
        assert_eq!(changes(&msgs), [(vec!["q1".to_string()], vec![], None)]);
    }

    send(&mut phone.ws, &send_mark("q1", QueueMark::Seen)).await;
    let msgs = take(&mut phone.ws, 3).await;
    assert_eq!(queue_results(&msgs), [("q1".to_string(), true, None, None)]);
    assert!(msgs.iter().any(|m| matches!(
        m,
        ServerMsg::Event { event: Event::NotificationWithdrawn { reason, .. }, .. }
            if reason == "seen"
    )));
    let changed = msgs
        .iter()
        .find_map(|m| match m {
            ServerMsg::QueueChanged { items, .. } => Some(items.clone()),
            _ => None,
        })
        .unwrap();
    assert!(changed[0].seen_ms.is_some() && changed[0].cleared_ms.is_some());
    // The tablet follows without having asked, and gets no result.
    let msgs = take(&mut tablet, 2).await;
    assert!(queue_results(&msgs).is_empty());
    assert_eq!(changes(&msgs).len(), 1);

    let list = review(&hub, "sess-1", json!({"action": "list"})).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert!(list["items"][0]["seen_ms"].is_number());
    assert_eq!(list["last_opened_ms"], Value::Null);

    // A session of another project sees none of it.
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-2", "git@h:u/other.git"),
        true,
    )
    .await;
    let list = review(&hub, "sess-2", json!({"action": "list"})).await;
    assert_eq!(list["items"], json!([]));
    let unknown = review(&hub, "nope", json!({"action": "list"})).await;
    assert_eq!(unknown["known"], json!(false));
    hub.handle.stop().await;
}

#[tokio::test]
async fn opening_the_queue_and_sending_to_the_back_reach_everyone_and_the_list() {
    use claude_hub::protocol::QueueMark;
    let hub = start(Duration::from_secs(1)).await;
    let mut phone = connect(&hub).await;
    let mut tablet = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-1", "git@h:u/r.git"),
        true,
    )
    .await;
    take(&mut phone, 2).await;
    take(&mut tablet, 2).await;
    post_item(&hub, "sess-1", "a", "problem", "x").await;
    post_item(&hub, "sess-1", "b", "done", "y").await;
    take(&mut phone, 3).await;
    take(&mut tablet, 3).await;

    send(&mut phone, &ClientMsg::QueueOpened).await;
    for ws in [&mut phone, &mut tablet] {
        let msgs = take(ws, 1).await;
        let seen = changes(&msgs);
        assert_eq!(seen.len(), 1);
        let (items, removed, opened) = &seen[0];
        assert!(items.is_empty() && removed.is_empty() && opened.is_some());
    }
    let list = review(&hub, "sess-1", json!({"action": "list"})).await;
    assert!(list["last_opened_ms"].is_number());
    let order: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["a", "b"]);

    tokio::time::sleep(Duration::from_millis(5)).await;
    send(&mut phone, &send_mark("q1", QueueMark::Back)).await;
    let msgs = take(&mut phone, 2).await;
    assert_eq!(queue_results(&msgs).len(), 1);
    let list = review(&hub, "sess-1", json!({"action": "list"})).await;
    let order: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["b", "a"]);
    assert_eq!(list["items"][1]["seen_ms"], Value::Null);

    // Marks that don't fit are refused to the sender alone.
    send(&mut phone, &send_mark("q9", QueueMark::Seen)).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q9".into(), false, Some("unknown_item".into()), None)
    );
    send(&mut phone, &send_mark("q1", QueueMark::Done)).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q1".into(), false, Some("not_action".into()), None)
    );
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_answer_goes_to_the_poster_else_another_live_session_else_is_refused() {
    let hub = start(Duration::from_secs(1)).await;
    let mut phone = connect(&hub).await;
    for id in ["poster", "other"] {
        post(
            &hub.socket,
            "/mod/hello",
            queue_hello(id, "git@h:u/r.git"),
            true,
        )
        .await;
    }
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("elsewhere", "git@h:u/else.git"),
        true,
    )
    .await;
    post_item(&hub, "poster", "d1", "decision", "ship?").await;
    post_item(&hub, "poster", "d2", "decision", "again?").await;
    post_item(&hub, "poster", "p", "problem", "oops").await;

    // With the poster live the prompt reaches its poll.
    let answer = |item: &str, text: &str| ClientMsg::QueueAnswer {
        item_id: item.into(),
        text: text.into(),
    };
    send(&mut phone, &answer("q1", "  yes  ")).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q1".into(), true, None, Some("poster".into()))
    );
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "poster"}),
        true,
    )
    .await;
    let commands = reply["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 1);
    assert_eq!(
        commands[0]["text"],
        json!("The user answered your review item d1 (\"title d1\"): yes")
    );
    assert!(
        commands[0]["command_id"]
            .as_str()
            .unwrap()
            .starts_with("queue-q1-")
    );
    let list = review(&hub, "poster", json!({"action": "list"})).await;
    let item = &list["items"][0];
    assert_eq!(item["answer"]["text"], json!("yes"));
    assert_eq!(item["answer"]["by"], json!("test"));
    assert_eq!(item["answer"]["session_id"], json!("poster"));
    assert!(item["seen_ms"].is_number());
    // The other project's session has no commands waiting.
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "elsewhere"}),
        true,
    )
    .await;
    assert_eq!(reply["commands"], json!([]));

    // Only decisions take answers, and an empty one is refused.
    send(&mut phone, &answer("q3", "x")).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q3".into(), false, Some("not_decision".into()), None)
    );
    send(&mut phone, &answer("q2", "  ")).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q2".into(), false, Some("bad_answer".into()), None)
    );

    // The poster ends: the project's other live session gets it.
    let end = json!({"session_id": "poster", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    send(&mut phone, &answer("q2", "no")).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q2".into(), true, None, Some("other".into()))
    );
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "other"}),
        true,
    )
    .await;
    assert_eq!(reply["commands"].as_array().unwrap().len(), 1);

    // No live session of the project: refused, and the item stays as it was.
    let end = json!({"session_id": "other", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    post_item(&hub, "elsewhere", "d3", "decision", "z").await;
    let (_, _) = post(
        &hub.socket,
        "/mod/hello",
        queue_hello("gone", "git@h:u/r.git"),
        true,
    )
    .await;
    let end = json!({"session_id": "gone", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    post_item(&hub, "gone", "d4", "decision", "w").await;
    send(&mut phone, &answer("q5", "maybe")).await;
    assert_eq!(
        next_queue_result(&mut phone).await,
        ("q5".into(), false, Some("no_session".into()), None)
    );
    let list = review(&hub, "gone", json!({"action": "list"})).await;
    let d4 = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == "d4")
        .unwrap();
    assert_eq!(d4["answer"], Value::Null);
    assert_eq!(d4["seen_ms"], Value::Null);
    hub.handle.stop().await;
}

#[tokio::test]
async fn the_queue_survives_a_restart_and_follows_the_login() {
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-1", "git@h:u/r.git"),
        true,
    )
    .await;
    post_item(&hub, "sess-1", "k", "problem", "a\nb").await;
    let (mut ws, _) = device.login(&hub, None).await;
    let before = next_queue(&mut ws).await;
    assert_eq!(before.items.len(), 1);
    send(&mut ws, &ClientMsg::QueueOpened).await;
    take(&mut ws, 1).await;
    drop(ws);

    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;
    assert!(state_dir.join("queue.json").is_file());

    let hub = start_in(_dir, state_dir, Duration::from_secs(1)).await;
    let (mut ws, _) = device.login(&hub, None).await;
    let after = next_queue(&mut ws).await;
    assert_eq!(after.items.len(), 1);
    assert_eq!(after.items[0].id, "q1");
    assert_eq!(after.items[0].lines, ["a", "b"]);
    assert!(after.last_opened_ms.is_some());

    // The counter went on: a new item doesn't reuse the id, and an update of the old key does.
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-9", "git@h:u/r.git"),
        true,
    )
    .await;
    let reply = post_item(&hub, "sess-9", "new", "done", "").await;
    assert_eq!(reply["item"]["id"], json!("q2"));
    let reply = post_item(&hub, "sess-9", "k", "problem", "a\nc").await;
    assert_eq!(reply["item"]["id"], json!("q1"));
    assert_eq!(reply["item"]["updates"], json!(1));
    hub.handle.stop().await;
}

#[tokio::test]
async fn review_notifications_survive_a_hub_restart_with_the_same_ids() {
    use claude_hub::protocol::{NotificationKind, QueueMark};
    let hub = start(Duration::from_secs(1)).await;
    let mut device = Device::new(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-1", "git@h:u/r.git"),
        true,
    )
    .await;
    let (mut ws, _) = device.login(&hub, None).await;
    assert!(matches!(
        next_msg(&mut ws).await,
        ServerMsg::Snapshot { .. }
    ));
    post_item(&hub, "sess-1", "a", "decision", "one").await;
    post_item(&hub, "sess-1", "b", "problem", "two").await;
    let msgs = take(&mut ws, 4).await;
    let ids: Vec<String> = msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Event {
                event: Event::Notification(n),
                ..
            } if n.kind == NotificationKind::Review => Some(n.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["review-q1-0", "review-q2-0"]);
    send(&mut ws, &send_mark("q2", QueueMark::Seen)).await;
    next_queue_result(&mut ws).await;
    drop(ws);

    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;
    let hub = start_in(_dir, state_dir, Duration::from_secs(1)).await;

    // No session yet: the decision is in the snapshot at hub level, the seen problem isn't.
    let (mut ws, _) = device.login(&hub, None).await;
    let ServerMsg::Snapshot {
        sessions,
        notifications,
        ..
    } = next_msg(&mut ws).await
    else {
        panic!("not a snapshot");
    };
    assert!(sessions.is_empty());
    let [n] = &notifications[..] else {
        panic!("one hub-level notification, got {notifications:?}")
    };
    assert_eq!(
        (n.id.as_str(), n.kind, n.item_id.as_deref()),
        ("review-q1-0", NotificationKind::Review, Some("q1"))
    );
    assert_eq!(n.title, "Decision: title a");

    // The poster's hello brings no second one; a new snapshot has it with the session.
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-1", "git@h:u/r.git"),
        true,
    )
    .await;
    assert!(matches!(
        next_msg(&mut ws).await,
        ServerMsg::Event {
            event: Event::SessionUpdated(_),
            ..
        }
    ));
    let (mut again, _) = device.login(&hub, None).await;
    let ServerMsg::Snapshot {
        sessions,
        notifications,
        ..
    } = next_msg(&mut again).await
    else {
        panic!("not a snapshot");
    };
    assert!(notifications.is_empty());
    let standing: Vec<&str> = sessions[0]
        .notifications
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(standing, ["review-q1-0"]);
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_action_stays_open_until_done_or_closed_and_bad_posts_are_told_why() {
    use claude_hub::protocol::QueueMark;
    let hub = start(Duration::from_secs(1)).await;
    let mut phone = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        queue_hello("sess-1", "git@h:u/r.git"),
        true,
    )
    .await;
    take(&mut phone, 2).await;
    post_item(&hub, "sess-1", "a1", "action", "do it").await;
    post_item(&hub, "sess-1", "a2", "action", "and this").await;
    take(&mut phone, 2).await;

    send(&mut phone, &send_mark("q1", QueueMark::Seen)).await;
    take(&mut phone, 2).await;
    let list = review(&hub, "sess-1", json!({"action": "list"})).await;
    assert!(list["items"][0]["seen_ms"].is_number());
    assert_eq!(list["items"][0]["cleared_ms"], Value::Null);
    send(&mut phone, &send_mark("q1", QueueMark::Done)).await;
    take(&mut phone, 2).await;
    let list = review(&hub, "sess-1", json!({"action": "list"})).await;
    assert_eq!(list["items"][0]["done_by"], json!("test"));

    let closed = review(&hub, "sess-1", json!({"action": "close", "key": "a2"})).await;
    assert_eq!(closed["item"]["done_by"], json!("lead"));
    let msgs = take(&mut phone, 1).await;
    assert_eq!(changes(&msgs).len(), 1);
    let again = review(&hub, "sess-1", json!({"action": "close", "key": "zz"})).await;
    assert_eq!(again["error"], json!("unknown_item"));

    let bad = review(
        &hub,
        "sess-1",
        json!({"action": "post", "key": "", "kind": "done", "title": "t"}),
    )
    .await;
    assert_eq!(
        (bad["known"].clone(), bad["error"].clone()),
        (json!(true), json!("bad_request"))
    );
    let bad = review(
        &hub,
        "sess-1",
        json!({"action": "post", "key": "k", "kind": "mystery", "title": "t"}),
    )
    .await;
    assert_eq!(bad["error"], json!("unknown_kind"));
    hub.handle.stop().await;
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@x")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@x")
        .env("GIT_AUTHOR_DATE", "1600000000 +0000")
        .env("GIT_COMMITTER_DATE", "1600000000 +0000")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Sends a git request and returns the hub's reply, skipping the events that arrive meanwhile.
async fn git_reply(ws: &mut Ws, msg: ClientMsg) -> ServerMsg {
    send(ws, &msg).await;
    loop {
        let got = next_msg(ws).await;
        if matches!(
            got,
            ServerMsg::GitLog(_)
                | ServerMsg::GitCommit(_)
                | ServerMsg::GitStatus(_)
                | ServerMsg::GitDiff(_)
        ) {
            return got;
        }
    }
}

fn git_log_msg(session: &str, agent: Option<&str>) -> ClientMsg {
    ClientMsg::GitLog {
        session_id: session.into(),
        agent_id: agent.map(String::from),
        skip: 0,
        tips: Vec::new(),
        limit: None,
    }
}

fn git_status_msg(session: &str, agent: Option<&str>) -> ClientMsg {
    ClientMsg::GitStatus {
        session_id: session.into(),
        agent_id: agent.map(String::from),
    }
}

fn git_diff_msg(
    session: &str,
    agent: Option<&str>,
    source: GitDiffSource,
    oid: Option<&str>,
    path: &str,
) -> ClientMsg {
    ClientMsg::GitDiff(GitDiffRef {
        session_id: session.into(),
        agent_id: agent.map(String::from),
        source,
        oid: oid.map(String::from),
        path: path.into(),
        old_path: None,
    })
}

fn git_reason(msg: &ServerMsg) -> Option<&str> {
    match msg {
        ServerMsg::GitLog(m) => m.reason.as_deref(),
        ServerMsg::GitCommit(m) => m.reason.as_deref(),
        ServerMsg::GitStatus(m) => m.reason.as_deref(),
        ServerMsg::GitDiff(m) => m.reason.as_deref(),
        other => panic!("not a git reply: {other:?}"),
    }
}

#[tokio::test]
async fn git_requests_read_the_sessions_and_the_agents_own_repo() {
    let hub = start(Duration::from_secs(1)).await;
    let (_, connection) = pair_device(&hub, "git").await;
    assert!(connection.hub.features.iter().any(|f| f == "git"));
    let mut ws = connection.ws;
    next_msg(&mut ws).await;

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let wt = dir.path().join("wt");
    std::fs::create_dir(&repo).unwrap();
    git_in(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a"), "1\n").unwrap();
    git_in(&repo, &["add", "a"]);
    git_in(&repo, &["commit", "-q", "-m", "one"]);
    git_in(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wbranch",
            wt.to_str().unwrap(),
        ],
    );
    std::fs::write(wt.join("a"), "1\n2\n").unwrap();
    git_in(&wt, &["commit", "-q", "-am", "on the worktree"]);
    std::fs::write(wt.join("a"), "1\n2\n3\n").unwrap();
    std::fs::write(repo.join("loose"), "x\n").unwrap();
    let plain = dir.path().join("plain");
    std::fs::create_dir(&plain).unwrap();

    let hello_in = |id: &str, cwd: &Path| {
        json!({"session_id": id, "cwd": cwd.to_str().unwrap(), "branch": "main",
               "mod_version": "0.11.0", "started_ms": 1})
    };
    post(&hub.socket, "/mod/hello", hello_in("gs", &repo), true).await;
    post(&hub.socket, "/mod/hello", hello_in("gplain", &plain), true).await;
    post(
        &hub.socket,
        "/mod/events",
        json!({"session_id": "gs", "events": [
            {"type": "agent", "id": "a1", "agent_type": "general", "status": "running",
             "cwd": wt.to_str().unwrap()},
            {"type": "agent", "id": "a2", "agent_type": "general", "status": "running"}
        ]}),
        true,
    )
    .await;

    let ServerMsg::GitLog(main) = git_reply(&mut ws, git_log_msg("gs", None)).await else {
        panic!()
    };
    assert_eq!(
        (main.session_id.as_str(), main.agent_id.clone()),
        ("gs", None)
    );
    assert_eq!(main.head.as_ref().unwrap().branch.as_deref(), Some("main"));
    assert_eq!(main.commits.len(), 2);
    assert_eq!(main.commits[1].subject, "one");
    assert!(main.folder.is_some() && main.reason.is_none());
    let one = main.commits[1].oid.clone();

    let ServerMsg::GitLog(agent) = git_reply(&mut ws, git_log_msg("gs", Some("a1"))).await else {
        panic!()
    };
    assert_eq!(agent.agent_id.as_deref(), Some("a1"));
    assert_eq!(
        agent.head.as_ref().unwrap().branch.as_deref(),
        Some("wbranch")
    );
    let subjects: Vec<&str> = agent.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["on the worktree", "one"]);
    assert!(
        agent.commits[0]
            .refs
            .iter()
            .any(|r| r.name == "wbranch" && r.current)
    );
    assert!(
        main.commits[1]
            .refs
            .iter()
            .any(|r| r.name == "main" && r.current)
    );
    assert!(
        main.commits[0]
            .refs
            .iter()
            .any(|r| r.name == "wbranch" && !r.current)
    );

    let commit = ClientMsg::GitCommit {
        session_id: "gs".into(),
        agent_id: Some("a1".into()),
        oid: agent.commits[0].oid.clone(),
    };
    let ServerMsg::GitCommit(info) = git_reply(&mut ws, commit).await else {
        panic!()
    };
    assert_eq!(info.message, "on the worktree");
    assert_eq!(info.files.len(), 1);
    assert_eq!(info.files[0].additions, Some(1));

    let ServerMsg::GitStatus(st) = git_reply(&mut ws, git_status_msg("gs", Some("a1"))).await
    else {
        panic!()
    };
    assert_eq!(st.branch.as_deref(), Some("wbranch"));
    assert_eq!(st.unstaged.len(), 1);
    assert!(st.untracked.is_empty());
    let ServerMsg::GitStatus(st) = git_reply(&mut ws, git_status_msg("gs", None)).await else {
        panic!()
    };
    assert_eq!(st.untracked.len(), 1);
    assert_eq!(st.untracked[0].path, "loose");

    let diff = git_diff_msg("gs", Some("a1"), GitDiffSource::Unstaged, None, "a");
    let ServerMsg::GitDiff(d) = git_reply(&mut ws, diff).await else {
        panic!()
    };
    assert_eq!(d.text, "@@ -1,2 +1,3 @@\n 1\n 2\n+3\n");
    assert_eq!(d.diff.path, "a");
    let diff = git_diff_msg("gs", None, GitDiffSource::Commit, Some(&one), "a");
    let ServerMsg::GitDiff(d) = git_reply(&mut ws, diff).await else {
        panic!()
    };
    assert_eq!(d.text, "@@ -0,0 +1 @@\n+1\n");

    let refusals = [
        (git_log_msg("nobody", None), "unknown_session"),
        (git_status_msg("gs", Some("nope")), "unknown_agent"),
        (git_log_msg("gs", Some("a2")), "no_folder"),
        (git_log_msg("gplain", None), "no_repo"),
        (git_status_msg("gplain", None), "no_repo"),
        (
            git_diff_msg("gs", None, GitDiffSource::Unstaged, None, "../a"),
            "bad_request",
        ),
        (
            ClientMsg::GitCommit {
                session_id: "gs".into(),
                agent_id: None,
                oid: "nothex".into(),
            },
            "bad_request",
        ),
    ];
    for (msg, reason) in refusals {
        let got = git_reply(&mut ws, msg).await;
        assert_eq!(git_reason(&got), Some(reason), "{got:?}");
    }
    let ServerMsg::GitLog(refused) = git_reply(&mut ws, git_log_msg("nobody", None)).await else {
        panic!()
    };
    assert_eq!(refused.session_id, "nobody");
    assert!(refused.commits.is_empty());
    hub.handle.stop().await;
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

    fn kill(&mut self, pid: u32) {
        let child = self.0.iter_mut().find(|c| c.id() == pid).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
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

/// The first `Locks` that `ok` accepts within `within`; other messages are skipped.
async fn locks_where(
    ws: &mut Ws,
    within: Duration,
    what: &str,
    ok: impl Fn(&claude_hub::protocol::LocksInfo) -> bool,
) -> claude_hub::protocol::LocksInfo {
    let end = Instant::now() + within;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let Ok(msg) = tokio::time::timeout(left, next_any(ws)).await else {
            panic!("no Locks with {what} within {within:?}");
        };
        if let ServerMsg::Locks(info) = msg
            && ok(&info)
        {
            return info;
        }
    }
}

fn machine_of(info: &claude_hub::protocol::LocksInfo) -> &claude_hub::protocol::LockResource {
    info.resources.iter().find(|r| r.name == "machine").unwrap()
}

#[tokio::test]
async fn locks_reach_clients_on_login_and_on_each_change_of_the_records() {
    use claude_hub::server::locks::LocksConfig;
    use claude_hub::server::{Options, serve_with};

    let dir = tempfile::tempdir().unwrap();
    let locks = dir.path().join("locks");
    let sessions = dir.path().join("sessions");
    std::fs::create_dir(&locks).unwrap();
    std::fs::create_dir(&sessions).unwrap();
    let socket = dir.path().join("mod.sock");
    let state_dir = dir.path().join("state");
    let handle = serve_with(
        config(&socket, &state_dir, Duration::from_secs(1)),
        Options {
            projects_dir: None,
            start: Default::default(),
            images_dir: None,
            backends: Vec::new(),
            usage: Default::default(),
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
    let hub = Hub {
        handle,
        socket,
        state_dir,
        _dir: dir,
    };
    let mut kids = Sleepers(vec![]);
    let (a, b, c) = (kids.spawn(), kids.spawn(), kids.spawn());
    let second = Duration::from_secs(1);

    let mut ws = connect(&hub).await;
    let first = locks_where(
        &mut ws,
        Duration::from_secs(5),
        "the login's reading",
        |_| true,
    )
    .await;
    assert_eq!(first.machine, "testbox");
    assert!(machine_of(&first).holders.is_empty() && first.landings.is_empty());

    // A holder.
    let started = Instant::now();
    write_lock_record(
        &locks,
        &format!("machine.lock.{a}.holder"),
        a,
        "w1",
        "--build cargo test",
        &[],
    );
    let info = locks_where(&mut ws, second, "the holder", |i| {
        !machine_of(i).holders.is_empty()
    })
    .await;
    assert!(started.elapsed() < second);
    let holder = &machine_of(&info).holders[0];
    assert_eq!((holder.pid, holder.mode.as_deref()), (a, Some("build")));
    assert_eq!(holder.session, "w1");

    // A waiter, which then takes the lock: its waiter record goes, then the old holder's.
    write_lock_record(
        &locks,
        &format!("machine.lock.{b}.waiter"),
        b,
        "w2",
        "--build y",
        &["2026-12-14 10:00:05"],
    );
    let info = locks_where(&mut ws, second, "the waiter", |i| {
        !machine_of(i).waiters.is_empty()
    })
    .await;
    assert_eq!(machine_of(&info).waiters[0].pid, b);
    assert_eq!(machine_of(&info).holders[0].pid, a);
    write_lock_record(
        &locks,
        &format!("machine.lock.{b}.holder"),
        b,
        "w2",
        "--build y",
        &[],
    );
    std::fs::remove_file(locks.join(format!("machine.lock.{b}.waiter"))).unwrap();
    std::fs::remove_file(locks.join(format!("machine.lock.{a}.holder"))).unwrap();
    let info = locks_where(&mut ws, second, "the waiter as holder", |i| {
        let m = machine_of(i);
        m.waiters.is_empty() && m.holders.len() == 1 && m.holders[0].pid == b
    })
    .await;
    assert!(info.landings.is_empty());

    // A holder whose process is gone is dropped though its file stays.
    kids.kill(b);
    locks_where(&mut ws, second * 2, "the dead holder dropped", |i| {
        machine_of(i).holders.is_empty()
    })
    .await;
    assert!(locks.join(format!("machine.lock.{b}.holder")).exists());

    // A landing changes step.
    let own = std::process::id();
    let land = |step: &str| {
        write_lock_record(
            &locks,
            &format!("land.{own}.run"),
            own,
            "lead",
            "workflow-land worktree-x",
            &["2026-12-14 10:01:00", "worktree-x", step],
        );
    };
    land("rebasing");
    let info = locks_where(&mut ws, second, "the landing", |i| !i.landings.is_empty()).await;
    assert_eq!(info.landings[0].step, "rebasing");
    land("checking");
    let info = locks_where(&mut ws, second, "the landing's next step", |i| {
        i.landings.first().is_some_and(|l| l.step == "checking")
    })
    .await;
    assert_eq!(info.landings[0].branch, "worktree-x");

    // A record from a child of the process whose session file names a session the hub knows.
    let (status, _) = post(&hub.socket, "/mod/hello", hello("sess-link"), true).await;
    assert_eq!(status, 200);
    std::fs::write(
        sessions.join(format!("{own}.json")),
        r#"{"sessionId":"sess-link"}"#,
    )
    .unwrap();
    write_lock_record(
        &locks,
        &format!("machine.lock.{c}.holder"),
        c,
        "unrelated",
        "--quiet sleep 3",
        &[],
    );
    let info = locks_where(&mut ws, second * 2, "the holder linked to a session", |i| {
        machine_of(i)
            .holders
            .first()
            .is_some_and(|h| h.session_id.as_deref() == Some("sess-link"))
    })
    .await;
    assert_eq!(machine_of(&info).holders[0].mode.as_deref(), Some("quiet"));

    // Nothing changes, so nothing is sent.
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Ok(msg) = tokio::time::timeout(Duration::from_millis(1000), next_any(&mut ws)).await {
        assert!(
            !matches!(msg, ServerMsg::Locks(_)),
            "an unchanged reading was sent: {msg:?}"
        );
    }
    hub.handle.stop().await;
}

/// Logs in with tungstenite's default limits, as clients built before 12-14 do.
async fn login_with_default_limits(
    hub: &Hub,
    device: &Device,
) -> tokio_tungstenite::WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>> {
    let tcp = TcpStream::connect(hub.addr()).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
    let tls = tokio_rustls::TlsConnector::from(client::client_config(hub.fingerprint()).unwrap())
        .connect(name, tcp)
        .await
        .unwrap();
    let (mut ws, _) = tokio_tungstenite::client_async(format!("wss://{}/ws", hub.addr()), tls)
        .await
        .unwrap();
    let auth = ClientMsg::Auth {
        token: device.token.clone(),
        resume: None,
    };
    ws.send(Message::text(serde_json::to_string(&auth).unwrap()))
        .await
        .unwrap();
    ws
}

#[tokio::test]
async fn a_snapshot_stays_under_the_old_frame_limit_however_many_rows_the_hub_holds() {
    let hub = start(Duration::from_secs(1)).await;
    let device = Device::new(&hub).await;
    post(&hub.socket, "/mod/hello", hello("big"), true).await;
    // 20 conversations of 100 rows of 9 kB: 18 MB, past the old clients' 16 MiB frame limit.
    let text = "x".repeat(9000);
    let mut at = 0;
    for agent in 0..20 {
        let id = format!("a{agent}");
        let mut events = vec![json!({"type": "agent", "id": id, "agent_type": "worker",
                                     "description": "d", "status": "completed"})];
        for n in 0..100 {
            at += 1;
            events.push(
                json!({"type": "row", "uuid": format!("{id}-{n}"), "agent_id": id,
                               "at_ms": at, "role": "assistant", "door": "transcript",
                               "blocks": [{"type": "text", "text": text}]}),
            );
        }
        let (status, reply) = post(
            &hub.socket,
            "/mod/events",
            json!({"session_id": "big", "events": events}),
            true,
        )
        .await;
        assert_eq!(status, 200, "{reply}");
    }

    let mut ws = login_with_default_limits(&hub, &device).await;
    let text = loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .expect("no message in 10 s")
            .expect("socket closed")
            .expect("a frame within the default limits");
        if let Message::Text(text) = frame
            && text.contains("\"type\":\"snapshot\"")
        {
            break text;
        }
    };
    assert!(text.len() < 4 << 20, "snapshot of {} bytes", text.len());
    let ServerMsg::Snapshot { sessions, .. } = serde_json::from_str(text.as_str()).unwrap() else {
        unreachable!();
    };
    let rows = &sessions[0].rows;
    assert!(rows.len() > 100 && rows.len() < 2000, "{} rows", rows.len());
    assert_eq!(rows.last().unwrap().uuid, "a19-99");
    hub.handle.stop().await;
}

async fn next_changed_items(ws: &mut Ws) -> Vec<claude_hub::protocol::QueueItem> {
    loop {
        if let ServerMsg::QueueChanged { items, .. } = next_msg(ws).await {
            return items;
        }
    }
}

fn files_post(key: &str, paths: &[&str]) -> Value {
    let files: Vec<Value> = paths.iter().map(|p| json!({"path": p})).collect();
    json!({"action": "post", "key": key, "kind": "done", "title": "t", "files": files})
}

fn store_files(hub: &Hub) -> Vec<String> {
    std::fs::read_dir(hub.state_dir.join("queue-files"))
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn files_are_copied_fetched_in_chunks_replaced_and_swept() {
    use claude_hub::protocol::FILE_CHUNK;
    use claude_hub::server::images::decode_base64;
    let hub = start(Duration::from_secs(1)).await;
    let src = tempfile::tempdir().unwrap();
    let big: Vec<u8> = (0..FILE_CHUNK * 2 + FILE_CHUNK / 2)
        .map(|i| (i % 253) as u8)
        .collect();
    std::fs::write(src.path().join("big.bin"), &big).unwrap();
    std::fs::write(src.path().join("pic.png"), b"\x89PNG small").unwrap();
    std::fs::create_dir(src.path().join("dir")).unwrap();
    let mut hello = queue_hello("sess-1", "git@h:u/r.git");
    hello["cwd"] = json!(src.path().to_str().unwrap());
    post(&hub.socket, "/mod/hello", hello, true).await;
    let mut device = Device::new(&hub).await;
    let (mut ws, _) = device.login(&hub, None).await;
    next_queue(&mut ws).await;

    // A relative path is taken against the session's cwd; an absolute one as it is.
    let abs = src.path().join("pic.png");
    let reply = review(
        &hub,
        "sess-1",
        files_post("k", &["big.bin", abs.to_str().unwrap()]),
    )
    .await;
    assert_eq!(reply["error"], json!(null), "{reply}");
    let files = reply["item"]["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["name"], json!("big.bin"));
    assert_eq!(files[0]["size"], json!(big.len()));
    assert_eq!(files[0]["media_type"], json!("application/octet-stream"));
    assert_eq!(files[1]["name"], json!("pic.png"));
    assert_eq!(files[1]["media_type"], json!("image/png"));
    let changed = next_changed_items(&mut ws).await;
    assert_eq!(changed[0].files.len(), 2);
    assert_eq!(changed[0].files[0].size, big.len() as u64);
    assert_eq!(store_files(&hub).len(), 2);

    let mut got = Vec::new();
    for offset in [0, FILE_CHUNK as u64, 2 * FILE_CHUNK as u64] {
        send(
            &mut ws,
            &ClientMsg::QueueFile {
                item_id: "q1".into(),
                index: 0,
                offset,
            },
        )
        .await;
        let chunk = loop {
            if let ServerMsg::QueueFile(c) = next_msg(&mut ws).await {
                break c;
            }
        };
        assert_eq!((chunk.offset, chunk.size), (offset, big.len() as u64));
        assert_eq!(
            chunk.file_id.as_deref(),
            Some(changed[0].files[0].id.as_str())
        );
        got.extend(decode_base64(&chunk.data.unwrap()).unwrap());
    }
    assert_eq!(got, big);
    send(
        &mut ws,
        &ClientMsg::QueueFile {
            item_id: "q1".into(),
            index: 5,
            offset: 0,
        },
    )
    .await;
    loop {
        if let ServerMsg::QueueFile(c) = next_msg(&mut ws).await {
            assert_eq!(c.reason.as_deref(), Some("unknown_file"));
            break;
        }
    }

    // Refusals leave the store as it was.
    for (path, error) in [("dir", "not_a_file"), ("nope.txt", "file_not_found")] {
        let reply = review(&hub, "sess-1", files_post("bad", &["pic.png", path])).await;
        assert_eq!(reply["error"], json!(error));
        assert_eq!(reply["known"], json!(true));
        assert_eq!(store_files(&hub).len(), 2);
    }

    // A post with the same key and no files drops the copies.
    let reply = review(&hub, "sess-1", files_post("k", &[])).await;
    assert_eq!(reply["item"]["files"], json!(null));
    assert!(store_files(&hub).is_empty());

    // The start-up sweep removes a copy no item names.
    let reply = review(&hub, "sess-1", files_post("k", &["pic.png"])).await;
    assert_eq!(reply["error"], json!(null));
    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;
    let stale = state_dir.join("queue-files").join("deadbeefdeadbeef");
    std::fs::write(&stale, b"x").unwrap();
    let hub = start_in(_dir, state_dir, Duration::from_secs(1)).await;
    assert_eq!(store_files(&hub).len(), 1);
    assert!(!stale.exists());
    hub.handle.stop().await;
}

async fn peer_pairing(hub: &Hub) -> Pairing {
    let (status, reply) = post(&hub.socket, "/admin/pair", json!({"peer": true}), true).await;
    assert_eq!(status, 200, "{reply}");
    let pairing = Pairing::parse(reply["payload"].as_str().unwrap()).unwrap();
    assert!(pairing.peer);
    pairing
}

/// Nothing arrives: no message, and no close either.
async fn silent(ws: &mut Ws) {
    let got = tokio::time::timeout(Duration::from_millis(500), ws.next()).await;
    assert!(got.is_err(), "{got:?}");
}

/// What a peer gets first after its `Welcome`, from a hub with no orchestrator.
async fn greeted(ws: &mut Ws) {
    let frame = PeerFrame::State {
        orchestrator: false,
    };
    assert_eq!(next_any(ws).await, ServerMsg::Peer { frame });
}

fn peer_message(text: &str) -> ClientMsg {
    ClientMsg::Peer {
        frame: PeerFrame::Message {
            id: "1".into(),
            text: text.into(),
        },
    }
}

#[tokio::test]
async fn a_peer_gets_the_welcome_and_its_messages_do_nothing() {
    let StartHub { hub, root, tools } = start_hub().await;
    let mut phone = connect(&hub).await;
    let (creds, connection) = client::pair(&peer_pairing(&hub).await, "mars")
        .await
        .unwrap();
    let mut peer = connection.ws;
    greeted(&mut peer).await;

    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;
    post(&hub.socket, "/mod/events", batch("sess-1"), true).await;
    let socket = hub.socket.clone();
    let held =
        tokio::spawn(async move { post(&socket, "/mod/ask", ask("sess-1", "q1"), true).await });
    next_question_msg(&mut phone).await;
    let note = json!({"session_id": "sess-1", "title": "t", "text": "x"});
    let (_, reply) = post(&hub.socket, "/mod/notify", note, true).await;
    assert_eq!(reply["devices"], 1, "the peer was counted: {reply}");
    silent(&mut peer).await;

    let prompt = Action::Prompt {
        text: "from the peer".into(),
        images: Vec::new(),
    };
    for msg in [
        command_msg("sess-1", "c1", prompt),
        answer_msg("q1", "Red"),
        ClientMsg::History {
            session_id: "sess-1".into(),
            agent_id: None,
            before: None,
            limit: None,
        },
        ClientMsg::Start {
            start_id: "s1".into(),
            root: root.display().to_string(),
            path: "proj".into(),
            model: None,
            agent: None,
            resume: None,
            backend: None,
        },
        ClientMsg::StartOrchestrator {
            start_id: "o1".into(),
        },
        ClientMsg::Usage,
        ClientMsg::Roots,
    ] {
        send(&mut peer, &msg).await;
    }
    silent(&mut peer).await;

    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(
        reply,
        json!({"known": true, "commands": []}),
        "a command got through"
    );
    assert!(!tools.join("tmux.log").exists(), "a start got through");
    send(&mut phone, &answer_msg("q1", "Blue")).await;
    let answered = loop {
        let msg = next_question_msg(&mut phone).await;
        if matches!(msg, ServerMsg::AnswerResult { .. }) {
            break msg;
        }
    };
    assert_eq!(
        accepted(&answered),
        (true, None),
        "the question was answered"
    );
    held.await.unwrap();

    // Logging in again with the token, resume and all, goes the same way.
    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    let resume = Some(Resume {
        run_id: connection.hub.run_id,
        seq: 0,
    });
    let token = creds.token;
    send(&mut ws, &ClientMsg::Auth { token, resume }).await;
    assert!(matches!(next_any(&mut ws).await, ServerMsg::Welcome { .. }));
    greeted(&mut ws).await;
    silent(&mut ws).await;
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_clients_peer_frame_is_ignored() {
    let hub = start(Duration::from_millis(300)).await;
    let mut ws = connect(&hub).await;
    post(
        &hub.socket,
        "/mod/hello",
        hello_runs_commands("sess-1"),
        true,
    )
    .await;
    send(&mut ws, &peer_message("hi")).await;
    send(&mut ws, &ClientMsg::Roots).await;
    loop {
        match next_msg(&mut ws).await {
            ServerMsg::Roots(_) => break,
            ServerMsg::Snapshot { .. } | ServerMsg::Event { .. } => {}
            other => panic!("the frame was answered: {other:?}"),
        }
    }
    let (_, reply) = post(
        &hub.socket,
        "/mod/poll",
        json!({"session_id": "sess-1"}),
        true,
    )
    .await;
    assert_eq!(reply, json!({"known": true, "commands": []}));
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_peer_is_revoked_or_replaced_and_its_name_is_a_machine_name() {
    let hub = start(Duration::from_secs(1)).await;
    let error = client::pair(&peer_pairing(&hub).await, "my laptop")
        .await
        .err()
        .unwrap();
    assert!(format!("{error:#}").contains("bad_name"), "{error:#}");

    let (old, first) = client::pair(&peer_pairing(&hub).await, "mars")
        .await
        .unwrap();
    let mut first = first.ws;
    greeted(&mut first).await;
    let (new, second) = client::pair(&peer_pairing(&hub).await, "mars")
        .await
        .unwrap();
    let mut second = second.ws;
    greeted(&mut second).await;
    assert_eq!(refused(&next_any(&mut first).await), "revoked");
    silent(&mut second).await;

    let (_, list) = request(&hub.socket, "GET", "/admin/clients", None, false).await;
    let clients = list["clients"].as_array().unwrap();
    assert_eq!(clients.len(), 1, "{list}");
    assert_eq!(clients[0]["id"], json!(new.device_id));
    assert_eq!(clients[0]["kind"], "peer");

    let mut ws = client::connect_one(&hub.addr(), hub.fingerprint())
        .await
        .unwrap();
    let auth = ClientMsg::Auth {
        token: old.token,
        resume: None,
    };
    send(&mut ws, &auth).await;
    assert_eq!(refused(&next_any(&mut ws).await), "bad_token");

    let revoke = json!({"id": new.device_id});
    let (_, reply) = post(&hub.socket, "/admin/revoke", revoke, true).await;
    assert_eq!(reply["revoked"], json!(true));
    assert_eq!(refused(&next_any(&mut second).await), "revoked");
    hub.handle.stop().await;
}

const TELL_AFTER: Duration = Duration::from_millis(500);

async fn start_telling(dir: tempfile::TempDir, state_dir: PathBuf, tell_after: Duration) -> Hub {
    let socket = dir.path().join("mod.sock");
    let mut config = config(&socket, &state_dir, Duration::from_secs(1));
    config.tell_after = tell_after;
    start_with(dir, config).await
}

/// A hub with `sess-1` of `h/u/r`, an action it posted per key, and a phone.
async fn telling_hub(tell_after: Duration, keys: &[&str]) -> (Hub, Ws) {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    let hub = start_telling(dir, state_dir, tell_after).await;
    let phone = connect(&hub).await;
    say_hello(&hub, "sess-1").await;
    for key in keys {
        post_item(&hub, "sess-1", key, "action", "do it").await;
    }
    (hub, phone)
}

async fn say_hello(hub: &Hub, session: &str) {
    let hello = queue_hello(session, "git@h:u/r.git");
    post(&hub.socket, "/mod/hello", hello, true).await;
}

async fn mark(phone: &mut Ws, item: &str, mark: claude_hub::protocol::QueueMark) {
    send(phone, &send_mark(item, mark)).await;
    let (_, accepted, ..) = next_queue_result(phone).await;
    assert!(accepted);
}

/// One poll: the commands waiting, or none once the hold has passed.
async fn polled(hub: &Hub, session: &str) -> Vec<Value> {
    let body = json!({ "session_id": session });
    let (_, reply) = post(&hub.socket, "/mod/poll", body, true).await;
    reply["commands"].as_array().unwrap().clone()
}

async fn end_session(hub: &Hub, session: &str) {
    let end = json!({"session_id": session, "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
}

/// The next prompt for the session, which must come alone, as (command id, text).
async fn told_prompt(hub: &Hub, session: &str) -> (String, String) {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut commands = polled(hub, session).await;
    while commands.is_empty() && Instant::now() < deadline {
        commands = polled(hub, session).await;
    }
    assert_eq!(commands.len(), 1, "{commands:?}");
    let id = commands[0]["command_id"].as_str().unwrap();
    assert!(id.starts_with("queue-done-q"), "{id}");
    (id.into(), commands[0]["text"].as_str().unwrap().into())
}

fn stored_tell(state_dir: &Path, index: usize) -> Value {
    let bytes = std::fs::read(state_dir.join("queue.json")).unwrap();
    let queue: Value = serde_json::from_slice(&bytes).unwrap();
    queue["items"][index]["tell"].clone()
}

const A_DONE: &str = "The user marked the review item a (\"title a\") done.";

#[tokio::test]
async fn done_marks_in_one_window_make_one_prompt_once() {
    use claude_hub::protocol::QueueMark;
    let (hub, mut phone) = telling_hub(TELL_AFTER, &["a", "b"]).await;
    end_session(&hub, "sess-1").await;
    mark(&mut phone, "q1", QueueMark::Done).await;
    mark(&mut phone, "q2", QueueMark::Done).await;
    say_hello(&hub, "sess-1").await;
    assert_eq!(
        told_prompt(&hub, "sess-1").await.1,
        "The user marked these review items done: a (\"title a\"), b (\"title b\")."
    );
    mark(&mut phone, "q1", QueueMark::Done).await;
    assert!(polled(&hub, "sess-1").await.is_empty());
    hub.handle.stop().await;
}

#[tokio::test]
async fn an_item_closed_or_posted_again_is_not_told() {
    use claude_hub::protocol::QueueMark;
    let (hub, mut phone) = telling_hub(TELL_AFTER, &["b", "c", "a"]).await;
    end_session(&hub, "sess-1").await;
    for item in ["q1", "q2", "q3"] {
        mark(&mut phone, item, QueueMark::Done).await;
    }
    review(&hub, "sess-1", json!({"action": "close", "key": "b"})).await;
    post_item(&hub, "sess-1", "c", "action", "again").await;
    say_hello(&hub, "sess-1").await;
    assert_eq!(told_prompt(&hub, "sess-1").await.1, A_DONE);
    hub.handle.stop().await;
}

#[tokio::test]
async fn seen_and_back_marks_tell_nothing() {
    use claude_hub::protocol::QueueMark;
    let (hub, mut phone) = telling_hub(TELL_AFTER, &["a"]).await;
    mark(&mut phone, "q1", QueueMark::Seen).await;
    mark(&mut phone, "q1", QueueMark::Back).await;
    assert!(polled(&hub, "sess-1").await.is_empty());
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_mark_with_no_live_session_reaches_the_next_one_of_the_project() {
    use claude_hub::protocol::QueueMark;
    let (hub, mut phone) = telling_hub(TELL_AFTER, &["a"]).await;
    let end = json!({"session_id": "sess-1", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    mark(&mut phone, "q1", QueueMark::Done).await;
    tokio::time::sleep(TELL_AFTER * 2).await;
    say_hello(&hub, "sess-2").await;
    assert_eq!(told_prompt(&hub, "sess-2").await.1, A_DONE);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_mark_survives_a_restart_and_is_told_once() {
    use claude_hub::protocol::QueueMark;
    let (hub, mut phone) = telling_hub(Duration::from_secs(60), &["a"]).await;
    mark(&mut phone, "q1", QueueMark::Done).await;
    // The hub waits out its window.
    assert!(polled(&hub, "sess-1").await.is_empty());
    drop(phone);
    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;

    let hub = start_telling(_dir, state_dir, TELL_AFTER).await;
    // Another session of the project is there first; the poster still gets it.
    say_hello(&hub, "sess-2").await;
    say_hello(&hub, "sess-1").await;
    let (id, text) = told_prompt(&hub, "sess-1").await;
    assert_eq!(text, A_DONE);
    command_result(&hub, &id, "done", None).await;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !stored_tell(&hub.state_dir, 0).is_null() {
        assert!(Instant::now() < deadline, "the mark is still to be told");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Hub {
        handle,
        state_dir,
        _dir,
        ..
    } = hub;
    handle.stop().await;

    let hub = start_telling(_dir, state_dir, TELL_AFTER).await;
    say_hello(&hub, "sess-1").await;
    assert!(polled(&hub, "sess-1").await.is_empty());
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_refused_prompt_is_not_sent_again_at_once_and_stays_untold() {
    use claude_hub::protocol::QueueMark;
    let (hub, mut phone) = telling_hub(TELL_AFTER, &["a"]).await;
    mark(&mut phone, "q1", QueueMark::Done).await;
    let (id, _) = told_prompt(&hub, "sess-1").await;
    command_result(&hub, &id, "refused", Some("nope")).await;
    assert!(polled(&hub, "sess-1").await.is_empty());
    assert_eq!(stored_tell(&hub.state_dir, 0)["sent"], json!(false));
    hub.handle.stop().await;
}

/// Two repos with a remote each, `a` and `b`, in one folder.
fn two_repos() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir(&path).unwrap();
        git_in(&path, &["init", "-q", "-b", "main"]);
        git_in(&path, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let url = format!("git@h:u/{name}.git");
        git_in(&path, &["remote", "add", "origin", &url]);
        path
    };
    let (a, b) = (repo("a"), repo("b"));
    (dir, a, b)
}

/// A hello from a shell in the repo at `shell`, as the mod words it.
fn hello_from(session: &str, shell: &Path) -> Value {
    let name = shell.file_name().unwrap().to_str().unwrap();
    let mut hello = queue_hello(session, &format!("git@h:u/{name}.git"));
    hello["cwd"] = json!(shell);
    hello["repo_root"] = json!(shell);
    hello
}

/// A transcript that began in `start` and went on in `then`, in the folder Claude Code would use.
fn transcript_from(dir: &Path, start: &Path, then: &Path) -> PathBuf {
    let folder: String = start
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let folder = dir.join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("s.jsonl");
    let lines = format!("{}\n{}\n", json!({ "cwd": start }), json!({ "cwd": then }));
    std::fs::write(&path, lines).unwrap();
    path
}

async fn posted_project(hub: &Hub, session: &str, key: &str) -> Value {
    post_item(hub, session, key, "action", "do it").await["item"]["project"].clone()
}

/// Posts, lists and marks done in a session that started in `a` and says hello from `b`.
async fn files_under_the_start(hello: Value, a: &Path, mut phone: Ws, hub: Hub) {
    post(&hub.socket, "/mod/hello", hello, true).await;
    let project = posted_project(&hub, "sess-1", "a").await;
    assert_eq!(project, json!({"id": "h/u/a", "name": "a", "path": a}));
    let list = review(&hub, "sess-1", json!({"action": "list"})).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    mark(&mut phone, "q1", claude_hub::protocol::QueueMark::Done).await;
    assert_eq!(told_prompt(&hub, "sess-1").await.1, A_DONE);
    hub.handle.stop().await;
}

async fn hub_and_phone() -> (Hub, Ws) {
    let (hub, phone) = telling_hub(TELL_AFTER, &[]).await;
    // `telling_hub` said hello as `sess-1` from nowhere; end it so the test's hello starts it.
    let end = json!({"session_id": "sess-1", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    (hub, phone)
}

#[tokio::test]
async fn an_old_mods_session_files_under_the_folder_its_transcript_began_in() {
    let (dir, a, b) = two_repos();
    let mut hello = hello_from("sess-1", &b);
    hello["transcript_path"] = json!(transcript_from(dir.path(), &a, &b));
    let (hub, phone) = hub_and_phone().await;
    files_under_the_start(hello, &a, phone, hub).await;
}

#[tokio::test]
async fn a_session_files_under_its_start_dir_wherever_its_shell_is() {
    let (_dir, a, b) = two_repos();
    let mut hello = hello_from("sess-1", &b);
    hello["start_dir"] = json!(a);
    let (hub, phone) = hub_and_phone().await;
    files_under_the_start(hello, &a, phone, hub).await;
}

#[tokio::test]
async fn a_start_in_a_worktree_counts_as_its_repo_even_once_it_is_gone() {
    let (_dir, a, b) = two_repos();
    let tree = a.join(".claude/worktrees/w");
    git_in(
        &a,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            tree.to_str().unwrap(),
        ],
    );
    let hub = start(Duration::from_secs(1)).await;
    for (session, gone) in [("here", false), ("gone", true)] {
        if gone {
            std::fs::remove_dir_all(&tree).unwrap();
        }
        let mut hello = hello_from(session, &b);
        hello["start_dir"] = json!(tree);
        post(&hub.socket, "/mod/hello", hello, true).await;
        let project = posted_project(&hub, session, session).await;
        assert_eq!(project, json!({"id": "h/u/a", "name": "a", "path": a}));
    }
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_mark_reaches_another_session_that_started_in_the_project() {
    let (_dir, a, b) = two_repos();
    let (hub, mut phone) = hub_and_phone().await;
    for session in ["sess-1", "sess-2"] {
        let mut hello = hello_from(session, &b);
        hello["start_dir"] = json!(a);
        post(&hub.socket, "/mod/hello", hello, true).await;
    }
    posted_project(&hub, "sess-1", "a").await;
    let end = json!({"session_id": "sess-1", "events": [{"type": "end"}]});
    post(&hub.socket, "/mod/events", end, true).await;
    mark(&mut phone, "q1", claude_hub::protocol::QueueMark::Done).await;
    assert_eq!(told_prompt(&hub, "sess-2").await.1, A_DONE);
    hub.handle.stop().await;
}

#[tokio::test]
async fn a_start_outside_any_repo_is_its_own_project() {
    let (dir, _a, b) = two_repos();
    let plain = dir.path().canonicalize().unwrap().join("plain");
    std::fs::create_dir(&plain).unwrap();
    let hub = start(Duration::from_secs(1)).await;
    let mut hello = hello_from("sess-1", &b);
    hello["start_dir"] = json!(plain);
    post(&hub.socket, "/mod/hello", hello, true).await;
    let project = posted_project(&hub, "sess-1", "a").await;
    let id = format!("path:testbox:{}", plain.display());
    assert_eq!(project, json!({"id": id, "name": "plain", "path": plain}));
    hub.handle.stop().await;
}
