use claude_usage::jsonl::Counts;
use claude_usage::predict::promo::{self, PROMOTIONS};
use claude_usage::predict::{
    Forecast, LimitSpec, Params, Projection, Reading, Usage, Weights, calibrate, forecast,
};
use jiff::Timestamp;

const HOUR: i64 = 3600;
const WEEK: i64 = 7 * 24 * HOUR;

fn time(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn holiday() -> (i64, i64) {
    (PROMOTIONS[0].start, PROMOTIONS[0].end)
}

#[test]
fn the_holiday_span_runs_from_19z_on_the_21st_to_midnight_on_jan_4() {
    let (start, end) = holiday();
    assert_eq!(start, time("2026-12-21T19:00:00Z").as_second());
    assert_eq!(end, time("2027-01-04T00:00:00Z").as_second());
    assert_eq!(PROMOTIONS[0].factor, 0.5);
}

#[test]
fn the_factor_is_half_inside_the_span_and_one_at_and_after_its_end() {
    let (start, end) = holiday();
    let at = |s: i64| promo::factor_at(Timestamp::from_second(s).unwrap());
    assert_eq!(at(start - 1), 1.0);
    assert_eq!(at(start), 0.5);
    assert_eq!(at(end - 1), 0.5);
    assert_eq!(at(end), 1.0);
    assert_eq!(at(0), 1.0);
}

#[test]
fn counted_seconds_integrate_the_factor_across_the_edges() {
    let (start, end) = holiday();
    assert_eq!(promo::counted_seconds(0, 1000), 1000.0);
    assert_eq!(promo::counted_seconds(start - 100, start), 100.0);
    assert_eq!(promo::counted_seconds(start, start + 100), 50.0);
    assert_eq!(promo::counted_seconds(start - HOUR, start + HOUR), 5400.0);
    assert_eq!(promo::counted_seconds(end - HOUR, end + HOUR), 5400.0);
    assert_eq!(
        promo::counted_seconds(start - 100, end + 100),
        200.0 + (end - start) as f64 / 2.0
    );
    assert_eq!(promo::counted_seconds(start, start), 0.0);
}

#[test]
fn overlaps_and_edges_find_the_span() {
    let (start, end) = holiday();
    assert!(!promo::overlaps(0, start));
    assert!(promo::overlaps(start - 1, start + 1));
    assert!(promo::overlaps(start + 5, start + 10));
    assert!(!promo::overlaps(end, end + 10));
    assert_eq!(promo::edges(start - 10, end + 10), vec![start, end]);
    assert_eq!(promo::edges(start, end), Vec::<i64>::new());
    assert_eq!(promo::edges(start + 1, end + 1), vec![end]);
}

#[test]
fn weigh_at_halves_inside_the_span_only() {
    let w = Weights::list();
    let c = Counts {
        input: 1_000_000,
        output: 500_000,
        ..Counts::default()
    };
    let m = "claude-opus-5-5";
    let full = w.weigh(m, &c);
    assert!(full > 0.0);
    assert_eq!(w.weigh_at(m, &c, time("2026-12-21T18:59:00Z")), full);
    assert_eq!(w.weigh_at(m, &c, time("2026-12-21T19:00:00Z")), full / 2.0);
    assert_eq!(w.weigh_at(m, &c, time("2027-01-03T23:59:00Z")), full / 2.0);
    assert_eq!(w.weigh_at(m, &c, time("2027-01-04T00:00:00Z")), full);
}

/// Raw demand per hour of the window, `h` hours from its start.
fn varied(h: i64) -> f64 {
    10.0 + (h % 7) as f64 * 3.0
}

fn steady(_: i64) -> f64 {
    10.0
}

/// A weekly window ending at `reset`, `now_h` hours in, with `weeks` weeks of hourly demand before
/// it and the readings of a limit that counts the span at its factor, at percent `scale` per
/// counted unit. The usage is counted, as `Usage::from_buckets` makes it.
fn series(
    reset: Timestamp,
    now_h: i64,
    weeks: i64,
    scale: f64,
    rate: impl Fn(i64) -> f64,
) -> (Usage, Vec<Reading>, Timestamp) {
    let start = reset.as_second() - WEEK;
    let at = |h: i64| Timestamp::from_second(start + h * HOUR).unwrap();
    let counted = |h: i64| rate(h.rem_euclid(168)) * promo::factor_at(at(h));
    let usage = Usage::from_points((-weeks * 168..now_h).map(|h| (at(h), counted(h))));
    let readings = (1..=now_h)
        .map(|h| Reading {
            at: at(h),
            percent: scale * (0..h).map(counted).sum::<f64>(),
            resets_at: reset,
            unattributed: None,
        })
        .collect();
    (usage, readings, at(now_h))
}

fn projected(f: Option<Forecast>) -> Projection {
    match f {
        Some(Forecast::Projected(p)) => p,
        other => panic!("expected a projection, got {other:?}"),
    }
}

fn project(usage: &Usage, readings: &[Reading], now: Timestamp) -> Projection {
    projected(forecast(
        now,
        &LimitSpec::default(),
        readings,
        usage,
        &Params::default(),
    ))
}

#[test]
fn the_fitted_scale_is_the_same_either_side_of_the_edge() {
    let scale = 0.037;
    // The window of 12-17 to 12-24 has the span's start 98 hours in.
    let reset = time("2026-12-24T00:00:00Z");
    let (usage, readings, now) = series(reset, 150, 3, scale, varied);
    let across = calibrate(&readings, &usage, &LimitSpec::default(), now).unwrap();
    assert!(
        (across.scale / scale - 1.0).abs() < 0.01,
        "fitted {} for {scale}",
        across.scale
    );

    // The same tokens four weeks earlier, with no span in range.
    let (usage, readings, now) = series(time("2026-11-26T00:00:00Z"), 150, 3, scale, varied);
    let plain = calibrate(&readings, &usage, &LimitSpec::default(), now).unwrap();
    assert!((plain.scale / scale - 1.0).abs() < 0.01);
    assert!((across.scale / plain.scale - 1.0).abs() < 0.01);
}

#[test]
fn a_window_inside_the_span_projects_half_the_rise_of_the_same_tokens_outside_it() {
    let scale = 0.037;
    let (usage, readings, now) = series(time("2026-12-29T00:00:00Z"), 84, 3, scale, varied);
    let inside = project(&usage, &readings, now);
    let (usage, readings, now) = series(time("2026-12-01T00:00:00Z"), 84, 3, scale, varied);
    let outside = project(&usage, &readings, now);
    let rise = |p: &Projection| p.expected_at_reset - p.current;
    let ratio = rise(&inside) / rise(&outside);
    assert!(rise(&outside) > 5.0, "{}", rise(&outside));
    assert!((0.45..0.55).contains(&ratio), "ratio {ratio}");
}

#[test]
fn a_window_running_out_of_the_span_projects_the_rest_at_the_full_rate() {
    let scale = 0.037;
    // The window of 12-30 to 01-06, 24 hours in; the span ends 120 hours in.
    let (usage, readings, now) = series(time("2027-01-06T00:00:00Z"), 24, 3, scale, steady);
    let p = project(&usage, &readings, now);
    let level = |s: &str| p.level_at(time(s)).unwrap();
    let before = (level("2027-01-04T00:00:00Z") - level("2026-12-31T00:00:00Z")) / 96.0;
    let after = (level("2027-01-06T00:00:00Z") - level("2027-01-04T00:00:00Z")) / 48.0;
    assert!(before > 0.0);
    let ratio = after / before;
    assert!((1.8..2.2).contains(&ratio), "ratio {ratio}");
}
