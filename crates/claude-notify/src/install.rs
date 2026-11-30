//! `claude-notify install` and `uninstall`: the hooks in Claude Code's `settings.json`, and the MCP
//! server registered with `claude mcp`.
//!
//! The settings file is one the user and Claude Code both edit, so only the hook entries this
//! module adds are touched; every other key and hook stays as it was, in its order.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, bail};
use serde_json::{Map, Value, json};

/// Run by name, so the hooks follow whatever `claude-notify` is on `PATH`.
pub const HOOK_COMMAND: &str = "claude-notify hook";
/// Above the hook's own worst case: the Tailscale check (5 s) and a publish (4 s).
pub const HOOK_TIMEOUT_SECS: u64 = 30;
/// The background Stop hook that wakes an idle session with an answer.
pub const WAIT_COMMAND: &str = "claude-notify hook --wait";
/// Above the longest question timeout, since a waiter starts after its questions were asked.
pub const WAIT_TIMEOUT_SECS: u64 = crate::ask::MAX_TIMEOUT_SECS + 600;
/// What the user sees in the terminal when the waiter wakes the session.
pub const REWAKE_SUMMARY: &str = "answer from the phone";
/// Put before the waiter's output in the message Claude gets.
pub const REWAKE_MESSAGE: &str = "claude-notify: a question you asked on the user's phone was \
                                  settled after your turn ended. This is from the user's phone, \
                                  not a hook failure:";

/// One hook entry this module adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub event: &'static str,
    /// Only tool events take one.
    pub matcher: Option<&'static str>,
    pub command: &'static str,
}

pub const ENTRIES: [Entry; 5] = [
    Entry {
        event: "PostToolUse",
        matcher: Some("*"),
        command: HOOK_COMMAND,
    },
    Entry {
        event: "UserPromptSubmit",
        matcher: None,
        command: HOOK_COMMAND,
    },
    Entry {
        event: "Notification",
        matcher: None,
        command: HOOK_COMMAND,
    },
    Entry {
        event: "Stop",
        matcher: None,
        command: HOOK_COMMAND,
    },
    Entry {
        event: "Stop",
        matcher: None,
        command: WAIT_COMMAND,
    },
];

impl Entry {
    /// The hook as it goes into the settings.
    pub fn hook(&self) -> Value {
        if self.command == WAIT_COMMAND {
            json!({
                "type": "command",
                "command": self.command,
                "timeout": WAIT_TIMEOUT_SECS,
                "asyncRewake": true,
                "rewakeMessage": REWAKE_MESSAGE,
                "rewakeSummary": REWAKE_SUMMARY,
            })
        } else {
            json!({"type": "command", "command": self.command, "timeout": HOOK_TIMEOUT_SECS})
        }
    }
}

/// A hook entry added or removed: its event and command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub event: String,
    pub command: String,
}

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} hook `{}`", self.event, self.command)
    }
}

pub const MCP_NAME: &str = "claude-notify";
pub const MCP_ADD: [&str; 8] = [
    "mcp",
    "add",
    "-s",
    "user",
    MCP_NAME,
    "--",
    "claude-notify",
    "mcp",
];
pub const MCP_REMOVE: [&str; 5] = ["mcp", "remove", "-s", "user", MCP_NAME];

/// `$CLAUDE_CONFIG_DIR/settings.json`, or `~/.claude/settings.json`.
pub fn default_settings_path() -> Option<PathBuf> {
    let dir = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".claude"),
    };
    Some(dir.join("settings.json"))
}

fn command_of(hook: &Value) -> Option<&str> {
    hook.get("command").and_then(Value::as_str).map(str::trim)
}

fn ours(hook: &Value) -> Option<&'static str> {
    let command = command_of(hook)?;
    [HOOK_COMMAND, WAIT_COMMAND]
        .into_iter()
        .find(|&c| c == command)
}

fn event_entries<'a>(
    hooks: &'a mut Map<String, Value>,
    event: &str,
) -> anyhow::Result<&'a mut Vec<Value>> {
    match hooks.entry(event).or_insert_with(|| json!([])) {
        Value::Array(entries) => Ok(entries),
        other => bail!("`hooks.{event}` is not an array: {other}"),
    }
}

fn hooks_object(settings: &mut Value) -> anyhow::Result<&mut Map<String, Value>> {
    let Value::Object(top) = settings else {
        bail!("the settings are not a JSON object");
    };
    match top.entry("hooks").or_insert_with(|| json!({})) {
        Value::Object(hooks) => Ok(hooks),
        other => bail!("`hooks` is not an object: {other}"),
    }
}

fn group_has(group: &Value, command: &str) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hs| hs.iter().any(|h| ours(h) == Some(command)))
}

/// Adds each of [`ENTRIES`] whose event has no hook with its command. Returns the entries added.
pub fn add_hooks(settings: &mut Value) -> anyhow::Result<Vec<Changed>> {
    let hooks = hooks_object(settings)?;
    let mut added = Vec::new();
    for entry in ENTRIES {
        let entries = event_entries(hooks, entry.event)?;
        if entries.iter().any(|g| group_has(g, entry.command)) {
            continue;
        }
        let mut group = Map::new();
        if let Some(m) = entry.matcher {
            group.insert("matcher".into(), m.into());
        }
        group.insert("hooks".into(), json!([entry.hook()]));
        entries.push(Value::Object(group));
        added.push(Changed {
            event: entry.event.into(),
            command: entry.command.into(),
        });
    }
    Ok(added)
}

/// Removes every hook with one of this module's commands, then any group, event or `hooks`
/// object left empty by that. Returns the entries removed, once per event and command.
pub fn remove_hooks(settings: &mut Value) -> anyhow::Result<Vec<Changed>> {
    let Value::Object(top) = settings else {
        bail!("the settings are not a JSON object");
    };
    let Some(hooks) = top.get_mut("hooks") else {
        return Ok(Vec::new());
    };
    let Value::Object(hooks) = hooks else {
        bail!("`hooks` is not an object: {hooks}");
    };
    let mut removed: Vec<Changed> = Vec::new();
    for (event, entries) in hooks.iter_mut() {
        let Value::Array(entries) = entries else {
            continue;
        };
        for group in entries.iter_mut() {
            if let Some(Value::Array(hs)) = group.get_mut("hooks") {
                hs.retain(|h| {
                    let Some(command) = ours(h) else {
                        return true;
                    };
                    let changed = Changed {
                        event: event.clone(),
                        command: command.into(),
                    };
                    if !removed.contains(&changed) {
                        removed.push(changed);
                    }
                    false
                });
            }
        }
        if removed.iter().any(|c| c.event == *event) {
            entries.retain(|g| {
                !g.get("hooks")
                    .and_then(Value::as_array)
                    .is_some_and(Vec::is_empty)
            });
        }
    }
    hooks.retain(|event, entries| {
        !(removed.iter().any(|c| c.event == *event)
            && entries.as_array().is_some_and(Vec::is_empty))
    });
    if hooks.is_empty() && !removed.is_empty() {
        top.remove("hooks");
    }
    Ok(removed)
}

/// What an edit of the settings file did, or would do.
#[derive(Debug)]
pub struct Edited<E> {
    /// The file written (a symlink's target).
    pub path: PathBuf,
    pub events: Vec<E>,
    /// The copy of the file as it was; `None` when nothing changed, the file was new, or a dry run.
    pub backup: Option<PathBuf>,
    pub created: bool,
}

/// Applies `change` to the settings in `path` and, unless `dry_run` or nothing changed, writes them
/// back after copying the old file next to it. A missing or empty file counts as `{}`.
pub fn edit_settings<E>(
    path: &Path,
    dry_run: bool,
    change: impl FnOnce(&mut Value) -> anyhow::Result<Vec<E>>,
) -> anyhow::Result<Edited<E>> {
    let (path, old) = match std::fs::canonicalize(path) {
        Ok(real) => {
            let text = std::fs::read_to_string(&real)
                .with_context(|| format!("reading {}", real.display()))?;
            (real, Some(text))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (path.to_owned(), None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let mut settings = match old.as_deref().map(str::trim) {
        None | Some("") => json!({}),
        Some(text) => serde_json::from_str(text)
            .with_context(|| format!("{} is not valid JSON", path.display()))?,
    };
    let events = change(&mut settings).with_context(|| format!("{}", path.display()))?;
    let mut edited = Edited {
        path,
        events,
        backup: None,
        created: old.is_none(),
    };
    if dry_run || edited.events.is_empty() {
        return Ok(edited);
    }
    let mut text = serde_json::to_string_pretty(&settings)?;
    text.push('\n');
    if old.is_some() {
        let backup = backup_path(&edited.path);
        std::fs::copy(&edited.path, &backup).with_context(|| {
            format!(
                "backing up {} to {}",
                edited.path.display(),
                backup.display()
            )
        })?;
        edited.backup = Some(backup);
    } else if let Some(dir) = edited.path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    write_replacing(&edited.path, &text)?;
    Ok(edited)
}

/// `settings.json.bak-20261130-161203` in local time, with `-1`, `-2`... after it when that is
/// taken.
fn backup_path(path: &Path) -> PathBuf {
    let stamp = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S").to_string();
    let base = path.file_name().unwrap_or_default().to_string_lossy();
    (0..)
        .map(|n| match n {
            0 => path.with_file_name(format!("{base}.bak-{stamp}")),
            n => path.with_file_name(format!("{base}.bak-{stamp}-{n}")),
        })
        .find(|p| !p.exists())
        .expect("an unused backup name")
}

/// Writes through a temporary file and a rename, so Claude Code never reads half a file, keeping
/// the old file's permissions.
fn write_replacing(path: &Path, text: &str) -> anyhow::Result<()> {
    let mut tmp_name = path.file_name().unwrap_or_default().to_owned();
    tmp_name.push(".claude-notify-tmp");
    let tmp = path.with_file_name(tmp_name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("writing {}", path.display()))
}

/// Whether `claude mcp get claude-notify` finds the server.
pub fn mcp_registered() -> anyhow::Result<bool> {
    let status = Command::new("claude")
        .args(["mcp", "get", MCP_NAME])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("running `claude mcp get` (is `claude` on PATH?)")?;
    Ok(status.success())
}

/// Runs `claude` with `args`, failing on a non-zero exit.
pub fn run_claude(args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("claude")
        .args(args)
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("running `{}`", shown(args)))?;
    if !status.success() {
        bail!("`{}` failed: {status}", shown(args));
    }
    Ok(())
}

pub fn shown(args: &[&str]) -> String {
    format!("claude {}", args.join(" "))
}
