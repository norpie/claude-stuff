//! Replays past windows: at points through each one, the predictor and the linear pace forecast
//! the end-of-window percent from what was known then, scored against the actual end.
//!
//! [`replay`] does it on readings made up from the JSONL; [`replay_limits`] on the daemon's stored
//! snapshots and buckets, through [`forecast_limits`] as the daemon calls it.

use jiff::{SignedDuration, Timestamp};

use super::{
    Forecast, LimitSpec, Method, Params, Reading, Usage, WEEK, Weights, forecast, forecast_limits,
    readings, share_reading, ts,
};
use crate::api::{LimitKind, Snapshot};
use crate::jsonl::Bucket;

/// One forecast in a replayed window.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub window_end: Timestamp,
    pub at: Timestamp,
    pub hours_in: f64,
    /// The last reading at or before `at`.
    pub percent: f64,
    pub predicted: f64,
    pub linear: f64,
    pub actual: f64,
}

/// Replays every window that has a reading within `end_slack` of its end, forecasting every
/// `step` from the window start. Both forecasts are capped at 100, where the real percent stops.
/// Points before the window's first reading are skipped, since the linear pace needs one.
pub fn replay(
    readings: &[Reading],
    usage: &Usage,
    spec: &LimitSpec,
    params: &Params,
    step: SignedDuration,
    end_slack: SignedDuration,
) -> Vec<Point> {
    let mut readings = readings.to_vec();
    readings.sort_by_key(|r| r.at);
    let w = spec.window_s();
    let mut ends: Vec<i64> = readings.iter().map(|r| r.resets_at.as_second()).collect();
    ends.sort_unstable();
    ends.dedup();

    let mut points = Vec::new();
    for end in ends {
        let start = end - w;
        let in_window: Vec<&Reading> = readings
            .iter()
            .filter(|r| r.resets_at.as_second() == end && r.at.as_second() < end)
            .collect();
        let Some(last) = in_window.last() else {
            continue;
        };
        if end - last.at.as_second() > end_slack.as_secs() {
            continue;
        }
        let actual = last.percent.min(100.0);
        let mut t = start + step.as_secs();
        while t < end {
            let at = ts(t);
            let Some(current) = in_window.iter().rev().find(|r| r.at <= at) else {
                t += step.as_secs();
                continue;
            };
            let elapsed = (t - start) as f64;
            let linear = (current.percent * w as f64 / elapsed).min(100.0);
            let predicted = match forecast(at, spec, &readings, usage, params) {
                Some(Forecast::Projected(p)) => p.expected_at_reset.min(100.0),
                Some(Forecast::Blocked { .. }) => 100.0,
                None => linear,
            };
            points.push(Point {
                window_end: ts(end),
                at,
                hours_in: elapsed / 3600.0,
                percent: current.percent,
                predicted,
                linear,
                actual,
            });
            t += step.as_secs();
        }
    }
    points
}

/// The whole percent the API shows at `level` percent used: rounded up, but 0 below half a percent.
pub fn shown_percent(level: f64) -> f64 {
    if level < 0.5 {
        0.0
    } else {
        level.ceil().min(100.0)
    }
}

/// Readings as the API would have shown them if JSONL usage were the whole story: every `every`
/// through each window ending at `ends`, the [`shown_percent`] of `scale * usage since the window start`.
pub fn synthetic_readings(
    usage: &Usage,
    scale: f64,
    ends: &[Timestamp],
    spec: &LimitSpec,
    every: SignedDuration,
) -> Vec<Reading> {
    let w = spec.window_s();
    let mut out = Vec::new();
    for end in ends {
        let end_s = end.as_second();
        let start = end_s - w;
        let mut t = start + every.as_secs();
        while t < end_s {
            let percent = shown_percent(scale * usage.between_s(start, t));
            out.push(Reading {
                at: ts(t),
                percent,
                resets_at: *end,
                unattributed: Some(0.0),
            });
            t += every.as_secs();
        }
    }
    out
}

/// Mean absolute error of the predictor and the linear pace.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub points: usize,
    pub predictor: f64,
    pub linear: f64,
}

pub fn score<'a>(points: impl IntoIterator<Item = &'a Point>) -> Score {
    let (mut n, mut p, mut l) = (0, 0.0, 0.0);
    for pt in points {
        n += 1;
        p += (pt.predicted - pt.actual).abs();
        l += (pt.linear - pt.actual).abs();
    }
    let d = n.max(1) as f64;
    Score {
        points: n,
        predictor: p / d,
        linear: l / d,
    }
}

/// Scores per span of `hours` into the window: `(span start in hours, score)`.
pub fn score_by_hours(points: &[Point], hours: f64) -> Vec<(f64, Score)> {
    let mut spans: Vec<f64> = points
        .iter()
        .map(|p| ((p.hours_in - 1e-9) / hours).floor() * hours)
        .collect();
    spans.sort_by(f64::total_cmp);
    spans.dedup();
    spans
        .into_iter()
        .map(|s| {
            let score = score(
                points
                    .iter()
                    .filter(|p| p.hours_in > s && p.hours_in <= s + hours),
            );
            (s, score)
        })
        .collect()
}

/// One weekly limit's forecast at one time of a [`replay_limits`] run. Holds only what was known
/// at `at`; the outcomes are looked up after with [`reading_at`] and [`final_reading`].
#[derive(Clone, Debug, PartialEq)]
pub struct LimitPoint {
    pub kind: LimitKind,
    pub model: Option<String>,
    pub at: Timestamp,
    pub window_end: Timestamp,
    /// The window start, or the latest reset in the window that gave back everything: what the
    /// linear pace averages over.
    pub level_from: Timestamp,
    /// The last reading at or before `at`.
    pub percent: f64,
    /// The limit was at 100%; both forecasts are then 100 and the point says nothing.
    pub blocked: bool,
    /// The predictor's percent at reset, not capped.
    pub predicted: f64,
    pub spread: f64,
    /// The intensity the profile was scaled by, when it projected from a profile.
    pub intensity: Option<f64>,
    pub linear: f64,
    /// Per horizon given: the predictor's and the linear pace's percent at `at + horizon`, not
    /// capped. Horizons past the reset are left out.
    pub ahead: Vec<Ahead>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ahead {
    pub horizon: SignedDuration,
    pub predicted: f64,
    /// About one standard deviation of `predicted`.
    pub spread: f64,
    pub linear: f64,
}

/// The weekly limits' forecasts at each of `times`, from what the daemon would have loaded then:
/// the snapshots fetched in the `history` up to `t` (inclusive, as `Store::snapshots`), the buckets
/// of minutes from `t - history` up to before `t`, with coverage from the first of them. Nothing
/// after `t` is used, so the result at `t` is the same with or without later data.
pub fn replay_limits(
    snapshots: &[Snapshot],
    buckets: &[Bucket],
    times: &[Timestamp],
    history: SignedDuration,
    horizons: &[SignedDuration],
    params: &Params,
) -> Vec<LimitPoint> {
    let mut snapshots = snapshots.to_vec();
    snapshots.sort_by_key(|s| s.fetched_at);
    let mut buckets = buckets.to_vec();
    buckets.sort_by_key(|b| b.minute);

    let mut out = Vec::new();
    for &now in times {
        let from = now - history;
        let seen = {
            let a = snapshots.partition_point(|s| s.fetched_at < from);
            let b = snapshots.partition_point(|s| s.fetched_at <= now);
            &snapshots[a..b]
        };
        let known = {
            let a = buckets.partition_point(|b| b.minute < from);
            let b = buckets.partition_point(|b| b.minute < now);
            &buckets[a..b]
        };
        let coverage = known.first().map(|b| b.minute);
        let shares: Vec<_> = seen
            .iter()
            .filter(|s| !s.scoped_shares.is_empty())
            .filter_map(share_reading)
            .collect();
        let f = forecast_limits(
            now,
            seen,
            &shares,
            known,
            coverage,
            &Weights::limits(),
            params,
        );
        for l in f.limits {
            if !matches!(l.kind, LimitKind::WeeklyAll | LimitKind::WeeklyScoped) {
                continue;
            }
            let Some(last) = readings(seen, &l.kind, l.model.as_deref()).pop() else {
                continue;
            };
            let window_end = last.resets_at;
            if window_end <= now {
                continue;
            }
            let level_from = l
                .resets
                .iter()
                .filter(|r| r.all && r.to == 0.0 && r.resets_at == window_end)
                .map(|r| r.event.at)
                .max()
                .unwrap_or(window_end - WEEK);
            let rate = last.percent / (now.as_second() - level_from.as_second()).max(1) as f64;
            let linear_at =
                |t: Timestamp| last.percent + rate * (t.as_second() - now.as_second()) as f64;
            let (blocked, predicted, spread, intensity, ahead) = match &l.forecast {
                Some(Forecast::Projected(p)) => {
                    let ahead = horizons
                        .iter()
                        .filter(|&&h| now + h <= window_end)
                        .filter_map(|&h| {
                            Some(Ahead {
                                horizon: h,
                                predicted: p.level_at(now + h)?,
                                spread: super::deviation(
                                    params.spread,
                                    h.as_secs(),
                                    WEEK.as_secs(),
                                ),
                                linear: linear_at(now + h),
                            })
                        })
                        .collect();
                    let intensity = match p.method {
                        Method::Profile { intensity, .. } | Method::Borrowed { intensity, .. } => {
                            Some(intensity)
                        }
                        Method::Linear => None,
                    };
                    (false, p.expected_at_reset, p.spread, intensity, ahead)
                }
                Some(Forecast::Blocked { .. }) => (true, 100.0, 0.0, None, Vec::new()),
                None => continue,
            };
            out.push(LimitPoint {
                kind: l.kind,
                model: l.model,
                at: now,
                window_end,
                level_from,
                percent: last.percent,
                blocked,
                predicted,
                spread,
                intensity,
                linear: linear_at(window_end),
                ahead,
            });
        }
    }
    out
}

/// The last reading at or before `at` in the window ending `window_end`.
pub fn reading_at(readings: &[Reading], at: Timestamp, window_end: Timestamp) -> Option<f64> {
    readings
        .iter()
        .filter(|r| r.resets_at == window_end && r.at <= at)
        .max_by_key(|r| r.at)
        .map(|r| r.percent)
}

/// The window's last reading, when it is within `slack` of the window's end.
pub fn final_reading(
    readings: &[Reading],
    window_end: Timestamp,
    slack: SignedDuration,
) -> Option<f64> {
    readings
        .iter()
        .filter(|r| r.resets_at == window_end && r.at < window_end)
        .max_by_key(|r| r.at)
        .filter(|r| window_end - slack <= r.at)
        .map(|r| r.percent)
}

/// Scores per whole day before the window's end: `(days left, rounded down; score)`.
pub fn score_by_days_left(points: &[Point]) -> Vec<(i64, Score)> {
    let day = |p: &Point| (p.window_end.as_second() - p.at.as_second()) / 86_400;
    let mut days: Vec<i64> = points.iter().map(day).collect();
    days.sort_unstable();
    days.dedup();
    days.into_iter()
        .rev()
        .map(|d| (d, score(points.iter().filter(|p| day(p) == d))))
        .collect()
}

/// How often the outcome fell within one and two spreads of the forecast.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub points: usize,
    pub within_one: usize,
    pub within_two: usize,
}

/// `(predicted, spread, actual)` per point. Readings stop at 100, so an actual of 100 counts as
/// within when the forecast's band reaches 100.
pub fn coverage(points: impl IntoIterator<Item = (f64, f64, f64)>) -> Coverage {
    let mut c = Coverage {
        points: 0,
        within_one: 0,
        within_two: 0,
    };
    for (predicted, spread, actual) in points {
        let within = |k: f64| {
            let (lo, hi) = (predicted - k * spread, predicted + k * spread);
            if actual >= 100.0 {
                hi >= 100.0
            } else {
                lo <= actual && actual <= hi
            }
        };
        c.points += 1;
        c.within_one += usize::from(within(1.0));
        c.within_two += usize::from(within(2.0));
    }
    c
}
