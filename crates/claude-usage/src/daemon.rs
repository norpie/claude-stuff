//! The poll loop: fetch the usage, record it, ingest the JSONL logs, forecast each limit, and keep
//! `state.json` current for readers.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use crate::api::{self, ApiError, Credentials, Limit, LimitKind, Snapshot};
use crate::jsonl::{Bucket, Ingester};
use crate::predict::{
    self, ElsewhereRise, Forecast, LIMIT_CACHE_READ, LimitForecast as PredictedLimit, LimitReset,
    Method, Params, ResetKind, Scope, Weights,
};
use crate::shared::{Import, Shared};
use crate::store::{DB_FILE, Recount, Store};

pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);
pub const STATE_FILE: &str = "state.json";
pub const STATE_VERSION: u32 = 2;
/// How far back the forecast reads readings and token buckets. Past windows are weighted down by
/// half every two windows, so the eighth back counts for under a tenth of the first.
pub const HISTORY: SignedDuration = SignedDuration::from_hours(8 * 7 * 24);

/// `$CLAUDE_CONFIG_DIR/projects`, or `~/.claude/projects`.
pub fn default_projects_dir() -> Option<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir).join("projects")),
        _ => Some(PathBuf::from(std::env::var_os("HOME")?).join(".claude/projects")),
    }
}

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
    /// The endpoint wasn't called: a host stored a reading recently enough.
    Skipped,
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
        Outcome::Ok | Outcome::TokenExpired | Outcome::Skipped => {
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

/// Spreads the polls of hosts that share readings, so they settle an interval apart in turn instead
/// of polling in lock-step. The hosts with a reading less than two intervals old, and this one, are
/// ranked by name; the host ranked `r` of `n` aims for `r * interval / n` after the first host's
/// latest reading, and the first never moves. A later host that would poll earlier in that cycle
/// than its aim waits longer; the wait is never shortened. `peers` are the other hosts' latest
/// reading times.
pub fn stagger(
    delay: Duration,
    now: Timestamp,
    me: &str,
    peers: &[(String, Timestamp)],
    interval: Duration,
) -> Duration {
    let Ok(period) = SignedDuration::try_from(interval) else {
        return delay;
    };
    if period.is_zero() {
        return delay;
    }
    let mut live: Vec<(&str, SignedDuration)> = peers
        .iter()
        .filter(|(host, _)| host != me)
        .map(|(host, at)| (host.as_str(), now.duration_since(*at)))
        .filter(|(_, age)| *age >= SignedDuration::ZERO && *age < period * 2)
        .collect();
    live.push((me, SignedDuration::ZERO));
    live.sort_by_key(|(host, _)| *host);
    let rank = live.iter().position(|(host, _)| *host == me).unwrap_or(0);
    if rank == 0 {
        return delay;
    }
    let period = period.as_nanos();
    let phase = live[0].1.as_nanos().rem_euclid(period);
    let aim = period * rank as i128 / live.len() as i128;
    if phase >= aim {
        return delay;
    }
    delay + Duration::from_nanos((aim - phase) as u64)
}

/// A random wait below `max`, so hosts started together drift apart.
fn jitter(max: Duration) -> Duration {
    let nanos = max.as_nanos() as u64;
    if nanos == 0 {
        return Duration::ZERO;
    }
    let random = RandomState::new().build_hasher().finish();
    Duration::from_nanos(random % nanos)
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
    /// One entry per limit in `snapshot`, keyed by [`limit_key`]; null when the limit couldn't be
    /// forecast.
    pub forecasts: BTreeMap<String, Option<LimitForecast>>,
    /// Each scoped model's fitted weight factor relative to the list prices, by lowercase model
    /// name; empty until a share reading and usage let one be fitted.
    #[serde(default)]
    pub factors: BTreeMap<String, f64>,
    /// The weight of cache reads, in input prices, that the forecasts' `limit_scale` goes with;
    /// null in files from before limits counted them at less than list price.
    #[serde(default)]
    pub cache_read_weight: Option<f64>,
    /// Limit resets used in each limit's current window, oldest first, keyed like `forecasts`;
    /// limits without one are left out.
    #[serde(default)]
    pub resets: BTreeMap<String, Vec<ResetState>>,
    /// The increases of the usage the logs don't explain on `weekly_all`, over the history,
    /// oldest first; empty without a fit.
    #[serde(default)]
    pub elsewhere: Vec<ElsewhereRise>,
    /// The JSONL ingest of this poll; null when the daemon doesn't read the logs.
    pub ingest: Option<IngestState>,
    /// The exchange with other hosts; null when the daemon runs without a shared dir.
    #[serde(default)]
    pub shared: Option<SharedState>,
}

/// What a poll exchanged through the shared dir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedState {
    pub host: String,
    /// The host `snapshot` was fetched by.
    pub snapshot_from: Option<String>,
    /// Why this poll didn't call the endpoint; null when it did.
    pub skipped: Option<String>,
    /// Lines this poll wrote to this host's folder.
    pub exported_lines: usize,
    /// Null while the shared dir doesn't exist or when the exchange failed.
    pub import: Option<Import>,
    pub error: Option<String>,
}

/// A limit reset found in the readings, as one limit saw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResetState {
    /// The midpoint of `before` and `after`, the readings on either side of it.
    pub at: Timestamp,
    pub before: Timestamp,
    pub after: Timestamp,
    /// `weekly` (every model's usage given back) or `model` (only `model`'s).
    pub kind: String,
    /// The scoped model of a `model` reset, lowercase.
    pub model: Option<String>,
    /// Whose earlier usage this limit dropped: `all`, or a lowercase model name.
    pub zeroed: String,
    /// The limit's percent before and after.
    pub from: f64,
    pub to: f64,
    /// The fall fits neither kind clearly; `kind` is the nearer one.
    #[serde(default)]
    pub ambiguous: bool,
}

impl From<&LimitReset> for ResetState {
    fn from(r: &LimitReset) -> Self {
        let (kind, model) = match &r.event.kind {
            ResetKind::Weekly => ("weekly", None),
            ResetKind::Model(m) => ("model", Some(m.clone())),
        };
        Self {
            at: r.event.at,
            before: r.event.before,
            after: r.event.after,
            kind: kind.into(),
            model,
            zeroed: match &r.zeroed {
                Scope::Model(m) => m.clone(),
                _ => "all".into(),
            },
            from: r.from,
            to: r.to,
            ambiguous: r.event.ambiguous,
        }
    }
}

/// `kind`, or `kind:model` for a limit scoped to a model, e.g. `weekly_scoped:Fable`.
pub fn limit_key(limit: &Limit) -> String {
    let kind = String::from(limit.kind.clone());
    match &limit.model {
        Some(m) => format!("{kind}:{m}"),
        None => kind,
    }
}

/// A [`Forecast`] as written into `state.json`. Percentages are of the limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
#[allow(clippy::large_enum_variant)]
pub enum LimitForecast {
    /// The last reading is at 100%.
    Blocked { until: Timestamp },
    Projected {
        resets_at: Timestamp,
        /// The estimated percent used, with a fraction: the last reading placed inside its whole
        /// percent by the local usage. The API's own figure is the snapshot's `percent`.
        current: f64,
        expected_at_reset: f64,
        /// About one standard deviation of `expected_at_reset`.
        spread: f64,
        /// Always 0. Only there for readers from before the spread grew with the time left, which
        /// can't parse a forecast without it.
        #[serde(default)]
        residuals: usize,
        /// When it reaches 100%, if it does before the reset.
        crosses_at: Option<Timestamp>,
        /// When the projected level plus its deviation, which grows with the time ahead, reaches
        /// 100%, if it does before the reset.
        #[serde(default)]
        upper_crosses_at: Option<Timestamp>,
        /// Percent per remaining day that lands exactly at 100% at the reset.
        daily_budget: f64,
        /// `profile` or `linear`.
        method: String,
        /// Past windows in the profile; 0 for `linear`.
        profile_windows: usize,
        /// Set when the profile is all models', borrowed by a scoped limit whose models have no
        /// past windows: their share of all models' weighted usage this window.
        #[serde(default)]
        borrowed_share: Option<f64>,
        /// The current window's usage against the profile so far; 1 for `linear`.
        intensity: f64,
        /// Percent per dollar of usage at list price, on average over the last week's tokens; null
        /// when no reading could be matched to usage. Readers from before `limit_scale` use it.
        scale: Option<f64>,
        /// The fitted scale: percent per dollar at list price but for cache reads, which count at
        /// the state's `cache_read_weight`.
        #[serde(default)]
        limit_scale: Option<f64>,
        /// `scale` is only a lower bound, from readings at 100%.
        scale_lower_bound: bool,
        /// Percent of the current window the breakdown puts outside Claude Code: the lower bound
        /// of `elsewhere`.
        unattributed: f64,
        /// Percent of the current window the local tokens don't explain: claude.ai, and Claude
        /// Code on other machines.
        #[serde(default)]
        elsewhere: f64,
        /// Scoped models whose usage is left out of the remainder while their limit is blocked.
        #[serde(default)]
        excluded: Vec<String>,
        /// Until when `excluded` is left out.
        #[serde(default)]
        excluded_until: Option<Timestamp>,
        /// Percent an hour over the last two hours, of the models that can still be used.
        #[serde(default)]
        pace_per_hour: Option<f64>,
        /// When it reaches 100% at `pace_per_hour`, if it does before the reset.
        #[serde(default)]
        pace_crosses_at: Option<Timestamp>,
    },
}

impl LimitForecast {
    /// `list_scale` turns the fitted scale into `scale`.
    fn new(f: Forecast, excluded: Vec<String>, list_scale: impl Fn(f64) -> Option<f64>) -> Self {
        match f {
            Forecast::Blocked { until } => Self::Blocked { until },
            Forecast::Projected(p) => {
                let (method, profile_windows, intensity, borrowed_share) = match p.method {
                    Method::Profile { windows, intensity } => ("profile", windows, intensity, None),
                    Method::Borrowed {
                        windows,
                        intensity,
                        share,
                    } => ("profile", windows, intensity, Some(share)),
                    Method::Linear => ("linear", 0, 1.0, None),
                };
                Self::Projected {
                    resets_at: p.resets_at,
                    current: p.current,
                    expected_at_reset: p.expected_at_reset,
                    spread: p.spread,
                    residuals: 0,
                    crosses_at: p.crosses_at,
                    upper_crosses_at: p.upper_crosses_at,
                    daily_budget: p.daily_budget,
                    method: method.into(),
                    profile_windows,
                    borrowed_share,
                    intensity,
                    scale: p.calibration.as_ref().and_then(|c| list_scale(c.scale)),
                    limit_scale: p.calibration.as_ref().map(|c| c.scale),
                    scale_lower_bound: p.calibration.is_some_and(|c| c.lower_bound_only),
                    unattributed: p.unattributed,
                    elsewhere: p.elsewhere,
                    excluded,
                    excluded_until: p.excluded_until,
                    pace_per_hour: p.pace_per_hour,
                    pace_crosses_at: p.pace_crosses_at,
                }
            }
        }
    }
}

/// What a poll's JSONL ingest did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IngestState {
    /// Files read past their last offset.
    pub files_read: usize,
    /// Minute buckets that got new tokens.
    pub new_buckets: usize,
    pub malformed_lines: usize,
    /// The latest minute with tokens in the store.
    pub usage_through: Option<Timestamp>,
    /// Why the ingest failed; the store keeps what earlier polls ingested.
    pub error: Option<String>,
}

/// What [`forecasts`] gives `state.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forecasted {
    pub forecasts: BTreeMap<String, Option<LimitForecast>>,
    pub factors: BTreeMap<String, f64>,
    pub resets: BTreeMap<String, Vec<ResetState>>,
    pub elsewhere: Vec<ElsewhereRise>,
}

/// Forecasts every limit of `latest` at `now` through [`predict::forecast_limits`], from the
/// snapshots (with their scoped shares) and buckets of the last [`HISTORY`] and the time the
/// bucket history starts. The one place the daemon calls the predictor. A limit the predictor can't
/// forecast (or panics on) gets `None`, logged to `errors`. Also returns the fitted model factors
/// and the limits' resets this window.
pub fn forecasts(
    now: Timestamp,
    latest: &Snapshot,
    snapshots: &[Snapshot],
    buckets: &[Bucket],
    coverage_start: Option<Timestamp>,
    errors: &mut Vec<String>,
) -> Forecasted {
    let share_readings: Vec<_> = snapshots
        .iter()
        .filter(|s| !s.scoped_shares.is_empty())
        .filter_map(predict::share_reading)
        .collect();
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        predict::forecast_limits(
            now,
            snapshots,
            &share_readings,
            buckets,
            coverage_start,
            &Weights::limits(),
            &Params::default(),
        )
    }));
    let Ok(all) = result else {
        errors.push("the predictor panicked".into());
        return Forecasted {
            forecasts: latest.limits.iter().map(|l| (limit_key(l), None)).collect(),
            ..Forecasted::default()
        };
    };
    let weights = Weights::limits().with_factors(&all.factors);
    let factors = all
        .factors
        .iter()
        .filter_map(|f| match &f.scope {
            Scope::Model(m) => Some((m.clone(), f.factor)),
            _ => None,
        })
        .collect();
    let resets = latest
        .limits
        .iter()
        .filter_map(|limit| {
            let found = all
                .limits
                .iter()
                .find(|f| f.kind == limit.kind && f.model == limit.model)?;
            (!found.resets.is_empty()).then(|| {
                let rs = found.resets.iter().map(ResetState::from).collect();
                (limit_key(limit), rs)
            })
        })
        .collect();
    let forecasts = latest
        .limits
        .iter()
        .map(|limit| {
            let key = limit_key(limit);
            let found = all
                .limits
                .iter()
                .find(|f| f.kind == limit.kind && f.model == limit.model);
            let forecast = match found {
                Some(PredictedLimit {
                    forecast: Some(f),
                    excluded,
                    ..
                }) => Some(LimitForecast::new(f.clone(), excluded.clone(), |scale| {
                    let scope = Scope::for_limit(limit);
                    predict::list_price_scale(scale, &weights, &scope, buckets, now)
                })),
                _ => {
                    errors.push(format!(
                        "{key}: no reading with a reset time to forecast from"
                    ));
                    None
                }
            };
            (key, forecast)
        })
        .collect();
    let elsewhere = all
        .limits
        .iter()
        .find(|f| f.kind == LimitKind::WeeklyAll && f.model.is_none())
        .and_then(|f| f.elsewhere.as_ref())
        .map(|e| e.rises())
        .unwrap_or_default();
    Forecasted {
        forecasts,
        factors,
        resets,
        elsewhere,
    }
}

/// [`forecasts`] from what `store` keeps of the last [`HISTORY`] before `now` (or before
/// `latest`'s fetch, if that is later). A store that can't be read leaves every limit without a
/// forecast, logged to `warnings`.
pub fn forecast_from_store(
    store: &Store,
    latest: &Snapshot,
    now: Timestamp,
    warnings: &mut Vec<String>,
) -> Forecasted {
    // `now` was taken before the fetch, so the reading just stored is a little after it.
    let now = now.max(latest.fetched_at);
    let from = now.checked_sub(HISTORY).unwrap_or(Timestamp::MIN);
    let loaded = (|| {
        let snapshots = store.snapshots(from, now)?;
        let buckets = store.buckets(from)?;
        let span = store.bucket_span()?;
        anyhow::Ok((snapshots, buckets, span))
    })();
    match loaded {
        Ok((snapshots, buckets, span)) => {
            let coverage_start = span.map(|(first, _)| first.max(from));
            forecasts(now, latest, &snapshots, &buckets, coverage_start, warnings)
        }
        Err(e) => {
            warnings.push(format!("forecast: {e:#}"));
            Forecasted {
                forecasts: latest.limits.iter().map(|l| (limit_key(l), None)).collect(),
                ..Forecasted::default()
            }
        }
    }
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
    /// Ingest and forecast problems that didn't stop the poll, one log line each.
    pub warnings: Vec<String>,
}

/// The daemon's state between polls, without the network or the clock.
pub struct Poller {
    store: Store,
    state_path: PathBuf,
    interval: Duration,
    max_backoff: Duration,
    backoff: Backoff,
    last: Option<Snapshot>,
    projects: Option<(PathBuf, Ingester)>,
    shared: Option<Shared>,
    recount: Option<Recount>,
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
            projects: None,
            shared: None,
            recount: None,
        })
    }

    /// Exchanges buckets and readings with the other hosts through `shared` on every poll, and
    /// skips the endpoint when any host's reading is fresh.
    pub fn with_shared(mut self, shared: Shared) -> Self {
        self.store.set_outbox(true);
        self.shared = Some(shared);
        self
    }

    /// Ingests the JSONL logs under `dir` on every poll, carrying on from the state saved in the
    /// store. Buckets stored before projects were recorded get theirs first, once
    /// ([`Store::recount_projects`]).
    pub fn with_projects(mut self, dir: PathBuf) -> anyhow::Result<Self> {
        let ingester = self.store.load_ingester()?;
        self.recount = self.store.recount_projects(&ingester)?;
        self.projects = Some((dir, ingester));
        Ok(self)
    }

    /// What [`Poller::with_projects`] recounted; `None` when there was nothing to do.
    pub fn recount(&self) -> Option<&Recount> {
        self.recount.as_ref()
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
        let mut warnings = Vec::new();
        let started = Instant::now();
        let mut shared = self.sync_shared(&mut warnings);
        self.refresh_last()?;
        let skipped = match &mut shared {
            Some(sh) => {
                sh.skipped = self.fresh_reading(now)?;
                sh.skipped.clone()
            }
            None => None,
        };

        let (outcome, status, message) = if skipped.is_some() {
            (Outcome::Skipped, Status::Ok, None)
        } else {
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
            (outcome, status, message)
        };

        let mut delay = next_delay(&outcome, &mut self.backoff, self.interval, self.max_backoff);
        if let Some(sh) = &self.shared {
            if matches!(outcome, Outcome::Ok | Outcome::Skipped) {
                let peers = self.store.peer_fetches()?;
                delay = stagger(delay, now, sh.host(), &peers, self.interval);
            }
            delay += jitter(self.interval / 20);
        }
        let next_poll_at = now
            .checked_add(delay)
            .context("next poll time out of range")?;

        let ingest = self.ingest(&mut warnings);
        if let (Some(sh), Some(state)) = (&self.shared, &mut shared) {
            if state.error.is_none() && state.import.is_some() {
                match sh.flush(&mut self.store) {
                    Ok(n) => state.exported_lines += n,
                    Err(e) => {
                        let msg = format!("{e:#}");
                        warnings.push(format!("shared: {msg}"));
                        state.error = Some(msg);
                    }
                }
            }
            state.snapshot_from = self.store.latest_fetch()?.map(|(_, host)| {
                if host.is_empty() {
                    sh.host().to_string()
                } else {
                    host
                }
            });
        }
        let ingest_time = started.elapsed();
        let started = Instant::now();
        let Forecasted {
            forecasts,
            factors,
            resets,
            elsewhere,
        } = self.forecast(now, &mut warnings);
        let forecast_time = started.elapsed();

        let state = State {
            version: STATE_VERSION,
            status,
            message,
            fetched_at: self.last.as_ref().map(|s| s.fetched_at),
            last_attempt_at: now,
            next_poll_at,
            snapshot: self.last.clone(),
            forecasts,
            factors,
            cache_read_weight: Some(LIMIT_CACHE_READ),
            resets,
            elsewhere,
            ingest,
            shared,
        };
        write_state(&self.state_path, &state)?;

        let mut log = log_line(&state, delay, self.backoff);
        log.push_str(&format!(
            "; sync and ingest {}ms, forecast {}ms",
            ingest_time.as_millis(),
            forecast_time.as_millis()
        ));
        Ok(Poll {
            outcome,
            delay,
            state,
            log,
            warnings,
        })
    }

    fn sync_shared(&mut self, warnings: &mut Vec<String>) -> Option<SharedState> {
        let sh = self.shared.as_ref()?;
        let mut state = SharedState {
            host: sh.host().to_string(),
            snapshot_from: None,
            skipped: None,
            exported_lines: 0,
            import: None,
            error: None,
        };
        match sh.sync(&mut self.store) {
            Ok(Some((written, import))) => {
                state.exported_lines = written;
                state.import = Some(import);
            }
            Ok(None) => {
                warnings.push(format!("shared: {} doesn't exist yet", sh.dir().display()));
            }
            Err(e) => {
                let msg = format!("{e:#}");
                warnings.push(format!("shared: {msg}"));
                state.error = Some(msg);
            }
        }
        Some(state)
    }

    /// Takes the store's latest snapshot when an import brought a newer one.
    fn refresh_last(&mut self) -> anyhow::Result<()> {
        if self.shared.is_none() {
            return Ok(());
        }
        let newest = self.store.latest_fetch()?.map(|(t, _)| t);
        if newest > self.last.as_ref().map(|s| s.fetched_at) {
            self.last = self.store.latest()?;
        }
        Ok(())
    }

    /// Why to skip the endpoint at `now`: some host's reading is less than 80% of the interval
    /// old. A reading more than an interval in the future (a host's clock far ahead) doesn't count.
    fn fresh_reading(&self, now: Timestamp) -> anyhow::Result<Option<String>> {
        let Some((at, host)) = self.store.latest_fetch()? else {
            return Ok(None);
        };
        let age = now.duration_since(at);
        let fresh = SignedDuration::try_from(self.interval.mul_f64(0.8))?;
        let ahead = SignedDuration::try_from(self.interval)?;
        if age >= fresh || age < -ahead {
            return Ok(None);
        }
        let who = if host.is_empty() {
            "this host".to_string()
        } else {
            host
        };
        Ok(Some(format!(
            "{who} read the usage {}s ago",
            age.as_secs().max(0)
        )))
    }

    fn ingest(&mut self, warnings: &mut Vec<String>) -> Option<IngestState> {
        let (dir, ingester) = self.projects.as_mut()?;
        let (batch, error) = match self.store.ingest(ingester, dir) {
            Ok(batch) => (batch, None),
            Err(e) => {
                let msg = format!("{e:#}");
                warnings.push(format!("ingest: {msg}"));
                (Default::default(), Some(msg))
            }
        };
        let usage_through = match self.store.bucket_span() {
            Ok(span) => span.map(|(_, last)| last),
            Err(e) => {
                warnings.push(format!("ingest: {e:#}"));
                None
            }
        };
        Some(IngestState {
            files_read: batch.files_read,
            new_buckets: batch.buckets.len(),
            malformed_lines: batch.malformed_lines,
            usage_through,
            error,
        })
    }

    fn forecast(&self, now: Timestamp, warnings: &mut Vec<String>) -> Forecasted {
        let Some(latest) = &self.last else {
            return Default::default();
        };
        forecast_from_store(&self.store, latest, now, warnings)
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
    if let Some(sh) = &state.shared {
        if let Some(why) = &sh.skipped {
            line.push_str(&format!("; skipped the poll: {why}"));
        }
        if let Some(from) = sh.snapshot_from.as_ref().filter(|h| **h != sh.host) {
            line.push_str(&format!("; reading from {from}"));
        }
        if let Some(i) = &sh.import {
            line.push_str(&format!(
                "; shared: {} hosts, {} files read, {} bucket lines, {} readings, {} malformed, {} lines out",
                i.hosts, i.files_read, i.bucket_lines, i.readings, i.malformed_lines, sh.exported_lines
            ));
        }
    }
    if !state.forecasts.is_empty() {
        let parts: Vec<String> = state
            .forecasts
            .iter()
            .map(|(key, f)| match f {
                Some(LimitForecast::Blocked { .. }) => format!("{key} blocked"),
                Some(LimitForecast::Projected {
                    expected_at_reset, ..
                }) => format!("{key} {expected_at_reset:.0}%"),
                None => format!("{key} -"),
            })
            .collect();
        line.push_str(&format!("; at reset {}", parts.join(", ")));
    }
    for (key, rs) in &state.resets {
        for r in rs {
            let at = r.at.round(jiff::Unit::Second).unwrap_or(r.at);
            let kind = match &r.model {
                Some(m) => format!("{m} reset"),
                None => format!("{} reset", r.kind),
            };
            line.push_str(&format!(
                "; {key}: {kind} near {at} ({}% to {}%{})",
                r.from,
                r.to,
                if r.ambiguous { ", ambiguous" } else { "" }
            ));
        }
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
    pub projects_dir: PathBuf,
    /// The synced dir shared with other hosts, and this host's name in it.
    pub shared: Option<(PathBuf, String)>,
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
    )?
    .with_projects(config.projects_dir.clone())?;
    let mut shared_note = String::new();
    if let Some((dir, host)) = &config.shared {
        shared_note = format!(", sharing through {} as {host}", dir.display());
        poller = poller.with_shared(Shared::new(dir.clone(), host.clone())?);
    }

    if let Some(r) = poller.recount() {
        eprintln!(
            "gave the stored buckets their projects: {} rows became {}, {} tokens with a project, \
             {} unknown (no cwd, or from logs that are gone); {} minute and model rows left \
             unknown because the logs held more than was stored",
            r.rows_before, r.rows_after, r.tokens_with_project, r.tokens_unknown, r.over
        );
    }
    eprintln!(
        "claude-usage daemon: state in {}, logs from {}, polling every {}s{shared_note}",
        config.state_dir.display(),
        config.projects_dir.display(),
        config.interval.as_secs()
    );
    loop {
        let credentials = Credentials::read(&config.credentials_path);
        let poll = poller.poll(Timestamp::now(), credentials, |c| {
            api::fetch(&config.base_url, c)
        })?;
        for warning in &poll.warnings {
            eprintln!("warning: {warning}");
        }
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
