//! Per-limit forecasts from API readings and JSONL token buckets.
//!
//! Everything here is pure: the current time is passed in, and inputs are plain slices. The steps
//! follow `plans/usage.md` ("Prediction design"):
//!
//! 1. [`Usage`] weighs tokens per model and kind with fixed weights ([`Weights::limits`]), times a
//!    per-model factor that [`fit_factors`] fits from the scoped shares, and [`calibrate`] fits one
//!    scale (percent per weighted unit) per limit against the readings.
//! 2. [`Profile`] is the expected usage per hour of the window from past windows, recent ones
//!    weighted more. A scoped limit whose models have no past windows borrows all models' profile
//!    at their share of the current window.
//! 3. The intensity compares the current window with the profile so far, recent hours weighted
//!    more.
//! 4. [`forecast`] projects to the reset, with a spread from past windows' residuals, the 100%
//!    crossing and a daily budget. While a scoped model is blocked, [`forecast_excluding`] projects
//!    the limits containing it from the other models' usage (decision 9).
//!
//! [`forecast_limits`] does all of it for every limit of the latest snapshot.
//!
//! Times are handled internally as Unix seconds.

use jiff::{SignedDuration, Timestamp};

use crate::api::{Limit, LimitKind, Snapshot};
use crate::jsonl::{Bucket, Counts};

pub mod backtest;
mod factors;
mod limits;
pub mod promo;
mod resets;

pub use factors::{ModelFactor, ShareReading, fit_factors, fit_factors_with_resets, share_reading};
pub use limits::{Forecasts, LimitForecast, forecast_limits};
pub use resets::{FALL_TOLERANCE, LimitReset, ResetEvent, ResetKind, detect_resets, limit_resets};

pub const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Increments with no tokens in this span before them count as unattributed usage.
const QUIET_BEFORE_INCREMENT: i64 = 30 * 60;
/// Percent added to the larger of a past window's predicted and actual remainder before dividing
/// by it, so two nearly idle windows don't give a large relative error.
const RELATIVE_FLOOR: f64 = 1.0;
/// The readings' pace spans at least this many percent steps when they are there...
const PACE_MIN_STEPS: f64 = 3.0;
/// ...and no more than this many seconds.
const PACE_MAX_SPAN: i64 = 6 * HOUR;
/// The weight of cache reads in the API's list prices.
pub const LIST_CACHE_READ: f64 = 0.1;
/// The weight of cache reads in the plan's limits, about a third of list price. The readings of the
/// two weeks to 2026-12-09 fit 0.025 to 0.04 about equally well.
pub const LIMIT_CACHE_READ: f64 = 0.033;
/// While the last reading is at most this many seconds old, the estimate stays in its range.
const READING_BOUNDS_FOR: i64 = 15 * 60;
/// The relative spread when no past window gives a residual.
const DEFAULT_RELATIVE_SPREAD: f64 = 0.5;

/// Relative cost of each token kind, as multiples of the input price.
#[derive(Clone, Debug, PartialEq)]
pub struct KindWeights {
    pub input: f64,
    pub output: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
    pub cache_read: f64,
}

/// Fixed relative weights: per model an input price in dollars per million tokens, times the
/// kind multiplier. [`Weights::list`] gives dollars at list price, [`Weights::limits`] the units a
/// limit's percent is proportional to.
#[derive(Clone, Debug, PartialEq)]
pub struct Weights {
    pub kinds: KindWeights,
    /// Substrings of the model id with their input price; the first match wins, so exact ids go
    /// before family names.
    pub models: Vec<(String, f64)>,
    /// For a model no entry matches.
    pub default_price: f64,
    /// Multipliers on top of the price for the models a [`Scope`] matches, fitted from the scoped
    /// shares by [`fit_factors`]. The first matching scope wins.
    pub factors: Vec<(Scope, f64)>,
}

impl Weights {
    /// API list prices (2026-11): token kinds at the standard ratios, models by input price.
    pub fn list() -> Self {
        let models = [
            ("claude-fable-5-2", 8.0),
            ("claude-fable-5-1", 10.0),
            ("claude-opus-5-5", 4.0),
            ("claude-sonnet-5-5", 2.0),
            ("claude-haiku-5-5", 0.1),
            ("fable", 10.0),
            ("mythos", 10.0),
            ("opus", 5.0),
            ("sonnet", 3.0),
            ("haiku", 1.0),
        ];
        Self {
            kinds: KindWeights {
                input: 1.0,
                output: 5.0,
                cache_write_5m: 1.25,
                cache_write_1h: 2.0,
                cache_read: LIST_CACHE_READ,
            },
            models: models.iter().map(|(m, p)| (m.to_string(), *p)).collect(),
            default_price: 5.0,
            factors: Vec::new(),
        }
    }

    /// How the limits count tokens: list prices, but for cache reads.
    pub fn limits() -> Self {
        Self::list().with_cache_read(LIMIT_CACHE_READ)
    }

    pub fn with_cache_read(mut self, weight: f64) -> Self {
        self.kinds.cache_read = weight;
        self
    }

    pub fn price(&self, model: &str) -> f64 {
        self.models
            .iter()
            .find(|(m, _)| model.contains(m.as_str()))
            .map_or(self.default_price, |(_, p)| *p)
    }

    pub fn factor(&self, model: &str) -> f64 {
        self.factors
            .iter()
            .find(|(s, _)| s.matches(model))
            .map_or(1.0, |(_, f)| *f)
    }

    pub fn weigh(&self, model: &str, c: &Counts) -> f64 {
        let k = &self.kinds;
        let tokens = c.input as f64 * k.input
            + c.output as f64 * k.output
            + c.cache_write_5m as f64 * k.cache_write_5m
            + c.cache_write_1h as f64 * k.cache_write_1h
            + c.cache_read as f64 * k.cache_read;
        tokens * self.price(model) * self.factor(model) / 1e6
    }

    /// [`weigh`](Self::weigh) times the promotion factor at `minute`.
    pub fn weigh_at(&self, model: &str, c: &Counts, minute: Timestamp) -> f64 {
        self.weigh(model, c) * promo::factor_at(minute)
    }

    /// These weights with `factors` in place of any they had.
    pub fn with_factors(&self, factors: &[ModelFactor]) -> Self {
        Self {
            factors: factors
                .iter()
                .map(|f| (f.scope.clone(), f.factor))
                .collect(),
            ..self.clone()
        }
    }
}

/// The percent per dollar at list price that comes to the same total as `scale` percent per unit of
/// `weights`, both with the factors of `weights`, over the usage of the week before `now`, or over
/// all `buckets` when that week has none. `None` without usage.
pub fn list_price_scale(
    scale: f64,
    weights: &Weights,
    scope: &Scope,
    buckets: &[Bucket],
    now: Timestamp,
) -> Option<f64> {
    let list = weights.clone().with_cache_read(LIST_CACHE_READ);
    let ratio = |from: Timestamp| {
        let (mut counted, mut dollars) = (0.0, 0.0);
        for b in buckets
            .iter()
            .filter(|b| b.minute >= from && b.minute < now && scope.matches(&b.model))
        {
            counted += weights.weigh(&b.model, &b.counts);
            dollars += list.weigh(&b.model, &b.counts);
        }
        (dollars > 0.0).then(|| counted / dollars)
    };
    let ratio = ratio(now - WEEK).or_else(|| ratio(Timestamp::MIN))?;
    Some(scale * ratio)
}

/// Which models' tokens count toward a limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    /// Lowercase substring of the model id, e.g. `fable` for the limit scoped to "Fable".
    Model(String),
    /// Every model that none of these lowercase substrings matches.
    Except(Vec<String>),
}

impl Scope {
    pub fn for_limit(limit: &Limit) -> Self {
        match (&limit.kind, &limit.model) {
            (LimitKind::WeeklyScoped, Some(m)) => Self::Model(m.to_lowercase()),
            _ => Self::All,
        }
    }

    pub fn matches(&self, model: &str) -> bool {
        match self {
            Self::All => true,
            Self::Model(m) => model.to_lowercase().contains(m.as_str()),
            Self::Except(ms) => {
                let model = model.to_lowercase();
                !ms.iter().any(|m| model.contains(m.as_str()))
            }
        }
    }
}

/// Weighted usage over time for one scope, per minute, with prefix sums for range queries.
#[derive(Clone, Debug, Default)]
pub struct Usage {
    minutes: Vec<i64>,
    /// `cum[i]` is the usage in all minutes up to and including `minutes[i]`.
    cum: Vec<f64>,
    /// From when the token history is complete. Past windows starting earlier aren't used for the
    /// profile.
    pub coverage_start: Option<Timestamp>,
}

impl Usage {
    pub fn from_buckets(buckets: &[Bucket], weights: &Weights, scope: &Scope) -> Self {
        Self::from_points(
            buckets
                .iter()
                .filter(|b| scope.matches(&b.model))
                .map(|b| (b.minute, weights.weigh_at(&b.model, &b.counts, b.minute))),
        )
    }

    /// Usage at given instants; coverage starts at the first one.
    pub fn from_points(points: impl IntoIterator<Item = (Timestamp, f64)>) -> Self {
        let mut points: Vec<(i64, f64)> = points
            .into_iter()
            .map(|(t, v)| (t.as_second(), v))
            .collect();
        points.sort_by_key(|p| p.0);
        let mut usage = Usage::default();
        let mut total = 0.0;
        for (t, v) in points {
            total += v;
            if usage.minutes.last() == Some(&t) {
                *usage.cum.last_mut().unwrap() = total;
            } else {
                usage.minutes.push(t);
                usage.cum.push(total);
            }
        }
        usage.coverage_start = usage.minutes.first().map(|&s| ts(s));
        usage
    }

    /// This usage plus `(unix second, value)` points; the coverage start is kept.
    pub fn with_points(&self, extra: impl IntoIterator<Item = (i64, f64)>) -> Self {
        let own = self.minutes.iter().enumerate().map(|(i, &m)| {
            let before = if i == 0 { 0.0 } else { self.cum[i - 1] };
            (ts(m), self.cum[i] - before)
        });
        let extra: Vec<(Timestamp, f64)> = extra.into_iter().map(|(t, v)| (ts(t), v)).collect();
        let mut out = Self::from_points(own.chain(extra));
        out.coverage_start = self.coverage_start.or(out.coverage_start);
        out
    }

    pub fn with_coverage_start(mut self, start: Timestamp) -> Self {
        self.coverage_start = Some(start);
        self
    }

    /// Usage recorded at instants in `[from, to)`.
    pub fn between(&self, from: Timestamp, to: Timestamp) -> f64 {
        self.between_s(from.as_second(), to.as_second())
    }

    fn between_s(&self, from: i64, to: i64) -> f64 {
        if to <= from {
            return 0.0;
        }
        self.before(to) - self.before(from)
    }

    /// The unweighted demand in `[from, to)`: usage in a promotion's span divided by its factor.
    fn demand_between_s(&self, from: i64, to: i64) -> f64 {
        if !promo::overlaps(from, to) {
            return self.between_s(from, to);
        }
        let mut edges: Vec<i64> = promo::PROMOTIONS
            .iter()
            .flat_map(|p| [p.start, p.end])
            .filter(|&e| e > from && e < to)
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let mut total = 0.0;
        let mut piece_from = from;
        for piece_to in edges.into_iter().chain([to]) {
            let factor = promo::factor_at(ts(piece_from));
            total += self.between_s(piece_from, piece_to) / factor;
            piece_from = piece_to;
        }
        total
    }

    fn before(&self, t: i64) -> f64 {
        let i = self.minutes.partition_point(|&m| m < t);
        if i == 0 { 0.0 } else { self.cum[i - 1] }
    }

    pub fn total(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    fn coverage_s(&self) -> Option<i64> {
        self.coverage_start.map(|t| t.as_second())
    }
}

/// One API reading of one limit.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub at: Timestamp,
    pub percent: f64,
    pub resets_at: Timestamp,
    /// Percent known to come from outside Claude Code (the breakdown's other rows), when the
    /// reading has a breakdown.
    pub unattributed: Option<f64>,
}

/// The readings of the limit `kind` (and `model`, for a scoped one) from snapshots, oldest first.
/// Readings without a reset time are left out. Reset times are rounded to the minute, since the API
/// gives them with a jitter of about a second between polls.
pub fn readings(snapshots: &[Snapshot], kind: &LimitKind, model: Option<&str>) -> Vec<Reading> {
    let mut out: Vec<Reading> = snapshots
        .iter()
        .filter_map(|s| {
            let limit = s
                .limits
                .iter()
                .find(|l| &l.kind == kind && l.model.as_deref() == model)?;
            let unattributed = match (kind, &s.breakdown) {
                (LimitKind::WeeklyAll, Some(b)) => Some(
                    b.rows
                        .iter()
                        .filter(|r| r.key != "claude_code")
                        .filter_map(|r| r.percent_of_limit)
                        .sum(),
                ),
                _ => None,
            };
            Some(Reading {
                at: s.fetched_at,
                percent: limit.percent,
                resets_at: to_minute(limit.resets_at?),
                unattributed,
            })
        })
        .collect();
    out.sort_by_key(|r| r.at);
    out
}

/// A reset of one limit inside its window, as the forecast uses it (see [`detect_resets`]). Only
/// resets seen by the time of the forecast may be given.
#[derive(Clone, Debug, PartialEq)]
pub struct Reset {
    pub at: Timestamp,
    /// The end of the window it is in.
    pub resets_at: Timestamp,
    /// The usage it gave back, weighed like the limit's: the zeroed models' usage in the window
    /// before `at` that no earlier reset gave back.
    pub dropped: f64,
    /// It gave back all of the limit's usage, not only some models'.
    pub all: bool,
}

/// The latest resets of a window at or before a time, as Unix seconds: any, and one that gave back
/// everything.
#[derive(Clone, Copy, Debug, Default)]
struct WindowResets {
    latest: Option<i64>,
    latest_all: Option<i64>,
}

impl WindowResets {
    fn of(resets: &[Reset], end: i64, w: i64, now: i64) -> Self {
        let mut out = Self::default();
        for r in resets {
            let at = r.at.as_second();
            if r.resets_at.as_second() != end || at < end - w || at > now {
                continue;
            }
            out.latest = out.latest.max(Some(at));
            if r.all {
                out.latest_all = out.latest_all.max(Some(at));
            }
        }
        out
    }
}

/// How a limit's windows run. Weekly limits reset at the same weekday and time each week.
#[derive(Clone, Debug, PartialEq)]
pub struct LimitSpec {
    pub window: SignedDuration,
}

impl Default for LimitSpec {
    fn default() -> Self {
        Self { window: WEEK }
    }
}

impl LimitSpec {
    fn window_s(&self) -> i64 {
        self.window.as_secs()
    }

    /// The end of the window holding `now`, given any reset time of the series.
    fn window_end(&self, reset: Timestamp, now: Timestamp) -> i64 {
        let w = self.window_s();
        let (reset, now) = (reset.as_second(), now.as_second());
        // The window is [end - w, end); `now` exactly at a reset belongs to the next one.
        reset + (now - reset).div_euclid(w) * w + w
    }
}

/// Tunables of the predictor.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Half-life of past windows' weight in the profile, in windows.
    pub profile_half_life: f64,
    /// Hours on each side of an hour that its profile value is smoothed over.
    pub smoothing_hours: usize,
    /// Share of the profile's shape taken from the hour of the window; `shape_daily` is the share
    /// from the hour of the day, pooled over the window's days, and the rest is flat. Sparse
    /// history makes the hour-of-window shape spiky, and an idle hour in it turns any use then
    /// into a large intensity.
    pub shape_weekly: f64,
    pub shape_daily: f64,
    /// Half-life of hours' weight in the intensity. A day: the JSONL replay scores 12 to 48 hours
    /// about the same and 6 hours worse.
    pub intensity_half_life: SignedDuration,
    /// Prior pulling the intensity toward 1, as this many hours of average profile usage.
    pub intensity_prior_hours: f64,
    /// While a scoped model is blocked, the other models' intensity is measured from the block's
    /// start, with a prior of this many hours of average profile usage at the intensity the
    /// moved demand gives (see [`Exclusion::demand`]).
    pub block_prior_hours: f64,
    /// The span the current pace is measured over.
    pub pace_window: SignedDuration,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            profile_half_life: 2.0,
            smoothing_hours: 3,
            shape_weekly: 0.2,
            shape_daily: 0.4,
            intensity_half_life: SignedDuration::from_hours(24),
            intensity_prior_hours: 24.0,
            block_prior_hours: 1.0,
            pace_window: SignedDuration::from_hours(2),
        }
    }
}

/// Percent per weighted unit for one limit.
#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    pub scale: f64,
    pub readings_used: usize,
    /// Every usable reading was at 100% (where the percent stops), so `scale` is only a lower
    /// bound, taken from the earliest of them.
    pub lower_bound_only: bool,
    /// Root mean square of `percent - scale * usage` over the readings used.
    pub rms_error: f64,
}

/// Fits the scale per limit: the typical rise of the attributed percent per weighted unit over
/// blocks of usage ([`fit_blocks`]), or least squares through the origin while there is too little
/// usage for that.
///
/// The attributed percent leaves out the usage the JSONL doesn't see (claude.ai, Claude Code on
/// other machines): see [`Elsewhere`]. Readings at 100% are capped, so they are used only when
/// nothing else is.
pub fn calibrate(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    now: Timestamp,
) -> Option<Calibration> {
    calibrate_elsewhere(readings, usage, spec, &[], now).map(|(c, _)| c)
}

/// Readings' percent that the local tokens don't explain, per reading, oldest first.
///
/// Its lower bound is the breakdown's non-Claude-Code rows when the reading has them, otherwise
/// increments that came with no JSONL tokens in the half hour before them. On top of that come the
/// spells in which the percent gained more than [`ELSEWHERE_TOLERANCE`] plus [`ELSEWHERE_DRIFT`] of
/// the scaled local usage in the same spell, so whole-percent steps and differences in how the
/// limit and the weights count tokens aren't taken for usage elsewhere. A reset that gives back all of the limit's usage
/// starts the series again from zero; one that gives back some models' keeps it, since which models
/// the usage elsewhere was on isn't known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Elsewhere {
    pub points: Vec<ElsewherePoint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElsewherePoint {
    pub at: Timestamp,
    /// The end of the reading's window.
    pub resets_at: Timestamp,
    /// Where the series started: the window start, or the latest reset that gave back everything.
    pub since: Timestamp,
    /// Percent elsewhere since `since`.
    pub percent: f64,
    pub lower: f64,
}

impl Elsewhere {
    /// The percent elsewhere in the window ending `end` as of its last reading, and its lower
    /// bound.
    pub fn in_window(&self, end: Timestamp) -> (f64, f64) {
        self.points
            .iter()
            .rev()
            .find(|p| p.resets_at == end)
            .map_or((0.0, 0.0), |p| (p.percent, p.lower))
    }

    /// Each increase of the series, with the span [`Elsewhere::added_to`] spreads it over: the
    /// time since the reading before it in the same series, or the series' start. Falls are left
    /// out.
    pub fn rises(&self) -> Vec<ElsewhereRise> {
        let mut rises = Vec::new();
        let mut prev: Option<&ElsewherePoint> = None;
        for p in &self.points {
            let (from, before) = match prev {
                Some(q) if q.resets_at == p.resets_at && q.since == p.since => (q.at, q.percent),
                _ => (p.since, 0.0),
            };
            let percent = p.percent - before;
            if percent > 0.0 {
                rises.push(ElsewhereRise {
                    from,
                    at: p.at,
                    percent,
                });
            }
            prev = Some(p);
        }
        rises
    }

    /// `usage` with the elsewhere percent added as usage at `scale`, each increase spread evenly
    /// over the time since the reading before it (or the series' start).
    pub fn added_to(&self, usage: &Usage, scale: f64) -> Usage {
        let mut extra = Vec::new();
        if scale > 0.0 {
            for r in self.rises() {
                let from = r.from.as_second();
                let minutes = ((r.at.as_second() - from) / 60).max(1);
                let each = r.percent / scale / minutes as f64;
                extra.extend((0..minutes).map(|m| (from + m * 60, each)));
            }
        }
        if extra.is_empty() {
            return usage.clone();
        }
        usage.with_points(extra)
    }
}

/// An increase of the elsewhere series: `percent` more between `from` and `at`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ElsewhereRise {
    pub from: Timestamp,
    pub at: Timestamp,
    pub percent: f64,
}

/// The elsewhere series [`forecast_with_resets`] fits for `readings`, `None` where it can't fit
/// one.
pub fn elsewhere_series(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    resets: &[Reset],
    now: Timestamp,
) -> Option<Elsewhere> {
    let mut known: Vec<Reading> = readings.iter().filter(|r| r.at <= now).cloned().collect();
    known.sort_by_key(|r| r.at);
    calibrate_elsewhere(&known, usage, spec, resets, now).map(|(_, e)| e)
}

/// A spell's gain up to this many percent is put down to whole-percent readings and token mix.
pub const ELSEWHERE_TOLERANCE: f64 = 2.0;
/// So is this share of the scaled local usage in the spell.
pub const ELSEWHERE_DRIFT: f64 = 0.2;
/// The usage in a block of [`fit_blocks`], in percent at the first estimate of the scale.
const BLOCK_PERCENT: f64 = 5.0;
/// A block this many percent from the median scale, for each [`BLOCK_PERCENT`] in it, is left out.
const BLOCK_TOLERANCE: f64 = 1.5;
/// With fewer blocks than this, one spell of usage elsewhere could be the median.
const MIN_BLOCKS: usize = 3;

/// One reading as the calibration sees it.
struct Point {
    at: i64,
    end: i64,
    /// Resets in the window at or before the reading.
    resets: usize,
    /// The window start, or the latest of those resets that gave back everything.
    since: i64,
    percent: f64,
    /// Lower bound of the percent elsewhere.
    lower: f64,
    /// Local usage from the window start to the reading, less what resets gave back.
    usage: f64,
    capped: bool,
}

/// [`calibrate`], with the elsewhere series at the fitted scale.
///
/// The scale never depends on the series. Fitting the two together has no safe answer: a scale of
/// zero with everything elsewhere matches any readings.
fn calibrate_elsewhere(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    resets: &[Reset],
    now: Timestamp,
) -> Option<(Calibration, Elsewhere)> {
    let points = calibration_points(readings, usage, spec, resets, now);
    let mut cal = fit(&points)?;
    let elsewhere = if cal.lower_bound_only {
        points.iter().map(|p| p.lower).collect()
    } else {
        if let Some(scale) = fit_blocks(&points, cal.scale) {
            cal.scale = scale;
        }
        let levels = elsewhere_levels(&points, cal.scale);
        let errors: Vec<f64> = points
            .iter()
            .zip(&levels)
            .filter(|(p, _)| !p.capped && p.usage > 0.0)
            .map(|(p, e)| (p.percent - e - cal.scale * p.usage).powi(2))
            .collect();
        cal.readings_used = errors.len();
        cal.rms_error = (errors.iter().sum::<f64>() / errors.len().max(1) as f64).sqrt();
        levels
    };
    let series = Elsewhere {
        points: points
            .iter()
            .zip(elsewhere)
            .map(|(p, e)| ElsewherePoint {
                at: ts(p.at),
                resets_at: ts(p.end),
                since: ts(p.since),
                percent: e,
                lower: p.lower,
            })
            .collect(),
    };
    Some((cal, series))
}

/// Least squares through the origin of each reading's percent less its lower bound elsewhere
/// against its usage since the window start.
fn fit(points: &[Point]) -> Option<Calibration> {
    let attributed: Vec<(f64, f64, bool)> = points
        .iter()
        .map(|p| ((p.percent - p.lower).max(0.0), p.usage, p.capped))
        .collect();
    let used: Vec<(f64, f64)> = attributed
        .iter()
        .filter(|(p, u, capped)| !*capped && *p > 0.0 && *u > 0.0)
        .map(|(p, u, _)| (*p, *u))
        .collect();
    if let Some(cal) = least_squares(&used) {
        return Some(cal);
    }
    let (p, u, _) = attributed
        .iter()
        .find(|(_, u, capped)| *capped && *u > 0.0)?;
    Some(Calibration {
        scale: p / u,
        readings_used: 1,
        lower_bound_only: true,
        rms_error: 0.0,
    })
}

/// The scale from blocks of about [`BLOCK_PERCENT`] of usage at `first`, a rough scale: the median
/// of the blocks' percent per unit, then the pooled percent per unit of the blocks near it. `None`
/// with fewer than [`MIN_BLOCKS`].
///
/// Blocks are cut by usage alone and left out on both sides alike. Cutting or choosing them by the
/// percent favours one sign of its error, which biases the scale. A block counts for at most one
/// block's usage: a window first read late is a single one from its start, whatever its size.
fn fit_blocks(points: &[Point], first: f64) -> Option<f64> {
    let size = BLOCK_PERCENT / first;
    let mut blocks: Vec<(f64, f64)> = Vec::new();
    let mut prev: Option<&Point> = None;
    let mut from = (0.0, 0.0);
    for p in points.iter().filter(|p| !p.capped) {
        let here = (p.percent - p.lower, p.usage);
        if prev.is_none_or(|q| q.end != p.end || q.since != p.since) {
            from = (0.0, 0.0);
        } else if prev.is_some_and(|q| q.resets != p.resets) {
            from = here;
        }
        prev = Some(p);
        if here.1 - from.1 >= size {
            blocks.push((here.0 - from.0, here.1 - from.1));
            from = here;
        }
    }
    if blocks.len() < MIN_BLOCKS {
        return None;
    }
    blocks.sort_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)));
    let half = blocks.iter().map(|(_, u)| u.min(size)).sum::<f64>() / 2.0;
    let mut passed = 0.0;
    let (percent, usage) = blocks.iter().find(|(_, u)| {
        passed += u.min(size);
        passed >= half
    })?;
    let median = percent / usage;
    let (mut percent, mut usage) = (0.0, 0.0);
    for (p, u) in &blocks {
        let sizes = (u / size).max(1.0);
        if (p - median * u).abs() <= BLOCK_TOLERANCE * sizes {
            percent += p / sizes;
            usage += u / sizes;
        }
    }
    let scale = percent / usage;
    (scale > 0.0).then_some(scale)
}

fn least_squares(pairs: &[(f64, f64)]) -> Option<Calibration> {
    if pairs.is_empty() {
        return None;
    }
    let pu: f64 = pairs.iter().map(|(p, u)| p * u).sum();
    let uu: f64 = pairs.iter().map(|(_, u)| u * u).sum();
    let scale = pu / uu;
    (scale > 0.0).then(|| {
        let sq: f64 = pairs.iter().map(|(p, u)| (p - scale * u).powi(2)).sum();
        Calibration {
            scale,
            readings_used: pairs.len(),
            lower_bound_only: false,
            rms_error: (sq / pairs.len() as f64).sqrt(),
        }
    })
}

/// The elsewhere series at `scale` (see [`Elsewhere`]), one level per point. Capped readings say
/// nothing about it.
///
/// A spell is measured from the reading with the least gain, the drift allowance taken off, since
/// the last spell. It ends once the gain has fallen [`ELSEWHERE_TOLERANCE`] below its highest.
fn elsewhere_levels(points: &[Point], scale: f64) -> Vec<f64> {
    let mut levels = Vec::with_capacity(points.len());
    let mut series = None;
    // Percent found in finished spells, and in all spells up to now.
    let (mut before, mut found) = (0.0, 0.0);
    // The reading the next or current spell is measured from, and the current one's highest gain:
    // each as the percent the local usage leaves, and that less the drift allowance.
    let mut from = (0.0, 0.0);
    let mut highest: Option<(f64, f64)> = None;
    let mut level = 0.0f64;
    for p in points {
        if series != Some((p.end, p.since)) {
            series = Some((p.end, p.since));
            (before, found, from, highest, level) = (0.0, 0.0, (0.0, 0.0), None, 0.0);
        }
        if !p.capped {
            let left = p.percent - p.lower - scale * p.usage;
            let here = (left, left - ELSEWHERE_DRIFT * scale * p.usage);
            match highest {
                None if here.1 <= from.1 => from = here,
                None if here.1 - from.1 > ELSEWHERE_TOLERANCE => highest = Some(here),
                None => {}
                Some(h) if here.0 > h.0 => highest = Some(here),
                Some(h) if here.1 < h.1 - ELSEWHERE_TOLERANCE => {
                    before = found;
                    from = here;
                    highest = None;
                }
                Some(_) => {}
            }
            if let Some(h) = highest {
                found = before + h.0 - from.0;
            }
        }
        level = level.max(p.lower + found).min(p.percent.max(level));
        levels.push(level);
    }
    levels
}

/// The readings up to `now` that fall inside their window, oldest first.
fn calibration_points(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    resets: &[Reset],
    now: Timestamp,
) -> Vec<Point> {
    let w = spec.window_s();
    let now = now.as_second();
    let mut sorted: Vec<&Reading> = readings
        .iter()
        .filter(|r| r.at.as_second() <= now)
        .collect();
    sorted.sort_by_key(|r| r.at);
    let mut out: Vec<Point> = Vec::new();
    let mut prev: Option<&Reading> = None;
    let mut estimated_unattributed = 0.0;
    for r in sorted {
        let (at, end) = (r.at.as_second(), r.resets_at.as_second());
        let start = end - w;
        if at < start || at >= end {
            continue;
        }
        let (mut count, mut since, mut dropped) = (0, start, 0.0);
        for x in resets {
            let x_at = x.at.as_second();
            if x.resets_at.as_second() == end && x_at >= start && x_at <= at {
                count += 1;
                dropped += x.dropped;
                if x.all {
                    since = since.max(x_at);
                }
            }
        }
        let last = out.last().filter(|p| p.end == end);
        if last.is_none_or(|p| p.since != since) {
            estimated_unattributed = 0.0;
        }
        let same_stretch = last.is_some_and(|p| p.resets == count);
        let lower = match r.unattributed {
            Some(u) => u,
            None => {
                if let Some(p) = prev.filter(|_| same_stretch) {
                    let step = r.percent - p.percent;
                    let quiet_from = p.at.as_second() - QUIET_BEFORE_INCREMENT;
                    if step > 0.0 && usage.between_s(quiet_from, at) == 0.0 {
                        estimated_unattributed += step;
                    }
                }
                estimated_unattributed
            }
        };
        out.push(Point {
            at,
            end,
            resets: count,
            since,
            percent: r.percent,
            lower,
            usage: usage.between_s(start, at) - dropped,
            capped: r.percent >= 100.0,
        });
        prev = Some(r);
    }
    out
}

/// Expected usage per hour of the window, in percent, from past windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub hours: Vec<f64>,
    /// Past windows it was built from.
    pub windows: usize,
}

impl Profile {
    /// Built from the complete windows before the one ending at `window_end`, each window `k`
    /// back weighted `0.5^((k-1)/half_life)`, then smoothed.
    fn build(
        usage: &Usage,
        scale: f64,
        window_end: i64,
        spec: &LimitSpec,
        params: &Params,
    ) -> Self {
        let w = spec.window_s();
        let n = (w / HOUR).max(1) as usize;
        let mut sums = vec![0.0; n];
        let mut weight_total = 0.0;
        let mut windows = 0;
        let Some(coverage) = usage.coverage_s() else {
            return Self {
                hours: sums,
                windows,
            };
        };
        for k in 1.. {
            let end = window_end - k * w;
            let start = end - w;
            if start < coverage {
                break;
            }
            let weight = 0.5f64.powf((k - 1) as f64 / params.profile_half_life);
            for (h, sum) in sums.iter_mut().enumerate() {
                let from = start + h as i64 * HOUR;
                *sum += weight * scale * usage.demand_between_s(from, (from + HOUR).min(end));
            }
            weight_total += weight;
            windows += 1;
        }
        if weight_total > 0.0 {
            for s in &mut sums {
                *s /= weight_total;
            }
        }
        let weekly = smooth(&sums, params.smoothing_hours);
        let mean = weekly.iter().sum::<f64>() / n as f64;
        let days = n.div_ceil(24);
        let mut daily = [0.0; 24];
        for (h, v) in weekly.iter().enumerate() {
            daily[h % 24] += v / days as f64;
        }
        let (a, b) = (params.shape_weekly, params.shape_daily);
        let hours = weekly
            .iter()
            .enumerate()
            .map(|(h, v)| a * v + b * daily[h % 24] + (1.0 - a - b) * mean)
            .collect();
        Self { hours, windows }
    }

    fn total(&self) -> f64 {
        self.hours.iter().sum()
    }

    /// Expected usage between offsets `from` and `to` (seconds into the window).
    fn between(&self, from: i64, to: i64) -> f64 {
        let mut total = 0.0;
        for (h, v) in self.hours.iter().enumerate() {
            let (a, b) = (h as i64 * HOUR, (h as i64 + 1) * HOUR);
            let overlap = (b.min(to) - a.max(from)).max(0);
            total += v * overlap as f64 / HOUR as f64;
        }
        total
    }
}

/// Triangular smoothing that keeps the total: each hour's value is spread over its neighbours.
fn smooth(values: &[f64], radius: usize) -> Vec<f64> {
    let n = values.len();
    let mut out = vec![0.0; n];
    for (i, &v) in values.iter().enumerate() {
        let lo = i.saturating_sub(radius);
        let hi = (i + radius).min(n - 1);
        let weights: Vec<f64> = (lo..=hi)
            .map(|j| (radius + 1 - i.abs_diff(j)) as f64)
            .collect();
        let sum: f64 = weights.iter().sum();
        for (j, wt) in (lo..=hi).zip(weights) {
            out[j] += v * wt / sum;
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Forecast {
    /// The last reading is at 100%: blocked until the reset.
    Blocked {
        until: Timestamp,
    },
    Projected(Projection),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Method {
    /// From the usage profile of past windows.
    Profile { windows: usize, intensity: f64 },
    /// A scoped limit whose models have no past windows: from the profile of all models' usage,
    /// at `share`, the scoped models' part of all models' weighted usage this window.
    Borrowed {
        windows: usize,
        intensity: f64,
        share: f64,
    },
    /// No usable history: the linear pace, `percent * window / elapsed`.
    Linear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub resets_at: Timestamp,
    /// The estimated percent used, with a fraction: the API's last reading placed inside its whole
    /// percent by the calibrated usage (`level_at_last`), plus the usage since it. Without a
    /// calibration, the reading itself.
    pub current: f64,
    pub expected_at_reset: f64,
    /// About one standard deviation of the percent at reset, from past windows' relative
    /// residuals at the same point in the window.
    pub spread: f64,
    /// Residuals the spread comes from; with none it is half the expected remainder.
    pub residuals: usize,
    pub crosses_at: Option<Timestamp>,
    /// When the projection plus its spread reaches 100%, if it does before the reset.
    pub upper_crosses_at: Option<Timestamp>,
    /// Percent per remaining day that lands exactly at 100% at the reset.
    pub daily_budget: f64,
    pub method: Method,
    /// `None` when no reading could be matched to usage, and the forecast is linear on readings.
    pub calibration: Option<Calibration>,
    /// Percent of the current window known to come from outside Claude Code on this machine: the
    /// lower bound of `elsewhere`.
    pub unattributed: f64,
    /// Percent of the current window the local tokens don't explain (see [`Elsewhere`]).
    pub elsewhere: f64,
    /// Until when the projection leaves out a blocked model's usage (decision 9).
    pub excluded_until: Option<Timestamp>,
    /// Percent an hour over the last [`Params::pace_window`], from the usage of the models that
    /// can still be used at the calibrated scale, or from the readings without a calibration.
    pub pace_per_hour: Option<f64>,
    /// When 100% is reached at `pace_per_hour`, if it is before the reset.
    pub pace_crosses_at: Option<Timestamp>,
    /// The projected percent from now to the reset, at each hour boundary of the window.
    pub path: Vec<(Timestamp, f64)>,
}

impl Projection {
    /// The projected percent at `at`, interpolated along `path`; the last level past its end.
    pub fn level_at(&self, at: Timestamp) -> Option<f64> {
        let (first_t, first_l) = *self.path.first()?;
        if at <= first_t {
            return Some(first_l);
        }
        let s = at.as_second();
        Some(
            self.path
                .windows(2)
                .find_map(|w| {
                    let ((t0, l0), (t1, l1)) = (w[0], w[1]);
                    let (t0, t1) = (t0.as_second(), t1.as_second());
                    (s <= t1).then(|| {
                        let f = if t1 > t0 {
                            (s - t0) as f64 / (t1 - t0) as f64
                        } else {
                            1.0
                        };
                        l0 + f * (l1 - l0)
                    })
                })
                .unwrap_or(self.path.last()?.1),
        )
    }
}

/// Models that can't be used until `until` (a scoped limit at 100%), given as the usage of the
/// models that still can, weighed like the limit's own usage.
#[derive(Clone, Copy, Debug)]
pub struct Exclusion<'a> {
    pub rest: &'a Usage,
    pub until: Timestamp,
    /// When the block began. With it, the rest's intensity is measured from then, since its use
    /// changes once it takes over the blocked model's work; without it, over the whole window.
    pub since: Option<Timestamp>,
    /// The rest's usage plus the blocked model's tokens weighed as the rest's: the demand if the
    /// blocked model's work moves to the rest. Its intensity is the prior for the one measured
    /// since the block, so it is what the projection uses right after the block begins.
    pub demand: Option<&'a Usage>,
}

/// The forecast for one limit at `now` from its readings (any order) and the usage of its scope.
/// Only readings and usage before `now` are used. `None` without a reading to anchor the window.
pub fn forecast(
    now: Timestamp,
    spec: &LimitSpec,
    readings: &[Reading],
    usage: &Usage,
    params: &Params,
) -> Option<Forecast> {
    forecast_excluding(now, spec, readings, usage, None, params)
}

/// [`forecast`], with the rest of the window up to `exclusion.until` projected from the usage of
/// the models still usable only. The usage so far and the calibration still use all of `usage`.
pub fn forecast_excluding(
    now: Timestamp,
    spec: &LimitSpec,
    readings: &[Reading],
    usage: &Usage,
    exclusion: Option<Exclusion<'_>>,
    params: &Params,
) -> Option<Forecast> {
    forecast_with_resets(now, spec, readings, usage, exclusion, &[], None, params)
}

/// [`forecast_excluding`] for a limit with `resets` used in its windows.
///
/// The calibration counts each reading's usage less what the resets before it gave back, and the
/// readings' pace uses only readings after the latest reset. What only measures demand keeps every
/// token, since a reset changes the percent and not the use: the profile, the spread, the intensity
/// and the pace of the last [`Params::pace_window`] of tokens. Without a profile, the linear rate
/// is the percent since the latest reset that gave back everything.
///
/// `all` is every model's usage, for a scoped limit: when `usage` has no past windows to build a
/// profile from, the profile is all models' at `usage`'s share of them in the current window
/// ([`Method::Borrowed`]).
#[allow(clippy::too_many_arguments)]
pub fn forecast_with_resets(
    now: Timestamp,
    spec: &LimitSpec,
    readings: &[Reading],
    usage: &Usage,
    exclusion: Option<Exclusion<'_>>,
    resets: &[Reset],
    all: Option<&Usage>,
    params: &Params,
) -> Option<Forecast> {
    let mut known: Vec<Reading> = readings.iter().filter(|r| r.at <= now).cloned().collect();
    known.sort_by_key(|r| r.at);
    let last = known.last()?;
    let w = spec.window_s();
    let end = spec.window_end(last.resets_at, now);
    let start = end - w;
    let now_s = now.as_second();
    let in_window = last.resets_at.as_second() == end;

    if in_window && last.percent >= 100.0 {
        return Some(Forecast::Blocked { until: ts(end) });
    }

    let window_resets = WindowResets::of(resets, end, w, now_s);
    let calibrated = calibrate_elsewhere(&known, usage, spec, resets, now);
    let scale = calibrated.as_ref().map(|(c, _)| c.scale);
    let (elsewhere, unattributed) = match &calibrated {
        Some((_, e)) if in_window => e.in_window(ts(end)),
        Some(_) => (0.0, 0.0),
        None => {
            let lower = if in_window {
                last.unattributed.unwrap_or(0.0)
            } else {
                0.0
            };
            (lower, lower)
        }
    };
    let current = match (in_window, scale) {
        (true, Some(s)) => {
            let last_at = last.at.as_second();
            let level = level_at_last(&known, usage, s, (start, end), resets)
                + s * usage.between_s(last_at, now_s);
            if now_s - last_at <= READING_BOUNDS_FOR {
                level.min(shown_range(last.percent).1)
            } else {
                level
            }
        }
        (true, None) => last.percent,
        (false, Some(s)) => s * usage.between_s(start, now_s),
        (false, None) => 0.0,
    };
    // Both are measured against whole percents, which are up to one above the estimate.
    let (elsewhere, unattributed) = (elsewhere.min(current), unattributed.min(current));

    // From here on, usage includes what was used elsewhere, so the profile, the intensity and the
    // pace see it.
    let with_elsewhere = |u: &Usage| match &calibrated {
        Some((c, e)) => e.added_to(u, c.scale),
        None => u.clone(),
    };
    let local = usage;
    let borrow = all.and_then(|all| {
        let total = all.between_s(start, now_s);
        let share = local.between_s(start, now_s) / total;
        (total > 0.0 && share > 0.0).then_some((all, share.min(1.0)))
    });
    let usage = &with_elsewhere(local);
    let rest = exclusion.map(|e| with_elsewhere(e.rest));
    let demand = exclusion.and_then(|e| e.demand).map(with_elsewhere);
    let exclusion = exclusion
        .filter(|e| e.until.as_second() > now_s && scale.is_some())
        .map(|e| Exclusion {
            until: ts(e.until.as_second().min(end)),
            rest: rest.as_ref().unwrap_or(e.rest),
            demand: demand.as_ref().or(e.demand),
            ..e
        });
    let fresh_start = window_resets.latest_all.unwrap_or(start);
    let core = match scale {
        Some(s) => project(
            usage,
            s,
            end,
            now_s,
            current,
            spec,
            params,
            exclusion.as_ref(),
            window_resets,
            borrow,
        ),
        None => linear(current, fresh_start, end, now_s),
    };

    let (relative, residuals) = match (scale, &core.method, borrow) {
        (Some(s), Method::Profile { .. }, _) => residual_spread(usage, s, end, now_s, spec, params),
        (Some(s), Method::Borrowed { .. }, Some((all, share))) => {
            residual_spread(all, s * share, end, now_s, spec, params)
        }
        _ => (None, 0),
    };
    let relative = relative.unwrap_or(DEFAULT_RELATIVE_SPREAD);
    let remaining = (core.expected - current).max(0.0);
    let days_left = (end - now_s) as f64 / DAY as f64;

    let window = params.pace_window.as_secs();
    let since_reset = window_resets.latest.unwrap_or(start);
    let from_readings = reading_pace(&known, end, since_reset, now_s, window);
    let from_usage = scale.map(|s| {
        let usable = exclusion.as_ref().map_or(usage, |e| e.rest);
        let from = (now_s - window).max(start);
        s * usable.between_s(from, now_s) * HOUR as f64 / (now_s - from).max(1) as f64
    });
    let pace_per_hour = match (from_usage, from_readings) {
        (Some(u), Some(r)) => Some(u.max(r)),
        (u, r) => u.or(r),
    };
    let pace_crosses_at = pace_per_hour.and_then(|rate| {
        let at = if current >= 100.0 {
            now_s
        } else if rate > 0.0 {
            now_s + ((100.0 - current) / rate * HOUR as f64) as i64
        } else {
            return None;
        };
        (at < end).then(|| ts(at))
    });

    Some(Forecast::Projected(Projection {
        resets_at: ts(end),
        current,
        expected_at_reset: core.expected,
        spread: relative * remaining,
        residuals,
        crosses_at: core.crossing(current, 1.0).map(ts),
        upper_crosses_at: core.crossing(current, 1.0 + relative).map(ts),
        daily_budget: if days_left > 0.0 {
            (100.0 - current).max(0.0) / days_left
        } else {
            0.0
        },
        method: core.method,
        calibration: calibrated.map(|(c, _)| c),
        unattributed,
        elsewhere,
        excluded_until: exclusion.map(|e| e.until),
        pace_per_hour,
        pace_crosses_at,
        path: core.path.iter().map(|&(t, l)| (ts(t), l)).collect(),
    }))
}

/// The percent used that a reading can stand for. The API rounds up, so a 15 is above 14 and at most
/// 15, except that it shows 0 until about half a percent. A reading with a fraction is exact.
fn shown_range(percent: f64) -> (f64, f64) {
    if percent.fract() != 0.0 {
        (percent, percent)
    } else if percent <= 0.0 {
        (0.0, 0.5)
    } else if percent <= 1.0 {
        (0.5, 1.0)
    } else {
        (percent - 1.0, percent)
    }
}

/// The estimated percent used at the last of `known` (oldest first) in the window `(start, end)`.
///
/// Going through the window's readings, the level grows by the scaled local usage and is kept in
/// each reading's [`shown_range`]. A step of one percent says where the level is, so there it starts
/// again from the bottom of the range, at the midpoint between the two readings.
fn level_at_last(
    known: &[Reading],
    usage: &Usage,
    scale: f64,
    (start, end): (i64, i64),
    resets: &[Reset],
) -> f64 {
    let mut prev: Option<(i64, f64)> = None;
    let mut level = 0.0;
    for r in known
        .iter()
        .filter(|r| r.resets_at.as_second() == end && r.at.as_second() >= start)
    {
        let at = r.at.as_second();
        let (low, high) = shown_range(r.percent);
        let from = prev.map_or(start, |(t, _)| t);
        let (mut emptied, mut dropped) = (None, 0.0);
        for x in resets {
            let x_at = x.at.as_second();
            if x.resets_at.as_second() != end || x_at <= from || x_at > at {
                continue;
            }
            if x.all {
                emptied = emptied.max(Some(x_at));
            } else {
                dropped += x.dropped;
            }
        }
        let since = |t: i64| scale * usage.between_s(t, at);
        let estimate = match (emptied, prev) {
            (Some(reset), _) => since(reset),
            (None, None) => {
                let used = since(start);
                if (low..=high).contains(&used) {
                    used
                } else {
                    (low + high) / 2.0
                }
            }
            (None, Some((_, shown))) if r.percent > 1.0 && r.percent - shown == 1.0 => {
                low + since(from + (at - from) / 2)
            }
            (None, Some(_)) => level + since(from) - scale * dropped,
        };
        level = estimate.clamp(low, high);
        prev = Some((at, r.percent));
    }
    level
}

/// Percent an hour from the readings in the window ending `end`: from the last one back to the
/// latest that is at least `window` and [`PACE_MIN_STEPS`] percent before it, or failing the
/// steps, [`PACE_MAX_SPAN`] before it. A whole-percent reading is off by up to a percent, so a span
/// with a few steps keeps that error to a fraction of the rate. `None` without two readings in that
/// span. Only readings from `since` on count.
fn reading_pace(known: &[Reading], end: i64, since: i64, now: i64, window: i64) -> Option<f64> {
    let in_window: Vec<&Reading> = known
        .iter()
        .filter(|r| r.resets_at.as_second() == end && (since..=now).contains(&r.at.as_second()))
        .collect();
    let last = in_window.last()?;
    let last_at = last.at.as_second();
    let candidates = in_window
        .iter()
        .rev()
        .take_while(|r| last_at - r.at.as_second() <= PACE_MAX_SPAN);
    let mut first = None;
    for r in candidates {
        first = Some(*r);
        if last_at - r.at.as_second() >= window && last.percent - r.percent >= PACE_MIN_STEPS {
            break;
        }
    }
    let first = first?;
    let hours = (last_at - first.at.as_second()) as f64 / HOUR as f64;
    (hours >= window as f64 / HOUR as f64).then(|| (last.percent - first.percent).max(0.0) / hours)
}

struct Core {
    expected: f64,
    /// `(time, level)` from `now` to the window's end, at each step of the projection.
    path: Vec<(i64, f64)>,
    method: Method,
}

impl Core {
    /// When `current` plus `factor` times the projected increase reaches 100%.
    fn crossing(&self, current: f64, factor: f64) -> Option<i64> {
        let level = |l: f64| current + factor * (l - current);
        let (first_t, first_l) = *self.path.first()?;
        if level(first_l) >= 100.0 {
            return Some(first_t);
        }
        self.path.windows(2).find_map(|w| {
            let ((t0, l0), (t1, l1)) = (w[0], w[1]);
            let (a, b) = (level(l0), level(l1));
            (b >= 100.0 && b > a).then(|| t0 + ((100.0 - a) / (b - a) * (t1 - t0) as f64) as i64)
        })
    }
}

/// How usage goes on from `now`: the profile times the intensity, or a flat rate without history.
enum Pace {
    Profile {
        profile: Profile,
        intensity: f64,
        /// The share of all models' profile it is, when borrowed.
        borrowed: Option<f64>,
    },
    /// Percent per second.
    Linear(f64),
}

/// The intensity's sums over offsets `[from, to)` of the window: the actual and the expected
/// usage, each hour weighted by its age at `to` with `half_life` in seconds.
fn weighted_sums(
    usage: &Usage,
    profile: &Profile,
    scale: f64,
    start: i64,
    (from, to): (i64, i64),
    half_life: f64,
) -> (f64, f64) {
    let (mut actual, mut expected) = (0.0, 0.0);
    let mut t = from;
    while t < to {
        let next = ((t / HOUR + 1) * HOUR).min(to);
        let age = (to - (t + next) / 2) as f64;
        let weight = 0.5f64.powf(age / half_life);
        actual += weight * scale * usage.demand_between_s(start + t, start + next);
        expected += weight * profile.between(t, next);
        t = next;
    }
    (actual, expected)
}

impl Pace {
    /// From the usage of the current window so far against the profile of past windows. `current`
    /// is the percent this usage stands for, used for the flat rate.
    /// `current` is the usage since `level_from`, the window start or the latest reset that gave
    /// back everything.
    ///
    /// Without a profile of its own, the profile is `borrow = (all, share)`'s at `share` when
    /// given. With `block = (since, demand)`, the intensity is measured from `since` on, with a
    /// prior at the intensity of `demand` over the window.
    #[allow(clippy::too_many_arguments)]
    fn measured(
        usage: &Usage,
        block: Option<(i64, &Usage)>,
        borrow: Option<(&Usage, f64)>,
        scale: f64,
        end: i64,
        now: i64,
        (current, level_from): (f64, i64),
        spec: &LimitSpec,
        params: &Params,
    ) -> Self {
        let w = spec.window_s();
        let start = end - w;
        let usable = |p: &Profile| p.windows > 0 && p.total() > 0.0;
        let own = Profile::build(usage, scale, end, spec, params);
        let (profile, borrowed) = if usable(&own) {
            (own, None)
        } else {
            match borrow
                .map(|(all, share)| (Profile::build(all, scale * share, end, spec, params), share))
                .filter(|(p, _)| usable(p))
            {
                Some((p, share)) => (p, Some(share)),
                None => {
                    return Self::Linear(
                        current.max(0.0) / promo::counted_seconds(level_from, now).max(1.0),
                    );
                }
            }
        };
        let total = profile.total();

        let elapsed = now - start;
        let hourly = total / (w as f64 / HOUR as f64);
        let prior = params.intensity_prior_hours * hourly;
        let half_life = params.intensity_half_life.as_secs() as f64;
        let over_window = |u: &Usage| {
            let (actual, expected) =
                weighted_sums(u, &profile, scale, start, (0, elapsed), half_life);
            (actual + prior) / (expected + prior)
        };
        let intensity = match block {
            None => over_window(usage),
            Some((since, demand)) => {
                let moved = over_window(demand);
                let from = (since - start).clamp(0, elapsed);
                // Unweighted: the span is short, and the prior is in unweighted hours.
                let (actual, expected) = weighted_sums(
                    usage,
                    &profile,
                    scale,
                    start,
                    (from, elapsed),
                    f64::INFINITY,
                );
                let prior = params.block_prior_hours * hourly;
                (actual + prior * moved) / (expected + prior)
            }
        };
        Self::Profile {
            intensity,
            profile,
            borrowed,
        }
    }

    /// Expected usage between offsets `from` and `to` (seconds into the window).
    fn between(&self, from: i64, to: i64) -> f64 {
        match self {
            Self::Profile {
                profile, intensity, ..
            } => intensity * profile.between(from, to),
            Self::Linear(rate) => rate * (to - from) as f64,
        }
    }

    fn method(&self) -> Method {
        match self {
            Self::Profile {
                profile,
                intensity,
                borrowed: None,
            } => Method::Profile {
                windows: profile.windows,
                intensity: *intensity,
            },
            Self::Profile {
                profile,
                intensity,
                borrowed: Some(share),
            } => Method::Borrowed {
                windows: profile.windows,
                intensity: *intensity,
                share: *share,
            },
            Self::Linear(_) => Method::Linear,
        }
    }
}

/// The profile projection from `current` at `now` to `end`, or the linear pace without history.
/// With an exclusion, the span up to its `until` goes on at the pace of its `rest`.
#[allow(clippy::too_many_arguments)]
fn project(
    usage: &Usage,
    scale: f64,
    end: i64,
    now: i64,
    current: f64,
    spec: &LimitSpec,
    params: &Params,
    exclusion: Option<&Exclusion<'_>>,
    resets: WindowResets,
    borrow: Option<(&Usage, f64)>,
) -> Core {
    let w = spec.window_s();
    let start = end - w;
    let level_from = resets.latest_all.unwrap_or(start);
    let full = Pace::measured(
        usage,
        None,
        borrow,
        scale,
        end,
        now,
        (current, level_from),
        spec,
        params,
    );
    if exclusion.is_none() && matches!(full, Pace::Linear(_)) {
        return linear(current, level_from, end, now);
    }
    let rest = exclusion.map(|e| {
        let blocked =
            scale * (usage.between_s(level_from, now) - e.rest.between_s(level_from, now));
        let block = e
            .since
            .map(|since| (since.as_second(), e.demand.unwrap_or(e.rest)));
        let pace = Pace::measured(
            e.rest,
            block,
            None,
            scale,
            end,
            now,
            (current - blocked, level_from),
            spec,
            params,
        );
        (pace, e.until.as_second() - start)
    });

    let mut level = current;
    let mut path = vec![(now, current)];
    let mut t = now - start;
    while t < w {
        let mut next = ((t / HOUR + 1) * HOUR).min(w);
        let pace = match &rest {
            Some((pace, until)) if t < *until => {
                next = next.min(*until);
                pace
            }
            _ => &full,
        };
        let mut step = pace.between(t, next);
        if promo::overlaps(start + t, start + next) {
            step *= promo::counted_seconds(start + t, start + next) / (next - t) as f64;
        }
        level += step;
        path.push((start + next, level));
        t = next;
    }
    Core {
        expected: level,
        path,
        method: rest.as_ref().map_or(&full, |(pace, _)| pace).method(),
    }
}

/// `current` at `now` went on at its average rate since `from`.
fn linear(current: f64, from: i64, end: i64, now: i64) -> Core {
    if promo::overlaps(from, end) {
        let rate = current / promo::counted_seconds(from, now).max(1.0);
        let at = |t: i64| current + rate * promo::counted_seconds(now, t);
        let mut edges: Vec<i64> = promo::PROMOTIONS
            .iter()
            .flat_map(|p| [p.start, p.end])
            .filter(|&e| e > now && e < end)
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let mut path = vec![(now, current)];
        path.extend(edges.into_iter().map(|e| (e, at(e))));
        path.push((end, at(end)));
        return Core {
            expected: at(end),
            path,
            method: Method::Linear,
        };
    }
    let elapsed = (now - from).max(1) as f64;
    let rate = current / elapsed;
    let expected = current + rate * (end - now) as f64;
    Core {
        expected,
        path: vec![(now, current), (end, current + rate * (end - now) as f64)],
        method: Method::Linear,
    }
}

/// The spread as a share of the expected remainder: the RMS of past windows' relative errors in
/// the remainder, each projected at the same point into it with only what was known then.
/// Relative, so light past weeks don't give a narrow spread to a heavy one. Each error is relative
/// to the larger of the predicted and actual remainder, so it stays under 1: one week far above its
/// forecast (a heavier week, or one with a limit reset) can't widen the spread past the remainder
/// itself. Windows without history of their own give no residual. A borrowed profile takes all
/// models' residuals, since their profile is what it projects.
fn residual_spread(
    usage: &Usage,
    scale: f64,
    end: i64,
    now: i64,
    spec: &LimitSpec,
    params: &Params,
) -> (Option<f64>, usize) {
    let w = spec.window_s();
    let Some(coverage) = usage.coverage_s() else {
        return (None, 0);
    };
    let offset = now - (end - w);
    let mut squares = Vec::new();
    for k in 1.. {
        let past_end = end - k * w;
        let past_start = past_end - w;
        if past_start - w < coverage {
            break;
        }
        let at = past_start + offset;
        let current = scale * usage.between_s(past_start, at);
        let core = project(
            usage,
            scale,
            past_end,
            at,
            current,
            spec,
            params,
            None,
            WindowResets::default(),
            None,
        );
        if !matches!(core.method, Method::Profile { .. }) {
            continue;
        }
        let actual = scale * usage.between_s(at, past_end);
        let predicted = core.expected - current;
        let error = (actual - predicted) / (predicted.max(actual) + RELATIVE_FLOOR);
        squares.push(error.powi(2));
    }
    if squares.is_empty() {
        return (None, 0);
    }
    let mean = squares.iter().sum::<f64>() / squares.len() as f64;
    (Some(mean.sqrt()), squares.len())
}

fn to_minute(t: Timestamp) -> Timestamp {
    ts((t.as_millisecond() + 30_000).div_euclid(60_000) * 60)
}

fn ts(s: i64) -> Timestamp {
    Timestamp::from_second(s).expect("timestamps from readings stay in range")
}
