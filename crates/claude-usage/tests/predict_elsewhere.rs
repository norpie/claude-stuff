//! Usage the local JSONL doesn't see: readings that rise with no local tokens behind them.

use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::{
    Forecast, LimitSpec, Params, Projection, Reading, Scope, Usage, Weights, calibrate,
    elsewhere_series, forecast,
};
use jiff::Timestamp;

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;
/// Percent per dollar of Opus at list price.
const SCALE: f64 = 0.2;

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64) as i64).unwrap()
}

/// $4 of Opus an hour in 10-minute buckets, from three weeks back to `to`, except in `idle`.
fn local(to: f64, idle: (f64, f64)) -> Usage {
    let mut buckets = Vec::new();
    let mut t = -3.0 * WEEK_H as f64;
    while t < to {
        if !(idle.0..idle.1).contains(&t) {
            buckets.push(Bucket {
                minute: at(t),
                model: "claude-opus-5-5".into(),
                counts: Counts {
                    input: 1_000_000 / 6,
                    ..Counts::default()
                },
            });
        }
        t += 1.0 / 6.0;
    }
    Usage::from_buckets(&buckets, &Weights::default(), &Scope::All)
        .with_coverage_start(at(-3.0 * WEEK_H as f64))
}

/// Readings every 15 minutes up to `to`: the local usage at `SCALE`, plus `remote` percent an hour
/// during `stretch`, floored. The breakdown puts all of it under Claude Code, as it does for Claude
/// Code on another machine.
fn readings(usage: &Usage, to: f64, stretch: (f64, f64), remote: f64) -> Vec<Reading> {
    let mut out = Vec::new();
    let mut h = 0.25;
    while h <= to {
        let elsewhere = remote * (h.min(stretch.1) - stretch.0).max(0.0);
        let percent = SCALE * usage.between(at(0.0), at(h)) + elsewhere;
        out.push(Reading {
            at: at(h),
            percent: percent.floor(),
            resets_at: reset(),
            unattributed: Some(0.0),
        });
        h += 0.25;
    }
    out
}

fn projected(f: Option<Forecast>) -> Projection {
    match f {
        Some(Forecast::Projected(p)) => p,
        other => panic!("expected a projection, got {other:?}"),
    }
}

#[test]
fn usage_on_another_machine_does_not_pull_the_scale() {
    // 20 hours of 1% an hour elsewhere while this machine is idle.
    let stretch = (40.0, 60.0);
    let usage = local(100.0, stretch);
    let rs = readings(&usage, 100.0, stretch, 1.0);
    let cal = calibrate(&rs, &usage, &LimitSpec::default(), at(100.0)).unwrap();
    assert!(
        (cal.scale / SCALE - 1.0).abs() < 0.03,
        "scale {} against {SCALE}",
        cal.scale
    );
    let p = projected(forecast(
        at(100.0),
        &LimitSpec::default(),
        &rs,
        &usage,
        &Params::default(),
    ));
    assert!((19.0..=22.0).contains(&p.elsewhere), "{}", p.elsewhere);
    assert_eq!(p.unattributed, 0.0);
    // The current percent is the last reading plus local usage since, not short by the 20%.
    assert!((p.current - rs.last().unwrap().percent).abs() < 0.5);
}

#[test]
fn whole_percent_steps_alone_are_not_usage_elsewhere() {
    let usage = local(100.0, (0.0, 0.0));
    let rs = readings(&usage, 100.0, (0.0, 0.0), 0.0);
    let p = projected(forecast(
        at(100.0),
        &LimitSpec::default(),
        &rs,
        &usage,
        &Params::default(),
    ));
    assert_eq!(p.elsewhere, 0.0);
}

#[test]
fn the_pace_and_the_projection_include_usage_elsewhere() {
    // The last 10 hours: this machine idle, 2% an hour elsewhere.
    let (now, stretch) = (80.0, (70.0, 80.0));
    let usage = local(now, stretch);
    let params = Params::default();
    let spec = LimitSpec::default();
    let with = projected(forecast(
        at(now),
        &spec,
        &readings(&usage, now, stretch, 2.0),
        &usage,
        &params,
    ));
    let without = projected(forecast(
        at(now),
        &spec,
        &readings(&usage, now, stretch, 0.0),
        &usage,
        &params,
    ));
    let pace = with.pace_per_hour.unwrap();
    assert!((1.5..=2.5).contains(&pace), "pace {pace}");
    assert!(without.pace_per_hour.unwrap() < 0.1, "{without:?}");
    let remaining = |p: &Projection| p.expected_at_reset - p.current;
    assert!(
        remaining(&with) > 1.3 * remaining(&without),
        "{} against {}",
        remaining(&with),
        remaining(&without)
    );
}

/// Where [`uneven`]'s readings end, hours into its last window.
const UNEVEN_TO: f64 = WEEK_H as f64 - 60.0;

/// Busy and idle hours with uneven amounts, read every 5 minutes, over the window before `reset()`'s
/// and that one up to `UNEVEN_TO`. The limit counts each busy hour at up to 40% more or less than
/// the weights do, as it does for sessions heavy on cache reads or on output. `elsewhere` is the
/// percent used elsewhere by an hour of the last window.
fn uneven(mut seed: u64, elsewhere: impl Fn(f64) -> f64) -> (Usage, Vec<Reading>) {
    const MISMATCH: f64 = 0.4;
    let week = WEEK_H as f64;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    let (mut buckets, mut counted) = (Vec::new(), Vec::new());
    let mut h = -week;
    while h < UNEVEN_TO {
        let busy = next() < 0.6;
        let mismatch = 1.0 + MISMATCH * (2.0 * next() - 1.0);
        for m in 0..12 {
            let amount = if busy { 0.5 * next() } else { 0.0 };
            if amount > 0.0 {
                let bucket = |amount: f64| Bucket {
                    minute: at(h + f64::from(m) / 12.0),
                    model: "claude-opus-5-5".into(),
                    counts: Counts {
                        input: (amount * 250_000.0) as u64,
                        ..Counts::default()
                    },
                };
                buckets.push(bucket(amount));
                counted.push(bucket(amount * mismatch));
            }
        }
        h += 1.0;
    }
    let weights = Weights::default();
    let usage = Usage::from_buckets(&buckets, &weights, &Scope::All).with_coverage_start(at(-week));
    let counted = Usage::from_buckets(&counted, &weights, &Scope::All);
    let mut rs = Vec::new();
    let mut h = -week + 1.0 / 12.0;
    while h <= UNEVEN_TO {
        let (start, end) = if h < 0.0 { (-week, 0.0) } else { (0.0, week) };
        let outside = if h < 0.0 { 0.0 } else { elsewhere(h) };
        rs.push(Reading {
            at: at(h),
            percent: (SCALE * counted.between(at(start), at(h)) + outside)
                .floor()
                .min(100.0),
            resets_at: at(end),
            unattributed: Some(0.0),
        });
        h += 1.0 / 12.0;
    }
    (usage, rs)
}

/// The fitted scale over `SCALE`, and the percent elsewhere at the last reading.
fn fitted(usage: &Usage, rs: &[Reading]) -> (f64, f64) {
    let (now, spec) = (at(UNEVEN_TO), LimitSpec::default());
    let cal = calibrate(rs, usage, &spec, now).unwrap();
    let p = projected(forecast(now, &spec, rs, usage, &Params::default()));
    (cal.scale / SCALE, p.elsewhere)
}

/// [`fitted`] for 40 seeds of readings from `make`: every scale within 8%, 3% on average, so the
/// error leans to neither side, and every percent elsewhere in `elsewhere`.
fn assert_fits(
    make: impl Fn(u64) -> (Usage, Vec<Reading>),
    elsewhere: std::ops::RangeInclusive<f64>,
) {
    let mut sum = 0.0;
    for seed in 1..=40 {
        let (usage, rs) = make(seed);
        let (scale, found) = fitted(&usage, &rs);
        assert!((scale - 1.0).abs() < 0.08, "seed {seed}: scale x{scale}");
        assert!(elsewhere.contains(&found), "seed {seed}: elsewhere {found}");
        sum += scale;
    }
    let mean = sum / 40.0;
    assert!((mean - 1.0).abs() < 0.03, "mean scale x{mean}");
}

#[test]
fn uneven_usage_with_nothing_elsewhere_keeps_the_scale() {
    assert_fits(|seed| uneven(seed, |_| 0.0), 0.0..=0.0);
}

#[test]
fn usage_elsewhere_is_found_beside_uneven_local_usage() {
    // 15% over 15 hours in the middle of the local usage.
    let outside = |h: f64| (h - 50.0).clamp(0.0, 15.0);
    assert_fits(|seed| uneven(seed, outside), 14.0..=19.0);
}

#[test]
fn a_window_first_read_late_does_not_set_the_scale() {
    // The window before is read only in its last 4 hours, and there at 8% less than the rest says:
    // far from the window's start, so least squares would give it most of the weight.
    let late = |seed| {
        let (usage, mut rs) = uneven(seed, |_| 0.0);
        rs.retain(|r| r.at >= at(-4.0));
        for r in rs.iter_mut().filter(|r| r.at < at(0.0)) {
            r.percent = (0.92 * r.percent).floor();
        }
        (usage, rs)
    };
    assert_fits(late, 0.0..=0.0);
}

#[test]
fn the_rises_sum_to_the_projected_elsewhere() {
    let (now, stretch) = (100.0, (40.0, 60.0));
    let spec = LimitSpec::default();
    let usage = local(now, stretch);
    let rs = readings(&usage, now, stretch, 1.0);
    let p = projected(forecast(at(now), &spec, &rs, &usage, &Params::default()));
    let series = elsewhere_series(&rs, &usage, &spec, &[], at(now)).unwrap();
    let rises = series.rises();
    assert!(!rises.is_empty());
    assert!(
        rises
            .iter()
            .all(|r| r.from >= at(0.0) && r.from <= r.at && r.at <= at(now))
    );
    let sum: f64 = rises.iter().map(|r| r.percent).sum();
    assert!(
        (sum - p.elsewhere).abs() < 1e-9,
        "{sum} against {}",
        p.elsewhere
    );

    let usage = local(now, (0.0, 0.0));
    let rs = readings(&usage, now, (0.0, 0.0), 0.0);
    let series = elsewhere_series(&rs, &usage, &spec, &[], at(now)).unwrap();
    assert!(series.rises().is_empty());
}
