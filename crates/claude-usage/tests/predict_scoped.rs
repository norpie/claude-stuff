//! A scoped limit whose models have no past windows borrows all models' profile.

use claude_usage::api::{Limit, LimitKind, Snapshot};
use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::{
    Forecast, LimitForecast, Method, Params, Projection, Weights, forecast_limits,
};
use jiff::{SignedDuration, Timestamp};

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;
const OPUS: &str = "claude-opus-5-5";
const FABLE: &str = "claude-fable-5-2";
/// Percent per dollar at list price of `weekly_all` and of the Fable limit.
const ALL_SCALE: f64 = 0.1;
const FABLE_SCALE: f64 = 0.2;

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

/// `h` hours into the current window; negative for past windows.
fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64).round() as i64).unwrap()
}

/// Opus from 8 to 20 h each day at a dollar an hour.
fn daytime(h: f64) -> f64 {
    if (8.0..20.0).contains(&h.rem_euclid(24.0)) {
        1.0
    } else {
        0.0
    }
}

/// Ten-minute buckets over `[from, to)` hours, each model at `rate(h)` dollars an hour.
fn usage(from: i64, to: i64, rate: impl Fn(f64) -> Vec<(&'static str, f64)>) -> Vec<Bucket> {
    let w = Weights::default();
    let mut out = Vec::new();
    for step in from * 6..to * 6 {
        let h = step as f64 / 6.0;
        for (model, dollars) in rate(h) {
            if dollars <= 0.0 {
                continue;
            }
            out.push(Bucket {
                minute: at(h),
                model: model.into(),
                counts: Counts {
                    input: (dollars / 6.0 / (w.price(model) / 1e6)).round() as u64,
                    ..Counts::default()
                },
            });
        }
    }
    out
}

fn dollars(buckets: &[Bucket], to: f64, model: Option<&str>) -> f64 {
    let w = Weights::default();
    buckets
        .iter()
        .filter(|b| b.minute >= at(0.0) && b.minute < at(to))
        .filter(|b| model.is_none_or(|m| b.model == m))
        .map(|b| w.weigh(&b.model, &b.counts))
        .sum()
}

fn limit(kind: LimitKind, model: Option<&str>, percent: f64) -> Limit {
    Limit {
        kind,
        group: Some("weekly".into()),
        label: model.map_or("All models".into(), |m| format!("{m} only")),
        model: model.map(Into::into),
        percent: (percent + 1e-3).floor().clamp(0.0, 100.0),
        resets_at: Some(reset()),
        severity: None,
        active: false,
    }
}

/// Hourly readings of both limits up to `now`, from the buckets.
fn snapshots(buckets: &[Bucket], now: f64) -> Vec<Snapshot> {
    (1..=now as i64)
        .map(|h| {
            let h = h as f64;
            Snapshot {
                fetched_at: at(h) + SignedDuration::from_millis(250),
                limits: vec![
                    limit(
                        LimitKind::WeeklyAll,
                        None,
                        ALL_SCALE * dollars(buckets, h, None),
                    ),
                    limit(
                        LimitKind::WeeklyScoped,
                        Some("Fable"),
                        FABLE_SCALE * dollars(buckets, h, Some(FABLE)),
                    ),
                ],
                breakdown: None,
                scoped_shares: Vec::new(),
            }
        })
        .collect()
}

/// The forecasts of `weekly_all` and the Fable limit just after the reading at `now`, with the
/// token history complete from `coverage` hours.
fn run(buckets: &[Bucket], now: f64, coverage: f64) -> (Projection, Projection) {
    let snapshots = snapshots(buckets, now);
    let f = forecast_limits(
        at(now + 0.01),
        &snapshots,
        &[],
        buckets,
        Some(at(coverage)),
        &Weights::default(),
        &Params::default(),
    );
    let projected = |l: &LimitForecast| match &l.forecast {
        Some(Forecast::Projected(p)) => p.clone(),
        other => panic!("{:?} isn't projected: {other:?}", l.kind),
    };
    (projected(&f.limits[0]), projected(&f.limits[1]))
}

/// Three past weeks of Opus in the daytime, then the current window's Opus with Fable at
/// `fable(h)` dollars an hour.
fn history(now: f64, fable: impl Fn(f64) -> f64) -> Vec<Bucket> {
    usage(-3 * WEEK_H, now.ceil() as i64, |h| {
        let f = if h >= 0.0 { fable(h) } else { 0.0 };
        vec![(OPUS, daytime(h)), (FABLE, f)]
    })
}

fn burst(h: f64) -> f64 {
    if (24.0..30.0).contains(&h) { 10.0 } else { 0.0 }
}

fn linear(p: &Projection, now: f64) -> f64 {
    p.current * WEEK_H as f64 / (now + 0.01)
}

#[test]
fn a_scoped_limit_without_its_own_history_borrows_all_models_profile() {
    let now = 30.0;
    let buckets = history(now, burst);
    let (all, fable) = run(&buckets, now, -3.0 * WEEK_H as f64);
    assert!(
        matches!(all.method, Method::Profile { windows: 3, .. }),
        "{all:?}"
    );
    let Method::Borrowed { windows, share, .. } = fable.method else {
        panic!("not borrowed: {fable:?}");
    };
    assert_eq!(windows, 3);
    let expected_share = dollars(&buckets, now, Some(FABLE)) / dollars(&buckets, now, None);
    assert!(
        (share - expected_share).abs() < 0.01,
        "{share} vs {expected_share}"
    );
    assert!(fable.residuals > 0, "{fable:?}");
}

#[test]
fn idle_hours_after_a_burst_pull_the_borrowed_projection_below_linear() {
    let (at_burst_end, idle) = (30.0, 35.0);
    let buckets = history(idle, burst);
    let (_, ending) = run(&buckets, at_burst_end, -3.0 * WEEK_H as f64);
    let (_, later) = run(&buckets, idle, -3.0 * WEEK_H as f64);
    let intensity = |p: &Projection| match p.method {
        Method::Borrowed { intensity, .. } => intensity,
        _ => panic!("not borrowed: {p:?}"),
    };
    assert!(
        intensity(&later) < intensity(&ending),
        "{ending:?} {later:?}"
    );
    assert!(
        later.expected_at_reset < linear(&later, idle),
        "{} vs linear {}",
        later.expected_at_reset,
        linear(&later, idle)
    );
    assert!(later.expected_at_reset < ending.expected_at_reset);
}

#[test]
fn a_scoped_limit_with_its_own_history_keeps_its_profile() {
    let now = 30.0;
    let buckets = usage(-3 * WEEK_H, now as i64, |h| {
        vec![(OPUS, daytime(h)), (FABLE, daytime(h) / 2.0)]
    });
    let (_, fable) = run(&buckets, now, -3.0 * WEEK_H as f64);
    assert!(
        matches!(fable.method, Method::Profile { windows: 3, .. }),
        "{fable:?}"
    );
}

#[test]
fn without_any_history_the_scoped_limit_stays_linear() {
    let now = 30.0;
    let buckets = history(now, burst);
    let (all, fable) = run(&buckets, now, 0.0);
    assert_eq!(all.method, Method::Linear);
    assert_eq!(fable.method, Method::Linear);
    assert!(
        (fable.expected_at_reset - linear(&fable, now)).abs() < 0.5,
        "{fable:?}"
    );
}
