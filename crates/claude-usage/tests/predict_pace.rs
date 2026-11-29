use claude_usage::api::{Limit, LimitKind, Snapshot};
use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::{
    Forecast, LimitForecast, Params, Projection, Scope, Usage, Weights, forecast_limits,
};
use jiff::Timestamp;

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;
const OPUS: &str = "claude-opus-5-5";
const FABLE: &str = "claude-fable-5-2";
const SCALE: f64 = 0.05;
/// Fable blocks at this hour of the current window.
const BLOCK_H: i64 = 80;

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64) as i64).unwrap()
}

/// Buckets every 10 minutes of hour `h`, `n` million input tokens in all: $4n of Opus or $8n of
/// Fable 5.2.
fn hour(h: i64, model: &str, n: u64) -> impl Iterator<Item = Bucket> {
    (0..6).map(move |i| Bucket {
        minute: at(h as f64 + i as f64 / 6.0),
        model: model.into(),
        counts: Counts {
            input: n * 1_000_000 / 6,
            ..Counts::default()
        },
    })
}

/// Three past weeks of $4 of Opus an hour. This week $4 of Opus and $8 of Fable an hour until
/// Fable blocks at `BLOCK_H`, then `opus_after` million Opus tokens an hour.
fn week(opus_after: u64) -> Vec<Bucket> {
    let mut out = Vec::new();
    for h in -3 * WEEK_H..WEEK_H {
        if h < BLOCK_H {
            out.extend(hour(h, OPUS, 1));
            if h >= 0 {
                out.extend(hour(h, FABLE, 1));
            }
        } else {
            out.extend(hour(h, OPUS, opus_after));
        }
    }
    out
}

fn limit(kind: LimitKind, model: Option<&str>, percent: f64) -> Limit {
    Limit {
        kind,
        group: Some("weekly".into()),
        label: String::new(),
        model: model.map(Into::into),
        percent,
        resets_at: Some(reset()),
        severity: None,
        active: false,
    }
}

/// Hourly readings up to `now`: weekly_all at `SCALE` per dollar, Fable at 100% from `BLOCK_H`.
fn snapshots(buckets: &[Bucket], now: f64) -> Vec<Snapshot> {
    let all = Usage::from_buckets(buckets, &Weights::default(), &Scope::All);
    (1..=now.floor() as i64)
        .map(|h| {
            let weekly = (SCALE * all.between(at(0.0), at(h as f64))).floor();
            let fable = if h >= BLOCK_H { 100.0 } else { 60.0 };
            Snapshot {
                fetched_at: at(h as f64),
                limits: vec![
                    limit(LimitKind::WeeklyAll, None, weekly),
                    limit(LimitKind::WeeklyScoped, Some("Fable"), fable),
                ],
                breakdown: None,
                scoped_shares: vec![],
            }
        })
        .collect()
}

fn weekly_at(buckets: &[Bucket], now: f64, params: &Params) -> (LimitForecast, Projection) {
    let f = forecast_limits(
        at(now),
        &snapshots(buckets, now),
        &[],
        buckets,
        Some(at(-3.0 * WEEK_H as f64)),
        &Weights::default(),
        params,
    );
    assert_eq!(
        f.limits[1].forecast,
        Some(Forecast::Blocked { until: reset() })
    );
    let weekly = f.limits[0].clone();
    let Some(Forecast::Projected(p)) = weekly.forecast.clone() else {
        panic!("weekly_all isn't projected: {weekly:?}");
    };
    (weekly, p)
}

fn remaining(p: &Projection) -> f64 {
    p.expected_at_reset - p.current
}

#[test]
fn a_model_that_takes_over_the_blocked_ones_work_projects_its_new_rate() {
    // After the block Opus runs at $16 an hour, four times its rate before and in past weeks.
    let buckets = week(4);
    let now = (BLOCK_H + 6) as f64;
    let (weekly, p) = weekly_at(&buckets, now, &Params::default());
    assert_eq!(weekly.excluded, ["fable"]);
    let scale = p.calibration.as_ref().unwrap().scale;
    let new_rate = scale * 16.0;
    let hours_left = WEEK_H as f64 - now;
    assert!(
        remaining(&p) >= 0.9 * new_rate * hours_left,
        "remainder {} against {} at the new rate",
        remaining(&p),
        new_rate * hours_left
    );
}

#[test]
fn right_after_the_block_the_blocked_models_work_moves_to_the_rest_at_its_price() {
    // Half an hour in, with nothing measured since: Fable's $8 an hour of tokens is $4 at Opus
    // prices, so the rest is expected to go on at about twice Opus's own $4.
    let buckets = week(4);
    let now = BLOCK_H as f64 + 0.5;
    let (_, p) = weekly_at(&buckets, now, &Params::default());
    let scale = p.calibration.as_ref().unwrap().scale;
    let opus_before = scale * 4.0 * (WEEK_H as f64 - now);
    let ratio = remaining(&p) / opus_before;
    assert!((1.5..2.5).contains(&ratio), "{ratio}");
}

#[test]
fn the_pace_is_the_last_two_hours_of_usable_models() {
    let buckets = week(4);
    let now = (BLOCK_H + 6) as f64;
    let (_, p) = weekly_at(&buckets, now, &Params::default());
    let scale = p.calibration.as_ref().unwrap().scale;
    let pace = p.pace_per_hour.unwrap();
    assert!((pace / (scale * 16.0) - 1.0).abs() < 1e-4, "{pace}");
    let crosses = p.pace_crosses_at.unwrap();
    let hours = (crosses.as_second() - at(now).as_second()) as f64 / HOUR as f64;
    assert!(
        ((100.0 - p.current) / pace - hours).abs() < 0.01,
        "{hours} h for {} at {pace}",
        p.current
    );
}

#[test]
fn a_pace_that_does_not_reach_100_before_the_reset_crosses_never() {
    let buckets = week(1);
    let (_, p) = weekly_at(&buckets, (BLOCK_H + 6) as f64, &Params::default());
    assert!(p.pace_per_hour.unwrap() > 0.0);
    assert_eq!(p.pace_crosses_at, None);
    assert_eq!(p.crosses_at, None);
}

#[test]
fn the_spread_crossing_comes_no_later_than_the_expected_one() {
    let buckets = week(4);
    let (_, p) = weekly_at(&buckets, (BLOCK_H + 6) as f64, &Params::default());
    let (Some(expected), Some(upper)) = (p.crosses_at, p.upper_crosses_at) else {
        panic!("{p:?}");
    };
    assert!(upper < expected, "{upper} {expected}");
}
