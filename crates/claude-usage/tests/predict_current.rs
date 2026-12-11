//! The estimated percent used (`Projection::current`) between the API's whole-percent readings.

use claude_usage::predict::backtest::shown_percent;
use claude_usage::predict::{
    Forecast, LimitSpec, Params, Projection, Reading, Reset, Usage, forecast, forecast_with_resets,
};
use jiff::{SignedDuration, Timestamp};

const WEEK_MIN: i64 = 168 * 60;
/// Percent per unit of usage.
const SCALE: f64 = 0.1;
/// Minutes between readings.
const POLL: i64 = 5;

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

/// `m` minutes from the start of the window.
fn at(m: i64) -> Timestamp {
    reset() + SignedDuration::from_mins(m - WEEK_MIN)
}

/// Bursts of use: 40 minutes at 0.02 to 0.06% a minute, then 20 idle.
fn bursts(to: i64) -> Usage {
    Usage::from_points((0..to).map(|m| {
        let rate = match m % 60 {
            0..40 => 0.2 + (m / 60 % 5) as f64 * 0.1,
            _ => 0.0,
        };
        (at(m), rate)
    }))
}

fn reading(m: i64, percent: f64) -> Reading {
    Reading {
        at: at(m),
        percent,
        resets_at: reset(),
        unattributed: None,
    }
}

/// What the API shows every [`POLL`] minutes after `from` up to `to`, with `level` percent used.
fn shown(from: i64, to: i64, level: impl Fn(i64) -> f64) -> Vec<Reading> {
    (from / POLL + 1..=to / POLL)
        .map(|i| reading(i * POLL, shown_percent(level(i * POLL))))
        .collect()
}

fn used(u: &Usage, from: i64, to: i64) -> f64 {
    SCALE * u.between(at(from), at(to))
}

fn projected(f: Option<Forecast>) -> Projection {
    match f {
        Some(Forecast::Projected(p)) => p,
        other => panic!("expected a projection, got {other:?}"),
    }
}

fn estimate(now: i64, readings: &[Reading], u: &Usage, resets: &[Reset]) -> f64 {
    projected(forecast_with_resets(
        at(now),
        &LimitSpec::default(),
        readings,
        u,
        None,
        resets,
        None,
        &Params::default(),
    ))
    .current
}

#[track_caller]
fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} against {b}");
}

#[test]
fn the_estimate_follows_the_usage_inside_each_percent() {
    let u = bursts(3000);
    let rs = shown(0, 3000, |m| used(&u, 0, m));
    for now in (5..=3000).step_by(35) {
        let got = estimate(now, &rs, &u, &[]);
        let percent = rs[(now / POLL - 1) as usize].percent;
        near(got, used(&u, 0, now), 0.35);
        assert_eq!(shown_percent(got.max(0.5)), percent.max(1.0), "at {now}");
    }
}

#[test]
fn a_window_first_read_late_starts_in_the_middle_of_the_percent_until_a_step() {
    // The window before gives the scale. In this one the logs start at minute 600, at 39.9%.
    let past = bursts(1500);
    let u = Usage::from_points(
        (0..1500)
            .map(|m| (at(m - 1500), past.between(at(m), at(m + 1))))
            .chain((600..1200).map(|m| (at(m), past.between(at(m), at(m + 1))))),
    );
    let mut rs: Vec<Reading> = shown(0, 1495, |m| used(&past, 0, m))
        .into_iter()
        .map(|r| Reading {
            at: r.at - SignedDuration::from_mins(1500),
            resets_at: at(0),
            ..r
        })
        .collect();
    rs.push(reading(600, 40.0));
    near(estimate(600, &rs, &u, &[]), 39.5, 1e-9);
    let level = |m: i64| 39.9 + used(&u, 600, m);
    rs.extend(shown(600, 1200, level));
    near(estimate(1200, &rs, &u, &[]), level(1200), 0.35);
}

#[test]
fn a_jump_lands_where_the_usage_says_inside_the_range() {
    let u = bursts(900);
    let mut rs = shown(0, 300, |m| used(&u, 0, m));
    // No readings for seven hours, then one.
    rs.push(reading(720, shown_percent(used(&u, 0, 720))));
    assert!(rs[rs.len() - 1].percent - rs[rs.len() - 2].percent > 5.0);
    near(estimate(720, &rs, &u, &[]), used(&u, 0, 720), 0.4);

    // Most of a jump was elsewhere: the bottom of the range is the nearest to the usage here.
    let mut rs = shown(0, 300, |m| used(&u, 0, m));
    rs.push(reading(305, 60.0));
    near(estimate(305, &rs, &u, &[]), 59.0, 1e-9);
}

#[test]
fn usage_elsewhere_moves_the_estimate_at_the_next_step() {
    let u = bursts(600);
    let mut rs = shown(0, 600, |m| used(&u, 0, m));
    let last = rs[rs.len() - 1].percent;
    // Nothing used here from minute 600 on, while the API goes up twice.
    rs.extend([reading(605, last), reading(610, last + 1.0)]);
    near(estimate(610, &rs, &u, &[]), last, 1e-9);
    rs.extend([reading(615, last + 1.0), reading(620, last + 2.0)]);
    near(estimate(620, &rs, &u, &[]), last + 1.0, 1e-9);
}

#[test]
fn a_full_reset_starts_again_from_zero() {
    let u = bursts(1500);
    let mut rs = shown(0, 1000, |m| used(&u, 0, m));
    rs.extend(shown(1000, 1500, |m| used(&u, 1002, m)));
    let given_back = Reset {
        at: at(1002),
        resets_at: reset(),
        dropped: u.between(at(0), at(1002)),
        all: true,
    };
    for now in [1005, 1030, 1100, 1500] {
        let got = estimate(now, &rs, &u, std::slice::from_ref(&given_back));
        near(got, used(&u, 1002, now), 0.35);
    }
}

#[test]
fn a_models_reset_takes_its_usage_off() {
    let u = bursts(1500);
    let back = 0.6 * used(&u, 0, 1002);
    let mut rs = shown(0, 1000, |m| used(&u, 0, m));
    rs.extend(shown(1000, 1500, |m| used(&u, 0, m) - back));
    let given_back = Reset {
        at: at(1002),
        resets_at: reset(),
        dropped: back / SCALE,
        all: false,
    };
    for now in [1005, 1030, 1100, 1500] {
        let got = estimate(now, &rs, &u, std::slice::from_ref(&given_back));
        near(got, used(&u, 0, now) - back, 0.4);
    }
}

#[test]
fn a_reading_bounds_the_estimate_only_while_it_is_fresh() {
    let u = bursts(700);
    let rs = shown(0, 600, |m| used(&u, 0, m));
    let last = rs[rs.len() - 1].percent;
    for now in 600..=615 {
        let got = estimate(now, &rs, &u, &[]);
        assert!(got > last - 1.0 && got <= last, "{got} at {now}");
    }
    let stale = estimate(640, &rs, &u, &[]);
    near(stale, used(&u, 0, 640), 0.35);
}

#[test]
fn a_hundred_blocks_and_without_usage_the_percent_stands() {
    let spec = LimitSpec::default();
    let u = bursts(600);
    let mut rs = shown(0, 595, |m| used(&u, 0, m));
    rs.push(reading(600, 100.0));
    assert_eq!(
        forecast(at(600), &spec, &rs, &u, &Params::default()),
        Some(Forecast::Blocked { until: reset() })
    );
    let rs = [reading(600, 15.0)];
    near(estimate(600, &rs, &Usage::default(), &[]), 15.0, 1e-9);
}

#[test]
fn after_the_window_ends_only_usage_since_counts() {
    let to = WEEK_MIN + 100;
    let u = bursts(to);
    let rs = shown(WEEK_MIN - 600, WEEK_MIN - 5, |m| {
        used(&u, WEEK_MIN - 900, m)
    });
    let got = estimate(to, &rs, &u, &[]);
    let p = projected(forecast(
        at(to),
        &LimitSpec::default(),
        &rs,
        &u,
        &Params::default(),
    ));
    let scale = p.calibration.unwrap().scale;
    near(got, scale * u.between(at(WEEK_MIN), at(to)), 1e-9);
}
