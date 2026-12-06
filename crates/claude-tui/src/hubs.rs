//! The hubs this device is paired with: their saved credentials and the connections to them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
use crate::sessions::Sessions;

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

/// The device name `pair` uses unless given one: `tui@<hostname>` for the default hubs dir, and
/// `tui@<hostname>:<folder>` for another, so a second device on the machine isn't paired under
/// the first one's name.
pub fn default_device_name(dir: &Path) -> String {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    device_name(&host, dir, &default_dir())
}

/// The folder naming a hubs dir is its own, or its parent's when it is called `hubs`.
fn device_name(host: &str, dir: &Path, default: &Path) -> String {
    if dir == default {
        return format!("tui@{host}");
    }
    let named = if dir.file_name().is_some_and(|n| n == "hubs") {
        dir.parent().unwrap_or(dir)
    } else {
        dir
    };
    match named.file_name() {
        Some(folder) => format!("tui@{host}:{}", folder.to_string_lossy()),
        None => format!("tui@{host}:{}", dir.display()),
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Holds `<dir>/.lock` for as long as it lives. Two clients on one device's credentials each
/// refresh the token the other holds, so only one may run per directory.
#[derive(Debug)]
pub struct DirLock {
    _file: std::fs::File,
}

/// Creates `dir` and takes its lock, or says another client holds it. The lock goes when the
/// process ends, however it ends.
pub fn lock_dir(dir: &Path) -> anyhow::Result<DirLock> {
    std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    let path = dir.join(".lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("can't open {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(DirLock { _file: file }),
        Err(std::fs::TryLockError::WouldBlock) => bail!(
            "another claude-tui is using {}: two clients on one device's credentials break each \
             other's tokens; pair a second device into another --dir",
            dir.display()
        ),
        Err(std::fs::TryLockError::Error(e)) => {
            Err(e).with_context(|| format!("can't lock {}", path.display()))
        }
    }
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

/// The board the hub tasks write and a revision the screen reads to know it changed.
///
/// The board stays in the mutex and the signal carries only a counter, `set` after the guard is
/// dropped: setting a signal runs its readers on the spot, and a reader that takes the mutex while
/// the writer still holds it, with the writer waiting for tuidom's runtime lock, is a deadlock. Writes
/// reach the signal with `set` and never `Signal::update`: it takes the value out while its closure
/// runs, and a concurrent `update` from another thread in that window is dropped, which lost one
/// hub's snapshot when two answered at once.
#[derive(Clone)]
pub struct SharedBoard {
    board: Arc<Mutex<Board>>,
    revision: Signal<u64>,
    counter: Arc<AtomicU64>,
}

impl SharedBoard {
    pub fn new(revision: Signal<u64>) -> SharedBoard {
        SharedBoard {
            board: Arc::new(Mutex::new(Board::default())),
            revision,
            counter: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn change(&self, f: impl FnOnce(&mut Board)) {
        {
            let mut board = self.board.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut board);
        }
        let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        self.revision.set(n);
    }

    /// Reads the board, depending on the revision. `f` must not touch a signal.
    pub fn read<R>(&self, f: impl FnOnce(&Board) -> R) -> R {
        self.revision.get();
        f(&self.board.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// Every hub's sessions, with the transcripts, and a revision the screen reads to know when they
/// changed.
///
/// The store is large, so it isn't copied into the signal: the signal carries a counter that is
/// `set` after each change, and readers take the lock. Writes never use `Signal::update`, for the
/// reason given on [`SharedBoard`].
#[derive(Clone)]
pub struct SharedSessions {
    sessions: Arc<Mutex<Sessions>>,
    revision: Signal<u64>,
    counter: Arc<AtomicU64>,
}

impl SharedSessions {
    pub fn new(revision: Signal<u64>) -> SharedSessions {
        SharedSessions {
            sessions: Arc::new(Mutex::new(Sessions::default())),
            revision,
            counter: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Changes the store; `f` says whether it changed anything a view shows. The lock is let go
    /// before the revision is set, since setting it runs the screen's readers right here.
    pub fn change<R>(&self, f: impl FnOnce(&mut Sessions) -> (bool, R)) -> R {
        let (changed, out) = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut sessions)
        };
        if changed {
            let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
            self.revision.set(n);
        }
        out
    }

    pub fn read<R>(&self, f: impl FnOnce(&Sessions) -> R) -> R {
        f(&self.sessions.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The revision, for a screen to depend on.
    pub fn revision(&self) -> Signal<u64> {
        self.revision
    }
}

/// The running connections, to send a message to a hub by its id. Hubs can be added and removed
/// while the app runs.
#[derive(Clone)]
pub struct Links(Arc<Mutex<Vec<Link>>>);

impl Links {
    pub fn new(links: Vec<Link>) -> Links {
        Links(Arc::new(Mutex::new(links)))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Link>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds a connection; one already there for the same hub is stopped and replaced.
    pub fn add(&self, link: Link) {
        let mut links = self.lock();
        if let Some(at) = links.iter().position(|l| l.hub_id == link.hub_id) {
            links.remove(at).task.abort();
        }
        links.push(link);
    }

    /// Stops a hub's connection and forgets it. False when there was none.
    pub fn remove(&self, hub_id: &str) -> bool {
        let mut links = self.lock();
        match links.iter().position(|l| l.hub_id == hub_id) {
            Some(at) => {
                links.remove(at).task.abort();
                true
            }
            None => false,
        }
    }

    /// The ids of the hubs connected to, in the order they were added.
    pub fn hub_ids(&self) -> Vec<String> {
        self.lock().iter().map(|l| l.hub_id.clone()).collect()
    }

    /// Reconnects one hub at once. False when there is no such hub.
    pub fn reconnect(&self, hub_id: &str) -> bool {
        match self.lock().iter().find(|l| l.hub_id == hub_id) {
            Some(link) => {
                link.reconnect();
                true
            }
            None => false,
        }
    }

    pub fn reconnect_all(&self) {
        for link in self.lock().iter() {
            link.reconnect();
        }
    }

    pub fn abort_all(&self) {
        for link in self.lock().iter() {
            link.task.abort();
        }
    }

    /// Hands `msg` to the hub's connection. False when there is no such hub or its task has ended.
    pub fn send(&self, hub_id: &str, msg: ClientMsg) -> bool {
        self.lock()
            .iter()
            .find(|l| l.hub_id == hub_id)
            .is_some_and(|l| l.outbox.send(msg).is_ok())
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

/// Spawns the task that keeps `client` connected and folds what it hears into `board` and
/// `sessions`, sending the retries the sessions ask for. It ends
/// after the hub refuses the device. Must run inside a tokio runtime.
pub fn connect(board: &SharedBoard, sessions: &SharedSessions, mut client: Client) -> Link {
    let hub_id = client.credentials().hub_id.clone();
    let machine = client.credentials().machine.clone();
    let outbox = client.outbox();
    let kick = Arc::new(Notify::new());
    board.change(|b| b.add_hub(&hub_id, &machine));
    let task = tokio::spawn({
        let board = board.clone();
        let sessions = sessions.clone();
        let outbox = outbox.clone();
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
                let outgoing = sessions.change(|s| {
                    let changed = s.apply(&hub_id, &update);
                    (changed, s.take_outgoing(&hub_id, now_ms()))
                });
                for msg in outgoing {
                    let _ = outbox.send(msg);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_outside_the_default_dir_is_named_by_its_folder() {
        let default = Path::new("/home/u/.local/share/claude-tui/hubs");
        assert_eq!(device_name("box", default, default), "tui@box");
        assert_eq!(
            device_name("box", Path::new("/tmp/run/hubs"), default),
            "tui@box:run"
        );
        assert_eq!(
            device_name("box", Path::new("/tmp/second"), default),
            "tui@box:second"
        );
    }
}
