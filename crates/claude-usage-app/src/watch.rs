//! Reloading when the daemon rewrites `state.json`, and on a timer so relative times move on.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use claude_usage::daemon::STATE_FILE;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

pub struct Timing {
    /// Reload at least this often.
    pub tick: Duration,
    /// After a change, wait until the files have been quiet this long.
    pub quiet: Duration,
    /// But no longer than this after the first change.
    pub max_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            tick: Duration::from_secs(60),
            quiet: Duration::from_millis(300),
            max_wait: Duration::from_secs(3),
        }
    }
}

/// Calls `reload` now, after each change to `state.json` in `dir` (debounced), and every tick,
/// until it returns false. The watch is retried each round, so a state dir that appears later
/// is picked up.
pub fn run(dir: &Path, timing: &Timing, mut reload: impl FnMut() -> bool) {
    let (tx, rx) = mpsc::channel();
    let mut watcher = None;
    loop {
        if watcher.is_none() {
            watcher = watch(dir, tx.clone()).ok();
        }
        if !reload() {
            return;
        }
        match rx.recv_timeout(timing.tick) {
            Ok(()) => settle(&rx, timing.quiet, timing.max_wait),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => unreachable!("run holds a sender"),
        }
    }
}

fn watch(dir: &Path, tx: Sender<()>) -> notify::Result<RecommendedWatcher> {
    let target: PathBuf = dir.join(STATE_FILE);
    let mut w = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
        if let Ok(ev) = ev
            && !ev.kind.is_access()
            && ev.paths.iter().any(|p| p == &target)
        {
            let _ = tx.send(());
        }
    })?;
    // The daemon replaces the file by a rename, so the directory is watched, not the file.
    w.watch(dir, RecursiveMode::NonRecursive)?;
    Ok(w)
}

/// Returns once `rx` has been quiet for `quiet`, or `max_wait` after the call.
pub fn settle(rx: &Receiver<()>, quiet: Duration, max_wait: Duration) {
    let end = Instant::now() + max_wait;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match rx.recv_timeout(quiet.min(left)) {
            Ok(()) => continue,
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::thread;

    #[test]
    fn settle_waits_for_a_quiet_spell() {
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        thread::spawn(move || {
            for _ in 0..5 {
                tx.send(()).unwrap();
                thread::sleep(Duration::from_millis(40));
            }
            // Hold the sender so the channel stays open.
            thread::sleep(Duration::from_secs(5));
        });
        settle(&rx, Duration::from_millis(150), Duration::from_secs(3));
        let took = start.elapsed();
        // The last send is at about 160 ms, so quiet from about 310 ms.
        assert!(took >= Duration::from_millis(300), "{took:?}");
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn settle_gives_up_at_max_wait() {
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        thread::spawn(move || {
            loop {
                if tx.send(()).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        settle(&rx, Duration::from_millis(200), Duration::from_millis(500));
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(500), "{took:?}");
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn reloads_on_a_renamed_state_file_and_not_on_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let (tx, rx) = mpsc::channel();
        let timing = Timing {
            tick: Duration::from_secs(60),
            quiet: Duration::from_millis(50),
            max_wait: Duration::from_millis(500),
        };
        thread::spawn(move || {
            run(&path, &timing, || tx.send(Instant::now()).is_ok());
        });
        let t = Duration::from_secs(5);
        rx.recv_timeout(t).expect("the first load");

        fs::write(dir.path().join("usage.db-wal"), "x").unwrap();
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "reloaded for another file"
        );

        let tmp = dir.path().join("state.json.tmp");
        fs::write(&tmp, "{}").unwrap();
        fs::rename(&tmp, dir.path().join(STATE_FILE)).unwrap();
        rx.recv_timeout(t).expect("a reload after the rename");
    }

    #[test]
    fn reloads_on_the_tick_and_watches_a_dir_made_later() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("state");
        let watched = dir.clone();
        let (tx, rx) = mpsc::channel();
        let timing = Timing {
            tick: Duration::from_millis(200),
            quiet: Duration::from_millis(20),
            max_wait: Duration::from_millis(200),
        };
        thread::spawn(move || {
            run(&watched, &timing, || tx.send(()).is_ok());
        });
        let t = Duration::from_secs(5);
        rx.recv_timeout(t).expect("the first load");
        rx.recv_timeout(t).expect("a tick without a state dir");
        fs::create_dir(&dir).unwrap();
        rx.recv_timeout(t).expect("a tick");
        // The watch is set up at the start of this round; drain its reload, then write.
        thread::sleep(Duration::from_millis(50));
        while rx.try_recv().is_ok() {}
        fs::write(dir.join(STATE_FILE), "{}").unwrap();
        let start = Instant::now();
        rx.recv_timeout(t).expect("a reload after the write");
        assert!(
            start.elapsed() < Duration::from_millis(190),
            "{:?}",
            start.elapsed()
        );
    }
}
