//! What the page gets: the view, or what went wrong in words the window can show.

use std::path::Path;

use claude_usage::daemon::STATE_FILE;
use claude_usage::store::DB_FILE;
use claude_usage::view::{self, View};
use jiff::Timestamp;
use serde::Serialize;

/// Weekly windows of history, counting the current one.
pub const WINDOWS: usize = 4;

#[derive(Debug, Clone, Serialize)]
pub struct Payload {
    pub view: Option<View>,
    pub error: Option<String>,
}

pub fn load(dir: Option<&Path>, now: Timestamp) -> Payload {
    let Some(dir) = dir else {
        return failed("No state directory: neither XDG_STATE_HOME nor HOME is set.".into());
    };
    if !dir.join(STATE_FILE).exists() {
        return failed(format!(
            "No {STATE_FILE} in {} yet. Is the claude-usage daemon running?",
            dir.display()
        ));
    }
    if !dir.join(DB_FILE).exists() {
        return failed(format!(
            "No {DB_FILE} in {} yet. Is the claude-usage daemon running?",
            dir.display()
        ));
    }
    match view::load(dir, WINDOWS, now) {
        Ok(v) => Payload {
            view: Some(v),
            error: None,
        },
        Err(e) => failed(format!("Could not read the usage data: {e:#}")),
    }
}

fn failed(error: String) -> Payload {
    Payload {
        view: None,
        error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_state_dir_says_the_daemon_may_not_run() {
        let dir = tempfile::tempdir().unwrap();
        let p = load(Some(dir.path()), Timestamp::now());
        assert!(p.view.is_none());
        let e = p.error.unwrap();
        assert!(e.contains("state.json") && e.contains("daemon"), "{e}");
    }

    #[test]
    fn no_state_dir_is_an_error_not_a_panic() {
        let p = load(None, Timestamp::now());
        assert!(p.view.is_none() && p.error.is_some());
    }

    #[test]
    fn a_broken_state_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(STATE_FILE), "not json").unwrap();
        std::fs::write(dir.path().join(DB_FILE), "").unwrap();
        let p = load(Some(dir.path()), Timestamp::now());
        assert!(p.error.unwrap().starts_with("Could not read"));
    }
}
