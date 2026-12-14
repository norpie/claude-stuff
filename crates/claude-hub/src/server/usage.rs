//! The local `claude-usage` daemon's figures for clients: the usage window's payload
//! (`claude_usage::view`), read again when the daemon rewrites `state.json`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use claude_usage::daemon::STATE_FILE;
use claude_usage::store::DB_FILE;
use claude_usage::view;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, watch};

use super::now_ms;
use crate::protocol::UsageInfo;

/// Weekly windows of history, counting the current one, as the desktop window shows.
pub const DEFAULT_WINDOWS: usize = 4;

#[derive(Debug, Clone)]
pub struct UsageConfig {
    /// The daemon's state directory; none: usage is off.
    pub dir: Option<PathBuf>,
    pub windows: usize,
    /// Read again at least this often, and retry the watch of a directory that wasn't there.
    pub tick: Duration,
    /// After a change, wait until the directory has been quiet this long...
    pub quiet: Duration,
    /// ...but no longer than this after the first change.
    pub max_wait: Duration,
    /// How often the sessions' shares of the weekly limits are read from their transcripts.
    pub spend_every: Duration,
}

impl Default for UsageConfig {
    fn default() -> UsageConfig {
        UsageConfig {
            dir: None,
            windows: DEFAULT_WINDOWS,
            tick: Duration::from_secs(60),
            quiet: Duration::from_millis(300),
            max_wait: Duration::from_secs(3),
            spend_every: super::spend::SPEND_EVERY,
        }
    }
}

fn unavailable(reason: &str) -> UsageInfo {
    UsageInfo {
        available: false,
        view: None,
        reason: Some(reason.to_string()),
        updated_ms: now_ms(),
    }
}

pub fn off() -> UsageInfo {
    unavailable("off")
}

/// Reads the daemon's files (the store read-only); blocks.
pub fn load(dir: &Path, windows: usize) -> UsageInfo {
    if !dir.join(STATE_FILE).is_file() || !dir.join(DB_FILE).is_file() {
        return unavailable("no_daemon");
    }
    let read = view::load(dir, windows, jiff::Timestamp::now())
        .and_then(|v| serde_json::to_value(v).map_err(Into::into));
    match read {
        Ok(view) => UsageInfo {
            available: true,
            view: Some(view),
            reason: None,
            updated_ms: now_ms(),
        },
        Err(e) => {
            eprintln!("can't read the usage in {}: {e:#}", dir.display());
            unavailable("read_failed")
        }
    }
}

/// Whether two readings would show the same; the time they were made is left out.
pub fn same(a: &UsageInfo, b: &UsageInfo) -> bool {
    let figures = |u: &UsageInfo| {
        u.view.clone().map(|mut v| {
            if let Some(o) = v.as_object_mut() {
                o.remove("generated_at");
            }
            v
        })
    };
    a.available == b.available && a.reason == b.reason && figures(a) == figures(b)
}

/// The first reading, before the hub takes clients.
pub async fn first(cfg: &UsageConfig) -> UsageInfo {
    let Some(dir) = cfg.dir.clone() else {
        return off();
    };
    let windows = cfg.windows;
    tokio::task::spawn_blocking(move || load(&dir, windows))
        .await
        .unwrap_or_else(|_| unavailable("read_failed"))
}

/// Reads again after each change to `state.json` (debounced) and every tick, and puts a reading
/// that differs from the last into `tx`.
pub(super) async fn run(cfg: UsageConfig, tx: watch::Sender<UsageInfo>) {
    let Some(dir) = cfg.dir.clone() else {
        return;
    };
    let (events, mut changed) = mpsc::unbounded_channel();
    let mut watcher: Option<RecommendedWatcher> = None;
    let mut first = true;
    loop {
        if watcher.is_none() {
            watcher = watch_dir(&dir, events.clone()).ok();
        }
        let mut again = false;
        if !first {
            let (d, windows) = (dir.clone(), cfg.windows);
            let fresh = tokio::task::spawn_blocking(move || load(&d, windows))
                .await
                .unwrap_or_else(|_| unavailable("read_failed"));
            if fresh.reason.as_deref() == Some("no_daemon") {
                // The directory may have been removed and made again, taking the watch with it.
                watcher = watch_dir(&dir, events.clone()).ok();
                // Files that came before the new watch would otherwise wait for the tick.
                again = dir.join(STATE_FILE).is_file() && dir.join(DB_FILE).is_file();
            }
            tx.send_if_modified(|last| {
                if same(last, &fresh) {
                    return false;
                }
                eprintln!("usage {}", fresh.reason.as_deref().unwrap_or("updated"));
                *last = fresh;
                true
            });
        }
        first = false;
        if again {
            continue;
        }
        tokio::select! {
            got = changed.recv() => {
                if got.is_none() {
                    return;
                }
                settle(&mut changed, cfg.quiet, cfg.max_wait).await;
            }
            () = tokio::time::sleep(cfg.tick) => {}
        }
    }
}

/// Watches `dir` for changes to `state.json`; while `dir` doesn't exist, its parent for `dir`
/// being made.
fn watch_dir(dir: &Path, tx: mpsc::UnboundedSender<()>) -> notify::Result<RecommendedWatcher> {
    let target = dir.join(STATE_FILE);
    let made = dir.to_path_buf();
    let mut w = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
        if let Ok(ev) = ev
            && !ev.kind.is_access()
            && ev.paths.iter().any(|p| p == &target || p == &made)
        {
            let _ = tx.send(());
        }
    })?;
    // The daemon replaces the file by a rename, so the directory is watched, not the file.
    match w.watch(dir, RecursiveMode::NonRecursive) {
        Ok(()) => Ok(w),
        Err(e) => {
            let parent = dir.parent().ok_or(e)?;
            w.watch(parent, RecursiveMode::NonRecursive)?;
            Ok(w)
        }
    }
}

/// Returns once `rx` has been quiet for `quiet`, or `max_wait` after the call.
pub(super) async fn settle(
    rx: &mut mpsc::UnboundedReceiver<()>,
    quiet: Duration,
    max_wait: Duration,
) {
    let end = tokio::time::Instant::now() + max_wait;
    loop {
        let left = end.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return;
        }
        match tokio::time::timeout(quiet.min(left), rx.recv()).await {
            Ok(Some(())) => continue,
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_daemon_is_unavailable_and_a_broken_state_a_failed_read() {
        let dir = tempfile::tempdir().unwrap();
        let u = load(dir.path(), 4);
        assert!(!u.available);
        assert_eq!(u.reason.as_deref(), Some("no_daemon"));
        assert_eq!(off().reason.as_deref(), Some("off"));

        std::fs::write(dir.path().join(STATE_FILE), "not json").unwrap();
        std::fs::write(dir.path().join(DB_FILE), "").unwrap();
        let u = load(dir.path(), 4);
        assert_eq!(
            (u.available, u.reason.as_deref()),
            (false, Some("read_failed"))
        );
    }

    #[test]
    fn readings_differing_only_in_when_they_were_made_are_the_same() {
        let at = |t: &str, pct: f64| UsageInfo {
            available: true,
            view: Some(serde_json::json!({"generated_at": t, "state": {"p": pct}})),
            reason: None,
            updated_ms: 1,
        };
        assert!(same(&at("a", 1.0), &at("b", 1.0)));
        assert!(!same(&at("a", 1.0), &at("a", 2.0)));
        assert!(!same(&at("a", 1.0), &off()));
        assert!(same(&off(), &off()));
    }
}
