//! The hubs this device is paired with: their saved credentials and the connections to them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use claude_hub::client::{self, Client, Credentials, Update};
use claude_hub::pairing::Pairing;
use claude_hub::protocol::ClientMsg;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tuidom_ui::Signal;

use crate::board::Board;

/// `$XDG_DATA_HOME/claude-tui/hubs`, else `~/.local/share/claude-tui/hubs`.
pub fn default_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    data.join("claude-tui").join("hubs")
}

/// The device name `pair` uses unless given one: `tui@<hostname>`.
pub fn default_device_name() -> String {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    format!("tui@{host}")
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The credentials file of a hub; refuses ids that aren't safe in a file name.
pub fn path_of(dir: &Path, hub_id: &str) -> anyhow::Result<PathBuf> {
    let safe = !hub_id.is_empty()
        && hub_id.len() <= 64
        && hub_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !safe {
        bail!("unusable hub id {hub_id:?}");
    }
    Ok(dir.join(format!("{hub_id}.json")))
}

fn saver(path: PathBuf) -> impl FnMut(&Credentials) -> anyhow::Result<()> + Send + 'static {
    move |creds: &Credentials| creds.save(&path)
}

/// Pairs with the hub in `payload` (the text `claude-hub pair` prints) as device `name`, saves the
/// credentials in `dir` and returns the client on the connection the pairing opened. Pairing again
/// with a hub already saved replaces its file.
pub async fn pair(dir: &Path, payload: &str, name: &str) -> anyhow::Result<Client> {
    let pairing = Pairing::parse(payload.trim()).context("not a claude-hub pairing code")?;
    let path = path_of(dir, &pairing.hub_id)?;
    let (credentials, connection) = client::pair(&pairing, name).await?;
    credentials.save(&path)?;
    Ok(Client::with_connection(
        credentials,
        connection,
        saver(path),
    ))
}

/// The saved credentials, sorted by file name, and a message for each file that couldn't be used.
pub fn load_credentials(dir: &Path) -> (Vec<Credentials>, Vec<String>) {
    let mut found = Vec::new();
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (found, errors);
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    for path in paths {
        match Credentials::load(&path) {
            Ok(creds) if path_of(dir, &creds.hub_id).ok().as_deref() == Some(path.as_path()) => {
                found.push(creds)
            }
            Ok(_) => errors.push(format!("{}: names another hub", path.display())),
            Err(e) => errors.push(format!("{e:#}")),
        }
    }
    (found, errors)
}

/// A client for every saved hub, each saving its refreshed credentials back to its own file, and
/// the files that couldn't be used. Every hub is listed on `board` as connecting.
pub fn load_all(dir: &Path, board: &SharedBoard) -> (Vec<Client>, Vec<String>) {
    let (credentials, errors) = load_credentials(dir);
    let mut clients = Vec::new();
    for creds in credentials {
        let Ok(path) = path_of(dir, &creds.hub_id) else {
            continue;
        };
        board.change(|b| b.add_hub(&creds.hub_id, &creds.machine));
        clients.push(Client::new(creds, saver(path)));
    }
    (clients, errors)
}

/// The board the hub tasks write and the signal the screen reads it from.
///
/// Writes go through one mutex and reach the signal with `set`: tuidom's `Signal::update` takes the
/// value out while its closure runs, and a concurrent `update` from another thread in that window is
/// dropped, which lost one hub's snapshot when two answered at once.
#[derive(Clone)]
pub struct SharedBoard {
    board: Arc<Mutex<Board>>,
    signal: Signal<Board>,
}

impl SharedBoard {
    pub fn new(signal: Signal<Board>) -> SharedBoard {
        SharedBoard {
            board: Arc::new(Mutex::new(signal.get())),
            signal,
        }
    }

    pub fn change(&self, f: impl FnOnce(&mut Board)) {
        let mut board = self.board.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut board);
        self.signal.set(board.clone());
    }
}

/// A running connection to one hub.
pub struct Link {
    pub hub_id: String,
    /// Messages for the hub, sent while the connection is up.
    pub outbox: mpsc::UnboundedSender<ClientMsg>,
    kick: Arc<Notify>,
    pub task: JoinHandle<()>,
}

impl Link {
    /// Drops the connection and connects again without waiting out the back-off.
    pub fn reconnect(&self) {
        self.kick.notify_one();
    }
}

/// Spawns the task that keeps `client` connected and folds what it hears into `board`. It ends
/// after the hub refuses the device. Must run inside a tokio runtime.
pub fn connect(board: &SharedBoard, mut client: Client) -> Link {
    let hub_id = client.credentials().hub_id.clone();
    let machine = client.credentials().machine.clone();
    let outbox = client.outbox();
    let kick = Arc::new(Notify::new());
    board.change(|b| b.add_hub(&hub_id, &machine));
    let task = tokio::spawn({
        let board = board.clone();
        let hub_id = hub_id.clone();
        let kick = Arc::clone(&kick);
        async move {
            loop {
                // `Client::next` may be dropped at any await: the saved token stays valid and a
                // dropped back-off just ends early.
                let update = tokio::select! {
                    update = client.next() => update,
                    () = kick.notified() => {
                        client.disconnect();
                        continue;
                    }
                };
                let last = matches!(update, Update::Refused { .. });
                board.change(|b| b.apply(&hub_id, &update, now_ms()));
                if last {
                    return;
                }
            }
        }
    });
    Link {
        hub_id,
        outbox,
        kick,
        task,
    }
}
