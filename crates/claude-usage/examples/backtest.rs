//! Replays past weekly windows from `~/.claude/projects` (or the directory given as the first
//! argument) against the predictor and the linear pace, at list prices and with the per-model
//! factor fitted from `weekly_scoped_shares`.
//!
//! The percentages are JSONL-derived: one scale per limit fitted to the API reading of
//! 2026-11-29 19:13:45Z (weekly_all 77, Fable 100, Fable's share of the weekly 50), so this is a
//! sanity check on the method, not the measure of decision 6. The forecasts at the end use the
//! readings recorded that evening, listed in `READINGS`.

use std::path::PathBuf;

use anyhow::Context;
use claude_usage::api::{Limit, LimitKind, parse_snapshot};
use claude_usage::jsonl::{Bucket, Ingester, totals_by_model};
use claude_usage::predict::backtest::{replay, score, score_by_hours, synthetic_readings};
use claude_usage::predict::{
    Forecast, LimitSpec, Params, Reading, Scope, Usage, Weights, calibrate, fit_factors,
    forecast_limits, share_reading,
};
use jiff::{SignedDuration, Timestamp};

const FIXTURE: &str = include_str!("../tests/fixtures/usage-2026-11-29.json");
const FIXTURE_AT: &str = "2026-11-29T19:13:45Z";

/// weekly_all readings after the fixture's, from the stage 2 live run and the daemon's database
/// (`briefs/done/m1-s2-daemon-store.md`); Fable stayed at 100 throughout.
const READINGS: &[(&str, f64)] = &[
    ("2026-11-29T19:23:41Z", 78.0),
    ("2026-11-29T19:36:45Z", 78.0),
    ("2026-11-29T19:37:45Z", 79.0),
    ("2026-11-29T19:41:00Z", 79.0),
    ("2026-11-29T19:46:00Z", 79.0),
    ("2026-11-29T19:51:00Z", 79.0),
];

fn main() -> anyhow::Result<()> {
    let root = match std::env::args_os().nth(1) {
        Some(arg) => PathBuf::from(arg),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?)
            .join(".claude/projects"),
    };
    let batch = Ingester::new().ingest(&root)?;
    let first = batch.buckets.first().context("no buckets")?.minute;
    let last = batch.buckets.last().context("no buckets")?.minute;
    println!("{} buckets, {first} to {last}", batch.buckets.len());

    let fixture_at: Timestamp = FIXTURE_AT.parse()?;
    let fixture = parse_snapshot(FIXTURE, fixture_at)?;
    let shares = [share_reading(&fixture).context("no share reading in the fixture")?];
    let spec = LimitSpec::default();
    let base = Weights::default();
    let factors = fit_factors(&shares, &batch.buckets, &base, &spec, fixture_at);
    println!("\nFactors from the fixture's weekly_scoped_shares: {factors:?}");
    let fitted = base.with_factors(&factors);

    for (label, weights) in [("list prices", &base), ("with the fitted factor", &fitted)] {
        println!("\n######## {label} ########");
        section(&batch.buckets, weights, first, last, fixture_at)?;
    }
    half_lives(&batch.buckets, &fitted, first, fixture_at)?;

    let mut snapshots = vec![fixture.clone()];
    for (at, percent) in READINGS {
        let mut s = fixture.clone();
        s.fetched_at = at.parse()?;
        s.breakdown = None;
        for l in &mut s.limits {
            if l.kind == LimitKind::WeeklyAll {
                l.percent = *percent;
            }
        }
        snapshots.push(s);
    }
    let now = Timestamp::now();
    println!(
        "\n== Forecasts now ({now}), from the fixture and {} later readings ==",
        READINGS.len()
    );
    for (label, weights, shares) in [
        ("list prices (no shares), decision 9", &base, &[][..]),
        ("fitted factor, decision 9", &base, &shares[..]),
    ] {
        let f = forecast_limits(
            now,
            &snapshots,
            shares,
            &batch.buckets,
            Some(first),
            weights,
            &Params::default(),
        );
        println!("  {label}:");
        for (l, lf) in fixture.limits.iter().zip(&f.limits) {
            let excluded = if lf.excluded.is_empty() {
                String::new()
            } else {
                format!(", excluding {:?}", lf.excluded)
            };
            print_forecast(l, lf.forecast.as_ref(), &excluded);
        }
    }
    let all = Usage::from_buckets(&batch.buckets, &fitted, &Scope::All).with_coverage_start(first);
    let rs = claude_usage::predict::readings(&snapshots, &LimitKind::WeeklyAll, None);
    let f = claude_usage::predict::forecast(now, &spec, &rs, &all, &Params::default());
    println!("  fitted factor, without decision 9:");
    print_forecast(&fixture.limits[0], f.as_ref(), "");

    let since_fixture = all.between(fixture_at, "2026-11-29T19:37:45Z".parse()?);
    let fable_since = Usage::from_buckets(&batch.buckets, &fitted, &Scope::Model("fable".into()))
        .between(fixture_at, now);
    println!(
        "\n  Check: weighted usage from 19:13:45Z to 19:37:45Z (77 -> 79), at the fitted scale \
         below: ${since_fixture:.2}; Fable since 19:13:45Z: ${fable_since:.2}"
    );
    if let Some(c) = calibrate(&rs, &all, &spec, now) {
        println!(
            "  weekly_all calibration on all {} readings: 1% = ${:.2}, rms {:.2}; 19:13:45Z to \
             19:37:45Z is {:.2}% at that scale",
            c.readings_used,
            1.0 / c.scale,
            c.rms_error,
            c.scale * since_fixture,
        );
    }
    Ok(())
}

fn section(
    buckets: &[Bucket],
    weights: &Weights,
    first: Timestamp,
    last: Timestamp,
    reading_at: Timestamp,
) -> anyhow::Result<()> {
    let spec = LimitSpec::default();
    let params = Params::default();
    let reset: Timestamp = "2026-12-02T23:00:00Z".parse()?;
    let window_start = reset - spec.window;

    let all = Usage::from_buckets(buckets, weights, &Scope::All);
    let fable = Usage::from_buckets(buckets, weights, &Scope::Model("fable".into()));
    let limits = [
        ("weekly_all", &all, 77.0),
        ("weekly_scoped (Fable)", &fable, 100.0),
    ];
    let mut scales = Vec::new();
    for (name, usage, percent) in limits {
        let reading = Reading {
            at: reading_at,
            percent,
            resets_at: reset,
            unattributed: Some(0.0),
        };
        let cal = calibrate(&[reading], usage, &spec, reading_at).context("no calibration")?;
        let used = usage.between(window_start, reading_at);
        println!(
            "{name}: ${used:.0} weighted since {window_start} -> 1% = ${:.2}{}",
            1.0 / cal.scale,
            if cal.lower_bound_only {
                " (at 100%: scale is a lower bound)"
            } else {
                ""
            },
        );
        scales.push(cal.scale);
    }
    println!("Per model since the window start, weighted:");
    let window_buckets: Vec<_> = buckets
        .iter()
        .filter(|b| b.minute >= window_start && b.minute < reading_at)
        .cloned()
        .collect();
    for (model, c) in totals_by_model(&window_buckets) {
        let dollars = weights.weigh(&model, &c);
        println!(
            "  {model:<20} ${dollars:6.0}  {:5.1}% of weekly_all",
            dollars * scales[0]
        );
    }
    println!(
        "Fable at the weekly_all scale: {:.1}% of the weekly limit (weekly_scoped_shares says 50)",
        scales[0] * fable.between(window_start, reading_at)
    );

    println!("Weekly windows, JSONL-derived percent at the weekly_all scale (and Fable's):");
    let mut end = reset;
    while end > first {
        let start = end - spec.window;
        let to = if end > last { last } else { end };
        println!(
            "  {start} .. {end}: all {:6.1}%  fable {:6.1}%{}{}",
            scales[0] * all.between(start, to),
            scales[1] * fable.between(start, to),
            if start < first {
                "  (partial history)"
            } else {
                ""
            },
            if end > last { "  (in progress)" } else { "" },
        );
        end -= spec.window;
    }

    let mut ends = Vec::new();
    let mut end = reset - spec.window;
    while end - spec.window >= first {
        ends.push(end);
        end -= spec.window;
    }
    ends.reverse();

    // Fable had no use before this week, so only weekly_all's replay says anything.
    let usage = all.clone().with_coverage_start(first);
    let readings = synthetic_readings(
        &usage,
        scales[0],
        &ends,
        &spec,
        SignedDuration::from_hours(1),
    );
    let points = replay(
        &readings,
        &usage,
        &spec,
        &params,
        SignedDuration::from_hours(6),
        SignedDuration::from_hours(2),
    );
    println!(
        "== weekly_all: replay of {} complete windows ==",
        ends.len()
    );
    for e in &ends {
        let s = score(points.iter().filter(|p| p.window_end == *e));
        let actual = points
            .iter()
            .find(|p| p.window_end == *e)
            .map_or(f64::NAN, |p| p.actual);
        println!(
            "  window ending {e}: actual {actual:5.1}%  MAE predictor {:5.1}  linear {:5.1}  ({} points)",
            s.predictor, s.linear, s.points
        );
    }
    let s = score(&points);
    println!(
        "  all: MAE predictor {:.2}  linear {:.2}  ({} points)",
        s.predictor, s.linear, s.points
    );
    let days: Vec<String> = score_by_hours(&points, 24.0)
        .iter()
        .map(|(from, s)| format!("d{} {:.1}/{:.1}", from / 24.0 + 1.0, s.predictor, s.linear))
        .collect();
    println!("  by day (predictor/linear): {}", days.join("  "));
    Ok(())
}

/// The replay at the fitted factor for several intensity half-lives, the rest of the parameters
/// at their defaults.
fn half_lives(
    buckets: &[Bucket],
    weights: &Weights,
    first: Timestamp,
    reading_at: Timestamp,
) -> anyhow::Result<()> {
    let spec = LimitSpec::default();
    let reset: Timestamp = "2026-12-02T23:00:00Z".parse()?;
    let all = Usage::from_buckets(buckets, weights, &Scope::All).with_coverage_start(first);
    let reading = Reading {
        at: reading_at,
        percent: 77.0,
        resets_at: reset,
        unattributed: Some(0.0),
    };
    let scale = calibrate(&[reading], &all, &spec, reading_at)
        .context("no calibration")?
        .scale;
    let mut ends = Vec::new();
    let mut end = reset - spec.window;
    while end - spec.window >= first {
        ends.push(end);
        end -= spec.window;
    }
    ends.reverse();
    let readings = synthetic_readings(&all, scale, &ends, &spec, SignedDuration::from_hours(1));
    println!(
        "
== weekly_all replay at the fitted factor, by intensity half-life =="
    );
    for hours in [6, 12, 24, 48, 96] {
        let params = Params {
            intensity_half_life: SignedDuration::from_hours(hours),
            ..Params::default()
        };
        let points = replay(
            &readings,
            &all,
            &spec,
            &params,
            SignedDuration::from_hours(6),
            SignedDuration::from_hours(2),
        );
        let s = score(&points);
        let days: Vec<String> = score_by_hours(&points, 24.0)
            .iter()
            .map(|(from, s)| format!("d{} {:.1}", from / 24.0 + 1.0, s.predictor))
            .collect();
        println!(
            "  {hours:3} h: MAE predictor {:.2}  linear {:.2}  ({} points)  {}",
            s.predictor,
            s.linear,
            s.points,
            days.join(" ")
        );
    }
    Ok(())
}

fn print_forecast(limit: &Limit, f: Option<&Forecast>, note: &str) {
    let name = &limit.label;
    match f {
        Some(Forecast::Blocked { until }) => println!("    {name}: blocked until {until}"),
        Some(Forecast::Projected(p)) => println!(
            "    {name}: now {:.1}%, at reset {:.1}% ± {:.1} ({} residuals), crosses {}, \
             budget {:.1}%/day, 1% = ${:.2}, {:?}{note}",
            p.current,
            p.expected_at_reset,
            p.spread,
            p.residuals,
            p.crosses_at.map_or("never".into(), |t| t.to_string()),
            p.daily_budget,
            p.calibration.as_ref().map_or(f64::NAN, |c| 1.0 / c.scale),
            p.method,
        ),
        None => println!("    {name}: no forecast"),
    }
}
