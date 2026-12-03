//! The paired hubs: their credentials on disk (one file per hub), one connection task per hub,
//! and the board they feed. Nothing here knows about Tauri.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, bail};
use claude_hub::client::{self, Client, Credentials, Update};
use claude_hub::pairing::Pairing;
use claude_hub::protocol::ServerMsg;
use serde::Serialize;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::board::{HubBoard, HubKey, SessionView};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Connecting,
    Connected {
        address: String,
    },
    Disconnected {
        error: String,
        retry_in_s: u64,
    },
    /// The hub turned the device away (revoked, or its token is unknown); it must pair again.
    Refused {
        reason: String,
    },
}

struct Hub {
    machine: String,
    addresses: Vec<String>,
    status: Status,
    board: HubBoard,
    kick: Arc<Notify>,
    task: Option<JoinHandle<()>>,
    /// Tells this hub's task from one it replaced, which may still deliver an update.
    generation: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HubView {
    pub hub_id: String,
    pub machine: String,
    pub addresses: Vec<String>,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardView {
    pub hubs: Vec<HubView>,
    /// Running sessions first (by project, then age), then the ended and disconnected ones,
    /// the latest first.
    pub sessions: Vec<SessionView>,
}

pub struct Hubs {
    dir: PathBuf,
    device_name: String,
    hubs: Mutex<BTreeMap<String, Hub>>,
    next_generation: Mutex<u64>,
    changed: Notify,
}

impl Hubs {
    /// `dir` holds one credentials file per hub, `<hub id>.json`.
    pub fn new(dir: PathBuf, device_name: String) -> Arc<Hubs> {
        Arc::new(Hubs {
            dir,
            device_name,
            hubs: Mutex::new(BTreeMap::new()),
            next_generation: Mutex::new(0),
            changed: Notify::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Hub>> {
        self.hubs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn path_of(&self, hub_id: &str) -> anyhow::Result<PathBuf> {
        let safe = !hub_id.is_empty()
            && hub_id.len() <= 64
            && hub_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !safe {
            bail!("unusable hub id {hub_id:?}");
        }
        Ok(self.dir.join(format!("{hub_id}.json")))
    }

    /// Starts a connection for every saved hub. Must run inside a tokio runtime. Returns the
    /// files it couldn't read.
    pub fn start_saved(self: &Arc<Self>) -> Vec<String> {
        let mut errors = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return errors;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        paths.sort();
        for path in paths {
            match Credentials::load(&path) {
                Ok(creds)
                    if self.path_of(&creds.hub_id).ok().as_deref() == Some(path.as_path()) =>
                {
                    let client = Client::new(creds.clone(), saver(path));
                    self.start(creds, client, Status::Connecting);
                }
                Ok(_) => errors.push(format!("{}: names another hub", path.display())),
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        errors
    }

    /// Pairs with the hub in `payload` (the text of `claude-hub pair`'s QR code), saves its
    /// credentials and starts its connection. Pairing again with a hub already here replaces it.
    /// Returns the hub's machine name.
    pub async fn pair(self: &Arc<Self>, payload: &str) -> anyhow::Result<String> {
        let pairing = Pairing::parse(payload.trim()).context("not a claude-hub pairing code")?;
        let path = self.path_of(&pairing.hub_id)?;
        let (creds, connection) = client::pair(&pairing, &self.device_name).await?;
        creds.save(&path)?;
        let machine = connection.hub.machine.clone();
        let address = connection.address.clone();
        let client = Client::with_connection(creds.clone(), connection, saver(path));
        self.start(creds, client, Status::Connected { address });
        Ok(machine)
    }

    fn start(self: &Arc<Self>, creds: Credentials, client: Client, status: Status) {
        let generation = {
            let mut next = self
                .next_generation
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *next += 1;
            *next
        };
        let kick = Arc::new(Notify::new());
        let hub_id = creds.hub_id.clone();
        let mut hubs = self.lock();
        if let Some(old) = hubs.get_mut(&hub_id)
            && let Some(task) = old.task.take()
        {
            task.abort();
        }
        let task = tokio::spawn(run(
            Arc::clone(self),
            hub_id.clone(),
            generation,
            client,
            Arc::clone(&kick),
        ));
        hubs.insert(
            hub_id,
            Hub {
                machine: creds.machine,
                addresses: creds.addresses,
                status,
                board: HubBoard::default(),
                kick,
                task: Some(task),
                generation,
            },
        );
        drop(hubs);
        self.changed.notify_one();
    }

    /// Forgets a hub: stops its connection and deletes its credentials. The hub still lists the
    /// device until `claude-hub clients revoke` removes it.
    pub fn remove(&self, hub_id: &str) -> anyhow::Result<bool> {
        let path = self.path_of(hub_id)?;
        let removed = self.lock().remove(hub_id);
        if let Some(task) = removed.as_ref().and_then(|h| h.task.as_ref()) {
            task.abort();
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("can't delete {}", path.display())),
        }
        self.changed.notify_one();
        Ok(removed.is_some())
    }

    /// Drops every hub's connection and connects again at once, resuming where it left off: for
    /// when the app returns to the foreground or the network comes back, when a connection may
    /// have died without a word or a retry may be waiting out its backoff.
    pub fn reconnect(&self) {
        for hub in self.lock().values() {
            hub.kick.notify_one();
        }
    }

    /// Waits until something on the board may have changed since the last call.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    pub fn view(&self) -> BoardView {
        let hubs = self.lock();
        let mut sessions = Vec::new();
        let mut views = Vec::new();
        for (id, hub) in hubs.iter() {
            let key = HubKey {
                hub_id: id,
                connected: matches!(hub.status, Status::Connected { .. }),
            };
            sessions.extend(hub.board.views(&key));
            views.push(HubView {
                hub_id: id.clone(),
                machine: hub.machine.clone(),
                addresses: hub.addresses.clone(),
                status: hub.status.clone(),
            });
        }
        views.sort_by(|a, b| a.machine.cmp(&b.machine).then(a.hub_id.cmp(&b.hub_id)));
        sessions.sort_by(|a, b| {
            let gone = |s: &SessionView| s.ended || !s.connected;
            gone(a).cmp(&gone(b)).then_with(|| {
                if gone(a) {
                    b.last_ms.cmp(&a.last_ms)
                } else {
                    a.project
                        .cmp(&b.project)
                        .then(a.first_seen_ms.cmp(&b.first_seen_ms))
                }
            })
        });
        BoardView {
            hubs: views,
            sessions,
        }
    }

    fn on_update(&self, hub_id: &str, generation: u64, update: Update) {
        let mut hubs = self.lock();
        let Some(hub) = hubs.get_mut(hub_id).filter(|h| h.generation == generation) else {
            return;
        };
        let changed = match update {
            Update::Connected { address } => {
                hub.status = Status::Connected { address };
                true
            }
            Update::Message(msg) => {
                if let ServerMsg::Welcome { hub: info, .. }
                | ServerMsg::Snapshot { hub: info, .. } = &msg
                {
                    hub.machine.clone_from(&info.machine);
                }
                hub.board.apply(&msg)
            }
            Update::Disconnected { error, retry_in } => {
                hub.status = Status::Disconnected {
                    error,
                    retry_in_s: retry_in.as_secs(),
                };
                true
            }
            Update::Refused { reason } => {
                hub.status = Status::Refused { reason };
                true
            }
        };
        drop(hubs);
        if changed {
            self.changed.notify_one();
        }
    }
}

fn saver(path: PathBuf) -> impl FnMut(&Credentials) -> anyhow::Result<()> + Send + 'static {
    move |creds: &Credentials| creds.save(&path)
}

async fn run(
    hubs: Arc<Hubs>,
    hub_id: String,
    generation: u64,
    mut client: Client,
    kick: Arc<Notify>,
) {
    loop {
        // `Client::next` can be dropped at any await: a login cut short leaves the saved token
        // valid (the hub keeps it until the new one is used), and a dropped backoff just ends early.
        let update = tokio::select! {
            update = client.next() => update,
            () = kick.notified() => {
                client.disconnect();
                continue;
            }
        };
        let last = matches!(update, Update::Refused { .. });
        hubs.on_update(&hub_id, generation, update);
        if last {
            return;
        }
    }
}

/// The name the hub lists this device under.
pub fn device_name() -> String {
    #[cfg(target_os = "android")]
    {
        let model = std::process::Command::new("getprop")
            .arg("ro.product.model")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        match model {
            Some(model) => format!("phone ({model})"),
            None => "phone".to_string(),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "desktop".to_string());
        format!("claude-app@{host}")
    }
}

/// Where the credentials go under the app's data directory.
pub fn hubs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("hubs")
}
