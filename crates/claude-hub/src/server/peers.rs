//! The other machines' hubs and the orchestrator messages exchanged with them. A link is one
//! connection with a peer, dialled from here or accepted by `clients`; both carry [`PeerFrame`]s.
//!
//! The registry's lock and the state lock are never held together.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State as AxumState;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::devices::{self, DeviceKind, is_peer_name};
use super::{ApiError, Shared, config, now_ms, parse};
use crate::client::{self, Client, Credentials, Update};
use crate::pairing::Pairing;
use crate::protocol::{
    ClientMsg, CommandStatus, PeerAction, PeerFrame, PeerInfo, PeerReply, PeerRequest, PeerStatus,
    ServerMsg, SessionRole,
};
use crate::state::{COMMAND_TEXT_MAX, peer_text};

/// Messages from one peer being delivered at once; one more is answered `busy`.
const DELIVERING_MAX: usize = 8;
/// Message ids remembered per peer, so a repeat is delivered once.
const SEEN_KEPT: usize = 256;
const ID_MAX: usize = 64;

/// The config's `peers` and the link's time limits.
#[derive(Debug, Clone)]
pub struct PeersConfig {
    /// The machines this hub may dial.
    pub names: Vec<String>,
    /// How long the orchestrator's mod has to take a message.
    pub take_wait: Duration,
    /// How long a send waits for the peer's result.
    pub result_wait: Duration,
    /// An accepted link with nothing heard for this long is dropped; a dialler's pings keep a
    /// quiet one alive, so this is longer than `ping_after`.
    pub silence: Duration,
    /// How often the links are told whether there is an orchestrator, if that changed.
    pub look: Duration,
    /// See [`Client::set_keepalive`].
    pub ping_after: Duration,
    pub pong_wait: Duration,
}

impl Default for PeersConfig {
    fn default() -> PeersConfig {
        PeersConfig {
            names: Vec::new(),
            take_wait: Duration::from_secs(8),
            result_wait: Duration::from_secs(15),
            silence: Duration::from_secs(30),
            look: Duration::from_secs(2),
            ping_after: client::PING_AFTER,
            pong_wait: client::PONG_WAIT,
        }
    }
}

type Outcome = Result<(), String>;
type SendFn = Box<dyn Fn(PeerFrame) + Send>;

struct Link {
    id: u64,
    send: SendFn,
    /// The other side's `state` has come.
    usable: bool,
    /// The other side has an orchestrator, as it last said.
    theirs: bool,
    /// What it was last told of ours.
    told: bool,
}

struct Waiting {
    link: u64,
    done: oneshot::Sender<Outcome>,
}

#[derive(Default)]
struct Peer {
    links: Vec<Link>,
    waiting: HashMap<String, Waiting>,
    seen: VecDeque<(String, watch::Receiver<Option<Outcome>>)>,
    delivering: usize,
    dial: Option<JoinHandle<()>>,
    refused: bool,
    since_ms: Option<u64>,
    error: Option<String>,
}

impl Peer {
    /// The newest link that can carry a message.
    fn link(&self) -> Option<&Link> {
        self.links.iter().rev().find(|l| l.usable)
    }

    fn send_on(&self, link: u64, frame: PeerFrame) {
        if let Some(link) = self.links.iter().find(|l| l.id == link) {
            (link.send)(frame);
        }
    }
}

#[derive(Default)]
struct Registry {
    peers: BTreeMap<String, Peer>,
    next_link: u64,
    stopped: bool,
}

pub(super) struct Peers {
    pub(super) config: PeersConfig,
    /// The credentials of the peers dialled, a file each.
    dir: PathBuf,
    registry: Mutex<Registry>,
    /// Held while a peer is added, so two can't both start to dial.
    adding: tokio::sync::Mutex<()>,
}

/// Takes its link out of the registry when the connection's task ends, however it ends.
pub(super) struct LinkGuard {
    sh: Arc<Shared>,
    name: String,
    id: u64,
}

impl Drop for LinkGuard {
    fn drop(&mut self) {
        let mut registry = self.sh.peers.registry();
        let Some(peer) = registry.peers.get_mut(&self.name) else {
            return;
        };
        let was = peer.link().is_some();
        // Whatever the link had queued goes with it: a failed send must never arrive later.
        peer.links.retain(|l| l.id != self.id);
        peer.waiting.retain(|_, w| w.link != self.id);
        if was && peer.link().is_none() {
            peer.since_ms = Some(now_ms());
            eprintln!("peer {} unreachable", self.name);
        }
    }
}

impl Peers {
    pub(super) fn new(config: PeersConfig, dir: PathBuf) -> anyhow::Result<Peers> {
        if let Some(bad) = config.names.iter().find(|n| !is_peer_name(n)) {
            anyhow::bail!("`{bad}` in `peers` is not a machine name");
        }
        Ok(Peers {
            config,
            dir,
            registry: Mutex::default(),
            adding: tokio::sync::Mutex::new(()),
        })
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn credentials_path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.json"))
    }

    /// Ends the dial tasks, and starts no more.
    pub(super) async fn stop(&self) {
        let dials: Vec<JoinHandle<()>> = {
            let mut registry = self.registry();
            registry.stopped = true;
            registry
                .peers
                .values_mut()
                .filter_map(|p| p.dial.take())
                .collect()
        };
        for dial in dials {
            dial.abort();
            let _ = dial.await;
        }
    }
}

/// A new connection with `name`, which gets our `state` first.
pub(super) fn open(sh: &Arc<Shared>, name: &str, send: SendFn) -> LinkGuard {
    let orchestrator = sh.state().orchestrator().is_some();
    send(PeerFrame::State { orchestrator });
    let mut registry = sh.peers.registry();
    registry.next_link += 1;
    let id = registry.next_link;
    let peer = registry.peers.entry(name.to_string()).or_default();
    peer.refused = false;
    peer.links.push(Link {
        id,
        send,
        usable: false,
        theirs: false,
        told: orchestrator,
    });
    LinkGuard {
        sh: sh.clone(),
        name: name.to_string(),
        id,
    }
}

impl LinkGuard {
    /// A frame that came in on this link.
    pub(super) fn received(&self, frame: PeerFrame) {
        match frame {
            PeerFrame::State { orchestrator } => {
                let mut registry = self.sh.peers.registry();
                let Some(peer) = registry.peers.get_mut(&self.name) else {
                    return;
                };
                let was = peer.link().is_some();
                if let Some(link) = peer.links.iter_mut().find(|l| l.id == self.id) {
                    link.usable = true;
                    link.theirs = orchestrator;
                }
                if !was && peer.link().is_some() {
                    peer.since_ms = Some(now_ms());
                    peer.error = None;
                    eprintln!("peer {} connected", self.name);
                }
            }
            PeerFrame::Message { id, text } => self.message(id, text),
            PeerFrame::Result {
                id,
                accepted,
                reason,
            } => {
                let mut registry = self.sh.peers.registry();
                if let Some(peer) = registry.peers.get_mut(&self.name)
                    && let Some(waiting) = peer.waiting.remove(&id)
                {
                    let outcome = if accepted {
                        Ok(())
                    } else {
                        Err(reason.unwrap_or_else(|| "refused".to_string()))
                    };
                    let _ = waiting.done.send(outcome);
                }
            }
            PeerFrame::Other => {}
        }
    }

    fn message(&self, id: String, text: String) {
        let valid = (1..=ID_MAX).contains(&id.len())
            && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !valid {
            eprintln!("peer {}: a message with a bad id ignored", self.name);
            return;
        }
        let (sh, name, link) = (self.sh.clone(), self.name.clone(), self.id);
        let mut registry = self.sh.peers.registry();
        let Some(peer) = registry.peers.get_mut(&self.name) else {
            return;
        };
        if let Some((_, first)) = peer.seen.iter().find(|(seen, _)| *seen == id) {
            let mut first = first.clone();
            tokio::spawn(async move {
                let outcome = match first.wait_for(Option::is_some).await {
                    Ok(outcome) => outcome.clone(),
                    Err(_) => None,
                };
                if let Some(outcome) = outcome {
                    answer(&sh, &name, link, id, outcome);
                }
            });
            return;
        }
        if peer.delivering >= DELIVERING_MAX {
            peer.send_on(link, result(id, Err("busy".to_string())));
            return;
        }
        peer.delivering += 1;
        let (done, seen) = watch::channel(None);
        if peer.seen.len() >= SEEN_KEPT {
            peer.seen.pop_front();
        }
        peer.seen.push_back((id.clone(), seen));
        drop(registry);
        tokio::spawn(async move {
            let outcome = deliver(&sh, &name, &id, &text).await;
            match &outcome {
                Ok(()) => eprintln!("message from peer {name} delivered"),
                Err(reason) => eprintln!("message from peer {name} refused: {reason}"),
            }
            done.send_replace(Some(outcome.clone()));
            if let Some(peer) = sh.peers.registry().peers.get_mut(&name) {
                peer.delivering -= 1;
            }
            answer(&sh, &name, link, id, outcome);
        });
    }
}

fn result(id: String, outcome: Outcome) -> PeerFrame {
    PeerFrame::Result {
        id,
        accepted: outcome.is_ok(),
        reason: outcome.err(),
    }
}

/// Sends a message's result back on the link it came in on, if that is still there.
fn answer(sh: &Shared, name: &str, link: u64, id: String, outcome: Outcome) {
    if let Some(peer) = sh.peers.registry().peers.get(name) {
        peer.send_on(link, result(id, outcome));
    }
}

/// Queues the message for the orchestrator and waits until its mod has taken it.
async fn deliver(sh: &Shared, from: &str, id: &str, text: &str) -> Outcome {
    let mut changes = sh.commands_tx.subscribe();
    let (session_id, command_id) = {
        let mut state = sh.state();
        let queued = state.peer_message(from, id, text, now_ms());
        sh.publish_commands(&mut state);
        queued?
    };
    let deadline = Instant::now() + sh.peers.config.take_wait;
    loop {
        {
            let mut state = sh.state();
            match state.command_outcome(&session_id, &command_id) {
                Some((CommandStatus::Pending, _)) if Instant::now() >= deadline => {
                    state.refuse_command(&session_id, &command_id, "not_taken", now_ms());
                    sh.publish_commands(&mut state);
                    return Err("not_taken".to_string());
                }
                Some((CommandStatus::Pending, _)) => {}
                Some((CommandStatus::Refused, reason)) => {
                    return Err(reason.unwrap_or_else(|| "refused".to_string()));
                }
                Some(_) => return Ok(()),
                None => return Err("not_taken".to_string()),
            }
        }
        // Any change, a lag included, is a reason to look again.
        let _ = tokio::time::timeout_at(deadline, changes.recv()).await;
    }
}

/// Sends `text` to `to`'s orchestrator. Nothing is kept for later: with no link, it fails now.
async fn send(sh: &Arc<Shared>, to: &str, text: String) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("empty".to_string());
    }
    if peer_text(&sh.hub.machine, &text).len() > COMMAND_TEXT_MAX {
        return Err("too_long".to_string());
    }
    if !names(sh).contains(to) {
        return Err("unknown_peer".to_string());
    }
    let id = devices::random_hex(16).map_err(|_| "server_error".to_string())?;
    let done = {
        let mut registry = sh.peers.registry();
        let unreachable = || "unreachable".to_string();
        let peer = registry.peers.get_mut(to).ok_or_else(unreachable)?;
        let link = peer.link().ok_or_else(unreachable)?.id;
        let (done, wait) = oneshot::channel();
        peer.waiting.retain(|_, w| !w.done.is_closed());
        peer.waiting.insert(id.clone(), Waiting { link, done });
        peer.send_on(
            link,
            PeerFrame::Message {
                id: id.clone(),
                text,
            },
        );
        wait
    };
    match tokio::time::timeout(sh.peers.config.result_wait, done).await {
        Ok(Ok(outcome)) => outcome,
        // The link went, or no result came: the message may have arrived.
        Ok(Err(_)) | Err(_) => {
            if let Some(peer) = sh.peers.registry().peers.get_mut(to) {
                peer.waiting.remove(&id);
            }
            Err("no_answer".to_string())
        }
    }
}

/// The peers that paired with this hub.
fn paired_with_us(sh: &Shared) -> BTreeSet<String> {
    sh.devices()
        .list()
        .iter()
        .filter(|d| d.kind == DeviceKind::Peer)
        .map(|d| d.name.clone())
        .collect()
}

/// Every peer there is: listed in the config, paired with us, or linked now.
fn names(sh: &Shared) -> BTreeSet<String> {
    let mut names = paired_with_us(sh);
    names.extend(sh.peers.config.names.iter().cloned());
    let registry = sh.peers.registry();
    names.extend(
        registry
            .peers
            .iter()
            .filter(|(_, p)| !p.links.is_empty())
            .map(|(name, _)| name.clone()),
    );
    names
}

pub(super) fn list(sh: &Shared) -> Vec<PeerInfo> {
    let paired = paired_with_us(sh);
    let names = names(sh);
    let registry = sh.peers.registry();
    names
        .into_iter()
        .map(|name| {
            let peer = registry.peers.get(&name);
            let link = peer.and_then(Peer::link);
            let status = match (link, peer) {
                (Some(_), _) => PeerStatus::Connected,
                (None, Some(p)) if p.refused => PeerStatus::Refused,
                (None, Some(p)) if p.dial.is_some() => PeerStatus::Unreachable,
                _ if paired.contains(&name) => PeerStatus::Unreachable,
                _ => PeerStatus::NotPaired,
            };
            PeerInfo {
                orchestrator: link.is_some_and(|l| l.theirs),
                since_ms: peer.and_then(|p| p.since_ms),
                error: peer.and_then(|p| p.error.clone()),
                status,
                name,
            }
        })
        .collect()
}

/// Dials the listed peers there are credentials for.
pub(super) fn start(sh: &Arc<Shared>) {
    for name in &sh.peers.config.names {
        let path = sh.peers.credentials_path(name);
        if !path.exists() {
            continue;
        }
        match Credentials::load(&path) {
            Ok(credentials) => {
                let save = path.clone();
                let client = Client::new(credentials, move |c| c.save(&save));
                spawn_dial(sh, name, client);
            }
            Err(e) => eprintln!("peer {name}: {e:#}"),
        }
    }
}

fn spawn_dial(sh: &Arc<Shared>, name: &str, mut client: Client) {
    client.set_keepalive(sh.peers.config.ping_after, sh.peers.config.pong_wait);
    let mut registry = sh.peers.registry();
    if registry.stopped {
        return;
    }
    let task = tokio::spawn(dial(sh.clone(), name.to_string(), client));
    let peer = registry.peers.entry(name.to_string()).or_default();
    peer.refused = false;
    peer.error = None;
    peer.dial = Some(task);
}

async fn dial(sh: Arc<Shared>, name: String, mut client: Client) {
    let mut link: Option<LinkGuard> = None;
    loop {
        match client.next().await {
            Update::Connected { .. } => {
                let outbox = client.outbox();
                let send = Box::new(move |frame| {
                    let _ = outbox.send(ClientMsg::Peer { frame });
                });
                link = Some(open(&sh, &name, send));
            }
            Update::Message(ServerMsg::Peer { frame }) => {
                if let Some(link) = &link {
                    link.received(frame);
                }
            }
            Update::Message(_) => {}
            Update::Disconnected { error, .. } => {
                // The link goes first, so nothing is put in the outbox after it is emptied.
                link = None;
                client.clear_outbox();
                if let Some(peer) = sh.peers.registry().peers.get_mut(&name) {
                    peer.error = Some(error);
                }
            }
            Update::Refused { reason } => {
                drop(link);
                eprintln!("peer {name} refused us: {reason}");
                if let Some(peer) = sh.peers.registry().peers.get_mut(&name) {
                    peer.refused = true;
                    peer.error = Some(reason);
                    peer.since_ms = Some(now_ms());
                }
                return;
            }
        }
    }
}

/// Tells each link when the answer to "is there an orchestrator" changes.
pub(super) async fn watch_orchestrator(sh: Arc<Shared>) {
    let mut every = tokio::time::interval(sh.peers.config.look);
    loop {
        every.tick().await;
        let orchestrator = sh.state().orchestrator().is_some();
        let mut registry = sh.peers.registry();
        for link in registry.peers.values_mut().flat_map(|p| &mut p.links) {
            if link.told != orchestrator {
                link.told = orchestrator;
                (link.send)(PeerFrame::State { orchestrator });
            }
        }
    }
}

/// Why a peer wasn't added, as `claude-hub peer add` prints it.
pub(super) enum AddError {
    BadPayload(String),
    NotPeer,
    NotListed(String),
    Failed(String),
}

impl std::fmt::Display for AddError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AddError::BadPayload(e) | AddError::Failed(e) => write!(f, "{e}"),
            AddError::NotPeer => write!(
                f,
                "not_peer: this code pairs a client; make one with `claude-hub pair --peer` on \
                 the other machine"
            ),
            AddError::NotListed(name) => write!(
                f,
                "not_listed: `{name}` is not in this hub's `peers`; add it to the config and \
                 restart the hub"
            ),
        }
    }
}

/// Pairs with the hub whose payload this is and starts to dial it. Returns its name.
pub(super) async fn add(sh: &Arc<Shared>, payload: &str) -> Result<String, AddError> {
    let pairing = Pairing::parse(payload).map_err(|e| AddError::BadPayload(e.to_string()))?;
    if !pairing.peer {
        return Err(AddError::NotPeer);
    }
    let name = pairing.machine.clone();
    if !sh.peers.config.names.contains(&name) {
        return Err(AddError::NotListed(name));
    }
    let _adding = sh.peers.adding.lock().await;
    let (credentials, connection) = client::pair(&pairing, &sh.hub.machine)
        .await
        .map_err(|e| AddError::Failed(format!("{e:#}")))?;
    // The old task saves its tokens to the same file, so it ends before the new one is written.
    let old = sh
        .peers
        .registry()
        .peers
        .get_mut(&name)
        .and_then(|p| p.dial.take());
    if let Some(old) = old {
        old.abort();
        let _ = old.await;
    }
    let path = sh.peers.credentials_path(&name);
    config::ensure_private_dir(&sh.peers.dir)
        .and_then(|()| credentials.save(&path))
        .map_err(|e| AddError::Failed(format!("{e:#}")))?;
    let client = Client::with_connection(credentials, connection, move |c| c.save(&path));
    spawn_dial(sh, &name, client);
    eprintln!("peer {name} added");
    Ok(name)
}

/// `POST /mod/peer`.
pub(super) async fn mod_peer(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<PeerReply>, ApiError> {
    let request: PeerRequest = parse(&body)?;
    let role = sh
        .state()
        .session_info(&request.session_id)
        .map(|i| i.role == Some(SessionRole::Orchestrator));
    let mut reply = PeerReply {
        known: role.is_some(),
        error: None,
        peers: Vec::new(),
    };
    match (role, request.action) {
        (None, _) => {}
        (Some(false), _) => reply.error = Some("not_orchestrator".to_string()),
        (Some(true), PeerAction::List) => reply.peers = list(&sh),
        (Some(true), PeerAction::Send { to, text }) => {
            reply.error = send(&sh, &to, text).await.err();
        }
    }
    Ok(Json(reply))
}
