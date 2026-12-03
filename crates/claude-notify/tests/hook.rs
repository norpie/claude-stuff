mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use claude_notify::config::Config;
use claude_notify::hook::{self, Env, Outcome};
use common::{DOWN, ID, Stub, write_config};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

const USER_PROMPT_SUBMIT: &str = include_str!("fixtures/hooks/user-prompt-submit.json");
const NOTIFICATION: &str = include_str!("fixtures/hooks/notification-permission.json");
const STOP: &str = include_str!("fixtures/hooks/stop.json");
/// The fixtures' cwd is a worktree of `/home/user/repos/claude`, which doesn't exist here, so the
/// project is the directory above `.claude/worktrees/`.
const TITLE_PREFIX: &str = "jupiter · claude: ";

fn t0() -> Timestamp {
    "2026-11-30T14:00:00Z".parse().unwrap()
}

struct World {
    dir: tempfile::TempDir,
    stub: Stub,
}

const HOOKS_ON: &str = "[hooks]\nnotification = true\nstop = true";

impl World {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            stub: Stub::start(),
        }
    }

    fn state_dir(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn env(&self, now: Timestamp) -> Env {
        Env {
            state_dir: self.state_dir(),
            host: "jupiter".into(),
            now,
            timeout: Duration::from_secs(2),
            processes: Vec::new(),
        }
    }

    /// `extra` without a `[hooks]` table gets [`HOOKS_ON`].
    fn config(&self, extra: &str) -> Config {
        let extra = if extra.contains("[hooks]") {
            extra.to_owned()
        } else {
            format!("{extra}\n{HOOKS_ON}")
        };
        Config::load(&write_config(self.dir.path(), &self.stub.base, &extra)).unwrap()
    }

    fn run(&self, input: &str, now: Timestamp, extra: &str) -> Outcome {
        hook::run(input, &self.env(now), || Ok(self.config(extra))).unwrap()
    }

    fn turn_file(&self, input: &str) -> PathBuf {
        let v: Value = serde_json::from_str(input).unwrap();
        self.state_dir()
            .join("turns")
            .join(v["session_id"].as_str().unwrap())
    }
}

/// `input` with `fields` replaced.
fn with(input: &str, fields: Value) -> String {
    let mut v: Value = serde_json::from_str(input).unwrap();
    for (k, x) in fields.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// The Stop fixture in the same session as `input`.
fn stop_for(input: &str, extra: Value) -> String {
    let session: Value = serde_json::from_str(input).unwrap();
    let mut fields = json!({ "session_id": session["session_id"] });
    for (k, x) in extra.as_object().unwrap() {
        fields[k] = x.clone();
    }
    with(STOP, fields)
}

fn no_config() -> anyhow::Result<Config> {
    panic!("this event shouldn't need the config")
}

#[test]
fn user_prompt_submit_records_the_start_and_sends_nothing() {
    let w = World::new();
    let out = hook::run(USER_PROMPT_SUBMIT, &w.env(t0()), no_config).unwrap();
    assert_eq!(out, Outcome::Recorded);
    let recorded = std::fs::read_to_string(w.turn_file(USER_PROMPT_SUBMIT)).unwrap();
    assert_eq!(recorded, "2026-11-30T14:00:00Z");
    assert!(w.stub.requests().is_empty());
}

#[test]
fn a_long_turn_sends_turn_finished_with_the_last_message() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let stop = stop_for(USER_PROMPT_SUBMIT, json!({}));
    let out = w.run(&stop, t0() + SignedDuration::from_secs(5 * 60 + 7), "");
    assert!(matches!(out, Outcome::Sent(ref p) if p.id == ID), "{out:?}");

    let sent = w.stub.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0],
        json!({
            "topic": "test",
            "title": format!("{TITLE_PREFIX}turn finished"),
            "message": "after 5m 07s\n\nThe wait finished.",
            "tags": ["white_check_mark"],
            "click": "claude-app://session/85665504-90db-478f-930e-a6306269c404",
        })
    );
    assert!(!w.turn_file(&stop).exists());
}

#[test]
fn a_turn_exactly_at_the_threshold_counts_as_long() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let stop = stop_for(USER_PROMPT_SUBMIT, json!({}));
    let out = w.run(&stop, t0() + SignedDuration::from_secs(120), "");
    assert!(matches!(out, Outcome::Sent(_)), "{out:?}");
}

#[test]
fn a_short_turn_sends_nothing_and_clears_its_record() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let stop = stop_for(USER_PROMPT_SUBMIT, json!({}));
    let out = w.run(&stop, t0() + SignedDuration::from_secs(119), "");
    assert!(matches!(out, Outcome::Ignored(_)), "{out:?}");
    assert!(w.stub.requests().is_empty());
    assert!(!w.turn_file(&stop).exists());
}

#[test]
fn long_turn_secs_sets_the_threshold() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let stop = stop_for(USER_PROMPT_SUBMIT, json!({}));
    let out = w.run(
        &stop,
        t0() + SignedDuration::from_secs(30),
        "long_turn_secs = 20",
    );
    assert!(matches!(out, Outcome::Sent(_)), "{out:?}");
}

#[test]
fn stop_without_a_recorded_start_sends_nothing() {
    let w = World::new();
    let out = hook::run(STOP, &w.env(t0()), no_config).unwrap();
    assert!(matches!(out, Outcome::Ignored(_)), "{out:?}");
    assert!(w.stub.requests().is_empty());
}

#[test]
fn stop_turned_off_sends_nothing_but_clears_the_record() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let stop = stop_for(USER_PROMPT_SUBMIT, json!({}));
    let out = w.run(
        &stop,
        t0() + SignedDuration::from_hours(1),
        "[hooks]\nstop = false",
    );
    assert!(matches!(out, Outcome::Ignored(_)), "{out:?}");
    assert!(w.stub.requests().is_empty());
    assert!(!w.turn_file(&stop).exists());
}

#[test]
fn a_long_last_message_is_cut() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let long = "é".repeat(hook::EXCERPT_CHARS + 50);
    let stop = stop_for(
        USER_PROMPT_SUBMIT,
        json!({ "last_assistant_message": long }),
    );
    w.run(&stop, t0() + SignedDuration::from_hours(1), "");
    let body = w.stub.requests()[0]["message"].as_str().unwrap().to_owned();
    let excerpt = body.strip_prefix("after 1h 00m\n\n").unwrap();
    assert_eq!(excerpt.chars().count(), hook::EXCERPT_CHARS + 1);
    assert!(excerpt.ends_with('…'));
}

#[test]
fn stop_without_a_last_message_sends_the_duration_alone() {
    let w = World::new();
    w.run(USER_PROMPT_SUBMIT, t0(), "");
    let mut stop: Value = serde_json::from_str(&stop_for(USER_PROMPT_SUBMIT, json!({}))).unwrap();
    stop.as_object_mut()
        .unwrap()
        .remove("last_assistant_message");
    w.run(&stop.to_string(), t0() + SignedDuration::from_secs(150), "");
    assert_eq!(w.stub.requests()[0]["message"], "after 2m 30s");
}

#[test]
fn notification_sends_waiting_for_you_with_the_message() {
    let w = World::new();
    let out = w.run(NOTIFICATION, t0(), "");
    assert!(matches!(out, Outcome::Sent(_)), "{out:?}");
    assert_eq!(
        w.stub.requests(),
        [json!({
            "topic": "test",
            "title": format!("{TITLE_PREFIX}waiting for you"),
            "message": "Claude needs your permission",
            "priority": 4,
            "tags": ["hourglass"],
            "click": "claude-app://session/85665504-90db-478f-930e-a6306269c404",
        })]
    );
}

#[test]
fn app_links_can_be_turned_off() {
    let w = World::new();
    w.run(NOTIFICATION, t0(), "app_links = false");
    let sent = w.stub.requests();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("click").is_none(), "{}", sent[0]);
}

#[test]
fn an_idle_prompt_is_sent_at_default_priority() {
    let w = World::new();
    let input = with(
        NOTIFICATION,
        json!({ "notification_type": "idle_prompt", "message": "Claude is waiting for your input" }),
    );
    w.run(&input, t0(), "");
    let sent = w.stub.requests();
    assert_eq!(sent[0]["priority"], 3);
    assert_eq!(sent[0]["message"], "Claude is waiting for your input");
}

#[test]
fn notification_turned_off_sends_nothing() {
    let w = World::new();
    let out = w.run(NOTIFICATION, t0(), "[hooks]\nnotification = false");
    assert!(matches!(out, Outcome::Ignored(_)), "{out:?}");
    assert!(w.stub.requests().is_empty());
}

#[test]
fn notifications_that_dont_wait_on_the_user_send_nothing() {
    let w = World::new();
    for kind in ["auth_success", "elicitation_complete", "agent_completed"] {
        let input = with(NOTIFICATION, json!({ "notification_type": kind }));
        let out = hook::run(&input, &w.env(t0()), no_config).unwrap();
        assert!(matches!(out, Outcome::Ignored(_)), "{kind}: {out:?}");
    }
    assert!(w.stub.requests().is_empty());
}

#[test]
fn other_events_are_ignored() {
    let w = World::new();
    let input = with(STOP, json!({ "hook_event_name": "PostToolUse" }));
    let out = hook::run(&input, &w.env(t0()), no_config).unwrap();
    assert!(matches!(out, Outcome::Ignored(_)), "{out:?}");
}

#[test]
fn a_session_id_that_isnt_a_plain_id_is_refused() {
    let w = World::new();
    let input = with(USER_PROMPT_SUBMIT, json!({ "session_id": "../../escape" }));
    let err = hook::run(&input, &w.env(t0()), no_config).unwrap_err();
    assert!(format!("{err:#}").contains("session_id"), "{err:#}");
    assert!(!w.dir.path().join("escape").exists());
}

#[test]
fn old_start_records_are_pruned() {
    let w = World::new();
    let stale = with(USER_PROMPT_SUBMIT, json!({ "session_id": "stale" }));
    w.run(&stale, t0(), "");
    let fresh = with(USER_PROMPT_SUBMIT, json!({ "session_id": "fresh" }));
    w.run(&fresh, t0() + SignedDuration::from_hours(47), "");
    w.run(
        USER_PROMPT_SUBMIT,
        t0() + SignedDuration::from_hours(49),
        "",
    );
    assert!(!w.turn_file(&stale).exists());
    assert!(w.turn_file(&fresh).exists());
    assert!(w.turn_file(USER_PROMPT_SUBMIT).exists());
}

#[test]
fn durations_read_naturally() {
    let f = |s| hook::fmt_duration(SignedDuration::from_secs(s));
    assert_eq!(f(45), "45s");
    assert_eq!(f(250), "4m 10s");
    assert_eq!(f(3900), "1h 05m");
}

// The binary, as Claude Code runs it.

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    took: Duration,
}

fn run_binary(args: &[&str], config: &Path, state_dir: &Path, input: &str) -> Run {
    let start = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-notify"))
        .arg("--config")
        .arg(config)
        .arg("hook")
        .arg("--state-dir")
        .arg(state_dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        took: start.elapsed(),
    }
}

#[test]
fn the_binary_sends_and_prints_nothing() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, HOOKS_ON);
    let run = run_binary(&[], &config, &w.state_dir(), NOTIFICATION);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "");
    assert_eq!(w.stub.requests().len(), 1);

    let run = run_binary(&[], &config, &w.state_dir(), USER_PROMPT_SUBMIT);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    assert!(w.turn_file(USER_PROMPT_SUBMIT).exists());
}

#[test]
fn the_binary_exits_0_silently_when_ntfy_is_down() {
    let w = World::new();
    let config = write_config(w.dir.path(), DOWN, HOOKS_ON);
    let run = run_binary(&[], &config, &w.state_dir(), NOTIFICATION);
    assert_eq!(run.code, Some(0));
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("claude-notify hook:"), "{}", run.stderr);
    assert!(run.took < Duration::from_secs(6), "{:?}", run.took);
}

#[test]
fn the_binary_exits_0_silently_when_ntfy_refuses() {
    let w = World::new();
    let stub = Stub::answering("403 Forbidden");
    let config = write_config(w.dir.path(), &stub.base, HOOKS_ON);
    let run = run_binary(&[], &config, &w.state_dir(), NOTIFICATION);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    assert!(run.stderr.contains("HTTP 403"), "{}", run.stderr);
}

#[test]
fn the_binary_exits_0_silently_without_a_config() {
    let w = World::new();
    let missing = w.dir.path().join("missing.toml");
    let run = run_binary(&[], &missing, &w.state_dir(), NOTIFICATION);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    assert!(run.stderr.contains("missing.toml"), "{}", run.stderr);
}

#[test]
fn the_binary_exits_0_silently_on_bad_input() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, "");
    for input in ["", "not json", r#"{"session_id":"x"}"#] {
        let run = run_binary(&[], &config, &w.state_dir(), input);
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""), "{input:?}");
        assert!(!run.stderr.is_empty(), "{input:?}");
    }
    assert!(w.stub.requests().is_empty());
}

#[test]
fn the_binary_exits_0_when_the_state_dir_cant_be_written() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, "");
    let blocked = w.dir.path().join("file");
    std::fs::write(&blocked, "").unwrap();
    let run = run_binary(&[], &config, &blocked, USER_PROMPT_SUBMIT);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    assert!(!run.stderr.is_empty());
}
