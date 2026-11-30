//! Where a message comes from: this machine's host name and the project a session runs in.

use std::path::Path;

/// The host and project a message names, as in `jupiter · claude`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub host: String,
    pub project: String,
}

impl Origin {
    pub fn new(host: impl Into<String>, project: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            project: project.into(),
        }
    }

    /// This machine, in the project of `cwd`.
    pub fn here(cwd: &Path) -> Self {
        Self::new(host_name(), project_name(cwd))
    }

    /// `jupiter · claude: <what>`.
    pub fn title(&self, what: &str) -> String {
        format!("{} · {}: {what}", self.host, self.project)
    }
}

/// The short host name (up to the first dot), or `unknown-host`.
pub fn host_name() -> String {
    let full = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_default();
    match full.trim().split('.').next() {
        Some(h) if !h.is_empty() => h.to_owned(),
        _ => "unknown-host".to_owned(),
    }
}

/// The directory name of the git repository `cwd` is in. A worktree under
/// `<repo>/.claude/worktrees/<name>` counts as `<repo>`. Without a repository above it, the
/// directory name of `cwd` itself.
pub fn project_name(cwd: &Path) -> String {
    const WORKTREES: &str = "/.claude/worktrees/";
    let text = cwd.to_string_lossy();
    let base = match text.find(WORKTREES) {
        Some(i) if text.len() > i + WORKTREES.len() => Path::new(&text[..i]),
        _ => cwd,
    };
    let repo = base
        .ancestors()
        .find(|dir| dir.join(".git").symlink_metadata().is_ok())
        .unwrap_or(base);
    match repo.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => repo.to_string_lossy().into_owned(),
    }
}
