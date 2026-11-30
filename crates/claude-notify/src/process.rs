//! Which Claude Code process a question belongs to, from `/proc`.
//!
//! After `/clear` the hooks get a new `session_id`, but the MCP server keeps running with the old
//! one in its environment. The Claude Code process stays the same, so a question also records
//! its server's parent, and a hook matches it against its own ancestors.

/// `<pid>:<start time>`: the start time (in clock ticks since boot) tells a reused pid apart.
pub fn key(pid: u32) -> Option<String> {
    let (_, start) = stat(pid)?;
    Some(format!("{pid}:{start}"))
}

/// Whether the process `key` names still runs: the same pid, started at the same time.
pub fn alive(key: &str) -> bool {
    key.split_once(':')
        .and_then(|(pid, _)| pid.parse().ok())
        .is_some_and(|pid| self::key(pid).as_deref() == Some(key))
}

/// The keys of this process's ancestors, nearest first.
pub fn ancestors() -> Vec<String> {
    let mut keys = Vec::new();
    let mut pid = std::os::unix::process::parent_id();
    while pid > 1 && keys.len() < 64 {
        let Some((ppid, start)) = stat(pid) else {
            break;
        };
        keys.push(format!("{pid}:{start}"));
        pid = ppid;
    }
    keys
}

/// The parent pid and start time from `/proc/<pid>/stat`.
fn stat(pid: u32) -> Option<(u32, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name (field 2) is in parentheses and may hold spaces or `)`.
    let rest = &text[text.rfind(')')? + 2..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // `rest` starts at field 3 (state): ppid is field 4, starttime field 22.
    Some((fields.get(1)?.parse().ok()?, fields.get(19)?.parse().ok()?))
}
