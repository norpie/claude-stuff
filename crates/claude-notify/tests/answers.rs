//! The hooks passing answers from the phone back into the session.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use claude_notify::config::Config;
use claude_notify::hook::{self, Env, Outcome};
use claude_notify::store::{Question, Store};
use common::{Stub, write_config};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

const USER_PROMPT_SUBMIT: &str = include_str!("fixtures/hooks/user-prompt-submit.json");
const POST_TOOL_USE: &str = include_str!("fixtures/hooks/post-tool-use.json");
const STOP: &str = include_str!("fixtures/hooks/stop.json");

fn t0() -> Timestamp {
    "2026-11-30T14:00:00Z".parse().unwrap()
}

fn after(secs: i64) -> Timestamp {
    t0() + SignedDuration::from_secs(secs)
}

fn session_of(input: &str) -> String {
    let v: Value = serde_json::from_str(input).unwrap();
    v["session_id"].as_str().unwrap().to_owned()
}

/// `input` with `fields` replaced.
fn with(input: &str, fields: Value) -> String {
    let mut v: Value = serde_json::from_str(input).unwrap();
    for (k, x) in fields.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// The fixtures come from different sessions; these put them in the PostToolUse one's.
fn prompt() -> String {
    with(
        USER_PROMPT_SUBMIT,
        json!({ "session_id": session_of(POST_TOOL_USE) }),
    )
}

fn stop(active: bool) -> String {
    with(
        STOP,
        json!({ "session_id": session_of(POST_TOOL_USE), "stop_hook_active": active }),
    )
}

struct World {
    dir: tempfile::TempDir,
    stub: Stub,
}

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

    fn store(&self) -> Store {
        Store::open(&self.state_dir()).unwrap()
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

    fn run(&self, input: &str, now: Timestamp) -> Outcome {
        let config = write_config(
            self.dir.path(),
            &self.stub.base,
            "long_turn_secs = 60\n[hooks]\nstop = true",
        );
        hook::run(input, &self.env(now), || Config::load(&config)).unwrap()
    }

    /// Asks `id` in the fixtures' session at `t0`.
    fn ask(&self, id: &str) {
        self.store()
            .insert(&Question {
                id: id.into(),
                session: Some(session_of(POST_TOOL_USE)),
                process: None,
                project: "claude".into(),
                question: format!("Question {id}?"),
                options: vec!["yes".into(), "no".into()],
                reply_topic: format!("claude-reply-{id}"),
                asked_at: t0().as_second(),
                timeout_secs: 600,
                answer: None,
                answered_at: None,
                delivered_at: None,
                held_at: None,
            })
            .unwrap();
    }

    fn reply(&self, id: &str, answer: &str, at: Timestamp) {
        assert!(self.store().record_answer(id, answer, at).unwrap());
    }

    fn turn_file(&self) -> PathBuf {
        self.state_dir()
            .join("turns")
            .join(session_of(POST_TOOL_USE))
    }
}

fn context(event: &str, text: &str) -> Outcome {
    Outcome::Context {
        event: event.into(),
        text: text.into(),
    }
}

#[test]
fn post_tool_use_passes_each_answer_on_once() {
    let w = World::new();
    w.ask("q1");
    w.ask("q2");
    assert!(matches!(
        w.run(POST_TOOL_USE, after(10)),
        Outcome::Ignored(_)
    ));

    w.reply("q1", "yes", after(20));
    let out = w.run(POST_TOOL_USE, after(30));
    assert_eq!(
        out,
        context(
            "PostToolUse",
            r#"The user answered your question q1 ("Question q1?") on the phone: "yes"."#
        )
    );
    assert_eq!(
        out.output().unwrap(),
        json!({
            "hookSpecificOutput": {
                "hookEventName": "PostToolUse",
                "additionalContext":
                    r#"The user answered your question q1 ("Question q1?") on the phone: "yes"."#,
            }
        })
        .to_string()
    );
    assert!(matches!(
        w.run(POST_TOOL_USE, after(40)),
        Outcome::Ignored(_)
    ));

    // q2 times out at 600 s.
    let Outcome::Context { text, .. } = w.run(POST_TOOL_USE, after(600)) else {
        panic!()
    };
    assert!(
        text.starts_with(r#"Your question q2 ("Question q2?") timed out after 10m"#),
        "{text}"
    );
    assert!(w.stub.requests().is_empty(), "nothing goes to the phone");
}

#[test]
fn another_sessions_answers_stay() {
    let w = World::new();
    w.ask("q1");
    w.reply("q1", "no", after(20));
    let other = with(POST_TOOL_USE, json!({ "session_id": "other-session" }));
    assert!(matches!(w.run(&other, after(30)), Outcome::Ignored(_)));
    assert!(matches!(
        w.run(POST_TOOL_USE, after(30)),
        Outcome::Context { .. }
    ));
}

#[test]
fn user_prompt_submit_records_the_start_and_passes_answers_on() {
    let w = World::new();
    w.ask("q1");
    w.reply("q1", "no", after(20));
    let out = w.run(&prompt(), after(30));
    assert_eq!(
        out,
        context(
            "UserPromptSubmit",
            r#"The user answered your question q1 ("Question q1?") on the phone: "no"."#
        )
    );
    assert!(w.turn_file().exists());
    assert_eq!(w.run(&prompt(), after(40)), Outcome::Recorded);
}

#[test]
fn stop_goes_on_with_undelivered_answers_even_when_already_continuing() {
    const ANSWER: &str =
        r#"The user answered your question q1 ("Question q1?") on the phone: "yes"."#;
    for active in [false, true] {
        let w = World::new();
        w.run(&prompt(), t0());
        w.ask("q1");
        w.reply("q1", "yes", after(20));
        let out = w.run(&stop(active), after(300));
        assert_eq!(out, context("Stop", ANSWER));
        assert_eq!(
            out.output().unwrap(),
            json!({
                "hookSpecificOutput": { "hookEventName": "Stop", "additionalContext": ANSWER }
            })
            .to_string()
        );
        assert!(w.turn_file().exists(), "the turn goes on");
        assert!(w.stub.requests().is_empty(), "no turn finished");

        // Delivered now, so the next Stop ends the turn.
        let out = w.run(&stop(true), after(310));
        assert!(matches!(out, Outcome::Sent(_)), "{out:?}");
        assert!(!w.turn_file().exists());
    }
}

#[test]
fn stop_holds_the_turn_once_for_open_questions() {
    let w = World::new();
    w.run(&prompt(), t0());
    w.ask("q1");
    let Outcome::Context { text: reason, .. } = w.run(&stop(false), after(185)) else {
        panic!()
    };
    assert!(
        reason.contains(
            r#"- q1 ("Question q1?", options "yes", "no"; asked 3m ago, times out in 6m)"#
        ),
        "{reason}"
    );
    assert!(reason.contains("`answer` tool"), "{reason}");
    assert!(w.stub.requests().is_empty());

    // Held once: the next Stop ends the turn, even outside a continuation.
    let out = w.run(&stop(false), after(190));
    assert!(matches!(out, Outcome::Sent(_)), "{out:?}");
    let sent = w.stub.requests();
    assert!(
        sent[0]["title"]
            .as_str()
            .unwrap()
            .ends_with("turn finished"),
        "{sent:?}"
    );
}

#[test]
fn stop_doesnt_hold_for_open_questions_while_already_continuing() {
    let w = World::new();
    w.run(&prompt(), t0());
    w.ask("q1");
    let out = w.run(&stop(true), after(30));
    assert!(matches!(out, Outcome::Ignored(_)), "{out:?}");
    assert_eq!(w.store().get("q1").unwrap().unwrap().held_at, None);
}

#[test]
fn without_a_store_the_hooks_behave_as_before() {
    let w = World::new();
    assert!(matches!(
        w.run(POST_TOOL_USE, after(10)),
        Outcome::Ignored(_)
    ));
    w.run(&prompt(), t0());
    assert!(matches!(w.run(&stop(false), after(90)), Outcome::Sent(_)));
    assert!(!w.state_dir().join("questions.db").exists());
}

// The binary, as Claude Code runs it.

#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    took: Duration,
}

fn run_binary(config: &Path, state_dir: &Path, input: &str) -> Run {
    let start = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-notify"))
        .arg("--config")
        .arg(config)
        .arg("hook")
        .arg("--state-dir")
        .arg(state_dir)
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

/// A question asked a second ago and answered, so the real clock sees it settled.
fn answered_now(w: &World) {
    let now = Timestamp::now();
    let store = w.store();
    store
        .insert(&Question {
            id: "q1".into(),
            session: Some(session_of(POST_TOOL_USE)),
            process: None,
            project: "claude".into(),
            question: "Deploy?".into(),
            options: vec!["yes".into()],
            reply_topic: "claude-reply-q1".into(),
            asked_at: now.as_second() - 1,
            timeout_secs: 600,
            answer: None,
            answered_at: None,
            delivered_at: None,
            held_at: None,
        })
        .unwrap();
    assert!(store.record_answer("q1", "yes", now).unwrap());
}

#[test]
fn the_binary_prints_the_context_json_and_logs_skips() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, "");
    let run = run_binary(&config, &w.state_dir(), POST_TOOL_USE);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    assert_eq!(
        run.stderr,
        "claude-notify hook: skipped: no answers to pass on\n"
    );

    answered_now(&w);
    let run = run_binary(&config, &w.state_dir(), POST_TOOL_USE);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let out: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    assert_eq!(
        out["hookSpecificOutput"]["additionalContext"],
        r#"The user answered your question q1 ("Deploy?") on the phone: "yes"."#
    );
}

#[test]
fn the_binary_finds_a_question_by_its_claude_process_after_clear() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, "");
    let now = Timestamp::now();
    let store = w.store();
    // Asked under the session id from before `/clear`, by a server whose parent is this test
    // process, which is also the hook's parent here.
    store
        .insert(&Question {
            id: "q1".into(),
            session: Some("before-clear".into()),
            process: claude_notify::process::key(std::process::id()),
            project: "claude".into(),
            question: "Deploy?".into(),
            options: vec!["yes".into()],
            reply_topic: "claude-reply-q1".into(),
            asked_at: now.as_second() - 1,
            timeout_secs: 600,
            answer: None,
            answered_at: None,
            delivered_at: None,
            held_at: None,
        })
        .unwrap();
    assert!(store.record_answer("q1", "yes", now).unwrap());

    let run = run_binary(&config, &w.state_dir(), POST_TOOL_USE);
    assert!(run.stdout.contains(r#"on the phone: \"yes\""#), "{run:?}");
}

#[test]
fn a_locked_store_is_skipped_quickly() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, "");
    answered_now(&w);
    let locker = rusqlite::Connection::open(w.state_dir().join("questions.db")).unwrap();
    locker.execute_batch("BEGIN EXCLUSIVE").unwrap();

    let run = run_binary(&config, &w.state_dir(), POST_TOOL_USE);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    assert!(run.stderr.contains("questions skipped"), "{}", run.stderr);
    assert!(run.took < Duration::from_secs(3), "{:?}", run.took);

    locker.execute_batch("ROLLBACK").unwrap();
    let run = run_binary(&config, &w.state_dir(), POST_TOOL_USE);
    assert!(run.stdout.contains("additionalContext"), "{}", run.stderr);
}
