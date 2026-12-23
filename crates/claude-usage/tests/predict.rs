use claude_usage::api::{LimitKind, parse_snapshot};
use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::backtest::{replay, score, synthetic_readings};
use claude_usage::predict::{
    Forecast, LimitSpec, Method, Params, Projection, Reading, Scope, Usage, Weights, calibrate,
    forecast, list_price_scale, readings,
};
use jiff::{SignedDuration, Timestamp};

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;

/// The reset of the current window in these tests.
fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

/// `h` hours from the start of the current window (negative for past windows).
fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64) as i64).unwrap()
}

/// Usage at `rate(hour)` per hour, one point per hour, from `from` to `to` hours.
fn usage(from: i64, to: i64, rate: impl Fn(i64) -> f64) -> Usage {
    Usage::from_points((from..to).map(|h| (at(h as f64), rate(h))))
}

fn reading(h: f64, percent: f64) -> Reading {
    Reading {
        at: at(h),
        percent,
        resets_at: reset(),
        unattributed: None,
    }
}

fn projected(f: Option<Forecast>) -> Projection {
    match f {
        Some(Forecast::Projected(p)) => p,
        other => panic!("expected a projection, got {other:?}"),
    }
}

fn linear(percent: f64, hours_in: f64) -> f64 {
    percent * WEEK_H as f64 / hours_in
}

#[test]
fn the_list_price_scale_gives_the_same_percent_over_the_last_week() {
    let bucket = |h: f64, model: &str, cache_read: u64| Bucket {
        minute: at(h),
        model: model.into(),
        counts: Counts {
            input: 1_000_000,
            cache_read,
            ..Counts::default()
        },
    };
    let (opus, fable) = ("claude-opus-5-5", "claude-fable-5-2");
    let buckets = [
        bucket(-200.0, opus, 500_000_000),
        bucket(1.0, opus, 20_000_000),
        bucket(2.0, fable, 5_000_000),
    ];
    let mut weights = Weights::limits();
    weights.factors = vec![(Scope::Model("fable".into()), 2.0)];
    let mut list = Weights::list();
    list.factors = weights.factors.clone();
    let percent = |w: &Weights, scale: f64| -> f64 {
        let week = buckets[1..].iter();
        scale * week.map(|b| w.weigh(&b.model, &b.counts)).sum::<f64>()
    };
    let scale = |now: f64| list_price_scale(0.05, &weights, &Scope::All, &buckets, at(now));
    let (want, got) = (percent(&weights, 0.05), percent(&list, scale(3.0).unwrap()));
    assert!((got - want).abs() < 1e-9, "{got} against {want}");
    // A week without usage falls back to all of it, here mostly reads: close to a third.
    let idle = scale(400.0).unwrap() / 0.05;
    assert!((0.33..0.45).contains(&idle), "{idle}");
    assert_eq!(scale(-300.0), None);
}

#[test]
fn weights_use_price_ratios_and_fall_back_by_family() {
    let w = Weights::list();
    let c = Counts {
        input: 1_000_000,
        output: 1_000_000,
        cache_write_5m: 0,
        cache_write_1h: 0,
        cache_read: 10_000_000,
    };
    assert_eq!(w.weigh("claude-opus-5-5", &c), 4.0 * (1.0 + 5.0 + 1.0));
    let limits = Weights::limits().weigh("claude-opus-5-5", &c);
    assert!((limits - 4.0 * (1.0 + 5.0 + 0.33)).abs() < 1e-9, "{limits}");
    assert_eq!(w.price("claude-fable-5-2"), 8.0);
    assert_eq!(w.price("claude-sonnet-4-6"), 3.0);
    assert_eq!(w.price("something-else"), 5.0);
}

#[test]
fn usage_from_buckets_keeps_the_scope() {
    let c = Counts {
        input: 1_000_000,
        ..Counts::default()
    };
    let buckets = [
        Bucket {
            minute: at(1.0),
            model: "claude-fable-5-2".into(),
            counts: c,
        },
        Bucket {
            minute: at(1.0),
            model: "claude-opus-5-5".into(),
            counts: c,
        },
    ];
    let w = Weights::limits();
    let all = Usage::from_buckets(&buckets, &w, &Scope::All);
    let fable = Usage::from_buckets(&buckets, &w, &Scope::Model("fable".into()));
    assert_eq!(all.total(), 12.0);
    assert_eq!(fable.total(), 8.0);
    assert_eq!(all.between(at(0.0), at(1.0)), 0.0);
    assert_eq!(all.between(at(1.0), at(1.5)), 12.0);
}

#[test]
fn a_known_scale_is_recovered_from_whole_percent_readings() {
    let scale = 0.037;
    let u = usage(0, 100, |h| 10.0 + (h % 7) as f64 * 3.0);
    let rs: Vec<Reading> = (1..100)
        .map(|h| reading(h as f64, (scale * u.between(at(0.0), at(h as f64))).floor()))
        .collect();
    let cal = calibrate(&rs, &u, &LimitSpec::default(), at(100.0)).unwrap();
    assert!(!cal.lower_bound_only);
    // Flooring loses half a percent on average, small against the ~60% reached here.
    assert!(
        (cal.scale / scale - 1.0).abs() < 0.03,
        "fitted {} for {scale}",
        cal.scale
    );
}

#[test]
fn increments_with_no_tokens_are_kept_out_of_the_fit() {
    let scale = 0.05;
    // Tokens only in the first 40 hours; 10% more arrives at hour 60 from elsewhere.
    let u = usage(0, 40, |_| 20.0);
    let rs: Vec<Reading> = (1..80)
        .map(|h| {
            let local = scale * u.between(at(0.0), at(h as f64));
            let other = if h >= 60 { 10.0 } else { 0.0 };
            reading(h as f64, (local + other).floor())
        })
        .collect();
    let cal = calibrate(&rs, &u, &LimitSpec::default(), at(80.0)).unwrap();
    assert!(
        (cal.scale / scale - 1.0).abs() < 0.03,
        "fitted {}",
        cal.scale
    );
    let p = projected(forecast(
        at(80.0),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    assert_eq!(p.unattributed, 10.0);
}

#[test]
fn breakdown_unattributed_is_subtracted() {
    let u = usage(0, 50, |_| 10.0);
    let r = Reading {
        unattributed: Some(20.0),
        ..reading(50.0, 45.0)
    };
    let cal = calibrate(&[r], &u, &LimitSpec::default(), at(50.0)).unwrap();
    assert!((cal.scale - 25.0 / 500.0).abs() < 1e-12);
}

#[test]
fn only_capped_readings_give_a_lower_bound() {
    let u = usage(0, 50, |h| if h < 30 { 10.0 } else { 0.0 });
    let rs = [reading(35.0, 100.0), reading(45.0, 100.0)];
    let cal = calibrate(&rs, &u, &LimitSpec::default(), at(50.0)).unwrap();
    assert!(cal.lower_bound_only);
    assert!((cal.scale - 100.0 / 300.0).abs() < 1e-12);
}

#[test]
fn a_limit_at_100_is_blocked_until_its_reset() {
    let u = usage(-3 * WEEK_H, 80, |_| 1.0);
    let rs = [reading(70.0, 99.0), reading(80.0, 100.0)];
    let f = forecast(at(90.0), &LimitSpec::default(), &rs, &u, &Params::default());
    assert_eq!(f, Some(Forecast::Blocked { until: reset() }));
}

#[test]
fn a_reading_from_the_last_window_at_100_does_not_block_the_next() {
    let u = usage(-3 * WEEK_H, 10, |_| 1.0);
    let rs = [Reading {
        at: at(-5.0),
        percent: 100.0,
        resets_at: at(0.0),
        unattributed: None,
    }];
    assert!(matches!(
        forecast(at(10.0), &LimitSpec::default(), &rs, &u, &Params::default()),
        Some(Forecast::Projected(_))
    ));
}

#[test]
fn a_window_with_no_history_uses_the_linear_pace() {
    let scale = 0.1;
    // 0.99% an hour, so that every reading has a fraction and is exact.
    let u = usage(0, 48, |_| 9.9);
    let rs: Vec<Reading> = (1..=48)
        .map(|h| reading(h as f64, scale * u.between(at(0.0), at(h as f64))))
        .collect();
    let p = projected(forecast(
        at(48.0),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    assert_eq!(p.method, Method::Linear);
    assert!((p.current - 47.52).abs() < 1e-9);
    assert!((p.expected_at_reset - linear(47.52, 48.0)).abs() < 1e-6);
    let crosses = p.crosses_at.unwrap().as_second();
    assert!((crosses - at(100.0 / 0.99).as_second()).abs() <= 1);
    assert!((p.daily_budget - 52.48 / 5.0).abs() < 1e-9);
}

#[test]
fn no_readings_means_no_forecast() {
    let u = usage(0, 48, |_| 5.0);
    assert_eq!(
        forecast(at(48.0), &LimitSpec::default(), &[], &u, &Params::default()),
        None
    );
}

#[test]
fn a_steady_user_gets_about_the_linear_pace() {
    let scale = 0.4;
    // 2 units an hour for three past weeks and the current one: 0.8%/h, 134% a week.
    let u = usage(-3 * WEEK_H, 84, |_| 2.0);
    let rs: Vec<Reading> = (1..=84)
        .map(|h| reading(h as f64, (scale * u.between(at(0.0), at(h as f64))).floor()))
        .collect();
    let p = projected(forecast(
        at(84.0),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    assert!(matches!(p.method, Method::Profile { windows: 3, .. }));
    let lin = linear(rs.last().unwrap().percent, 84.0);
    assert!(
        (p.expected_at_reset - lin).abs() < 0.03 * lin,
        "predictor {} linear {lin}",
        p.expected_at_reset
    );
    assert!(p.crosses_at.is_some());
}

#[test]
fn the_spread_grows_with_the_square_root_of_the_time_left() {
    let u = usage(0, 126, |_| 1.0);
    let spread = |now: f64, r: Reading| {
        let spec = LimitSpec::default();
        projected(forecast(at(now), &spec, &[r], &u, &Params::default())).spread
    };
    // The last window's reading, at the moment it resets: a whole window is ahead.
    let last = Reading {
        resets_at: at(0.0),
        ..reading(-5.0, 40.0)
    };
    let whole = spread(0.0, last);
    assert!((whole - 31.0).abs() < 1e-9, "{whole}");
    let quarter = spread(126.0, reading(126.0, 40.0));
    assert!((quarter - 15.5).abs() < 1e-9, "{quarter}");
}

#[test]
fn an_unused_limit_still_has_a_spread() {
    let u = usage(0, 1, |_| 0.0);
    let rs = [reading(24.0, 0.0), reading(120.0, 0.0)];
    let p = projected(forecast(
        at(120.0),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    assert!(p.expected_at_reset < 1e-9, "{p:?}");
    let want = 31.0 * (48.0 / WEEK_H as f64).sqrt();
    assert!((p.spread - want).abs() < 1e-9, "{}", p.spread);
}

#[test]
fn the_upper_crossing_is_where_the_level_plus_its_deviation_is_100() {
    let scale = 0.1;
    let u = usage(0, 84, |_| 4.9);
    let rs: Vec<Reading> = (1..=84)
        .map(|h| reading(h as f64, scale * u.between(at(0.0), at(h as f64))))
        .collect();
    let p = projected(forecast(
        at(84.0),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    assert!(p.expected_at_reset < 100.0 && p.expected_at_reset + p.spread > 100.0);
    assert_eq!(p.crosses_at, None);
    let upper = p.upper_crosses_at.unwrap();
    let ahead = (upper.as_second() - at(84.0).as_second()) as f64 / (WEEK_H * HOUR) as f64;
    let level = p.level_at(upper).unwrap() + 31.0 * ahead.sqrt();
    assert!((level - 100.0).abs() < 0.01, "{level} at {upper}");
}

#[test]
fn a_quiet_start_then_heavy_use_projects_higher_than_linear() {
    let scale = 0.1;
    // Past weeks: 1 unit an hour. This week: nothing for three days, then 4 an hour.
    let u = usage(-3 * WEEK_H, 96, |h| match h {
        h if h < 0 => 1.0,
        h if h < 72 => 0.0,
        _ => 4.0,
    });
    let rs: Vec<Reading> = (1..=96)
        .map(|h| reading(h as f64, (scale * u.between(at(0.0), at(h as f64))).floor()))
        .collect();
    let p = projected(forecast(
        at(96.0),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    let lin = linear(rs.last().unwrap().percent, 96.0);
    assert!(
        p.expected_at_reset > 1.1 * lin,
        "predictor {} linear {lin}",
        p.expected_at_reset
    );
    let Method::Profile { intensity, .. } = p.method else {
        panic!("expected the profile method");
    };
    // One heavy day is damped by the 48h half-life and the prior: about 1.4, not 4.
    assert!(intensity > 1.2, "intensity {intensity}");
}

#[test]
fn usage_after_now_does_not_change_the_forecast() {
    let rate = |h: i64| 1.0 + (h % 5) as f64;
    let past = usage(-3 * WEEK_H, 60, rate);
    let more = usage(-3 * WEEK_H, WEEK_H, rate);
    let rs = [reading(50.0, 30.0)];
    let later = [reading(50.0, 30.0), reading(100.0, 60.0)];
    let params = Params::default();
    let spec = LimitSpec::default();
    assert_eq!(
        forecast(at(60.0), &spec, &rs, &past, &params),
        forecast(at(60.0), &spec, &later, &more, &params)
    );
}

#[test]
fn readings_come_from_snapshots_with_the_breakdown() {
    let body = include_str!("fixtures/usage-2026-11-29.json");
    let fetched: Timestamp = "2026-11-29T19:16:00Z".parse().unwrap();
    let snapshot = parse_snapshot(body, fetched).unwrap();
    let all = readings(std::slice::from_ref(&snapshot), &LimitKind::WeeklyAll, None);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].percent, 77.0);
    assert_eq!(all[0].unattributed, Some(0.0));
    let fable = readings(&[snapshot], &LimitKind::WeeklyScoped, Some("Fable"));
    assert_eq!(fable[0].percent, 100.0);
    assert_eq!(fable[0].unattributed, None);
    assert_eq!(
        Scope::for_limit(&parse_snapshot(body, fetched).unwrap().limits[1]),
        Scope::Model("fable".into())
    );
}

#[test]
fn the_replay_scores_steady_use_close_to_linear() {
    let spec = LimitSpec::default();
    let scale = 0.4;
    let u = usage(-4 * WEEK_H, 0, |_| 2.0).with_coverage_start(at(-4.0 * WEEK_H as f64));
    let ends: Vec<Timestamp> = (0..4).map(|k| at(-(k * WEEK_H) as f64)).collect();
    let rs = synthetic_readings(&u, scale, &ends, &spec, SignedDuration::from_hours(1));
    assert_eq!(rs[0].percent, 1.0);
    let points = replay(
        &rs,
        &u,
        &spec,
        &Params::default(),
        SignedDuration::from_hours(6),
        SignedDuration::from_hours(2),
    );
    // Every window is replayed, 27 points each (6h to 162h).
    assert_eq!(points.len(), 4 * 27);
    assert!(points.iter().all(|p| p.actual == 100.0));
    let s = score(&points);
    // Steady use at 134% a week: both reach the cap once they see enough of the window.
    assert!(s.predictor <= s.linear + 1.0, "{s:?}");
}
