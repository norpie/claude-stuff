//! The database replay: forecasts rebuilt at past times from stored snapshots and buckets.

use claude_usage::api::{Limit, LimitKind, Snapshot};
use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::backtest::{
    Point, coverage, final_reading, reading_at, replay_limits, score_by_days_left,
};
use claude_usage::predict::{Params, Reading, Weights};
use jiff::{SignedDuration, Timestamp};

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;
const OPUS: &str = "claude-opus-5-5";
/// Percent of `weekly_all` per dollar at list price.
const SCALE: f64 = 0.1;
const HISTORY: SignedDuration = SignedDuration::from_hours(8 * WEEK_H);

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64).round() as i64).unwrap()
}

/// Ten-minute Opus buckets over `[from, to)` hours at `rate(h)` dollars an hour.
fn usage(from: i64, to: i64, rate: impl Fn(f64) -> f64) -> Vec<Bucket> {
    let per_token = Weights::default().price(OPUS) / 1e6;
    (from * 6..to * 6)
        .map(|step| {
            let h = step as f64 / 6.0;
            Bucket {
                minute: at(h),
                model: OPUS.into(),
                counts: Counts {
                    input: (rate(h) / 6.0 / per_token).round() as u64,
                    ..Counts::default()
                },
            }
        })
        .collect()
}

fn snapshot(h: f64, percent: f64) -> Snapshot {
    Snapshot {
        fetched_at: at(h) + SignedDuration::from_millis(248),
        limits: vec![Limit {
            kind: LimitKind::WeeklyAll,
            group: Some("weekly".into()),
            label: "All models".into(),
            model: None,
            percent,
            resets_at: Some(reset()),
            severity: None,
            active: false,
        }],
        breakdown: None,
        scoped_shares: Vec::new(),
    }
}

/// Hourly whole-percent readings of the current window from `buckets`, up to `to` hours.
fn readings(buckets: &[Bucket], to: i64) -> Vec<Snapshot> {
    let w = Weights::default();
    (1..=to)
        .map(|h| {
            let used: f64 = buckets
                .iter()
                .filter(|b| b.minute >= at(0.0) && b.minute < at(h as f64))
                .map(|b| w.weigh(&b.model, &b.counts))
                .sum();
            snapshot(h as f64, (SCALE * used).floor().min(100.0))
        })
        .collect()
}

/// Three past weeks at 2 dollars an hour, then the current window at `rate`.
fn world(rate: impl Fn(f64) -> f64) -> Vec<Bucket> {
    let mut b = usage(-3 * WEEK_H, 0, |_| 2.0);
    b.extend(usage(0, WEEK_H, rate));
    b
}

fn horizons() -> Vec<SignedDuration> {
    vec![
        SignedDuration::from_hours(6),
        SignedDuration::from_hours(24),
    ]
}

#[test]
fn a_point_uses_nothing_after_its_time() {
    // Steady for two days, then a burst that the forecast at hour 48 mustn't see.
    let buckets = world(|h| if h < 48.0 { 2.0 } else { 20.0 });
    let snapshots = readings(&buckets, 100);
    let t = at(48.0);
    let full = replay_limits(
        &snapshots,
        &buckets,
        &[t],
        HISTORY,
        &horizons(),
        &Params::default(),
    );
    let cut_snapshots: Vec<_> = snapshots
        .iter()
        .filter(|s| s.fetched_at <= t)
        .cloned()
        .collect();
    let cut_buckets: Vec<_> = buckets.iter().filter(|b| b.minute < t).cloned().collect();
    let cut = replay_limits(
        &cut_snapshots,
        &cut_buckets,
        &[t],
        HISTORY,
        &horizons(),
        &Params::default(),
    );
    assert_eq!(full.len(), 1);
    assert_eq!(full, cut);

    let later = replay_limits(
        &snapshots,
        &buckets,
        &[at(60.0)],
        HISTORY,
        &horizons(),
        &Params::default(),
    );
    assert!(
        later[0].predicted > full[0].predicted + 5.0,
        "{later:?} vs {full:?}"
    );
}

#[test]
fn a_steady_window_matches_the_linear_pace() {
    let buckets = world(|_| 2.0);
    let snapshots = readings(&buckets, 80);
    let points = replay_limits(
        &snapshots,
        &buckets,
        &[at(72.0)],
        HISTORY,
        &horizons(),
        &Params::default(),
    );
    let p = &points[0];
    assert_eq!(p.window_end, reset());
    assert_eq!(p.level_from, at(0.0));
    assert!(!p.blocked);
    // 0.2% an hour: 14% at hour 72, 33.6% at the reset, less the whole-percent readings' bias in the
    // fitted scale.
    assert_eq!(p.percent, 14.0);
    assert!((p.linear - 14.0 * 168.0 / 72.0).abs() < 1e-6, "{p:?}");
    assert!((p.predicted - 33.6).abs() < 2.0, "{p:?}");
    assert_eq!(p.ahead.len(), 2);
    let day = &p.ahead[1];
    assert_eq!(day.horizon, SignedDuration::from_hours(24));
    assert!((day.linear - 14.0 * 96.0 / 72.0).abs() < 1e-6, "{day:?}");
    assert!((day.predicted - 14.4 - 4.8).abs() < 1.0, "{day:?}");
}

#[test]
fn horizons_past_the_reset_are_left_out_and_the_last_one_is_the_reset() {
    let buckets = world(|_| 2.0);
    let snapshots = readings(&buckets, 165);
    let to_reset = SignedDuration::from_hours(WEEK_H - 160);
    let points = replay_limits(
        &snapshots,
        &buckets,
        &[at(160.0)],
        HISTORY,
        &[to_reset, SignedDuration::from_hours(24)],
        &Params::default(),
    );
    let p = &points[0];
    assert_eq!(p.ahead.len(), 1);
    assert!((p.ahead[0].predicted - p.predicted).abs() < 1e-9, "{p:?}");
    assert!((p.ahead[0].linear - p.linear).abs() < 1e-9, "{p:?}");
}

#[test]
fn the_linear_pace_starts_at_a_full_reset() {
    let buckets = world(|_| 2.0);
    let mut snapshots = readings(&buckets, 72);
    // An early reset at hour 48 gives everything back; readings count again from there.
    for s in snapshots.iter_mut().skip(48) {
        let h = (s.fetched_at.as_second() - at(0.0).as_second()) / HOUR;
        s.limits[0].percent = (0.2 * (h - 48) as f64).floor();
    }
    let points = replay_limits(
        &snapshots,
        &buckets,
        &[at(72.0)],
        HISTORY,
        &[],
        &Params::default(),
    );
    let p = &points[0];
    assert!(
        (p.level_from.as_second() - at(48.5).as_second()).abs() <= HOUR,
        "{p:?}"
    );
    let elapsed = (at(72.0).as_second() - p.level_from.as_second()) as f64;
    let left = (reset().as_second() - at(72.0).as_second()) as f64;
    assert!(
        (p.linear - p.percent * (1.0 + left / elapsed)).abs() < 1e-6,
        "{p:?}"
    );
}

fn reading(h: f64, percent: f64) -> Reading {
    Reading {
        at: at(h),
        percent,
        resets_at: reset(),
        unattributed: None,
    }
}

#[test]
fn outcomes_are_the_readings_then() {
    let r = vec![reading(10.0, 5.0), reading(20.0, 9.0), reading(167.5, 40.0)];
    assert_eq!(reading_at(&r, at(15.0), reset()), Some(5.0));
    assert_eq!(reading_at(&r, at(5.0), reset()), None);
    assert_eq!(reading_at(&r, at(15.0), at(100.0)), None);
    let hour = SignedDuration::from_hours(1);
    assert_eq!(final_reading(&r, reset(), hour), Some(40.0));
    assert_eq!(final_reading(&r[..2], reset(), hour), None);
}

#[test]
fn coverage_counts_outcomes_inside_the_spread() {
    let c = coverage([
        (50.0, 10.0, 55.0),
        (50.0, 10.0, 65.0),
        (50.0, 10.0, 75.0),
        (98.0, 3.0, 100.0),
        (90.0, 3.0, 100.0),
    ]);
    assert_eq!((c.points, c.within_one, c.within_two), (5, 2, 3));
}

#[test]
fn scores_group_by_days_before_the_reset() {
    let point = |h: f64, predicted: f64| Point {
        window_end: reset(),
        at: at(h),
        hours_in: h,
        percent: 0.0,
        predicted,
        linear: 50.0,
        actual: 50.0,
    };
    let s = score_by_days_left(&[point(100.0, 52.0), point(110.0, 56.0), point(160.0, 49.0)]);
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].0, 2);
    assert_eq!(s[0].1.points, 2);
    assert!((s[0].1.predictor - 4.0).abs() < 1e-9);
    assert_eq!(s[1].0, 0);
    assert!((s[1].1.predictor - 1.0).abs() < 1e-9);
}
