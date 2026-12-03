//! The daemon: the mod's HTTP router on a Unix socket, the clients' WebSocket router on TCP, and the
//! timers (sweep, titles) around the shared [`State`].

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::SocketAddr;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State as AxumState};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

pub mod addresses;
pub mod config;
pub mod devices;
pub mod tls;

use crate::protocol::{Event, EventBatch, Hello, HubInfo, ModEvent, ModReply, ServerMsg};
use crate::state::{Numbered, State};
use crate::title::TitleReader;

const BROADCAST_CAPACITY: usize = 256;
const SWEEP_EVERY: Duration = Duration::from_secs(5);
const TITLES_EVERY: Duration = Duration::from_secs(10);

pub const DEFAULT_LISTEN: &str = "127.0.0.1:47810";
pub const DEFAULT_POLL_HOLD: Duration = Duration::from_secs(25);

pub struct Config {
    pub socket: PathBuf,
    pub listen: SocketAddr,
    pub machine: String,
    pub poll_hold: Duration,
}

pub struct Handle {
    /// The bound address of the client side (useful with port 0).
    pub addr: SocketAddr,
    socket: PathBuf,
    tasks: Vec<JoinHandle<()>>,
}

impl Handle {
    /// Stops the servers and timers and removes the socket file.
    pub async fn stop(self) {
        for task in &self.tasks {
            task.abort();
        }
        for task in self.tasks {
            let _ = task.await;
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// `$XDG_RUNTIME_DIR/claude-hub/mod.sock`, when the variable is set.
pub fn default_socket() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(dir).join("claude-hub").join("mod.sock"))
}

pub fn default_machine() -> String {
    let from_proc = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    from_proc
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn new_hub_id() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    format!("{:016x}", hasher.finish())
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

struct Shared {
    state: Mutex<State>,
    tx: broadcast::Sender<Numbered>,
    titles: Mutex<HashMap<String, TitleReader>>,
    poll_hold: Duration,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn titles(&self) -> MutexGuard<'_, HashMap<String, TitleReader>> {
        self.titles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Called with the state lock held, so events reach the broadcast in sequence order.
    fn publish(&self, events: Vec<Numbered>) {
        for event in events {
            if let Event::SessionRemoved { session_id } = &event.1 {
                eprintln!("session {} removed", short(session_id));
                self.titles().remove(session_id);
            }
            let _ = self.tx.send(event);
        }
    }
}

/// Starts the hub: binds both sides and spawns the servers and timers.
pub async fn serve(config: Config) -> anyhow::Result<Handle> {
    let mod_listener = bind_socket(&config.socket).await?;
    let tcp = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("can't listen on {}", config.listen))?;
    let addr = tcp.local_addr()?;

    let hub = HubInfo {
        machine: config.machine,
        hub_id: new_hub_id(),
        run_id: new_hub_id(),
        started_ms: now_ms(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    let shared = Arc::new(Shared {
        state: Mutex::new(State::new(hub)),
        tx: broadcast::channel(BROADCAST_CAPACITY).0,
        titles: Mutex::new(HashMap::new()),
        poll_hold: config.poll_hold,
    });
    eprintln!("mod socket {}", config.socket.display());
    eprintln!("clients on ws://{addr}/ws");

    let mod_router = Router::new()
        .route("/mod/hello", post(mod_hello))
        .route("/mod/events", post(mod_events))
        .route("/mod/poll", post(mod_poll))
        .with_state(shared.clone());
    let client_router = Router::new()
        .route("/ws", get(ws_upgrade))
        .with_state(shared.clone());

    let mut tasks = Vec::new();
    tasks.push(tokio::spawn(async move {
        if let Err(e) = axum::serve(mod_listener, mod_router).await {
            eprintln!("mod socket stopped: {e}");
        }
    }));
    tasks.push(tokio::spawn(async move {
        let service = client_router.into_make_service_with_connect_info::<SocketAddr>();
        if let Err(e) = axum::serve(tcp, service).await {
            eprintln!("client listener stopped: {e}");
        }
    }));
    tasks.push(tokio::spawn(sweep_loop(shared.clone())));
    tasks.push(tokio::spawn(titles_loop(shared)));

    Ok(Handle {
        addr,
        socket: config.socket,
        tasks,
    })
}

async fn bind_socket(path: &Path) -> anyhow::Result<UnixListener> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let existed = dir.exists();
        std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
        if !existed {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            bail!("{} exists and is not a socket", path.display());
        }
        if UnixStream::connect(path).await.is_ok() {
            bail!("a hub already answers on {}", path.display());
        }
        std::fs::remove_file(path)
            .with_context(|| format!("can't remove stale socket {}", path.display()))?;
    }
    UnixListener::bind(path).with_context(|| format!("can't bind {}", path.display()))
}

type ApiError = (StatusCode, String);

fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(body).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

fn reply(known: bool) -> Json<ModReply> {
    Json(ModReply {
        known,
        commands: Vec::new(),
    })
}

async fn mod_hello(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<ModReply>, ApiError> {
    let hello: Hello = parse(&body)?;
    let id = hello.session_id.clone();
    if let Some(path) = &hello.transcript_path {
        let mut titles = sh.titles();
        if titles.get(&id).is_none_or(|r| r.path() != Path::new(path)) {
            titles.insert(id.clone(), TitleReader::new(path));
        }
    }
    let mut state = sh.state();
    let out = state.hello(hello, now_ms());
    if let Some((_, Event::SessionUpdated(info))) = out.first() {
        let again = if info.hellos > 1 { "again" } else { "first" };
        eprintln!(
            "hello {} ({again}, {} so far) cwd {}",
            short(&id),
            info.hellos,
            info.cwd
        );
    }
    sh.publish(out);
    Ok(reply(true))
}

async fn mod_events(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<ModReply>, ApiError> {
    let batch: EventBatch = parse(&body)?;
    let id = batch.session_id.clone();
    let ended = batch.events.iter().find_map(|e| match e {
        ModEvent::End { reason, .. } => Some(reason.clone()),
        _ => None,
    });
    let mut state = sh.state();
    match state.apply(batch, now_ms()) {
        Ok(out) => {
            if let Some(reason) = ended {
                eprintln!("end {} ({})", short(&id), reason.as_deref().unwrap_or("-"));
                sh.titles().remove(&id);
            }
            sh.publish(out);
            Ok(reply(true))
        }
        Err(_) => Ok(reply(false)),
    }
}

#[derive(Deserialize)]
struct PollRequest {
    session_id: String,
}

/// Counts a held poll down when the handler finishes or its future is dropped (the client left).
struct PollGuard {
    shared: Arc<Shared>,
    session_id: String,
}

impl Drop for PollGuard {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        if let Some(out) = state.poll_ended(&self.session_id, now_ms()) {
            self.shared.publish(out);
        }
    }
}

async fn mod_poll(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<ModReply>, ApiError> {
    let req: PollRequest = parse(&body)?;
    let guard = {
        let mut state = sh.state();
        match state.poll_started(&req.session_id, now_ms()) {
            None => return Ok(reply(false)),
            Some(out) => sh.publish(out),
        }
        PollGuard {
            shared: sh.clone(),
            session_id: req.session_id,
        }
    };
    tokio::time::sleep(sh.poll_hold).await;
    drop(guard);
    Ok(reply(true))
}

async fn ws_upgrade(
    AxumState(sh): AxumState<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade.on_upgrade(move |socket| async move {
        eprintln!("client connected {peer}");
        client(socket, sh).await;
        eprintln!("client gone {peer}");
    })
}

fn snapshot_and_subscribe(sh: &Shared) -> (ServerMsg, broadcast::Receiver<Numbered>) {
    let state = sh.state();
    (state.snapshot(), sh.tx.subscribe())
}

async fn send(socket: &mut WebSocket, msg: &ServerMsg) -> bool {
    match serde_json::to_string(msg) {
        Ok(text) => socket.send(Message::text(text)).await.is_ok(),
        Err(_) => false,
    }
}

fn snapshot_seq(msg: &ServerMsg) -> u64 {
    match msg {
        ServerMsg::Snapshot { seq, .. } | ServerMsg::Event { seq, .. } => *seq,
        _ => 0,
    }
}

async fn client(mut socket: WebSocket, sh: Arc<Shared>) {
    let (snapshot, mut rx) = snapshot_and_subscribe(&sh);
    let mut last = snapshot_seq(&snapshot);
    if !send(&mut socket, &snapshot).await {
        return;
    }
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                Some(Ok(_)) => {}
            },
            event = rx.recv() => match event {
                Ok((seq, event)) => {
                    // After a lag the receiver may still hold events the new snapshot covers.
                    if seq > last {
                        last = seq;
                        if !send(&mut socket, &ServerMsg::Event { seq, event }).await {
                            return;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let (snapshot, fresh) = snapshot_and_subscribe(&sh);
                    rx = fresh;
                    last = snapshot_seq(&snapshot);
                    if !send(&mut socket, &snapshot).await {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

async fn sweep_loop(sh: Arc<Shared>) {
    let mut tick = tokio::time::interval(SWEEP_EVERY);
    loop {
        tick.tick().await;
        let mut state = sh.state();
        let out = state.sweep(now_ms());
        sh.publish(out);
    }
}

async fn titles_loop(sh: Arc<Shared>) {
    let mut tick = tokio::time::interval(TITLES_EVERY);
    loop {
        tick.tick().await;
        let worker = sh.clone();
        let found = tokio::task::spawn_blocking(move || {
            let mut titles = worker.titles();
            titles
                .iter_mut()
                .filter_map(|(id, reader)| {
                    let title = reader.poll().ok().flatten()?.to_string();
                    Some((id.clone(), title))
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let mut state = sh.state();
        for (id, title) in found {
            if let Some(out) = state.set_name(&id, Some(title)) {
                sh.publish(out);
            }
        }
    }
}
