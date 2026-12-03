//! `claude-notify hook`: what Claude Code's hooks run, one entry for every event, chosen by
//! `hook_event_name` in the JSON on stdin.
//!
//! - `UserPromptSubmit` records when the turn started, per session, under the state dir, and
//!   passes on the session's answers from the phone, as `PostToolUse` does.
//! - `PostToolUse` adds the answers (and timeouts) not yet passed on to Claude's context.
//! - `Notification` sends "waiting for you" with Claude Code's message, when `[hooks]
//!   notification` is on.
//! - `Stop` keeps the turn going with answers not yet passed on, or once for questions still
//!   open; otherwise, when `[hooks] stop` is on, it sends "turn finished" when the turn ran at
//!   least `long_turn_secs`. Either way it removes the start record.
//!
//! `claude-notify hook --wait` is a second Stop hook, run in the background: see [`crate::wait`].
//!
//! Anything else is ignored. Stdout carries only the JSON of [`Outcome::output`], since Claude
//! Code adds a `UserPromptSubmit` hook's plain stdout to the model's context. Reading the
//! questions needs no network, and a missing or locked store only skips them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use crate::config::Config;
use crate::ntfy::{self, Message, Published};
use crate::origin::{self, Origin};
use crate::process;
use crate::store::{Question, Store};

/// How long a hook waits on ntfy; a hook holds up the session while it runs.
pub const PUBLISH_TIMEOUT: Duration = Duration::from_secs(4);
/// The start of the last assistant message that goes into "turn finished", in characters.
pub const EXCERPT_CHARS: usize = 300;

const TURNS_DIR: &str = "turns";
const STALE_TURN: SignedDuration = SignedDuration::from_hours(48);

/// The fields of a hook's input this uses; Claude Code sends more.
#[derive(Debug, Deserialize)]
pub struct Input {
    pub hook_event_name: String,
    pub session_id: Option<String>,
    pub cwd: Option<PathBuf>,
    /// Notification.
    pub message: Option<String>,
    /// Notification: `permission_prompt`, `idle_prompt`, ...
    pub notification_type: Option<String>,
    /// Stop.
    pub last_assistant_message: Option<String>,
    /// Stop: the turn already goes on because a Stop hook blocked its end.
    #[serde(default)]
    pub stop_hook_active: bool,
}

/// What a hook run did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Ignored(String),
    Recorded,
    Sent(Published),
    /// Text for Claude's context, on the event named. On Stop it also keeps the turn going.
    Context {
        event: String,
        text: String,
    },
}

impl Outcome {
    /// What the hook prints on stdout for Claude Code, if anything.
    pub fn output(&self) -> Option<String> {
        match self {
            Self::Context { event, text } => Some(
                serde_json::json!({
                    "hookSpecificOutput": { "hookEventName": event, "additionalContext": text }
                })
                .to_string(),
            ),
            _ => None,
        }
    }
}

/// What a run depends on besides its input.
pub struct Env {
    pub state_dir: PathBuf,
    pub host: String,
    pub now: Timestamp,
    pub timeout: Duration,
    /// This process's ancestors as [`process::key`]s: one is the Claude Code process, whose
    /// questions are this session's even when asked under an earlier session id.
    pub processes: Vec<String>,
}

impl Env {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            host: origin::host_name(),
            now: Timestamp::now(),
            timeout: PUBLISH_TIMEOUT,
            processes: process::ancestors(),
        }
    }
}

/// Notification types that mean the session is waiting on the user. Others (`auth_success`,
/// `elicitation_complete`, ...) send nothing.
const WAITING: &[&str] = &[
    "permission_prompt",
    "idle_prompt",
    "elicitation_dialog",
    "elicitation_url_dialog",
    "agent_needs_input",
];

/// Handles one hook input. `config` is only loaded for events that send.
pub fn run(
    input: &str,
    ctx: &Env,
    config: impl FnOnce() -> anyhow::Result<Config>,
) -> anyhow::Result<Outcome> {
    let input: Input =
        serde_json::from_str(input).context("hook input is not the JSON expected")?;
    match input.hook_event_name.as_str() {
        "UserPromptSubmit" => {
            let path = turn_path(ctx, &input)?;
            write_start(&path, ctx.now)?;
            prune_turns(&ctx.state_dir.join(TURNS_DIR), ctx.now);
            Ok(match answers_context(ctx, &input) {
                Some(outcome) => outcome,
                None => Outcome::Recorded,
            })
        }
        "PostToolUse" => Ok(answers_context(ctx, &input)
            .unwrap_or_else(|| Outcome::Ignored("no answers to pass on".into()))),
        "Notification" => {
            if let Some(kind) = input.notification_type.as_deref()
                && !WAITING.contains(&kind)
            {
                return Ok(Outcome::Ignored(format!("notification type {kind}")));
            }
            let config = config()?;
            if !config.hooks.notification {
                return Ok(Outcome::Ignored("notification hook turned off".into()));
            }
            let urgent = input.notification_type.as_deref() != Some("idle_prompt");
            let message = Message {
                title: Some(origin_of(ctx, &input).title("waiting for you")),
                body: input
                    .message
                    .clone()
                    .filter(|m| !m.trim().is_empty())
                    .unwrap_or_else(|| "Claude Code is waiting for you".into()),
                priority: Some(if urgent { 4 } else { 3 }),
                tags: vec!["hourglass".into()],
                click: config.app_link(input.session_id.as_deref()),
                ..Message::default()
            };
            send(&config, ctx, &message)
        }
        "Stop" => {
            let path = turn_path(ctx, &input)?;
            if let Some(go_on) = stop_continue(ctx, &input) {
                return Ok(go_on);
            }
            let started = read_start(&path);
            if let Err(e) = std::fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                bail!("removing {}: {e}", path.display());
            }
            let Some(started) = started else {
                return Ok(Outcome::Ignored("no start recorded for this turn".into()));
            };
            let config = config()?;
            if !config.hooks.stop {
                return Ok(Outcome::Ignored("stop hook turned off".into()));
            }
            let took = ctx.now.duration_since(started);
            let threshold = SignedDuration::from_secs(config.long_turn_secs as i64);
            if took < threshold {
                return Ok(Outcome::Ignored(format!(
                    "turn took {}, under {}",
                    fmt_duration(took),
                    fmt_duration(threshold)
                )));
            }
            let mut body = format!("after {}", fmt_duration(took));
            if let Some(text) = input.last_assistant_message.as_deref()
                && !text.trim().is_empty()
            {
                body.push_str("\n\n");
                body.push_str(&excerpt(text.trim(), EXCERPT_CHARS));
            }
            let message = Message {
                title: Some(origin_of(ctx, &input).title("turn finished")),
                body,
                tags: vec!["white_check_mark".into()],
                click: config.app_link(input.session_id.as_deref()),
                ..Message::default()
            };
            send(&config, ctx, &message)
        }
        other => Ok(Outcome::Ignored(format!("event {other}"))),
    }
}

/// The session's answers and timeouts not yet passed on, as context for `input`'s event.
fn answers_context(ctx: &Env, input: &Input) -> Option<Outcome> {
    let settled = with_store(ctx, input, |store, session| {
        store.take_undelivered(session, &ctx.processes, ctx.now)
    })?;
    if settled.is_empty() {
        return None;
    }
    Some(Outcome::Context {
        event: input.hook_event_name.clone(),
        text: settled_texts(&settled, ctx.now),
    })
}

/// Why the turn shouldn't end yet: answers not passed on, or (once, and not while a Stop hook
/// already keeps the turn going) questions still open. Context on Stop continues the turn like
/// `decision: "block"`, with the same loop limits, but isn't shown to the user as a hook error.
fn stop_continue(ctx: &Env, input: &Input) -> Option<Outcome> {
    if let Some(answers) = answers_context(ctx, input) {
        return Some(answers);
    }
    if input.stop_hook_active {
        return None;
    }
    let open = with_store(ctx, input, |store, session| {
        store.take_unheld(session, &ctx.processes, ctx.now)
    })?;
    if open.is_empty() {
        return None;
    }
    let list = open
        .iter()
        .map(|q| format!("- {}", q.open_text(ctx.now)))
        .collect::<Vec<_>>()
        .join("\n");
    Some(Outcome::Context {
        event: input.hook_event_name.clone(),
        text: format!(
            "Questions you asked on the user's phone have no answer yet:\n{list}\n\
         You can wait for an answer with the `answer` tool (wait_secs up to 300), or end the turn \
         now: an answer that comes later is passed to you when it arrives, after your next tool \
         call or, once the turn has ended, as a new message. This reminder comes once per question."
        ),
    })
}

pub(crate) fn settled_texts(questions: &[Question], now: Timestamp) -> String {
    questions
        .iter()
        .filter_map(|q| q.settled_text(now))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs `f` on the store for `input`'s session. A missing store means no questions; a failure is
/// logged and treated the same, so the session goes on.
fn with_store<T>(
    ctx: &Env,
    input: &Input,
    f: impl FnOnce(&mut Store, &str) -> anyhow::Result<Vec<T>>,
) -> Option<Vec<T>> {
    let session = input.session_id.as_deref()?;
    let result = Store::open_existing(&ctx.state_dir)
        .and_then(|store| store.map_or(Ok(Vec::new()), |mut s| f(&mut s, session)));
    match result {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("claude-notify hook: questions skipped: {e:#}");
            None
        }
    }
}

fn send(config: &Config, ctx: &Env, message: &Message) -> anyhow::Result<Outcome> {
    let published = ntfy::publish_with_timeout(
        &config.server,
        &config.topic,
        config.token.as_ref(),
        message,
        ctx.timeout,
    )?;
    Ok(Outcome::Sent(published))
}

fn origin_of(ctx: &Env, input: &Input) -> Origin {
    let project = match &input.cwd {
        Some(cwd) => origin::project_name(cwd),
        None => "?".to_owned(),
    };
    Origin::new(ctx.host.clone(), project)
}

fn turn_path(ctx: &Env, input: &Input) -> anyhow::Result<PathBuf> {
    Ok(ctx.state_dir.join(TURNS_DIR).join(session_id(input)?))
}

/// The input's session id, checked to be usable as a file name.
pub(crate) fn session_id(input: &Input) -> anyhow::Result<&str> {
    let Some(id) = input.session_id.as_deref() else {
        bail!("hook input has no session_id");
    };
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("session_id {id:?} is not a plain id");
    }
    Ok(id)
}

fn write_start(path: &Path, now: Timestamp) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(path, now.to_string()).with_context(|| format!("writing {}", path.display()))
}

fn read_start(path: &Path) -> Option<Timestamp> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Removes start records older than [`STALE_TURN`]: an interrupted turn or a killed session gets
/// no Stop, so its record would stay.
fn prune_turns(dir: &Path, now: Timestamp) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if read_start(&path).is_none_or(|t| now.duration_since(t) > STALE_TURN) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// `45s`, `4m 10s`, `1h 05m`.
pub fn fmt_duration(d: SignedDuration) -> String {
    let s = d.as_secs().max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

/// The first `max` characters of `text`, with `…` when cut.
pub fn excerpt(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", text[..i].trim_end()),
        None => text.to_owned(),
    }
}

/// `$XDG_STATE_HOME/claude-notify`, or `~/.local/state/claude-notify`.
pub fn default_state_dir() -> Option<PathBuf> {
    let dir = match std::env::var_os("XDG_STATE_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME")?)
            .join(".local")
            .join("state"),
    };
    Some(dir.join("claude-notify"))
}
