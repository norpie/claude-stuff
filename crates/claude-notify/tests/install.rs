use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use claude_notify::install::{
    Changed, HOOK_COMMAND, HOOK_TIMEOUT_SECS, REWAKE_MESSAGE, WAIT_COMMAND, add_hooks, remove_hooks,
};
use serde_json::{Value, json};

fn ours() -> Value {
    json!({"type": "command", "command": HOOK_COMMAND, "timeout": HOOK_TIMEOUT_SECS})
}

fn waiter() -> Value {
    json!({
        "type": "command",
        "command": "claude-notify hook --wait",
        "timeout": 43800,
        "asyncRewake": true,
        "rewakeMessage": REWAKE_MESSAGE,
        "rewakeSummary": "answer from the phone",
    })
}

fn installed() -> Value {
    json!({
        "hooks": {
            "PostToolUse": [{"matcher": "*", "hooks": [ours()]}],
            "UserPromptSubmit": [{"hooks": [ours()]}],
            "Stop": [{"hooks": [ours()]}, {"hooks": [waiter()]}],
        }
    })
}

/// What `install` added before the waiter existed.
fn installed_without_the_waiter() -> Value {
    let mut s = installed();
    s["hooks"]["Stop"].as_array_mut().unwrap().pop();
    s
}

fn changed(entries: &[(&str, &str)]) -> Vec<Changed> {
    entries
        .iter()
        .map(|(event, command)| Changed {
            event: (*event).into(),
            command: (*command).into(),
        })
        .collect()
}

fn all_four() -> Vec<Changed> {
    changed(&[
        ("PostToolUse", HOOK_COMMAND),
        ("UserPromptSubmit", HOOK_COMMAND),
        ("Stop", HOOK_COMMAND),
        ("Stop", WAIT_COMMAND),
    ])
}

fn other_settings() -> Value {
    json!({
        "model": "opus",
        "hooks": {
            "Stop": [{"hooks": [{"type": "command", "command": "notify-send done"}]}],
            "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "check-bash"}]}],
        },
        "permissions": {"allow": ["Bash(ls:*)"]},
    })
}

#[test]
fn adds_the_four_hooks_to_empty_settings() {
    let mut s = json!({});
    assert_eq!(add_hooks(&mut s).unwrap(), all_four());
    assert_eq!(s, installed());
}

#[test]
fn over_the_earlier_hooks_only_the_waiter_is_added() {
    let mut s = installed_without_the_waiter();
    assert_eq!(
        add_hooks(&mut s).unwrap(),
        changed(&[("Stop", WAIT_COMMAND)])
    );
    assert_eq!(s, installed());
    assert!(add_hooks(&mut s).unwrap().is_empty());
}

#[test]
fn keeps_other_keys_and_hooks_and_their_order() {
    let mut s = other_settings();
    add_hooks(&mut s).unwrap();
    assert_eq!(s["model"], "opus");
    assert_eq!(s["permissions"], other_settings()["permissions"]);
    assert_eq!(
        s["hooks"]["PreToolUse"],
        other_settings()["hooks"]["PreToolUse"]
    );
    assert_eq!(
        s["hooks"]["Stop"],
        json!([
            {"hooks": [{"type": "command", "command": "notify-send done"}]},
            {"hooks": [ours()]},
            {"hooks": [waiter()]},
        ])
    );
    let keys: Vec<_> = s.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["model", "hooks", "permissions"]);
}

#[test]
fn adding_twice_changes_nothing() {
    let mut s = other_settings();
    add_hooks(&mut s).unwrap();
    let once = s.clone();
    assert!(add_hooks(&mut s).unwrap().is_empty());
    assert_eq!(s, once);
}

#[test]
fn an_existing_entry_in_another_group_counts() {
    let mut s = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": "notify-send done"},
        {"type": "command", "command": " claude-notify hook "},
    ]}]}});
    let added = add_hooks(&mut s).unwrap();
    assert!(!added.contains(&changed(&[("Stop", HOOK_COMMAND)])[0]));
    assert!(added.contains(&changed(&[("Stop", WAIT_COMMAND)])[0]));
    assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 2);

    let mut s = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": "claude-notify  hook --wait"},
    ]}]}});
    let added = add_hooks(&mut s).unwrap();
    assert!(
        added.contains(&changed(&[("Stop", WAIT_COMMAND)])[0]),
        "only a trimmed command counts as the same"
    );
}

#[test]
fn remove_undoes_add_and_keeps_the_rest() {
    let mut s = other_settings();
    add_hooks(&mut s).unwrap();
    let mut removed = remove_hooks(&mut s).unwrap();
    removed.sort_by(|a, b| (&a.event, &a.command).cmp(&(&b.event, &b.command)));
    assert_eq!(
        removed,
        changed(&[
            ("PostToolUse", HOOK_COMMAND),
            ("Stop", HOOK_COMMAND),
            ("Stop", WAIT_COMMAND),
            ("UserPromptSubmit", HOOK_COMMAND),
        ])
    );
    assert_eq!(s, other_settings());
    assert!(remove_hooks(&mut s).unwrap().is_empty());

    let mut s = json!({});
    add_hooks(&mut s).unwrap();
    remove_hooks(&mut s).unwrap();
    assert_eq!(s, json!({}));
}

#[test]
fn remove_takes_the_notification_hook_an_older_install_added() {
    let mut s = installed();
    s["hooks"]["Notification"] = json!([{"hooks": [ours()]}]);
    let removed = remove_hooks(&mut s).unwrap();
    assert!(removed.contains(&changed(&[("Notification", HOOK_COMMAND)])[0]));
    assert_eq!(s, json!({}));
}

#[test]
fn remove_drops_only_the_events_it_emptied() {
    let mut s = json!({"hooks": {"Stop": []}});
    add_hooks(&mut s).unwrap();
    remove_hooks(&mut s).unwrap();
    // Stop was emptied by the removal; there's no telling it was empty before, so it goes.
    assert_eq!(s, json!({}));

    let mut s = json!({"hooks": {"PreCompact": []}});
    add_hooks(&mut s).unwrap();
    remove_hooks(&mut s).unwrap();
    assert_eq!(s, json!({"hooks": {"PreCompact": []}}));
}

#[test]
fn settings_of_the_wrong_shape_are_refused() {
    for mut bad in [
        json!([]),
        json!({"hooks": []}),
        json!({"hooks": {"Stop": {}}}),
    ] {
        let before = bad.clone();
        assert!(add_hooks(&mut bad).is_err(), "{before}");
    }
}

/// A `claude` on `PATH` that logs its arguments and keeps "registered" as a file.
struct FakeClaude {
    dir: tempfile::TempDir,
}

impl FakeClaude {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("claude");
        std::fs::write(
            &script,
            format!(
                r#"#!/bin/sh
d={dir}
echo "$*" >> "$d/log"
case "$1 $2" in
  "mcp get") test -e "$d/registered" ;;
  "mcp add") touch "$d/registered" ;;
  "mcp remove") rm "$d/registered" ;;
  *) exit 3 ;;
esac
"#,
                dir = dir.path().display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn run(&self, home: &Path, args: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.dir.path().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = Command::new(env!("CARGO_BIN_EXE_claude-notify"))
            .args(args)
            .env("PATH", path)
            .env("HOME", home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn backups(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().contains(".bak-"))
        .collect();
    found.sort();
    found
}

#[test]
fn install_into_a_missing_file_at_the_default_path_registers_the_server() {
    let home = tempfile::tempdir().unwrap();
    let claude = FakeClaude::new();
    let out = claude.run(home.path(), &["install"]);
    let settings = home.path().join(".claude/settings.json");
    assert_eq!(read_json(&settings), installed());
    let text = stdout(&out);
    assert!(
        text.contains("added PostToolUse hook `claude-notify hook`"),
        "{text}"
    );
    assert!(
        text.contains("added Stop hook `claude-notify hook --wait`"),
        "{text}"
    );
    assert!(text.contains("created"), "{text}");
    assert!(text.contains("note: no config at"), "{text}");
    assert!(backups(&home.path().join(".claude")).is_empty());
    assert_eq!(
        claude.log(),
        [
            "mcp get claude-notify",
            "mcp add -s user claude-notify -- claude-notify mcp"
        ]
    );

    let out = claude.run(home.path(), &["install"]);
    assert!(stdout(&out).contains("the hooks are already there"));
    assert!(stdout(&out).contains("already registered"));
    assert_eq!(claude.log().len(), 3, "only another `mcp get`");
    assert_eq!(read_json(&settings), installed());

    let out = claude.run(home.path(), &["uninstall"]);
    assert!(
        stdout(&out).contains("removed Stop hook"),
        "{}",
        stdout(&out)
    );
    assert_eq!(read_json(&settings), json!({}));
    assert_eq!(
        claude.log()[3..],
        ["mcp get claude-notify", "mcp remove -s user claude-notify"]
    );
}

#[test]
fn install_into_an_empty_file_keeps_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    std::fs::write(&settings, "").unwrap();
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o600)).unwrap();
    let claude = FakeClaude::new();
    let out = claude.run(
        dir.path(),
        &[
            "install",
            "--no-mcp",
            "--settings",
            settings.to_str().unwrap(),
        ],
    );
    assert_eq!(read_json(&settings), installed());
    assert_eq!(
        std::fs::metadata(&settings).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let b = backups(dir.path());
    assert_eq!(b.len(), 1);
    assert_eq!(std::fs::read_to_string(&b[0]).unwrap(), "");
    let text = stdout(&out);
    assert!(text.contains("backup at"), "{text}");
    assert!(
        text.contains("to register the MCP server, run: claude mcp add -s user claude-notify -- claude-notify mcp"),
        "{text}"
    );
    assert!(claude.log().is_empty());
}

#[test]
fn install_twice_into_a_file_with_other_hooks_then_uninstall() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    let original = serde_json::to_string_pretty(&other_settings()).unwrap();
    std::fs::write(&settings, &original).unwrap();
    let claude = FakeClaude::new();
    let args = ["--no-mcp", "--settings", settings.to_str().unwrap()];

    claude.run(dir.path(), &[&["install"], &args[..]].concat());
    let once = std::fs::read_to_string(&settings).unwrap();
    let v: Value = serde_json::from_str(&once).unwrap();
    assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 3);
    assert_eq!(v["model"], "opus");
    assert_eq!(backups(dir.path()).len(), 1);

    let out = claude.run(dir.path(), &[&["install"], &args[..]].concat());
    assert!(stdout(&out).contains("the hooks are already there"));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), once);
    assert_eq!(backups(dir.path()).len(), 1, "nothing changed, no backup");

    claude.run(dir.path(), &[&["uninstall"], &args[..]].concat());
    assert_eq!(read_json(&settings), other_settings());
    let b = backups(dir.path());
    assert_eq!(b.len(), 2, "{b:?}");
    assert!(
        b.iter()
            .any(|p| std::fs::read_to_string(p).unwrap() == original),
        "the first backup is still there"
    );
    assert!(claude.log().is_empty());
}

#[test]
fn dry_run_writes_nothing_and_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    std::fs::write(&settings, "{\"model\": \"opus\"}").unwrap();
    let claude = FakeClaude::new();
    let out = claude.run(
        dir.path(),
        &[
            "install",
            "--dry-run",
            "--settings",
            settings.to_str().unwrap(),
        ],
    );
    let text = stdout(&out);
    for event in ["PostToolUse", "UserPromptSubmit", "Stop"] {
        assert!(text.contains(&format!("would add {event} hook")), "{text}");
    }
    assert!(!text.contains("Notification"), "{text}");
    assert!(text.contains("would run"), "{text}");
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        "{\"model\": \"opus\"}"
    );
    assert!(backups(dir.path()).is_empty());
    assert!(claude.log().is_empty());

    let missing = dir.path().join("none/settings.json");
    claude.run(
        dir.path(),
        &[
            "install",
            "--dry-run",
            "--settings",
            missing.to_str().unwrap(),
        ],
    );
    assert!(!missing.exists());
}

#[test]
fn invalid_json_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    std::fs::write(&settings, "{ not json").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_claude-notify"))
        .args([
            "install",
            "--no-mcp",
            "--settings",
            settings.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not valid JSON"));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{ not json");
    assert!(backups(dir.path()).is_empty());
}

#[test]
fn a_symlinked_settings_file_is_edited_through_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.json");
    std::fs::write(&real, "{}").unwrap();
    let link = dir.path().join("settings.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    FakeClaude::new().run(
        dir.path(),
        &["install", "--no-mcp", "--settings", link.to_str().unwrap()],
    );
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(read_json(&real), installed());
}

#[test]
fn install_over_the_earlier_hooks_adds_only_the_waiter() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    std::fs::write(
        &settings,
        serde_json::to_string_pretty(&installed_without_the_waiter()).unwrap(),
    )
    .unwrap();
    let claude = FakeClaude::new();
    let args = ["--no-mcp", "--settings", settings.to_str().unwrap()];

    let out = claude.run(dir.path(), &[&["install"], &args[..]].concat());
    let text = stdout(&out);
    assert_eq!(text.matches(": added ").count(), 1, "{text}");
    assert!(
        text.contains("added Stop hook `claude-notify hook --wait`"),
        "{text}"
    );
    assert_eq!(read_json(&settings), installed());

    let out = claude.run(dir.path(), &[&["uninstall"], &args[..]].concat());
    assert_eq!(stdout(&out).matches(": removed ").count(), 4);
    assert_eq!(read_json(&settings), json!({}));
}
