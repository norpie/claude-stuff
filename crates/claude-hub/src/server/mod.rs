//! The daemon: the mod's and the admin's HTTP router on a Unix socket, the clients' WebSocket
//! protocol over TLS on TCP, and the timers (sweep, titles) around the shared [`State`].

use std::collections::HashMap;
use std::net::SocketAddr;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use axum::body::Bytes;
use axum::extract::State as AxumState;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::sync::{Notify, broadcast, watch};

use self::devices::Devices;
use self::tls::HubKeys;
use tokio::task::JoinHandle;

pub mod addresses;
mod admin;
mod clients;
pub mod config;
pub mod ctl;
pub mod devices;
mod exit;
pub mod folders;
pub mod git;
pub mod images;
pub mod locks;
mod picker;
pub mod projects;
pub mod queue;
pub mod queue_files;
mod spend;
pub mod start;
pub mod tls;
pub mod usage;

use self::locks::LocksConfig;
use self::queue::{Post, Queue};
use self::start::{StartConfig, Starts};
use self::usage::UsageConfig;
use crate::history::{self, Anchors};
use crate::pairing::Fingerprint;
use crate::protocol::{
    Action, AskReply, AskRequest, AskStatus, Block, CommandInfo, CommandStatus, Event, EventBatch,
    Hello, HubInfo, LocksInfo, ModEvent, ModReply, NotifyReply, NotifyRequest, QuestionReply,
    QuestionRequest, QueueItem, QueueKind, QueueProject, ReviewAction, ReviewReply, ReviewRequest,
    Role, ServerMsg, StartInfo, UsageInfo,
};
use crate::state::{Numbered, State};
use crate::title::TitleReader;

const BROADCAST_CAPACITY: usize = 256;
const SWEEP_EVERY: Duration = Duration::from_secs(5);
const TITLES_EVERY: Duration = Duration::from_secs(10);
const ADDRESSES_EVERY: Duration = Duration::from_secs(60);
/// How long `Handle::stop` waits for client connections to close.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

pub const DEFAULT_LISTEN: &str = "0.0.0.0:47810";
pub const DEFAULT_PAIR_TTL: Duration = Duration::from_secs(300);
/// How long a refused pairing or login waits before the answer, to slow guessing.
pub const DEFAULT_REFUSE_DELAY: Duration = Duration::from_secs(1);
/// A client connection that sends no first message in this time is closed.
pub const DEFAULT_FIRST_MESSAGE_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_POLL_HOLD: Duration = Duration::from_secs(25);

pub struct Config {
    pub socket: PathBuf,
    pub listen: SocketAddr,
    pub machine: String,
    pub poll_hold: Duration,
    /// Holds `hub-id`, the certificate and key, and `clients.json`.
    pub state_dir: PathBuf,
    /// Addresses for the pairing payload, in order; empty means detect them.
    pub addresses: Vec<String>,
    /// How long a pairing code lives unless the request names another.
    pub pair_ttl: Duration,
    pub refuse_delay: Duration,
    pub first_message_timeout: Duration,
}

pub struct Handle {
    /// The bound address of the client side (useful with port 0).
    pub addr: SocketAddr,
    pub hub_id: String,
    pub fingerprint: Fingerprint,
    socket: PathBuf,
    tasks: Vec<JoinHandle<()>>,
    /// Set to true on stop; every client connection holds a receiver and closes when it changes.
    shutdown: watch::Sender<bool>,
    shared: Arc<Shared>,
}

impl Handle {
    /// Stops the servers and timers, closes the client connections and removes the socket file.
    /// A connection that outlives the wait no longer writes the client list, and a write already
    /// under way is waited for, so the next hub on the state directory has the file to itself.
    pub async fn stop(self) {
        let _ = self.shutdown.send(true);
        for task in &self.tasks {
            task.abort();
        }
        for task in self.tasks {
            let _ = task.await;
        }
        let _ = tokio::time::timeout(CLOSE_WAIT, self.shutdown.closed()).await;
        self.shared.devices().close();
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

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

struct Shared {
    state: Mutex<State>,
    tx: broadcast::Sender<Numbered>,
    titles: Mutex<HashMap<String, TitleReader>>,
    poll_hold: Duration,
    hub: HubInfo,
    fingerprint: Fingerprint,
    devices: Mutex<Devices>,
    devices_path: PathBuf,
    /// Device ids as they are revoked, so open connections can end.
    revoked: broadcast::Sender<String>,
    /// Open authenticated connections per device id.
    connected: Mutex<HashMap<String, u32>>,
    configured_addresses: Vec<String>,
    /// The latest of `addresses::detect`, sent in every `Welcome`.
    addresses: Mutex<Vec<String>>,
    listen_port: u16,
    pair_ttl: Duration,
    refuse_delay: Duration,
    first_message_timeout: Duration,
    /// Woken whenever a client answers a question, so held asks look again.
    answered: Notify,
    /// Command changes, to every client; outside the numbered events.
    commands_tx: broadcast::Sender<CommandInfo>,
    /// Woken whenever a command is waiting for a mod, so held polls look again.
    commands_ready: Notify,
    /// Each session's transcript file, from its hellos or found under `projects_dir`.
    transcripts: Mutex<HashMap<String, PathBuf>>,
    /// Where Claude Code keeps transcripts, one folder per project.
    projects_dir: Option<PathBuf>,
    /// Where prompts' images are written.
    images_dir: PathBuf,
    anchors: Mutex<Anchors>,
    /// Past sessions read from `projects_dir`.
    projects: Mutex<projects::Cache>,
    start: StartConfig,
    starts: Mutex<Starts>,
    /// Start changes, to every client; outside the numbered events.
    starts_tx: broadcast::Sender<StartInfo>,
    /// Held while a start runs tmux.
    launching: tokio::sync::Mutex<()>,
    /// The latest usage reading, to every client.
    usage: watch::Sender<UsageInfo>,
    /// The latest locks reading, to every client; `None` when the hub reads no locks.
    locks: watch::Sender<Option<LocksInfo>>,
    /// The review queue. Lock order: `state`, then `queue`.
    queue: Mutex<Queue>,
    queue_path: PathBuf,
    /// The copies of the queue items' files.
    queue_files_dir: PathBuf,
    /// Where the devices' watches are kept between runs.
    watches_path: PathBuf,
    /// `ServerMsg::QueueChanged`, to every client; sent with both locks held.
    queue_tx: broadcast::Sender<ServerMsg>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Saves the queue and tells every client what changed. Called with the state and queue locks
    /// held, so `catch_up`, which takes both, misses and repeats nothing. A failed save is logged.
    fn publish_queue(&self, queue: &Queue, items: Vec<QueueItem>, removed: Vec<String>) {
        if let Err(e) = queue.save(&self.queue_path) {
            eprintln!("queue: can't save {}: {e:#}", self.queue_path.display());
        }
        let _ = self.queue_tx.send(ServerMsg::QueueChanged {
            items,
            removed,
            last_opened_ms: queue.last_opened_ms(),
        });
    }

    fn devices(&self) -> MutexGuard<'_, Devices> {
        self.devices.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn connected(&self) -> MutexGuard<'_, HashMap<String, u32>> {
        self.connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn titles(&self) -> MutexGuard<'_, HashMap<String, TitleReader>> {
        self.titles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn transcripts(&self) -> MutexGuard<'_, HashMap<String, PathBuf>> {
        self.transcripts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn anchors(&self) -> MutexGuard<'_, Anchors> {
        self.anchors.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn projects(&self) -> MutexGuard<'_, projects::Cache> {
        self.projects.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn starts(&self) -> MutexGuard<'_, Starts> {
        self.starts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish_start(&self, start: StartInfo) {
        eprintln!(
            "start {}: {:?}{}",
            start.start_id,
            start.status,
            start
                .reason
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default()
        );
        let _ = self.starts_tx.send(start);
    }

    fn addresses(&self) -> Vec<String> {
        self.addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Detects the addresses again and keeps the result unless it is empty.
    async fn refresh_addresses(&self) -> Vec<String> {
        let found = addresses::detect(&self.configured_addresses, self.listen_port).await;
        if !found.is_empty() {
            *self
                .addresses
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = found.clone();
        }
        found
    }

    /// Sends the commands that changed to every client. Called with the state lock held, so the
    /// changes go out in order and none slips past a client's catch-up.
    fn publish_commands(&self, state: &mut State) {
        let mut waiting = false;
        for c in state.take_command_changes() {
            eprintln!(
                "command {} in {}: {:?}{}",
                c.command_id,
                short(&c.session_id),
                c.status,
                c.reason
                    .as_deref()
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default()
            );
            waiting |= c.status == CommandStatus::Pending;
            let _ = self.commands_tx.send(c);
        }
        if waiting {
            self.commands_ready.notify_waiters();
        }
    }

    /// Writes the watches to disk if they changed. Called with the state lock held.
    fn save_watches(&self, state: &mut State) {
        let Some(watches) = state.take_watches_to_save() else {
            return;
        };
        let saved = serde_json::to_vec(&watches)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| config::write_atomic(&self.watches_path, &bytes, 0o600));
        if let Err(e) = saved {
            eprintln!("watches not saved: {e:#}");
        }
    }

    /// Called with the state lock held, so events reach the broadcast in sequence order.
    fn publish(&self, events: Vec<Numbered>) {
        for event in events {
            match &event.1 {
                Event::SessionRemoved { session_id } => {
                    eprintln!("session {} removed", short(session_id));
                    self.titles().remove(session_id);
                }
                Event::QuestionOpened(q) => eprintln!(
                    "question {} opened in {}",
                    q.question_id,
                    short(&q.session_id)
                ),
                Event::QuestionClosed {
                    session_id,
                    question_id,
                    outcome,
                    by,
                    ..
                } => {
                    eprintln!(
                        "question {question_id} closed in {}: {outcome:?}{}",
                        short(session_id),
                        by.as_deref()
                            .map(|b| format!(" by {b}"))
                            .unwrap_or_default()
                    );
                    self.answered.notify_waiters();
                }
                _ => {}
            }
            let _ = self.tx.send(event);
        }
    }
}

/// `$CLAUDE_CONFIG_DIR/projects`, else `~/.claude/projects`.
pub fn default_projects_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join("projects"));
    }
    let home = std::env::var_os("HOME").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(home).join(".claude").join("projects"))
}

/// Starts the hub: binds both sides and spawns the servers and timers. History pages of sessions
/// it has no transcript path for are looked for under [`default_projects_dir`].
pub async fn serve(config: Config) -> anyhow::Result<Handle> {
    serve_with_projects(config, default_projects_dir()).await
}

/// [`serve`], looking for transcripts under `projects_dir`.
pub async fn serve_with_projects(
    config: Config,
    projects_dir: Option<PathBuf>,
) -> anyhow::Result<Handle> {
    let images_dir = Some(config.state_dir.join("images"));
    serve_with(
        config,
        Options {
            projects_dir,
            start: StartConfig::default(),
            usage: UsageConfig::default(),
            locks: LocksConfig::default(),
            images_dir,
        },
    )
    .await
}

/// What [`serve_with`] takes beside the [`Config`].
pub struct Options {
    /// Where transcripts are looked for (see [`default_projects_dir`]).
    pub projects_dir: Option<PathBuf>,
    /// Roots, models and tmux for starting sessions; no roots: starting is off.
    pub start: StartConfig,
    /// Where the `claude-usage` daemon's figures are read; no directory: usage is off.
    pub usage: UsageConfig,
    /// Where `workflow-lock`'s records are read; no directory: locks are off.
    pub locks: LocksConfig,
    /// Where a prompt's images are written; none: [`images::default_dir`], beside the mod socket.
    pub images_dir: Option<PathBuf>,
}

/// [`serve`] with the options a plain [`Config`] doesn't carry.
pub async fn serve_with(config: Config, options: Options) -> anyhow::Result<Handle> {
    let Options {
        projects_dir,
        start,
        usage,
        locks,
        images_dir,
    } = options;
    let images_dir =
        images_dir.unwrap_or_else(|| images::default_dir(&config.socket, &config.state_dir));
    images::cleanup(&images_dir, std::time::SystemTime::now(), images::KEEP);
    let keys = HubKeys::load_or_create(&config.state_dir, &config.machine)?;
    let tls = keys.server_config()?;
    let devices_path = config.state_dir.join("clients.json");
    let devices = Devices::load(&devices_path)?;
    let queue_path = config.state_dir.join("queue.json");
    let watches_path = config.state_dir.join("watches.json");
    let queue = Queue::load(&queue_path, now_ms());
    let queue_files_dir = queue_files::default_dir(&config.state_dir);
    let stale = queue_files::cleanup(&queue_files_dir, &queue.file_ids());
    if stale > 0 {
        eprintln!("queue dropped {stale} stale files");
    }

    let mod_listener = bind_socket(&config.socket).await?;
    let tcp = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("can't listen on {}", config.listen))?;
    let addr = tcp.local_addr()?;

    let hub = HubInfo {
        machine: config.machine,
        hub_id: keys.hub_id.clone(),
        run_id: devices::random_hex(8)?,
        started_ms: now_ms(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        features: {
            let mut features: Vec<String> = [
                "busy",
                "image",
                "stop",
                "clear",
                "notifications",
                "tool_image",
                "queue",
                "queue_files",
                "git",
                "set_model",
            ]
            .map(String::from)
            .to_vec();
            if locks.dir.is_some() {
                features.push("locks".to_string());
            }
            features
        },
    };
    let found = addresses::detect(&config.addresses, addr.port()).await;
    let first_usage = usage::first(&usage).await;
    let first_locks = locks::first(&locks, &hub.machine).await;
    let mut state = State::new(hub.clone());
    state.restore_watches(load_watches(&watches_path));
    state.set_session_models(start.session_models.clone());
    for item in queue.items() {
        let open = matches!(item.kind, QueueKind::Decision | QueueKind::Problem)
            && item.seen_ms.is_none()
            && item.cleared_ms.is_none();
        if open {
            state.review_raise(&item, item.updated_ms);
        }
    }
    let shared = Arc::new(Shared {
        state: Mutex::new(state),
        tx: broadcast::channel(BROADCAST_CAPACITY).0,
        titles: Mutex::new(HashMap::new()),
        poll_hold: config.poll_hold,
        hub,
        fingerprint: keys.fingerprint,
        devices: Mutex::new(devices),
        devices_path,
        revoked: broadcast::channel(64).0,
        connected: Mutex::new(HashMap::new()),
        configured_addresses: config.addresses,
        addresses: Mutex::new(found),
        listen_port: addr.port(),
        pair_ttl: config.pair_ttl,
        refuse_delay: config.refuse_delay,
        first_message_timeout: config.first_message_timeout,
        answered: Notify::new(),
        commands_tx: broadcast::channel(BROADCAST_CAPACITY).0,
        commands_ready: Notify::new(),
        transcripts: Mutex::new(HashMap::new()),
        projects_dir,
        images_dir,
        anchors: Mutex::new(Anchors::default()),
        projects: Mutex::new(projects::Cache::default()),
        start,
        starts: Mutex::new(Starts::default()),
        starts_tx: broadcast::channel(BROADCAST_CAPACITY).0,
        launching: tokio::sync::Mutex::new(()),
        usage: watch::channel(first_usage).0,
        locks: watch::channel(first_locks).0,
        queue: Mutex::new(queue),
        queue_path,
        queue_files_dir,
        watches_path,
        queue_tx: broadcast::channel(BROADCAST_CAPACITY).0,
    });
    eprintln!("mod socket {}", config.socket.display());
    eprintln!(
        "clients on wss://{addr}/ws, certificate {}",
        keys.fingerprint
    );

    let mod_router = Router::new()
        .route("/mod/hello", post(mod_hello))
        .route("/mod/events", post(mod_events))
        .route("/mod/poll", post(mod_poll))
        .route("/mod/ask", post(mod_ask))
        .route("/mod/question", post(mod_question))
        .route("/mod/notify", post(mod_notify))
        .route("/mod/review", post(mod_review))
        .route("/admin/pair", post(admin::pair))
        .route("/admin/clients", get(admin::clients))
        .route("/admin/revoke", post(admin::revoke))
        .with_state(shared.clone());

    let (shutdown, closing) = watch::channel(false);
    let mut tasks = Vec::new();
    tasks.push(tokio::spawn(async move {
        if let Err(e) = axum::serve(mod_listener, mod_router).await {
            eprintln!("mod socket stopped: {e}");
        }
    }));
    tasks.push(tokio::spawn(clients::accept_loop(
        tcp,
        tokio_rustls::TlsAcceptor::from(tls),
        shared.clone(),
        closing,
    )));
    tasks.push(tokio::spawn(sweep_loop(shared.clone())));
    tasks.push(tokio::spawn(addresses_loop(shared.clone())));
    tasks.push(tokio::spawn(spend::run(
        shared.clone(),
        usage.dir.clone(),
        usage.spend_every,
    )));
    tasks.push(tokio::spawn(usage::run(usage, shared.usage.clone())));
    if locks.dir.is_some() {
        tasks.push(tokio::spawn(locks::run(locks, shared.clone())));
    }
    tasks.push(tokio::spawn(titles_loop(shared.clone())));

    Ok(Handle {
        addr,
        hub_id: keys.hub_id,
        fingerprint: keys.fingerprint,
        socket: config.socket,
        tasks,
        shutdown,
        shared,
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
    let pane = hello.tmux_pane.clone();
    if let Some(path) = &hello.transcript_path {
        sh.transcripts().insert(id.clone(), PathBuf::from(path));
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
    sh.publish_commands(&mut state);
    drop(state);
    let started = sh.starts().hello(&id, pane.as_deref(), now_ms());
    if let Some(start) = started {
        sh.publish_start(start);
    }
    Ok(reply(true))
}

/// A row the mod read back when it loaded and that came without blocks: the API it reads leaves
/// thinking out, and with it the summaries.
fn is_bare(event: &ModEvent) -> bool {
    matches!(event, ModEvent::Row(r)
        if r.door == "backfill" && r.role == Role::Assistant && r.blocks.is_empty())
}

/// Gives bare rows their blocks from the transcript. Those it can't find stay as they are.
fn fill_bare_rows(sh: &Shared, batch: &mut EventBatch) {
    let mut pages: HashMap<Option<String>, HashMap<String, Vec<Block>>> = HashMap::new();
    for event in batch.events.iter_mut().filter(|e| is_bare(e)) {
        let ModEvent::Row(row) = event else { continue };
        let page = pages.entry(row.agent_id.clone()).or_insert_with(|| {
            let agent = row.agent_id.as_deref();
            clients::conversation_file(sh, &batch.session_id, agent)
                .ok()
                .and_then(|path| {
                    let limit = history::DEFAULT_LIMIT;
                    sh.anchors().page(&path, agent, None, limit).ok()
                })
                .map(|page| page.rows.into_iter().map(|r| (r.uuid, r.blocks)).collect())
                .unwrap_or_default()
        });
        if let Some(blocks) = page.remove(&row.uuid) {
            row.blocks = blocks;
        }
    }
}

async fn mod_events(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<ModReply>, ApiError> {
    let mut batch: EventBatch = parse(&body)?;
    let id = batch.session_id.clone();
    if batch.events.iter().any(is_bare) {
        let worker = sh.clone();
        batch = tokio::task::spawn_blocking(move || {
            fill_bare_rows(&worker, &mut batch);
            batch
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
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
            sh.publish_commands(&mut state);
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
    let deadline = tokio::time::Instant::now() + sh.poll_hold;
    loop {
        let notified = sh.commands_ready.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let commands = {
            let mut state = sh.state();
            let commands = state.take_commands(&guard.session_id, now_ms());
            sh.publish_commands(&mut state);
            commands
        };
        if !commands.is_empty() {
            for c in &commands {
                let (sh, session, id) =
                    (sh.clone(), guard.session_id.clone(), c.command_id.clone());
                match &c.action {
                    Action::Stop => {
                        tokio::spawn(exit::answer(sh, session, id));
                    }
                    Action::SetModel { model, effort } => {
                        tokio::spawn(picker::switch(
                            sh,
                            session,
                            id,
                            model.clone(),
                            effort.clone(),
                        ));
                    }
                    Action::Prompt { .. } | Action::Abort | Action::Note { .. } => {}
                }
            }
            drop(guard);
            return Ok(Json(ModReply {
                known: true,
                commands,
            }));
        }
        tokio::select! {
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => break,
        }
    }
    drop(guard);
    Ok(reply(true))
}

/// Ends a held ask in the state. Dropped before `finish` (the mod closed the fetch), it counts as
/// the mod having gone away from the question.
struct AskGuard {
    shared: Arc<Shared>,
    session_id: String,
    question_id: String,
    finished: bool,
}

impl AskGuard {
    fn finish(mut self) {
        self.finished = true;
    }
}

impl Drop for AskGuard {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        let out = state.ask_ended(
            &self.session_id,
            &self.question_id,
            !self.finished,
            now_ms(),
        );
        self.shared.publish(out);
    }
}

fn ask_reply(status: AskStatus, answers: Option<crate::protocol::Answers>) -> Json<AskReply> {
    Json(AskReply {
        known: true,
        status,
        answers,
    })
}

async fn mod_ask(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<AskReply>, ApiError> {
    let req: AskRequest = parse(&body)?;
    let session_id = req.session_id.clone();
    let question_id = req.question_id.clone();
    let deadline = tokio::time::Instant::now() + sh.poll_hold;
    {
        let mut state = sh.state();
        match state.ask(req, now_ms()) {
            Err(_) => {
                return Ok(Json(AskReply {
                    known: false,
                    status: AskStatus::Closed,
                    answers: None,
                }));
            }
            Ok((AskStatus::Open, _, out)) => sh.publish(out),
            Ok((status, answers, out)) => {
                sh.publish(out);
                return Ok(ask_reply(status, answers));
            }
        }
    }
    let guard = AskGuard {
        shared: sh.clone(),
        session_id: session_id.clone(),
        question_id: question_id.clone(),
        finished: false,
    };
    loop {
        let notified = sh.answered.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let status = sh.state().ask_status(&session_id, &question_id);
        match status {
            Some((AskStatus::Open, _)) => {}
            Some((status, answers)) => {
                guard.finish();
                return Ok(ask_reply(status, answers));
            }
            None => {
                guard.finish();
                return Ok(ask_reply(AskStatus::Closed, None));
            }
        }
        tokio::select! {
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => {
                guard.finish();
                return Ok(ask_reply(AskStatus::Open, None));
            }
        }
    }
}

async fn mod_question(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<QuestionReply>, ApiError> {
    let req: QuestionRequest = parse(&body)?;
    let mut state = sh.state();
    let reply = match state.question(req, now_ms()) {
        Ok((reply, out)) => {
            sh.publish(out);
            reply
        }
        Err(_) => QuestionReply {
            known: false,
            status: AskStatus::Closed,
            error: None,
        },
    };
    Ok(Json(reply))
}

async fn mod_notify(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<NotifyReply>, ApiError> {
    let req: NotifyRequest = parse(&body)?;
    let mut state = sh.state();
    let reply = match state.notify(&req.session_id, &req.title, &req.text, now_ms()) {
        Ok((id, out)) => {
            sh.publish(out);
            NotifyReply {
                known: true,
                notification_id: Some(id),
                devices: sh.connected().len(),
            }
        }
        Err(_) => NotifyReply {
            known: false,
            notification_id: None,
            devices: 0,
        },
    };
    Ok(Json(reply))
}

/// An item as the log names it.
fn describe(item: &QueueItem) -> String {
    format!("{:?} {:?} in {}", item.kind, item.key, item.project.name)
}

async fn mod_review(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<ReviewReply>, ApiError> {
    let mut req: ReviewRequest = parse(&body)?;
    let now = now_ms();
    let mut copies = Vec::new();
    if let ReviewAction::Post { key, files, .. } = &mut req.action
        && !files.is_empty()
    {
        let requests = std::mem::take(files);
        let found = sh
            .state()
            .session_info(&req.session_id)
            .map(|info| (QueueProject::of(info).id, info.cwd.clone()));
        let Some((project_id, cwd)) = found else {
            return Ok(Json(ReviewReply::default()));
        };
        let used = sh.queue().files_total_except(&project_id, key.trim());
        let budget = queue_files::MAX_FILES_TOTAL.saturating_sub(used);
        let dir = sh.queue_files_dir.clone();
        let made = tokio::task::spawn_blocking(move || {
            queue_files::copy_in(&dir, std::path::Path::new(&cwd), &requests, budget)
        })
        .await
        .unwrap_or(Err(queue_files::FileError::CopyFailed));
        match made {
            Ok(made) => copies = made,
            Err(e) => {
                return Ok(Json(ReviewReply {
                    known: true,
                    error: Some(e.as_str().to_string()),
                    ..Default::default()
                }));
            }
        }
    }
    let mut state = sh.state();
    let Some(info) = state.session_info(&req.session_id) else {
        queue_files::delete(&sh.queue_files_dir, copies.iter().map(|f| f.id.as_str()));
        return Ok(Json(ReviewReply::default()));
    };
    let project = QueueProject::of(info);
    let machine = info.machine.clone();
    let mut queue = sh.queue();
    let mut reply = ReviewReply {
        known: true,
        ..Default::default()
    };
    match req.action {
        ReviewAction::Post {
            key,
            kind,
            title,
            text,
            links,
            files: _,
            default,
            options,
        } => {
            let replaced = queue.file_ids_of(&project.id, key.trim());
            let post = Post {
                key,
                kind,
                title,
                text,
                links,
                files: copies.clone(),
                default,
                options,
            };
            match queue.post(project, &req.session_id, &machine, post, now) {
                Ok((item, new)) => {
                    queue_files::delete(&sh.queue_files_dir, replaced.iter().map(String::as_str));
                    eprintln!(
                        "queue {} {} {}",
                        item.id,
                        if new { "posted" } else { "updated" },
                        describe(&item)
                    );
                    let out = state.review_raise(&item, now);
                    sh.publish(out);
                    sh.publish_queue(&queue, vec![item.clone()], Vec::new());
                    reply.item = Some(item);
                }
                Err(e) => {
                    queue_files::delete(&sh.queue_files_dir, copies.iter().map(|f| f.id.as_str()));
                    reply.error = Some(e.as_str().to_string());
                }
            }
        }
        ReviewAction::List => {
            reply.items = queue.list(&project.id);
            reply.last_opened_ms = queue.last_opened_ms();
        }
        ReviewAction::Close { key } => match queue.close(&project.id, &key, now) {
            Ok(item) => {
                eprintln!("queue {} closed {}", item.id, describe(&item));
                let out = state.review_withdraw(&item.id, "seen");
                sh.publish(out);
                sh.publish_queue(&queue, vec![item.clone()], Vec::new());
                reply.item = Some(item);
            }
            Err(e) => reply.error = Some(e.as_str().to_string()),
        },
    }
    Ok(Json(reply))
}

/// Drops the queue's expired history and tells the clients.
fn expire_queue(sh: &Shared) {
    let mut state = sh.state();
    let mut queue = sh.queue();
    let now = now_ms();
    let files = queue.expired_file_ids(now);
    let removed = queue.expire(now);
    if removed.is_empty() {
        return;
    }
    queue_files::delete(&sh.queue_files_dir, files.iter().map(String::as_str));
    eprintln!("queue dropped {}", removed.join(" "));
    for id in &removed {
        let out = state.review_withdraw(id, "seen");
        sh.publish(out);
    }
    sh.publish_queue(&queue, Vec::new(), removed);
}

type Watches = std::collections::BTreeMap<String, std::collections::BTreeSet<String>>;

/// `watches.json`: device id to the sessions it watches. A missing or unreadable file is no watches.
fn load_watches(path: &std::path::Path) -> Watches {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

async fn sweep_loop(sh: Arc<Shared>) {
    let mut tick = tokio::time::interval(SWEEP_EVERY);
    loop {
        tick.tick().await;
        {
            let mut state = sh.state();
            let out = state.sweep(now_ms());
            sh.publish(out);
            sh.publish_commands(&mut state);
            sh.save_watches(&mut state);
        }
        expire_queue(&sh);
        let dir = sh.images_dir.clone();
        let _ = tokio::task::spawn_blocking(move || {
            images::cleanup(&dir, std::time::SystemTime::now(), images::KEEP);
        })
        .await;
    }
}

async fn addresses_loop(sh: Arc<Shared>) {
    let mut tick = tokio::time::interval(ADDRESSES_EVERY);
    tick.tick().await;
    loop {
        tick.tick().await;
        sh.refresh_addresses().await;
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
