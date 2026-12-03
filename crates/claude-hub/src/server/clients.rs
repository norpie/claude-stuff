//! The clients' side: a TLS listener and, per connection, the WebSocket protocol. The client speaks
//! first (`pair` or `auth`); the hub says nothing before that, and drops a connection that sends
//! nothing within `Config::first_message_timeout`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

use super::{Shared, now_ms, short};
use crate::protocol::{ClientMsg, Resume, ServerMsg};
use crate::state::Numbered;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

type Ws = WebSocketStream<TlsStream<TcpStream>>;

/// `closing` turns true when the hub stops: connections still in their handshake are dropped and
/// logged-in ones get a close frame.
pub(super) async fn accept_loop(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    sh: Arc<Shared>,
    closing: watch::Receiver<bool>,
) {
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                eprintln!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let acceptor = acceptor.clone();
        let sh = sh.clone();
        let mut closing = closing.clone();
        tokio::spawn(async move {
            let handshake = async {
                let tls = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp))
                    .await
                    .ok()?
                    .ok()?;
                let upgrade = tokio_tungstenite::accept_hdr_async(tls, only_ws);
                tokio::time::timeout(HANDSHAKE_TIMEOUT, upgrade)
                    .await
                    .ok()?
                    .ok()
            };
            let ws = tokio::select! {
                ws = handshake => ws,
                true = stopping(&mut closing) => None,
            };
            if let Some(ws) = ws {
                session(ws, peer, sh, closing).await;
            }
        });
    }
}

/// True once the hub is stopping; false if it was dropped without `stop`.
async fn stopping(closing: &mut watch::Receiver<bool>) -> bool {
    closing.wait_for(|c| *c).await.is_ok()
}

// The callback signature is fixed by tungstenite.
#[allow(clippy::result_large_err)]
fn only_ws(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    if request.uri().path() == "/ws" {
        return Ok(response);
    }
    let mut refusal = ErrorResponse::new(Some("not found".to_string()));
    *refusal.status_mut() = StatusCode::NOT_FOUND;
    Err(refusal)
}

async fn send(ws: &mut Ws, msg: &ServerMsg) -> bool {
    match serde_json::to_string(msg) {
        Ok(text) => ws.send(Message::text(text)).await.is_ok(),
        Err(_) => false,
    }
}

async fn refuse(ws: &mut Ws, reason: &str) {
    let msg = ServerMsg::Refused {
        reason: reason.to_string(),
    };
    send(ws, &msg).await;
    let _ = ws.close(None).await;
}

/// `None`: nothing usable arrived (silence, a close or an error). `Some(Err)`: a malformed message.
async fn first_message(ws: &mut Ws, timeout: Duration) -> Option<Result<ClientMsg, ()>> {
    let read = async {
        while let Some(frame) = ws.next().await {
            match frame.ok()? {
                Message::Text(text) => {
                    return Some(serde_json::from_str(text.as_str()).map_err(|_| ()));
                }
                Message::Close(_) => return None,
                Message::Binary(_) => return Some(Err(())),
                _ => {}
            }
        }
        None
    };
    tokio::time::timeout(timeout, read).await.ok().flatten()
}

/// Counts an authenticated connection and, when dropped, records when the device was last seen.
struct Connection {
    sh: Arc<Shared>,
    device_id: String,
    name: String,
    addr: String,
}

impl Connection {
    fn new(sh: Arc<Shared>, device_id: String, name: String, addr: String) -> Connection {
        *sh.connected().entry(device_id.clone()).or_insert(0) += 1;
        Connection {
            sh,
            device_id,
            name,
            addr,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        {
            let mut connected = self.sh.connected();
            if let Some(count) = connected.get_mut(&self.device_id) {
                *count -= 1;
                if *count == 0 {
                    connected.remove(&self.device_id);
                }
            }
        }
        {
            let mut devices = self.sh.devices();
            if devices.seen(&self.device_id, &self.addr, now_ms())
                && let Err(e) = devices.save(&self.sh.devices_path)
            {
                eprintln!("can't save the client list: {e:#}");
            }
        }
        eprintln!(
            "client gone {} ({}) {}",
            short(&self.device_id),
            self.name,
            self.addr
        );
    }
}

struct Login {
    device_id: String,
    token: String,
    name: String,
}

/// Runs the login against the device list and saves the list before returning, so a crash after
/// the `Welcome` is sent can't lose the new token.
fn log_in(sh: &Shared, first: ClientMsg, addr: &str) -> Result<Login, &'static str> {
    let now = now_ms();
    let mut devices = sh.devices();
    let (device_id, token) = match first {
        ClientMsg::Pair { code, name } => devices.pair(&code, &name, addr, now),
        ClientMsg::Auth { token, .. } => devices.auth(&token, addr, now),
        ClientMsg::Answer { .. } => return Err("bad_message"),
    }
    .map_err(|r| r.as_str())?;
    if let Err(e) = devices.save(&sh.devices_path) {
        eprintln!("can't save the client list: {e:#}");
        // A device that was never saved would be lost by a restart: undo it and let the user retry.
        devices.revoke(&device_id);
        return Err("server_error");
    }
    let name = devices
        .list()
        .iter()
        .find(|d| d.id == device_id)
        .map(|d| d.name.clone())
        .unwrap_or_default();
    Ok(Login {
        device_id,
        token,
        name,
    })
}

/// What a client gets after `Welcome`: a replay when it can have one, else a snapshot. Taken under
/// the state lock together with the subscription, so no event is lost or repeated.
fn catch_up(
    sh: &Shared,
    resume: Option<Resume>,
) -> (Vec<ServerMsg>, broadcast::Receiver<Numbered>, u64, String) {
    let state = sh.state();
    let rx = sh.tx.subscribe();
    let seq = state.seq();
    if let Some(resume) = resume
        && resume.run_id == sh.hub.run_id
        && let Some(events) = state.events_since(resume.seq)
    {
        let mut msgs = vec![ServerMsg::Resumed {
            from_seq: resume.seq,
            seq,
        }];
        msgs.extend(
            events
                .into_iter()
                .map(|(seq, event)| ServerMsg::Event { seq, event }),
        );
        return (msgs, rx, seq, format!("resumed from {}", resume.seq));
    }
    (vec![state.snapshot()], rx, seq, "snapshot".to_string())
}

/// A message after the login. Anything but an answer is ignored, so a newer client's messages
/// don't end the connection.
fn handle(sh: &Shared, text: &str, device_name: &str) -> Option<ServerMsg> {
    let Ok(ClientMsg::Answer {
        session_id,
        question_id,
        answers,
    }) = serde_json::from_str(text)
    else {
        return None;
    };
    let result = {
        let mut state = sh.state();
        state
            .answer(&session_id, &question_id, answers, device_name)
            .map(|out| sh.publish(out))
    };
    if let Err(e) = result {
        eprintln!(
            "answer to {question_id} from {device_name} refused: {}",
            e.as_str()
        );
    }
    Some(ServerMsg::AnswerResult {
        session_id,
        question_id,
        accepted: result.is_ok(),
        reason: result.err().map(|e| e.as_str().to_string()),
    })
}

fn snapshot_and_subscribe(sh: &Shared) -> (ServerMsg, broadcast::Receiver<Numbered>, u64) {
    let state = sh.state();
    (state.snapshot(), sh.tx.subscribe(), state.seq())
}

async fn session(
    mut ws: Ws,
    peer: SocketAddr,
    sh: Arc<Shared>,
    mut closing: watch::Receiver<bool>,
) {
    let addr = peer.to_string();
    let first = tokio::select! {
        first = first_message(&mut ws, sh.first_message_timeout) => first,
        true = stopping(&mut closing) => None,
    };
    let Some(first) = first else {
        return;
    };
    let Ok(first) = first else {
        eprintln!("refused bad_message {addr}");
        refuse(&mut ws, "bad_message").await;
        return;
    };
    let resume = match &first {
        ClientMsg::Auth { resume, .. } => resume.clone(),
        ClientMsg::Pair { .. } | ClientMsg::Answer { .. } => None,
    };
    let paired = matches!(first, ClientMsg::Pair { .. });

    // Before the login, so a revocation that lands right after it is not missed.
    let mut revoked = sh.revoked.subscribe();
    let login = match log_in(&sh, first, &addr) {
        Ok(login) => login,
        Err(reason) => {
            eprintln!("refused {reason} {addr}");
            if reason.starts_with("bad_") {
                tokio::time::sleep(sh.refuse_delay).await;
            }
            refuse(&mut ws, reason).await;
            return;
        }
    };
    let Login {
        device_id,
        token,
        name,
    } = login;
    if paired {
        eprintln!("paired {name} ({})", short(&device_id));
    }

    let guard = Connection::new(sh.clone(), device_id.clone(), name.clone(), addr.clone());
    let (initial, mut rx, mut last, how) = catch_up(&sh, resume);
    let welcome = ServerMsg::Welcome {
        device_id: device_id.clone(),
        token,
        hub: sh.hub.clone(),
        addresses: sh.addresses(),
    };
    if !send(&mut ws, &welcome).await {
        return;
    }
    eprintln!(
        "client connected {} ({name}) {addr}, {how}",
        short(&device_id)
    );
    for msg in &initial {
        if !send(&mut ws, msg).await {
            return;
        }
    }

    loop {
        tokio::select! {
            incoming = ws.next() => match incoming {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                Some(Ok(Message::Text(text))) => {
                    if let Some(reply) = handle(&sh, text.as_str(), &name)
                        && !send(&mut ws, &reply).await
                    {
                        break;
                    }
                }
                Some(Ok(_)) => {}
            },
            event = rx.recv() => match event {
                Ok((seq, event)) => {
                    // After a lag the receiver may still hold events the new snapshot covers.
                    if seq > last {
                        last = seq;
                        if !send(&mut ws, &ServerMsg::Event { seq, event }).await {
                            break;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let (snapshot, fresh, seq) = snapshot_and_subscribe(&sh);
                    rx = fresh;
                    last = seq;
                    if !send(&mut ws, &snapshot).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            true = stopping(&mut closing) => {
                let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
                break;
            }
            gone = revoked.recv() => {
                let this_one = match gone {
                    Ok(id) => id == device_id,
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        !sh.devices().list().iter().any(|d| d.id == device_id)
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                if this_one {
                    refuse(&mut ws, "revoked").await;
                    break;
                }
            }
        }
    }
    drop(guard);
}
