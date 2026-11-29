//! Replays past windows: at points through each one, the predictor and the linear pace forecast
//! the end-of-window percent from what was known then, scored against the actual end.

use jiff::{SignedDuration, Timestamp};

use super::{Forecast, LimitSpec, Params, Reading, Usage, forecast, ts};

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

/// Readings as the API would have shown them if JSONL usage were the whole story: every `every`
/// through each window ending at `ends`, `floor(scale * usage since the window start)`, capped at
/// 100.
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
            let percent = (scale * usage.between_s(start, t)).floor().min(100.0);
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
