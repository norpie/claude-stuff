//! Per-limit forecasts from API readings and JSONL token buckets.
//!
//! Everything here is pure: the current time is passed in, and inputs are plain slices. The steps
//! follow `plans/MILESTONE1.md` ("Prediction design"):
//!
//! 1. [`Usage`] weighs tokens per model and kind with fixed [`Weights`], times a per-model factor
//!    that [`fit_factors`] fits from the scoped shares, and [`calibrate`] fits one scale (percent
//!    per weighted unit) per limit against the readings.
//! 2. [`Profile`] is the expected usage per hour of the window from past windows, recent ones
//!    weighted more.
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

pub use factors::{ModelFactor, ShareReading, fit_factors, share_reading};
pub use limits::{Forecasts, LimitForecast, forecast_limits};

pub const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Increments with no tokens in this span before them count as unattributed usage.
const QUIET_BEFORE_INCREMENT: i64 = 30 * 60;
/// Percent added to a past window's predicted remainder before dividing by it, so a nearly idle
/// window doesn't give an unbounded relative error.
const RELATIVE_FLOOR: f64 = 1.0;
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
/// kind multiplier. A weighted unit is then a dollar at list price.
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

impl Default for Weights {
    /// API list prices (2026-11): token kinds at the standard ratios, models by input price.
    fn default() -> Self {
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
                cache_read: 0.1,
            },
            models: models.iter().map(|(m, p)| (m.to_string(), *p)).collect(),
            default_price: 5.0,
            factors: Vec::new(),
        }
    }
}

impl Weights {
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
                .map(|b| (b.minute, weights.weigh(&b.model, &b.counts))),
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
    /// Half-life of hours' weight in the intensity.
    pub intensity_half_life: SignedDuration,
    /// Prior pulling the intensity toward 1, as this many hours of average profile usage.
    pub intensity_prior_hours: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            profile_half_life: 2.0,
            smoothing_hours: 3,
            shape_weekly: 0.2,
            shape_daily: 0.4,
            intensity_half_life: SignedDuration::from_hours(48),
            intensity_prior_hours: 24.0,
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

/// Fits the scale per limit by least squares through the origin: each reading's attributed
/// percent against the weighted usage from its window's start to the reading.
///
/// The attributed percent leaves out unattributed usage: the breakdown's non-Claude-Code rows when
/// the reading has them, otherwise increments that came with no JSONL tokens in the half hour
/// before them (claude.ai, other machines). Readings at 100% are capped, so they are used only
/// when nothing else is.
pub fn calibrate(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    now: Timestamp,
) -> Option<Calibration> {
    let attributed = attributed_readings(readings, usage, spec, now);
    let fit: Vec<&(f64, f64, bool)> = attributed
        .iter()
        .filter(|(p, u, capped)| !*capped && *p > 0.0 && *u > 0.0)
        .collect();
    if !fit.is_empty() {
        let pu: f64 = fit.iter().map(|(p, u, _)| p * u).sum();
        let uu: f64 = fit.iter().map(|(_, u, _)| u * u).sum();
        let scale = pu / uu;
        let sq: f64 = fit.iter().map(|(p, u, _)| (p - scale * u).powi(2)).sum();
        return Some(Calibration {
            scale,
            readings_used: fit.len(),
            lower_bound_only: false,
            rms_error: (sq / fit.len() as f64).sqrt(),
        });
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

/// `(attributed percent, usage since the window start, capped at 100)` per reading up to `now`.
fn attributed_readings(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    now: Timestamp,
) -> Vec<(f64, f64, bool)> {
    let w = spec.window_s();
    let now = now.as_second();
    let mut out = Vec::new();
    let mut prev: Option<&Reading> = None;
    let mut estimated_unattributed = 0.0;
    for r in readings.iter().filter(|r| r.at.as_second() <= now) {
        let (at, end) = (r.at.as_second(), r.resets_at.as_second());
        let start = end - w;
        if at < start || at >= end {
            continue;
        }
        let same_window = prev.is_some_and(|p| p.resets_at == r.resets_at);
        if !same_window {
            estimated_unattributed = 0.0;
        }
        let unattributed = match r.unattributed {
            Some(u) => u,
            None => {
                if let Some(p) = prev.filter(|_| same_window) {
                    let step = r.percent - p.percent;
                    let quiet_from = p.at.as_second() - QUIET_BEFORE_INCREMENT;
                    if step > 0.0 && usage.between_s(quiet_from, at) == 0.0 {
                        estimated_unattributed += step;
                    }
                }
                estimated_unattributed
            }
        };
        let u = usage.between_s(start, at);
        out.push(((r.percent - unattributed).max(0.0), u, r.percent >= 100.0));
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
                *sum += weight * scale * usage.between_s(from, (from + HOUR).min(end));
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
    /// No usable history: the linear pace, `percent * window / elapsed`.
    Linear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub resets_at: Timestamp,
    /// The last reading plus the calibrated usage since it.
    pub current: f64,
    pub expected_at_reset: f64,
    /// About one standard deviation of the percent at reset, from past windows' relative
    /// residuals at the same point in the window.
    pub spread: f64,
    /// Residuals the spread comes from; with none it is half the expected remainder.
    pub residuals: usize,
    pub crosses_at: Option<Timestamp>,
    /// Percent per remaining day that lands exactly at 100% at the reset.
    pub daily_budget: f64,
    pub method: Method,
    /// `None` when no reading could be matched to usage, and the forecast is linear on readings.
    pub calibration: Option<Calibration>,
    /// Percent of the current window that came from outside the JSONL.
    pub unattributed: f64,
    /// Until when the projection leaves out a blocked model's usage (decision 9).
    pub excluded_until: Option<Timestamp>,
}

/// Models that can't be used until `until` (a scoped limit at 100%), given as the usage of the
/// models that still can, weighed like the limit's own usage.
#[derive(Clone, Copy, Debug)]
pub struct Exclusion<'a> {
    pub rest: &'a Usage,
    pub until: Timestamp,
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

    let calibration = calibrate(&known, usage, spec, now);
    let scale = calibration.as_ref().map(|c| c.scale);
    let (current, unattributed) = match (in_window, scale) {
        (true, Some(s)) => {
            let attributed = attributed_readings(&known, usage, spec, now);
            let (p, _, _) = attributed
                .last()
                .copied()
                .unwrap_or((last.percent, 0.0, false));
            (
                last.percent + s * usage.between_s(last.at.as_second(), now_s),
                last.percent - p,
            )
        }
        (true, None) => (last.percent, last.unattributed.unwrap_or(0.0)),
        (false, Some(s)) => (s * usage.between_s(start, now_s), 0.0),
        (false, None) => (0.0, 0.0),
    };

    let exclusion = exclusion
        .filter(|e| e.until.as_second() > now_s && scale.is_some())
        .map(|e| (e.rest, e.until.as_second().min(end)));
    let core = match scale {
        Some(s) => project(usage, s, end, now_s, current, spec, params, exclusion),
        None => linear(current, start, end, now_s),
    };

    let (relative, residuals) = match (scale, &core.method) {
        (Some(s), Method::Profile { .. }) => residual_spread(usage, s, end, now_s, spec, params),
        _ => (None, 0),
    };
    let remaining = (core.expected - current).max(0.0);
    let spread = relative.unwrap_or(DEFAULT_RELATIVE_SPREAD) * remaining;
    let days_left = (end - now_s) as f64 / DAY as f64;

    Some(Forecast::Projected(Projection {
        resets_at: ts(end),
        current,
        expected_at_reset: core.expected,
        spread,
        residuals,
        crosses_at: core.crosses_at.map(ts),
        daily_budget: if days_left > 0.0 {
            (100.0 - current).max(0.0) / days_left
        } else {
            0.0
        },
        method: core.method,
        calibration,
        unattributed,
        excluded_until: exclusion.map(|(_, until)| ts(until)),
    }))
}

struct Core {
    expected: f64,
    crosses_at: Option<i64>,
    method: Method,
}

/// How usage goes on from `now`: the profile times the intensity, or a flat rate without history.
enum Pace {
    Profile {
        profile: Profile,
        intensity: f64,
    },
    /// Percent per second.
    Linear(f64),
}

impl Pace {
    /// From the usage of the current window so far against the profile of past windows. `current`
    /// is the percent this usage stands for, used for the flat rate.
    fn of(
        usage: &Usage,
        scale: f64,
        end: i64,
        now: i64,
        current: f64,
        spec: &LimitSpec,
        params: &Params,
    ) -> Self {
        let w = spec.window_s();
        let start = end - w;
        let profile = Profile::build(usage, scale, end, spec, params);
        let total = profile.total();
        if profile.windows == 0 || total <= 0.0 {
            return Self::Linear(current.max(0.0) / (now - start).max(1) as f64);
        }

        let elapsed = now - start;
        let half_life = params.intensity_half_life.as_secs() as f64;
        let (mut actual, mut expected) = (0.0, 0.0);
        let mut from = 0;
        while from < elapsed {
            let to = (from + HOUR).min(elapsed);
            let age = (elapsed - (from + to) / 2) as f64;
            let weight = 0.5f64.powf(age / half_life);
            actual += weight * scale * usage.between_s(start + from, start + to);
            expected += weight * profile.between(from, to);
            from = to;
        }
        let prior = params.intensity_prior_hours * total / (w as f64 / HOUR as f64);
        Self::Profile {
            intensity: (actual + prior) / (expected + prior),
            profile,
        }
    }

    /// Expected usage between offsets `from` and `to` (seconds into the window).
    fn between(&self, from: i64, to: i64) -> f64 {
        match self {
            Self::Profile { profile, intensity } => intensity * profile.between(from, to),
            Self::Linear(rate) => rate * (to - from) as f64,
        }
    }

    fn method(&self) -> Method {
        match self {
            Self::Profile { profile, intensity } => Method::Profile {
                windows: profile.windows,
                intensity: *intensity,
            },
            Self::Linear(_) => Method::Linear,
        }
    }
}

/// The profile projection from `current` at `now` to `end`, or the linear pace without history.
/// With an exclusion `(rest, until)`, the span up to `until` goes on at the pace of `rest`.
#[allow(clippy::too_many_arguments)]
fn project(
    usage: &Usage,
    scale: f64,
    end: i64,
    now: i64,
    current: f64,
    spec: &LimitSpec,
    params: &Params,
    exclusion: Option<(&Usage, i64)>,
) -> Core {
    let w = spec.window_s();
    let start = end - w;
    let full = Pace::of(usage, scale, end, now, current, spec, params);
    if exclusion.is_none() && matches!(full, Pace::Linear(_)) {
        return linear(current, start, end, now);
    }
    let rest = exclusion.map(|(rest, until)| {
        let blocked = scale * (usage.between_s(start, now) - rest.between_s(start, now));
        let pace = Pace::of(rest, scale, end, now, current - blocked, spec, params);
        (pace, until - start)
    });

    let mut level = current;
    let mut crosses_at = (current >= 100.0).then_some(now);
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
        let step = pace.between(t, next);
        if crosses_at.is_none() && step > 0.0 && level + step >= 100.0 {
            let frac = (100.0 - level) / step;
            crosses_at = Some(start + t + (frac * (next - t) as f64) as i64);
        }
        level += step;
        t = next;
    }
    Core {
        expected: level,
        crosses_at,
        method: rest.as_ref().map_or(&full, |(pace, _)| pace).method(),
    }
}

fn linear(current: f64, start: i64, end: i64, now: i64) -> Core {
    let elapsed = (now - start).max(1) as f64;
    let rate = current / elapsed;
    let expected = rate * (end - start) as f64;
    let crosses_at = if current >= 100.0 {
        Some(now)
    } else if expected >= 100.0 && rate > 0.0 {
        Some(now + ((100.0 - current) / rate) as i64)
    } else {
        None
    };
    Core {
        expected,
        crosses_at,
        method: Method::Linear,
    }
}

/// The spread as a share of the expected remainder: the RMS of past windows' relative errors in
/// the remainder, each projected at the same point into it with only what was known then.
/// Relative, so light past weeks don't give a narrow spread to a heavy one. Windows without
/// history of their own give no residual.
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
        let core = project(usage, scale, past_end, at, current, spec, params, None);
        if !matches!(core.method, Method::Profile { .. }) {
            continue;
        }
        let actual = scale * usage.between_s(at, past_end);
        let predicted = core.expected - current;
        squares.push(((actual - predicted) / (predicted + RELATIVE_FLOOR)).powi(2));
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
