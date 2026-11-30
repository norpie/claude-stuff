//! `claude-notify hook --wait`: a Stop hook Claude Code runs in the background (`asyncRewake`),
//! which waits for the session's open questions to be answered or to time out. When one is, it
//! gives the same text the other hooks pass on, and exiting with code 2 makes Claude Code show
//! it to Claude as a new message, waking a session that sits idle.
//!
//! It stops waiting, with nothing to say, when nothing is left open for the session (another hook
//! or `answer` passed it on), when its Claude Code process ends, when a newer waiter for the same
//! process takes over, or past the last deadline plus [`MARGIN`] (a store it can no longer read).
//!
//! One waiter per Claude Code process: the newest takes over. Each Stop starts a waiter after
//! every question so far was asked, so the newest one's hook timeout covers every deadline; an
//! older one could be killed by its timeout before a question asked turns later timed out.
//! A waiter writes its id to `waiters/<key>` under the state dir and, on each poll, stops when the
//! file names another. Two waiters overlap by at most a poll, which is harmless: taking an answer
//! marks it delivered in one transaction, so only one of them passes it on.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use jiff::{SignedDuration, Timestamp};

use crate::hook::{self, Env, Input};
use crate::process;
use crate::store::{Question, Store};

/// The MCP server reads the reply topics every 3 s, so polling faster gains nothing.
pub const POLL: Duration = Duration::from_secs(3);
/// How long past the last deadline a waiter that can't read the store goes on.
pub const MARGIN: SignedDuration = SignedDuration::from_secs(60);

const WAITERS_DIR: &str = "waiters";
/// Older than any waiter lives (the hook's timeout is a little over 12 h).
const STALE_WAITER: Duration = Duration::from_secs(24 * 3600);

pub struct Options {
    pub poll: Duration,
    pub margin: SignedDuration,
    /// Tells this waiter apart from every other, including others in the same process.
    pub id: String,
}

impl Options {
    pub fn new() -> Self {
        Self {
            poll: POLL,
            margin: MARGIN,
            id: format!(
                "{}-{}",
                std::process::id(),
                Timestamp::now().as_nanosecond()
            ),
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Waited {
    /// Answers or timeouts for Claude; the hook exits 2 with this on stderr.
    Settled(String),
    /// Nothing to pass on, and why; the hook exits 0.
    Done(String),
}

/// Waits for the session in the Stop input `input`. An error means nothing to pass on either.
pub fn wait(
    input: &str,
    ctx: &Env,
    clock: impl Fn() -> Timestamp,
    opts: &Options,
) -> anyhow::Result<Waited> {
    let input: Input =
        serde_json::from_str(input).context("hook input is not the JSON expected")?;
    let session = hook::session_id(&input)?;
    let open = match check(ctx, session, clock())? {
        Check::Settled(text) => return Ok(Waited::Settled(text)),
        Check::Open(open) if open.is_empty() => {
            return Ok(Waited::Done("nothing open for this session".into()));
        }
        Check::Open(open) => open,
    };
    // The Claude Code process, when a question names it; otherwise only the session is known.
    let claude = open
        .iter()
        .filter_map(|q| q.process.as_deref())
        .find(|p| ctx.processes.iter().any(|a| a == p))
        .map(str::to_owned);
    let key = match &claude {
        Some(p) => p.clone(),
        None => format!("session-{session}"),
    };
    let slot = Slot::claim(&ctx.state_dir, &key, &opts.id)?;
    let mut deadline = last_deadline(&open);
    loop {
        std::thread::sleep(opts.poll);
        if !slot.ours() {
            return Ok(Waited::Done("a newer waiter took over".into()));
        }
        if let Some(p) = &claude
            && !process::alive(p)
        {
            return Ok(Waited::Done(format!("Claude Code process {p} ended")));
        }
        let now = clock();
        let error = match check(ctx, session, now) {
            Ok(Check::Settled(text)) => return Ok(Waited::Settled(text)),
            Ok(Check::Open(open)) if open.is_empty() => {
                return Ok(Waited::Done("nothing left open for this session".into()));
            }
            Ok(Check::Open(open)) => {
                deadline = last_deadline(&open);
                None
            }
            Err(e) => Some(e),
        };
        if now > Timestamp::from_second(deadline)? + opts.margin {
            let mut why = "past the last deadline".to_owned();
            if let Some(e) = error {
                why.push_str(&format!("; the store: {e:#}"));
            }
            return Ok(Waited::Done(why));
        }
    }
}

enum Check {
    Settled(String),
    Open(Vec<Question>),
}

/// The settled questions not yet passed on, taken, or else the open ones. The open ones are read
/// first: an answer recorded in between is then either taken or still seen as open, never missed.
fn check(ctx: &Env, session: &str, now: Timestamp) -> anyhow::Result<Check> {
    let Some(mut store) = Store::open_existing(&ctx.state_dir)? else {
        return Ok(Check::Open(Vec::new()));
    };
    let open = store.open_for(session, &ctx.processes, now)?;
    let settled = store.take_undelivered(session, &ctx.processes, now)?;
    if settled.is_empty() {
        Ok(Check::Open(open))
    } else {
        Ok(Check::Settled(hook::settled_texts(&settled, now)))
    }
}

fn last_deadline(open: &[Question]) -> i64 {
    open.iter().map(Question::deadline).max().unwrap_or(0)
}

/// `waiters/<key>`, naming the waiter that owns the key.
struct Slot {
    path: PathBuf,
    id: String,
}

impl Slot {
    fn claim(state_dir: &Path, key: &str, id: &str) -> anyhow::Result<Self> {
        let dir = state_dir.join(WAITERS_DIR);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        prune(&dir);
        let path = dir.join(key);
        let tmp = dir.join(format!(".{key}.{id}"));
        std::fs::write(&tmp, id)
            .and_then(|()| std::fs::rename(&tmp, &path))
            .with_context(|| format!("writing {}", path.display()))?;
        Ok(Self {
            path,
            id: id.to_owned(),
        })
    }

    /// A missing or unreadable file doesn't count as taken over: the waiter that removes its own
    /// file can race with a newer one writing it, and the newer one must not stop for that.
    fn ours(&self) -> bool {
        std::fs::read_to_string(&self.path).map_or(true, |owner| owner == self.id)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if std::fs::read_to_string(&self.path).is_ok_and(|owner| owner == self.id) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Removes the files of waiters that were killed before they could.
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE_WAITER);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
