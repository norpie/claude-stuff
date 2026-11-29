//! Usage the local JSONL doesn't see: readings that rise with no local tokens behind them.

use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::{
    Forecast, LimitSpec, Params, Projection, Reading, Scope, Usage, Weights, calibrate, forecast,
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
