//! The poll loop: fetch the usage, record it, and keep `state.json` current for readers.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::Context;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use crate::api::{self, ApiError, Credentials, Snapshot};
use crate::store::{DB_FILE, Store};

pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);
pub const STATE_FILE: &str = "state.json";
pub const STATE_VERSION: u32 = 1;

/// What a poll came to, as far as the timing of the next one is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    TokenExpired,
    RateLimited {
        retry_after: Option<Duration>,
    },
    /// Transport, status, parse and credentials-file errors.
    Failed,
}

impl Outcome {
    pub fn of(result: &Result<Snapshot, ApiError>) -> Self {
        match result {
            Ok(_) => Self::Ok,
            Err(ApiError::TokenExpired { .. }) => Self::TokenExpired,
            Err(ApiError::RateLimited { retry_after }) => Self::RateLimited {
                retry_after: *retry_after,
            },
            Err(_) => Self::Failed,
        }
    }
}

/// Consecutive failed polls; reset by a success or an expired token.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Backoff {
    pub failures: u32,
}

/// The wait before the next poll. Failures double the wait from `2 * interval` up to `max_backoff`;
/// a 429's `Retry-After` is honoured when it is longer than that. An expired token keeps the normal
/// interval, since the daemon only waits for Claude Code to write a new one.
pub fn next_delay(
    outcome: &Outcome,
    backoff: &mut Backoff,
    interval: Duration,
    max_backoff: Duration,
) -> Duration {
    match outcome {
        Outcome::Ok | Outcome::TokenExpired => {
            backoff.failures = 0;
            interval
        }
        Outcome::Failed => {
            backoff.failures = backoff.failures.saturating_add(1);
            backoff_delay(backoff.failures, interval, max_backoff)
        }
        Outcome::RateLimited { retry_after } => {
            backoff.failures = backoff.failures.saturating_add(1);
            let delay = backoff_delay(backoff.failures, interval, max_backoff);
            retry_after.map_or(delay, |r| r.max(delay))
        }
    }
}

fn backoff_delay(failures: u32, interval: Duration, max_backoff: Duration) -> Duration {
    let factor = 2u32.saturating_pow(failures.min(16));
    interval
        .saturating_mul(factor)
        .min(max_backoff)
        .max(interval)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// The last poll succeeded.
    Ok,
    /// The last poll couldn't get a new reading for an expected reason: the token has expired or
    /// was rejected, or the server rate-limited the request.
    Stale,
    /// The last poll failed: network, an unexpected status or body, or the credentials file.
    Error,
}

/// The contents of `state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// [`STATE_VERSION`]; bumped when a field changes meaning or goes away.
    pub version: u32,
    pub status: Status,
    /// Why the status isn't `ok`; null when it is.
    pub message: Option<String>,
    /// When `snapshot` was fetched; null until the first success.
    pub fetched_at: Option<Timestamp>,
    pub last_attempt_at: Timestamp,
    pub next_poll_at: Timestamp,
    /// The latest successful reading, kept through later failures.
    pub snapshot: Option<Snapshot>,
}

/// Writes `state` to `path` through a temporary file in the same directory and a rename, so a reader
/// never sees a partly written file.
pub fn write_state(path: &Path, state: &State) -> anyhow::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut json = serde_json::to_vec_pretty(state)?;
    json.push(b'\n');
    let mut file = fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    file.write_all(&json)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}

pub fn read_state(path: &Path) -> anyhow::Result<State> {
    let json = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(serde_json::from_str(&json)?)
}

/// The result of one poll.
#[derive(Debug)]
pub struct Poll {
    pub outcome: Outcome,
    pub delay: Duration,
    pub state: State,
    /// One line for the log; never holds the token.
    pub log: String,
}

/// The daemon's state between polls, without the network or the clock.
pub struct Poller {
    store: Store,
    state_path: PathBuf,
    interval: Duration,
    max_backoff: Duration,
    backoff: Backoff,
    last: Option<Snapshot>,
}

impl Poller {
    /// Starts from the latest snapshot in `store`, so a restart keeps showing it.
    pub fn new(
        store: Store,
        state_path: PathBuf,
        interval: Duration,
        max_backoff: Duration,
    ) -> anyhow::Result<Self> {
        let last = store.latest()?;
        Ok(Self {
            store,
            state_path,
            interval,
            max_backoff,
            backoff: Backoff::default(),
            last,
        })
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn backoff(&self) -> Backoff {
        self.backoff
    }

    /// Runs one poll at `now`: `fetch` is called only when the credentials were read and their
    /// `expiresAt` hasn't passed. Records a success, writes the state file and returns the wait
    /// before the next poll. Errors are from the store or the state file only.
    pub fn poll(
        &mut self,
        now: Timestamp,
        credentials: Result<Credentials, ApiError>,
        fetch: impl FnOnce(&Credentials) -> Result<Snapshot, ApiError>,
    ) -> anyhow::Result<Poll> {
        let result = credentials.and_then(|c| {
            if c.is_expired(now) {
                Err(ApiError::TokenExpired {
                    expires_at: Some(c.expires_at),
                })
            } else {
                fetch(&c)
            }
        });

        let outcome = Outcome::of(&result);
        let delay = next_delay(&outcome, &mut self.backoff, self.interval, self.max_backoff);
        let next_poll_at = now
            .checked_add(delay)
            .context("next poll time out of range")?;

        let (status, message) = match result {
            Ok(snapshot) => {
                self.store.insert(&snapshot)?;
                self.last = Some(snapshot);
                (Status::Ok, None)
            }
            Err(e @ (ApiError::TokenExpired { .. } | ApiError::RateLimited { .. })) => {
                (Status::Stale, Some(e.to_string()))
            }
            Err(e) => (Status::Error, Some(e.to_string())),
        };

        let state = State {
            version: STATE_VERSION,
            status,
            message,
            fetched_at: self.last.as_ref().map(|s| s.fetched_at),
            last_attempt_at: now,
            next_poll_at,
            snapshot: self.last.clone(),
        };
        write_state(&self.state_path, &state)?;

        let log = log_line(&state, delay, self.backoff);
        Ok(Poll {
            outcome,
            delay,
            state,
            log,
        })
    }
}

fn log_line(state: &State, delay: Duration, backoff: Backoff) -> String {
    let mut line = format!(
        "{} {}",
        state
            .last_attempt_at
            .round(jiff::Unit::Second)
            .unwrap_or(state.last_attempt_at),
        match state.status {
            Status::Ok => "ok",
            Status::Stale => "stale",
            Status::Error => "error",
        }
    );
    match (&state.status, &state.snapshot, &state.message) {
        (Status::Ok, Some(s), _) => {
            for l in &s.limits {
                let kind = String::from(l.kind.clone());
                match &l.model {
                    Some(m) => line.push_str(&format!(" {kind}({m})={}%", l.percent)),
                    None => line.push_str(&format!(" {kind}={}%", l.percent)),
                }
            }
        }
        (_, _, Some(msg)) => line.push_str(&format!(": {msg}")),
        _ => {}
    }
    line.push_str(&format!("; next poll in {}s", delay.as_secs()));
    if backoff.failures > 0 {
        line.push_str(&format!(" ({} failed in a row)", backoff.failures));
    }
    line
}

pub struct Config {
    pub state_dir: PathBuf,
    pub credentials_path: PathBuf,
    pub base_url: String,
    pub interval: Duration,
}

/// Polls until SIGTERM or SIGINT. Logs one line per poll to stderr.
pub fn run(config: Config) -> anyhow::Result<()> {
    // Registered first: a background job started by a non-interactive shell inherits SIGINT as
    // ignored, so one sent before this point is lost.
    let mut signals = Signals::new([SIGTERM, SIGINT])?;
    let signal_handle = signals.handle();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for signal in signals.forever() {
            if tx.send(signal).is_err() {
                break;
            }
        }
    });

    fs::create_dir_all(&config.state_dir)
        .with_context(|| format!("creating {}", config.state_dir.display()))?;
    let store = Store::open(&config.state_dir.join(DB_FILE))?;
    let mut poller = Poller::new(
        store,
        config.state_dir.join(STATE_FILE),
        config.interval,
        MAX_BACKOFF.max(config.interval),
    )?;

    eprintln!(
        "claude-usage daemon: state in {}, polling every {}s",
        config.state_dir.display(),
        config.interval.as_secs()
    );
    loop {
        let credentials = Credentials::read(&config.credentials_path);
        let poll = poller.poll(Timestamp::now(), credentials, |c| {
            api::fetch(&config.base_url, c)
        })?;
        eprintln!("{}", poll.log);
        match rx.recv_timeout(poll.delay) {
            Ok(signal) => {
                let name = if signal == SIGTERM {
                    "SIGTERM"
                } else {
                    "SIGINT"
                };
                eprintln!("{name}: stopping");
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    signal_handle.close();
    Ok(())
}
