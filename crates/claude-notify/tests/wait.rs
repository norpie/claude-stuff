//! `claude-notify hook --wait`: the background Stop hook that wakes an idle session.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use claude_notify::hook::Env;
use claude_notify::process;
use claude_notify::store::{Question, Store};
use claude_notify::wait::{self, Options, Waited};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

const STOP: &str = include_str!("fixtures/hooks/stop.json");

fn t0() -> Timestamp {
    "2026-11-30T14:00:00Z".parse().unwrap()
}

fn session() -> String {
    let v: Value = serde_json::from_str(STOP).unwrap();
    v["session_id"].as_str().unwrap().to_owned()
}

/// A clock starting at `t0` and running `speed` times as fast as the real one.
fn clock(speed: u32) -> impl Fn() -> Timestamp + Send + 'static {
    let start = Instant::now();
    move || t0() + SignedDuration::try_from(start.elapsed() * speed).unwrap()
}

fn opts(id: &str) -> Options {
    Options {
        poll: Duration::from_millis(20),
        margin: SignedDuration::from_secs(60),
        id: id.into(),
    }
}

struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn state_dir(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn store(&self) -> Store {
        Store::open(&self.state_dir()).unwrap()
    }

    fn env(&self, processes: &[String]) -> Env {
        Env {
            state_dir: self.state_dir(),
            host: "jupiter".into(),
            now: t0(),
            timeout: Duration::from_secs(2),
            processes: processes.to_vec(),
        }
    }

    /// Asks `id` at `t0`, in the fixture's session and, when given, Claude Code process.
    fn ask(&self, id: &str, process: Option<&str>, timeout_secs: i64) {
        self.store()
            .insert(&Question {
                id: id.into(),
                session: Some(session()),
                process: process.map(str::to_owned),
                project: "claude".into(),
                question: format!("Question {id}?"),
                options: vec!["yes".into(), "no".into()],
                reply_topic: format!("claude-reply-{id}"),
                asked_at: t0().as_second(),
                timeout_secs,
                answer: None,
                answered_at: None,
                delivered_at: None,
                held_at: None,
            })
            .unwrap();
    }

    fn reply(&self, id: &str, answer: &str) {
        let now = t0() + SignedDuration::from_secs(1);
        assert!(self.store().record_answer(id, answer, now).unwrap());
    }

    /// Starts a waiter in a thread.
    fn spawn(
        &self,
        processes: &[String],
        speed: u32,
        opts: Options,
    ) -> JoinHandle<anyhow::Result<Waited>> {
        let env = self.env(processes);
        thread::spawn(move || wait::wait(STOP, &env, clock(speed), &opts))
    }

    fn slot(&self, key: &str) -> PathBuf {
        self.state_dir().join("waiters").join(key)
    }
}

fn session_key() -> String {
    format!("session-{}", session())
}

/// Waits for `path` to hold `text`: the waiter past its first check.
fn wait_for(path: &Path, text: &str) {
    let start = Instant::now();
    while std::fs::read_to_string(path).ok().as_deref() != Some(text) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{}",
            path.display()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn answered_text(id: &str, answer: &str) -> String {
    format!("The user answered your question {id} (\"Question {id}?\") on the phone: \"{answer}\".")
}

#[test]
fn nothing_open_ends_at_once() {
    let w = World::new();
    // Long enough that only a waiter that slept can take this long.
    let poll = Duration::from_secs(120);
    let slow = Options { poll, ..opts("a") };
    let start = Instant::now();
    let out = wait::wait(STOP, &w.env(&[]), clock(1), &slow).unwrap();
    assert_eq!(out, Waited::Done("nothing open for this session".into()));

    // Another session's question isn't this one's.
    w.store()
        .insert(&Question {
            session: Some("another".into()),
            ..Question {
                id: "q9".into(),
                session: None,
                process: None,
                project: "claude".into(),
                question: "Other?".into(),
                options: vec!["yes".into()],
                reply_topic: "claude-reply-q9".into(),
                asked_at: t0().as_second(),
                timeout_secs: 600,
                answer: None,
                answered_at: None,
                delivered_at: None,
                held_at: None,
            }
        })
        .unwrap();
    let out = wait::wait(STOP, &w.env(&[]), clock(1), &slow).unwrap();
    assert_eq!(out, Waited::Done("nothing open for this session".into()));
    assert!(start.elapsed() < poll);
    assert!(!w.slot(&session_key()).exists());
}

#[test]
fn an_answer_settled_before_it_starts_is_passed_on_at_once() {
    let w = World::new();
    w.ask("q1", None, 600);
    w.reply("q1", "no");
    let out = wait::wait(STOP, &w.env(&[]), clock(1), &opts("a")).unwrap();
    assert_eq!(out, Waited::Settled(answered_text("q1", "no")));
    assert!(w.store().get("q1").unwrap().unwrap().delivered_at.is_some());
}

#[test]
fn an_answer_recorded_while_waiting_is_passed_on_and_marked_delivered() {
    let w = World::new();
    w.ask("q1", None, 600);
    w.ask("q2", None, 600);
    let waiter = w.spawn(&[], 1, opts("a"));
    wait_for(&w.slot(&session_key()), "a");
    thread::sleep(Duration::from_millis(60));
    w.reply("q2", "yes");

    let out = waiter.join().unwrap().unwrap();
    assert_eq!(out, Waited::Settled(answered_text("q2", "yes")));
    let store = w.store();
    assert!(store.get("q2").unwrap().unwrap().delivered_at.is_some());
    assert!(store.get("q1").unwrap().unwrap().delivered_at.is_none());
    assert!(!w.slot(&session_key()).exists(), "its file is removed");
}

#[test]
fn a_timeout_while_waiting_is_passed_on() {
    let w = World::new();
    w.ask("q1", None, 2);
    let out = w.spawn(&[], 20, opts("a")).join().unwrap().unwrap();
    assert_eq!(
        out,
        Waited::Settled(
            "Your question q1 (\"Question q1?\") timed out after 2s without an answer; go on \
             with your default."
                .into()
        )
    );
    assert!(w.store().get("q1").unwrap().unwrap().delivered_at.is_some());
}

#[test]
fn an_answer_passed_on_elsewhere_ends_it_with_nothing() {
    let w = World::new();
    w.ask("q1", None, 600);
    let waiter = w.spawn(&[], 1, opts("a"));
    wait_for(&w.slot(&session_key()), "a");
    // Answered and passed on by another hook in one step, so the waiter can't take it first.
    let conn = rusqlite::Connection::open(w.state_dir().join("questions.db")).unwrap();
    conn.execute(
        "UPDATE questions SET answer = 'yes', answered_at = ?1, delivered_at = ?1 WHERE id = 'q1'",
        [t0().as_second() + 1],
    )
    .unwrap();

    let out = waiter.join().unwrap().unwrap();
    assert_eq!(
        out,
        Waited::Done("nothing left open for this session".into())
    );
}

#[test]
fn a_newer_waiter_for_the_same_process_takes_over() {
    let w = World::new();
    let claude = process::key(std::process::id()).unwrap();
    let processes = vec!["1:1".to_owned(), claude.clone()];
    w.ask("q1", Some(&claude), 600);

    let older = w.spawn(&processes, 1, opts("older"));
    wait_for(&w.slot(&claude), "older");
    // A later turn, after `/clear`: another session id, the same Claude Code process.
    let env = w.env(&processes);
    let stop = STOP.replace(&session(), "after-clear");
    let newer = thread::spawn(move || wait::wait(&stop, &env, clock(1), &opts("newer")));

    let out = older.join().unwrap().unwrap();
    assert_eq!(out, Waited::Done("a newer waiter took over".into()));
    assert_eq!(std::fs::read_to_string(w.slot(&claude)).unwrap(), "newer");

    w.reply("q1", "yes");
    let out = newer.join().unwrap().unwrap();
    assert_eq!(out, Waited::Settled(answered_text("q1", "yes")));
    assert!(!w.slot(&claude).exists());
}

#[test]
fn it_ends_when_the_claude_code_process_does() {
    let w = World::new();
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let claude = process::key(child.id()).unwrap();
    w.ask("q1", Some(&claude), 600);
    let waiter = w.spawn(std::slice::from_ref(&claude), 1, opts("a"));
    wait_for(&w.slot(&claude), "a");
    child.kill().unwrap();
    child.wait().unwrap();

    let out = waiter.join().unwrap().unwrap();
    assert_eq!(
        out,
        Waited::Done(format!("Claude Code process {claude} ended"))
    );
    assert_eq!(w.store().get("q1").unwrap().unwrap().answer, None);
}

#[test]
fn past_the_last_deadline_with_a_store_it_cant_use_it_ends_with_nothing() {
    let w = World::new();
    w.ask("q1", None, 600);
    // 600 s of question and 60 s of margin go by in about 0.7 s.
    let waiter = w.spawn(&[], 1000, opts("a"));
    wait_for(&w.slot(&session_key()), "a");
    let locker = rusqlite::Connection::open(w.state_dir().join("questions.db")).unwrap();
    locker.execute_batch("BEGIN EXCLUSIVE").unwrap();

    let out = waiter.join().unwrap().unwrap();
    locker.execute_batch("ROLLBACK").unwrap();
    let Waited::Done(why) = out else {
        panic!("{out:?}")
    };
    assert!(
        why.starts_with("past the last deadline; the store: "),
        "{why}"
    );
    assert_eq!(w.store().get("q1").unwrap().unwrap().delivered_at, None);
}

#[test]
fn input_it_cant_use_is_an_error() {
    let w = World::new();
    assert!(wait::wait("not json", &w.env(&[]), clock(1), &opts("a")).is_err());
    let no_session = json!({"hook_event_name": "Stop"}).to_string();
    assert!(wait::wait(&no_session, &w.env(&[]), clock(1), &opts("a")).is_err());
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_binary(state_dir: &Path, input: &str) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-notify"))
        .args(["hook", "--wait", "--state-dir"])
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
    }
}

#[test]
fn the_binary_exits_2_only_with_an_answer() {
    let w = World::new();
    let run = run_binary(&w.state_dir(), STOP);
    assert_eq!(
        (run.code, run.stdout.as_str(), run.stderr.as_str()),
        (
            Some(0),
            "",
            "claude-notify hook --wait: nothing open for this session\n"
        )
    );

    let run = run_binary(&w.state_dir(), "{");
    assert_eq!(run.code, Some(0));
    assert!(
        run.stderr.contains("not the JSON expected"),
        "{}",
        run.stderr
    );

    // Asked a second ago on the real clock, and answered.
    let now = Timestamp::now();
    let store = w.store();
    store
        .insert(&Question {
            id: "q1".into(),
            session: Some(session()),
            process: None,
            project: "claude".into(),
            question: "Question q1?".into(),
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
    let run = run_binary(&w.state_dir(), STOP);
    assert_eq!(
        (run.code, run.stdout.as_str(), run.stderr.as_str()),
        (
            Some(2),
            "",
            format!("{}\n", answered_text("q1", "yes")).as_str()
        )
    );
}
