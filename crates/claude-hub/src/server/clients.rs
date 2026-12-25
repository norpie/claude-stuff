//! The clients' side: a TLS listener and, per connection, the WebSocket protocol. The client speaks
//! first (`pair` or `auth`); the hub says nothing before that, and drops a connection that sends
//! nothing within `Config::first_message_timeout`.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio::time::Instant;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use super::backend::{Choices, claude};
use super::devices::{DeviceKind, Refusal};
use super::git::{self, GitError};
use super::{Shared, images, now_ms, peers, projects, queue_files, short, start};
use crate::history::{self, Page};
use crate::protocol::{
    Action, BackendOptions, ClientMsg, CommandInfo, CommandStatus, GitCommitInfo, GitDiffRef,
    GitDiffText, GitLogPage, GitStatusInfo, HistoryPage, ImageData, QueueAnswer, QueueKind,
    QueueList, QueueMark, Resume, ServerMsg, SlashCommandList, StartOptions,
};
use crate::state::Numbered;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// History pages and folder reads one connection may have running at once; more wait their turn.
const HISTORY_READS: usize = 2;
/// How long a backend has to say which models it takes.
const CHOICES_WAIT: Duration = Duration::from_secs(5);
/// A prompt is one frame: its four 5 MiB images are 26.7 MiB in base64, more than tungstenite's
/// default of 16 MiB.
const MAX_FRAME: usize = 32 << 20;

type Ws = WebSocketStream<TlsStream<TcpStream>>;

/// `closing` turns true when the hub stops: connections still in their handshake are dropped and
/// logged-in ones get a close frame.
pub(super) async fn accept_loop(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    sh: Arc<Shared>,
    closing: watch::Receiver<bool>,
) {
    let mut accepted = 0;
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                eprintln!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        accepted += 1;
        let connection = accepted;
        let acceptor = acceptor.clone();
        let sh = sh.clone();
        let mut closing = closing.clone();
        tokio::spawn(async move {
            let handshake = async {
                let tls = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp))
                    .await
                    .ok()?
                    .ok()?;
                let config = WebSocketConfig::default().max_frame_size(Some(MAX_FRAME));
                let upgrade =
                    tokio_tungstenite::accept_hdr_async_with_config(tls, only_ws, Some(config));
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
                session(ws, peer, connection, sh, closing).await;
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
        Ok(text) => {
            if matches!(msg, ServerMsg::Snapshot { .. }) {
                eprintln!("snapshot of {} bytes", text.len());
            }
            ws.send(Message::text(text)).await.is_ok()
        }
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
    kind: DeviceKind,
}

enum LoginError {
    /// Answered with the reason, which is final for the client.
    Refused(&'static str),
    /// Closed without an answer: the client tries again with the token it holds.
    Dropped(&'static str),
}

/// Runs the login against the device list and saves the list before returning, so a crash after
/// the `Welcome` is sent can't lose the new token.
fn log_in(sh: &Shared, first: ClientMsg, connection: u64, addr: &str) -> Result<Login, LoginError> {
    let now = now_ms();
    let pairing = matches!(first, ClientMsg::Pair { .. });
    let mut devices = sh.devices();
    let before = devices.list().to_vec();
    let (device_id, token) = match first {
        ClientMsg::Pair { code, name } => devices.pair(&code, &name, addr, now),
        ClientMsg::Auth { token, .. } => devices.auth(&token, connection, addr, now),
        ClientMsg::Answer { .. }
        | ClientMsg::Command { .. }
        | ClientMsg::History { .. }
        | ClientMsg::Roots
        | ClientMsg::Folder { .. }
        | ClientMsg::CreateFolder { .. }
        | ClientMsg::Start { .. }
        | ClientMsg::StartOrchestrator { .. }
        | ClientMsg::Projects
        | ClientMsg::ProjectSessions { .. }
        | ClientMsg::SlashCommands { .. }
        | ClientMsg::Image { .. }
        | ClientMsg::Watch { .. }
        | ClientMsg::Opened { .. }
        | ClientMsg::QueueMark { .. }
        | ClientMsg::QueueOpened
        | ClientMsg::QueueFile { .. }
        | ClientMsg::QueueAnswer { .. }
        | ClientMsg::GitLog { .. }
        | ClientMsg::GitCommit { .. }
        | ClientMsg::GitStatus { .. }
        | ClientMsg::GitDiff(_)
        | ClientMsg::Usage
        | ClientMsg::ToolImage(_)
        | ClientMsg::Peer { .. } => {
            return Err(LoginError::Refused("bad_message"));
        }
    }
    .map_err(|refusal| match refusal {
        Refusal::Superseded => LoginError::Dropped(refusal.as_str()),
        Refusal::BadCode | Refusal::BadToken | Refusal::BadName => {
            LoginError::Refused(refusal.as_str())
        }
    })?;
    if let Err(e) = devices.save(&sh.devices_path) {
        eprintln!("can't save the client list: {e:#}");
        // A restart would lose what was never saved: undo it and let the client or the user retry.
        devices.restore(before);
        return Err(if pairing {
            LoginError::Refused("server_error")
        } else {
            LoginError::Dropped("server_error")
        });
    }
    // Pairing a peer drops the earlier one of its name, whose connection has to end.
    for old in before {
        if !devices.list().iter().any(|d| d.id == old.id) {
            let _ = sh.revoked.send(old.id.clone());
            eprintln!("replaced {} ({})", old.name, short(&old.id));
        }
    }
    let Some(device) = devices.list().iter().find(|d| d.id == device_id) else {
        return Err(LoginError::Dropped("server_error"));
    };
    Ok(Login {
        name: device.name.clone(),
        kind: device.kind,
        device_id,
        token,
    })
}

struct CatchUp {
    msgs: Vec<ServerMsg>,
    rx: broadcast::Receiver<Numbered>,
    commands: broadcast::Receiver<CommandInfo>,
    queue: broadcast::Receiver<ServerMsg>,
    seq: u64,
    how: String,
}

/// What a client gets after `Welcome`: a replay when it can have one, else a snapshot, then the
/// recent commands and the review queue. Taken under the state and queue locks together with the
/// subscriptions, so no event, command or queue change is lost or repeated.
fn catch_up(sh: &Shared, device_id: &str, resume: Option<Resume>) -> CatchUp {
    let state = sh.state();
    let queue = sh.queue();
    let queue_rx = sh.queue_tx.subscribe();
    let commands = sh.commands_tx.subscribe();
    let recent = state
        .recent_commands(now_ms())
        .into_iter()
        .map(ServerMsg::Command);
    let (msgs, rx, seq, how) = events_catch_up(sh, &state, device_id, resume);
    let watching = ServerMsg::Watching {
        session_ids: state.watching(device_id),
    };
    CatchUp {
        msgs: msgs
            .into_iter()
            .chain(recent)
            .chain(std::iter::once(watching))
            .chain(std::iter::once(queue_list(&queue)))
            .collect(),
        rx,
        commands,
        queue: queue_rx,
        seq,
        how,
    }
}

fn queue_list(queue: &super::queue::Queue) -> ServerMsg {
    ServerMsg::Queue(QueueList {
        items: queue.items(),
        last_opened_ms: queue.last_opened_ms(),
    })
}

fn events_catch_up(
    sh: &Shared,
    state: &crate::state::State,
    device_id: &str,
    resume: Option<Resume>,
) -> (Vec<ServerMsg>, broadcast::Receiver<Numbered>, u64, String) {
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
                .filter(|(_, event)| is_for(event, device_id))
                .map(|(seq, event)| ServerMsg::Event { seq, event }),
        );
        return (msgs, rx, seq, format!("resumed from {}", resume.seq));
    }
    (
        vec![state.snapshot_for(device_id)],
        rx,
        seq,
        "snapshot".to_string(),
    )
}

/// Whether a device gets the event: a notification only when it is for that device.
fn is_for(event: &crate::protocol::Event, device_id: &str) -> bool {
    !matches!(event, crate::protocol::Event::Notification(n) if !n.is_for(device_id))
}

/// The device a message came from.
struct Device<'a> {
    id: &'a str,
    name: &'a str,
}

/// Where a connection's replies that take a while (history pages, folders) come back to it.
struct Later {
    replies: mpsc::Sender<ServerMsg>,
    reads: Arc<Semaphore>,
}

/// A message after the login; what to answer the sender alone. A message it doesn't know is
/// ignored, so a newer client's messages don't end the connection.
fn handle(sh: &Arc<Shared>, text: &str, device: &Device<'_>, later: &Later) -> Option<ServerMsg> {
    let device_name = device.name;
    match serde_json::from_str(text) {
        Ok(ClientMsg::History {
            session_id,
            agent_id,
            before,
            limit,
        }) => {
            let sh = sh.clone();
            let replies = later.replies.clone();
            let reads = later.reads.clone();
            tokio::spawn(async move {
                let Ok(_permit) = reads.acquire_owned().await else {
                    return;
                };
                let page = history_page(sh, session_id, agent_id, before, limit).await;
                let _ = replies.send(ServerMsg::History(page)).await;
            });
            None
        }
        Ok(ClientMsg::Answer {
            session_id,
            question_id,
            answers,
        }) => Some(answer(sh, session_id, question_id, answers, device_name)),
        Ok(ClientMsg::Command {
            session_id,
            command_id,
            action,
        }) => {
            if matches!(&action, Action::Prompt { images, .. } if !images.is_empty()) {
                later.command_with_images(sh, session_id, command_id, action, device);
                None
            } else {
                command(sh, session_id, command_id, action, device)
            }
        }
        Ok(ClientMsg::GitLog {
            session_id,
            agent_id,
            skip,
            tips,
            limit,
        }) => {
            later.blocking(sh, move |sh| {
                git_log(sh, session_id, agent_id, skip, tips, limit)
            });
            None
        }
        Ok(ClientMsg::GitCommit {
            session_id,
            agent_id,
            oid,
        }) => {
            later.blocking(sh, move |sh| git_commit(sh, session_id, agent_id, oid));
            None
        }
        Ok(ClientMsg::GitStatus {
            session_id,
            agent_id,
        }) => {
            later.blocking(sh, move |sh| git_status(sh, session_id, agent_id));
            None
        }
        Ok(ClientMsg::GitDiff(req)) => {
            later.blocking(sh, move |sh| git_diff(sh, req));
            None
        }
        Ok(ClientMsg::Roots) if sh.backends.len() == 1 => {
            Some(ServerMsg::Roots(sh.start.options()))
        }
        Ok(ClientMsg::Roots) => {
            later.run(
                sh,
                |sh| async move { Some(ServerMsg::Roots(roots(&sh).await)) },
            );
            None
        }
        Ok(ClientMsg::Folder { root, path }) => {
            later.blocking(sh, move |sh| {
                ServerMsg::Folder(start::listing(&sh.start, root, path))
            });
            None
        }
        Ok(ClientMsg::CreateFolder { root, path, name }) => {
            later.blocking(sh, move |sh| {
                ServerMsg::FolderCreated(start::create_folder(&sh.start, root, path, name))
            });
            None
        }
        Ok(ClientMsg::Start {
            start_id,
            root,
            path,
            model,
            agent,
            resume,
            backend,
        }) => {
            let asked = start::Request {
                start_id,
                root,
                path,
                model,
                agent,
                resume,
                backend,
                orchestrator: false,
            };
            start::request(sh, asked, device_name).map(ServerMsg::Start)
        }
        Ok(ClientMsg::StartOrchestrator { start_id }) => {
            let asked = start::Request::orchestrator(&sh.start, start_id);
            start::request(sh, asked, device_name).map(ServerMsg::Start)
        }
        Ok(ClientMsg::Projects) => {
            later.run(sh, |sh| async move {
                projects::list(sh).await.map(ServerMsg::Projects)
            });
            None
        }
        Ok(ClientMsg::ProjectSessions { root, path }) => {
            later.run(sh, |sh| async move {
                projects::sessions(sh, root, path)
                    .await
                    .map(ServerMsg::ProjectSessions)
            });
            None
        }
        Ok(ClientMsg::SlashCommands { session_id }) => {
            let found = sh
                .state()
                .slash_commands(&session_id)
                .map(|c| c.map(<[_]>::to_vec));
            let (commands, reason) = match found {
                Ok(Some(commands)) => (commands, None),
                Ok(None) => (Vec::new(), Some("unsupported")),
                Err(_) => (Vec::new(), Some("unknown_session")),
            };
            Some(ServerMsg::SlashCommands(SlashCommandList {
                session_id,
                commands,
                reason: reason.map(str::to_string),
            }))
        }
        Ok(ClientMsg::Image { path }) => {
            later.blocking(sh, move |sh| {
                let (media_type, data, reason) = match images::load(&sh.images_dir, &path) {
                    Ok((media_type, bytes)) => (
                        Some(media_type.to_string()),
                        Some(images::encode_base64(&bytes)),
                        None,
                    ),
                    Err(reason) => (None, None, Some(reason.to_string())),
                };
                ServerMsg::Image(ImageData {
                    path,
                    media_type,
                    data,
                    reason,
                    tool: None,
                })
            });
            None
        }
        Ok(ClientMsg::ToolImage(tool)) => {
            later.run(sh, |sh| async move {
                let began = std::time::Instant::now();
                let mut found = Err("unknown_session");
                for backend in sh.readers(&tool.session_id) {
                    found = backend.tool_image(&tool).await;
                    if !matches!(found, Err("unknown_session")) {
                        break;
                    }
                }
                let took = began.elapsed().as_millis();
                let what = format!(
                    "tool image {}{} {}[{}]",
                    short(&tool.session_id),
                    tool.agent_id
                        .as_deref()
                        .map(|a| format!(" agent {}", short(a)))
                        .unwrap_or_default(),
                    short(&tool.tool_use_id),
                    tool.index
                );
                let (media_type, data, reason) = match found {
                    Ok((media_type, bytes)) => {
                        eprintln!("{what}: {media_type}, {} bytes in {took} ms", bytes.len());
                        (Some(media_type), Some(images::encode_base64(&bytes)), None)
                    }
                    Err(reason) => {
                        eprintln!("{what}: {reason} in {took} ms");
                        (None, None, Some(reason.to_string()))
                    }
                };
                Some(ServerMsg::Image(ImageData {
                    path: String::new(),
                    media_type,
                    data,
                    reason,
                    tool: Some(tool),
                }))
            });
            None
        }
        Ok(ClientMsg::Usage) => Some(ServerMsg::Usage(sh.usage.borrow().clone())),
        Ok(ClientMsg::Watch { session_id, watch }) => {
            let mut state = sh.state();
            let session_ids = state.watch(device.id, &session_id, watch);
            sh.save_watches(&mut state);
            Some(ServerMsg::Watching { session_ids })
        }
        Ok(ClientMsg::Opened { session_id }) => {
            let mut state = sh.state();
            if let Ok(out) = state.opened(&session_id, now_ms()) {
                sh.publish(out);
            }
            None
        }
        Ok(ClientMsg::QueueMark { item_id, mark }) => {
            Some(queue_mark(sh, item_id, mark, device_name))
        }
        Ok(ClientMsg::QueueFile {
            item_id,
            index,
            offset,
        }) => {
            later.blocking(sh, move |sh| {
                let item = sh.queue().get(&item_id);
                ServerMsg::QueueFile(queue_files::chunk_for(
                    &sh.queue_files_dir,
                    &item_id,
                    item.as_ref(),
                    index,
                    offset,
                ))
            });
            None
        }
        Ok(ClientMsg::QueueOpened) => {
            let _state = sh.state();
            let mut queue = sh.queue();
            queue.opened(now_ms());
            eprintln!("queue opened by {device_name}");
            sh.publish_queue(&queue, Vec::new(), Vec::new());
            None
        }
        Ok(ClientMsg::QueueAnswer { item_id, text }) => {
            Some(queue_answer(sh, item_id, text, device_name))
        }
        _ => None,
    }
}

fn queue_result(item_id: String, refused: Option<&str>, session_id: Option<String>) -> ServerMsg {
    ServerMsg::QueueResult {
        item_id,
        accepted: refused.is_none(),
        reason: refused.map(str::to_string),
        session_id,
    }
}

fn queue_mark(sh: &Shared, item_id: String, mark: QueueMark, device_name: &str) -> ServerMsg {
    let now = now_ms();
    let mut state = sh.state();
    let mut queue = sh.queue();
    match queue.mark(&item_id, mark, device_name, now) {
        Ok(item) => {
            let what = match mark {
                QueueMark::Seen => "seen",
                QueueMark::Back => "back",
                QueueMark::Done => "done",
            };
            eprintln!("queue {} {what} by {device_name}", item.id);
            if mark != QueueMark::Back {
                let out = state.review_withdraw(&item.id, "seen");
                sh.publish(out);
            }
            sh.publish_queue(&queue, vec![item], Vec::new());
            queue_result(item_id, None, None)
        }
        Err(e) => {
            eprintln!(
                "queue {item_id} mark from {device_name} refused: {}",
                e.as_str()
            );
            queue_result(item_id, Some(e.as_str()), None)
        }
    }
}

/// Sends the answer to a decision to a session of its project as a prompt and keeps it on the item.
fn queue_answer(sh: &Shared, item_id: String, text: String, device_name: &str) -> ServerMsg {
    let now = now_ms();
    let mut state = sh.state();
    let mut queue = sh.queue();
    let refuse = |item_id: String, reason: &str| {
        eprintln!("queue {item_id} answer from {device_name} refused: {reason}");
        queue_result(item_id, Some(reason), None)
    };
    let Some(item) = queue.get(&item_id) else {
        return refuse(item_id, "unknown_item");
    };
    let text = text.trim().to_string();
    if item.kind != QueueKind::Decision {
        return refuse(item_id, "not_decision");
    }
    if text.is_empty() || text.chars().count() > 4000 {
        return refuse(item_id, "bad_answer");
    }
    let Some(target) = state.answer_target(&item.project.id, &item.session_id) else {
        return refuse(item_id, "no_session");
    };
    let prompt = format!(
        "The user answered your review item {} (\"{}\"): {text}",
        item.key, item.title
    );
    let action = Action::Prompt {
        text: prompt,
        images: Vec::new(),
    };
    let command_id = format!("queue-{item_id}-{now}");
    match state.command(&target, &command_id, action, device_name, now) {
        Ok((sent, _)) if sent.status != CommandStatus::Refused => {}
        Ok((sent, _)) => {
            let reason = sent.reason.unwrap_or_else(|| "refused".to_string());
            sh.publish_commands(&mut state);
            return refuse(item_id, &reason);
        }
        Err(e) => return refuse(item_id, e.as_str()),
    }
    sh.publish_commands(&mut state);
    let answer = QueueAnswer {
        text,
        by: device_name.to_string(),
        at_ms: now,
        session_id: Some(target.clone()),
    };
    match queue.set_answer(&item_id, answer, now) {
        Ok(item) => {
            eprintln!(
                "queue {} answered by {device_name} to {}",
                item.id,
                short(&target)
            );
            let out = state.review_withdraw(&item.id, "seen");
            sh.publish(out);
            sh.publish_queue(&queue, vec![item], Vec::new());
            queue_result(item_id, None, Some(target))
        }
        Err(e) => refuse(item_id, e.as_str()),
    }
}

impl Later {
    /// A prompt with images: they are checked and written on a blocking thread, then the command
    /// goes on as any other. A refused image answers the sender as a refused command, without the
    /// image data.
    fn command_with_images(
        &self,
        sh: &Arc<Shared>,
        session_id: String,
        command_id: String,
        action: Action,
        device: &Device<'_>,
    ) {
        let sh = sh.clone();
        let replies = self.replies.clone();
        let reads = self.reads.clone();
        let device_name = device.name.to_string();
        let device_id = device.id.to_string();
        tokio::spawn(async move {
            let Ok(_permit) = reads.acquire_owned().await else {
                return;
            };
            let Action::Prompt { text, images } = action else {
                return;
            };
            let dir = sh.images_dir.clone();
            let id = command_id.clone();
            let stored = tokio::task::spawn_blocking(move || {
                images::store(&dir, &id, &images).map(|stored| (stored, images.len()))
            })
            .await
            .unwrap_or(Err("bad_image"));
            let reply = match stored {
                Ok((images, _)) => {
                    let action = Action::Prompt { text, images };
                    let device = Device {
                        id: &device_id,
                        name: &device_name,
                    };
                    command(&sh, session_id, command_id, action, &device)
                }
                Err(reason) => {
                    eprintln!("command {command_id} from {device_name} refused: {reason}");
                    let now = now_ms();
                    Some(ServerMsg::Command(CommandInfo {
                        session_id,
                        command_id,
                        action: Action::Prompt {
                            text,
                            images: Vec::new(),
                        },
                        status: CommandStatus::Refused,
                        reason: Some(reason.to_string()),
                        by: Some(device_name),
                        sent_ms: now,
                        updated_ms: now,
                    }))
                }
            };
            if let Some(msg) = reply {
                let _ = replies.send(msg).await;
            }
        });
    }

    /// Runs `answer` as one of the connection's reads and sends its result, if it has one.
    fn run<F>(&self, sh: &Arc<Shared>, answer: impl FnOnce(Arc<Shared>) -> F + Send + 'static)
    where
        F: Future<Output = Option<ServerMsg>> + Send,
    {
        let sh = sh.clone();
        let replies = self.replies.clone();
        let reads = self.reads.clone();
        tokio::spawn(async move {
            let Ok(_permit) = reads.acquire_owned().await else {
                return;
            };
            if let Some(msg) = answer(sh).await {
                let _ = replies.send(msg).await;
            }
        });
    }

    /// Runs `answer` on a blocking thread, as one of the connection's reads, and sends its result.
    fn blocking(
        &self,
        sh: &Arc<Shared>,
        answer: impl FnOnce(&Shared) -> ServerMsg + Send + 'static,
    ) {
        let sh = sh.clone();
        let replies = self.replies.clone();
        let reads = self.reads.clone();
        tokio::spawn(async move {
            let Ok(_permit) = reads.acquire_owned().await else {
                return;
            };
            if let Ok(msg) = tokio::task::spawn_blocking(move || answer(&sh)).await {
                let _ = replies.send(msg).await;
            }
        });
    }
}

/// A new command reaches the sender with every other client; a repeated or malformed one is
/// answered to the sender alone.
async fn history_page(
    sh: Arc<Shared>,
    session_id: String,
    agent_id: Option<String>,
    before: Option<String>,
    limit: Option<u32>,
) -> HistoryPage {
    let limit = limit.map_or(history::DEFAULT_LIMIT, |l| {
        (l as usize).clamp(1, history::MAX_LIMIT)
    });
    let began = std::time::Instant::now();
    let mut read = Err("unknown_session");
    for backend in sh.readers(&session_id) {
        read = backend
            .history(&session_id, agent_id.as_deref(), before.as_deref(), limit)
            .await;
        if !matches!(read, Err("unknown_session")) {
            break;
        }
    }
    let took = began.elapsed().as_millis();
    let what = format!(
        "history {}{} before {}",
        short(&session_id),
        agent_id
            .as_deref()
            .map(|a| format!(" agent {}", short(a)))
            .unwrap_or_default(),
        before.as_deref().map_or("the end", short),
    );
    match read {
        Ok(Page { rows, start }) => {
            eprintln!(
                "{what}: {} rows{} in {took} ms",
                rows.len(),
                if start { ", the start" } else { "" }
            );
            HistoryPage {
                session_id,
                agent_id,
                before,
                rows,
                start,
                reason: None,
            }
        }
        Err(reason) => {
            eprintln!("{what}: {reason}");
            HistoryPage {
                session_id,
                agent_id,
                before,
                rows: Vec::new(),
                start: false,
                reason: Some(reason.to_string()),
            }
        }
    }
}

/// The start options with what every backend offers; one that doesn't answer has no models.
async fn roots(sh: &Shared) -> StartOptions {
    let asked = sh.backends.iter().map(|backend| async move {
        let choices = tokio::time::timeout(CHOICES_WAIT, backend.choices())
            .await
            .unwrap_or_else(|_| Err("no answer".to_string()));
        let choices = choices.unwrap_or_else(|e| {
            eprintln!("can't list {}'s models: {e}", backend.name());
            Choices {
                models: Vec::new(),
                default_model: None,
            }
        });
        BackendOptions {
            id: backend.id().to_string(),
            name: backend.name().to_string(),
            models: choices.models,
            default_model: choices.default_model,
            agents: backend.id() == claude::ID,
        }
    });
    let mut options = sh.start.options();
    options.backends = join_all(asked).await;
    options
}

/// Runs on a blocking thread: reads git in the folder a session or one of its agents works in. The
/// client names the session and agent, never a path; a line on stderr tells what was read.
fn git_read<T>(
    sh: &Shared,
    what: &str,
    session_id: &str,
    agent_id: Option<&str>,
    count: impl FnOnce(&T) -> String,
    read: impl FnOnce(&Path) -> Result<T, GitError>,
) -> Result<T, &'static str> {
    let began = std::time::Instant::now();
    let what = format!(
        "git {what} {}{}",
        short(session_id),
        agent_id
            .map(|a| format!(" agent {}", short(a)))
            .unwrap_or_default()
    );
    let folder = sh.state().git_folder(session_id, agent_id);
    let result = folder.and_then(|cwd| {
        git::top(Path::new(&cwd))
            .and_then(|top| read(&top))
            .map_err(|e| e.as_str())
    });
    let took = began.elapsed().as_millis();
    match &result {
        Ok(value) => eprintln!("{what}: {} in {took} ms", count(value)),
        Err(reason) => eprintln!("{what}: {reason} in {took} ms"),
    }
    result
}

fn git_log(
    sh: &Shared,
    session_id: String,
    agent_id: Option<String>,
    skip: u32,
    tips: Vec<String>,
    limit: Option<u32>,
) -> ServerMsg {
    let limit = limit.unwrap_or(git::DEFAULT_LOG_LIMIT);
    let read = git_read(
        sh,
        "log",
        &session_id,
        agent_id.as_deref(),
        |p: &GitLogPage| format!("{} commits", p.commits.len()),
        |top| git::log(top, &tips, skip, limit),
    );
    let mut page = read.unwrap_or_else(|reason| GitLogPage {
        session_id: String::new(),
        agent_id: None,
        skip,
        tips,
        folder: None,
        head: None,
        commits: Vec::new(),
        more: false,
        reason: Some(reason.to_string()),
    });
    page.session_id = session_id;
    page.agent_id = agent_id;
    ServerMsg::GitLog(page)
}

fn git_commit(sh: &Shared, session_id: String, agent_id: Option<String>, oid: String) -> ServerMsg {
    let read = git_read(
        sh,
        "commit",
        &session_id,
        agent_id.as_deref(),
        |c: &GitCommitInfo| format!("{} files", c.files.len()),
        |top| git::commit(top, &oid),
    );
    let mut info = read.unwrap_or_else(|reason| GitCommitInfo {
        session_id: String::new(),
        agent_id: None,
        oid,
        folder: None,
        commit: None,
        committer: None,
        committer_time_ms: None,
        message: String::new(),
        files: Vec::new(),
        files_cut: false,
        reason: Some(reason.to_string()),
    });
    info.session_id = session_id;
    info.agent_id = agent_id;
    ServerMsg::GitCommit(info)
}

fn git_status(sh: &Shared, session_id: String, agent_id: Option<String>) -> ServerMsg {
    let read = git_read(
        sh,
        "status",
        &session_id,
        agent_id.as_deref(),
        |s: &GitStatusInfo| {
            format!(
                "{} staged, {} unstaged, {} untracked",
                s.staged.len(),
                s.unstaged.len(),
                s.untracked.len()
            )
        },
        git::status,
    );
    let mut info = read.unwrap_or_else(|reason| GitStatusInfo {
        session_id: String::new(),
        agent_id: None,
        folder: None,
        branch: None,
        oid: None,
        upstream: None,
        ahead: None,
        behind: None,
        staged: Vec::new(),
        unstaged: Vec::new(),
        untracked: Vec::new(),
        files_cut: false,
        reason: Some(reason.to_string()),
    });
    info.session_id = session_id;
    info.agent_id = agent_id;
    ServerMsg::GitStatus(info)
}

fn git_diff(sh: &Shared, req: GitDiffRef) -> ServerMsg {
    let read = git_read(
        sh,
        "diff",
        &req.session_id,
        req.agent_id.as_deref(),
        |d: &GitDiffText| format!("{} lines", d.lines),
        |top| git::diff(top, &req),
    );
    ServerMsg::GitDiff(read.unwrap_or_else(|reason| GitDiffText {
        diff: req,
        folder: None,
        text: String::new(),
        lines: 0,
        cut: false,
        binary: false,
        reason: Some(reason.to_string()),
    }))
}

fn command(
    sh: &Shared,
    session_id: String,
    command_id: String,
    action: crate::protocol::Action,
    device: &Device<'_>,
) -> Option<ServerMsg> {
    let device_name = device.name;
    let now = now_ms();
    let mut state = sh.state();
    match state.command(&session_id, &command_id, action.clone(), device_name, now) {
        Ok((_, true)) => {
            if matches!(action, Action::Prompt { .. }) {
                state.prompted(&session_id, device.id);
            }
            sh.publish_commands(&mut state);
            None
        }
        Ok((known, false)) => Some(ServerMsg::Command(known)),
        Err(e) => {
            eprintln!(
                "command {command_id} from {device_name} refused: {}",
                e.as_str()
            );
            Some(ServerMsg::Command(CommandInfo {
                session_id,
                command_id,
                action,
                status: CommandStatus::Refused,
                reason: Some(e.as_str().to_string()),
                by: Some(device_name.to_string()),
                sent_ms: now,
                updated_ms: now,
            }))
        }
    }
}

fn answer(
    sh: &Shared,
    session_id: String,
    question_id: String,
    answers: crate::protocol::Answers,
    device_name: &str,
) -> ServerMsg {
    let result = {
        let mut state = sh.state();
        let result = state
            .answer(&session_id, &question_id, answers, device_name, now_ms())
            .map(|out| sh.publish(out));
        sh.publish_commands(&mut state);
        result
    };
    if let Err(e) = result {
        eprintln!(
            "answer to {question_id} from {device_name} refused: {}",
            e.as_str()
        );
    }
    ServerMsg::AnswerResult {
        session_id,
        question_id,
        accepted: result.is_ok(),
        reason: result.err().map(|e| e.as_str().to_string()),
    }
}

fn snapshot_and_subscribe(
    sh: &Shared,
    device_id: &str,
) -> (ServerMsg, broadcast::Receiver<Numbered>, u64) {
    let state = sh.state();
    (
        state.snapshot_for(device_id),
        sh.tx.subscribe(),
        state.seq(),
    )
}

async fn session(
    mut ws: Ws,
    peer: SocketAddr,
    connection: u64,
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
        ClientMsg::Pair { .. }
        | ClientMsg::Answer { .. }
        | ClientMsg::Command { .. }
        | ClientMsg::History { .. }
        | ClientMsg::Roots
        | ClientMsg::Folder { .. }
        | ClientMsg::CreateFolder { .. }
        | ClientMsg::Start { .. }
        | ClientMsg::StartOrchestrator { .. }
        | ClientMsg::Projects
        | ClientMsg::ProjectSessions { .. }
        | ClientMsg::SlashCommands { .. }
        | ClientMsg::Image { .. }
        | ClientMsg::Watch { .. }
        | ClientMsg::Opened { .. }
        | ClientMsg::QueueMark { .. }
        | ClientMsg::QueueOpened
        | ClientMsg::QueueFile { .. }
        | ClientMsg::QueueAnswer { .. }
        | ClientMsg::GitLog { .. }
        | ClientMsg::GitCommit { .. }
        | ClientMsg::GitStatus { .. }
        | ClientMsg::GitDiff(_)
        | ClientMsg::Usage
        | ClientMsg::ToolImage(_)
        | ClientMsg::Peer { .. } => None,
    };
    let paired = matches!(first, ClientMsg::Pair { .. });

    // Before the login, so a revocation that lands right after it is not missed.
    let mut revoked = sh.revoked.subscribe();
    let login = match log_in(&sh, first, connection, &addr) {
        Ok(login) => login,
        Err(LoginError::Dropped(reason)) => {
            eprintln!("dropped a login: {reason} {addr}");
            return;
        }
        Err(LoginError::Refused(reason)) => {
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
        kind,
    } = login;
    if paired {
        eprintln!("paired {name} ({})", short(&device_id));
    }

    let guard = Connection::new(sh.clone(), device_id.clone(), name.clone(), addr.clone());
    let welcome = ServerMsg::Welcome {
        device_id: device_id.clone(),
        token,
        hub: sh.hub.clone(),
        addresses: sh.addresses(),
    };
    // A peer leaves here: what follows hands a client the board and takes its commands.
    if kind == DeviceKind::Peer {
        if send(&mut ws, &welcome).await {
            eprintln!("peer connected {} ({name}) {addr}", short(&device_id));
            let device = Device {
                id: &device_id,
                name: &name,
            };
            peer_session(&mut ws, &sh, &device, &mut closing, &mut revoked).await;
        }
        drop(guard);
        return;
    }
    let CatchUp {
        msgs: initial,
        mut rx,
        mut commands,
        queue: mut queue_rx,
        seq: mut last,
        how,
    } = catch_up(&sh, &device_id, resume);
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
    let mut usage = sh.usage.subscribe();
    let first_usage = ServerMsg::Usage(usage.borrow_and_update().clone());
    if !send(&mut ws, &first_usage).await {
        return;
    }

    let mut locks = sh.locks.subscribe();
    let first_locks = locks.borrow_and_update().clone();
    if let Some(info) = first_locks
        && !send(&mut ws, &ServerMsg::Locks(info)).await
    {
        return;
    }

    let mut starts = sh.starts_tx.subscribe();
    let (replies, mut later_replies) = mpsc::channel(16);
    let later = Later {
        replies,
        reads: Arc::new(Semaphore::new(HISTORY_READS)),
    };
    loop {
        tokio::select! {
            incoming = ws.next() => match incoming {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                Some(Ok(Message::Text(text))) => {
                    let device = Device { id: &device_id, name: &name };
                    if let Some(reply) = handle(&sh, text.as_str(), &device, &later)
                        && !send(&mut ws, &reply).await
                    {
                        break;
                    }
                }
                Some(Ok(_)) => {}
            },
            Some(reply) = later_replies.recv() => {
                if !send(&mut ws, &reply).await {
                    break;
                }
            }
            event = rx.recv() => match event {
                Ok((seq, event)) => {
                    // After a lag the receiver may still hold events the new snapshot covers.
                    if seq > last {
                        last = seq;
                        if is_for(&event, &device_id)
                            && !send(&mut ws, &ServerMsg::Event { seq, event }).await
                        {
                            break;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let (snapshot, fresh, seq) = snapshot_and_subscribe(&sh, &device_id);
                    rx = fresh;
                    last = seq;
                    if !send(&mut ws, &snapshot).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            change = commands.recv() => match change {
                Ok(c) => {
                    if !send(&mut ws, &ServerMsg::Command(c)).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let recent = sh.state().recent_commands(now_ms());
                    for c in recent {
                        if !send(&mut ws, &ServerMsg::Command(c)).await {
                            break;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            change = queue_rx.recv() => match change {
                Ok(msg) => {
                    if !send(&mut ws, &msg).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let fresh = {
                        let _state = sh.state();
                        let queue = sh.queue();
                        queue_rx = sh.queue_tx.subscribe();
                        queue_list(&queue)
                    };
                    if !send(&mut ws, &fresh).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            change = starts.recv() => match change {
                Ok(s) => {
                    if !send(&mut ws, &ServerMsg::Start(s)).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            Ok(()) = usage.changed() => {
                let msg = ServerMsg::Usage(usage.borrow_and_update().clone());
                if !send(&mut ws, &msg).await {
                    break;
                }
            }
            Ok(()) = locks.changed() => {
                let current = locks.borrow_and_update().clone();
                if let Some(info) = current
                    && !send(&mut ws, &ServerMsg::Locks(info)).await
                {
                    break;
                }
            }
            true = stopping(&mut closing) => {
                let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
                break;
            }
            gone = revoked.recv() => match revokes(&sh, gone, &device_id) {
                Some(true) => {
                    refuse(&mut ws, "revoked").await;
                    break;
                }
                Some(false) => {}
                None => break,
            }
        }
    }
    drop(guard);
}

/// Whether what `revoked` gave ends this device's connection; `None` once the hub is gone.
fn revokes(
    sh: &Shared,
    gone: Result<String, broadcast::error::RecvError>,
    device_id: &str,
) -> Option<bool> {
    match gone {
        Ok(id) => Some(id == device_id),
        Err(broadcast::error::RecvError::Lagged(_)) => {
            Some(!sh.devices().list().iter().any(|d| d.id == device_id))
        }
        Err(broadcast::error::RecvError::Closed) => None,
    }
}

/// A peer's connection after its `Welcome`: a link that carries `Peer` frames. Nothing else it
/// sends is read.
async fn peer_session(
    ws: &mut Ws,
    sh: &Arc<Shared>,
    device: &Device<'_>,
    closing: &mut watch::Receiver<bool>,
    revoked: &mut broadcast::Receiver<String>,
) {
    let (outgoing, mut frames) = mpsc::unbounded_channel();
    let link = peers::open(
        sh,
        device.name,
        Box::new(move |frame| {
            let _ = outgoing.send(frame);
        }),
    );
    // A sleeping machine closes nothing, so silence ends the link; its pings count.
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            incoming = ws.next() => {
                heard = Instant::now();
                match incoming {
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(ClientMsg::Peer { frame }) = serde_json::from_str(text.as_str()) {
                            link.received(frame);
                        }
                    }
                    Some(Ok(_)) => {}
                }
            }
            Some(frame) = frames.recv() => {
                // A machine asleep with full buffers would hold the loop here, past the limit below.
                let msg = ServerMsg::Peer { frame };
                let sent = tokio::time::timeout(sh.peers.config.silence, send(ws, &msg)).await;
                if !matches!(sent, Ok(true)) {
                    return;
                }
            }
            () = tokio::time::sleep_until(heard + sh.peers.config.silence) => {
                eprintln!("peer {} silent", device.name);
                return;
            }
            true = stopping(closing) => {
                let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
                return;
            }
            gone = revoked.recv() => match revokes(sh, gone, device.id) {
                Some(true) => {
                    refuse(ws, "revoked").await;
                    return;
                }
                Some(false) => {}
                None => return,
            }
        }
    }
}
