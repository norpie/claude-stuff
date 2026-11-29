//! Replays past weekly windows from `~/.claude/projects` (or the directory given as the first
//! argument) against the predictor and the linear pace.
//!
//! The percentages are JSONL-derived: one scale per limit fitted to the API readings of
//! 2026-11-29 20:16 CET (weekly_all 77, Fable 100), so this is a sanity check on the method, not
//! the measure of decision 6.

use std::path::PathBuf;

use anyhow::Context;
use claude_usage::jsonl::{Ingester, totals_by_model};
use claude_usage::predict::backtest::{replay, score, score_by_hours, synthetic_readings};
use claude_usage::predict::{
    Forecast, LimitSpec, Params, Reading, Scope, Usage, Weights, calibrate, forecast,
};
use jiff::{SignedDuration, Timestamp};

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

    let weights = Weights::default();
    let spec = LimitSpec::default();
    let params = Params::default();
    let reset: Timestamp = "2026-12-02T22:59:59Z".parse()?;
    let reading_at: Timestamp = "2026-11-29T19:16:00Z".parse()?;
    let window_start = reset - spec.window;

    let all = Usage::from_buckets(&batch.buckets, &weights, &Scope::All);
    let fable = Usage::from_buckets(&batch.buckets, &weights, &Scope::Model("fable".into()));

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
            "\n{name}: ${used:.0} at list price since {window_start} -> 1% = ${:.2}{}",
            1.0 / cal.scale,
            if cal.lower_bound_only {
                " (at 100%: scale is a lower bound)"
            } else {
                ""
            },
        );
        scales.push(cal.scale);
    }
    println!("\nPer model since the window start, at list price:");
    let window_buckets: Vec<_> = batch
        .buckets
        .iter()
        .filter(|b| b.minute >= window_start && b.minute < reading_at)
        .cloned()
        .collect();
    for (model, c) in totals_by_model(&window_buckets) {
        let dollars = weights.weigh(&model, &c);
        let cache_read =
            c.cache_read as f64 * weights.kinds.cache_read * weights.price(&model) / 1e6;
        println!(
            "  {model:<20} ${dollars:6.0}  {:5.1}%  (cache reads ${cache_read:.0}; in {} out {} \
             w5m {} w1h {} read {})",
            dollars * scales[0],
            c.input,
            c.output,
            c.cache_write_5m,
            c.cache_write_1h,
            c.cache_read,
        );
    }
    let fable_share = scales[0] * fable.between(window_start, reading_at);
    println!(
        "\nFable tokens at the weekly_all scale: {fable_share:.1}% of the weekly limit \
         (API weekly_scoped_shares says 50)"
    );

    println!("\nWeekly windows, JSONL-derived percent at the weekly_all scale (and Fable's):");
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

    let coverage = first;
    let mut ends = Vec::new();
    let mut end = reset - spec.window;
    while end - spec.window >= coverage {
        ends.push(end);
        end -= spec.window;
    }
    ends.reverse();

    for ((name, usage, _), scale) in limits.iter().zip(&scales) {
        let usage = (*usage).clone().with_coverage_start(coverage);
        let readings =
            synthetic_readings(&usage, *scale, &ends, &spec, SignedDuration::from_hours(1));
        let points = replay(
            &readings,
            &usage,
            &spec,
            &params,
            SignedDuration::from_hours(6),
            SignedDuration::from_hours(2),
        );
        println!("\n== {name}: replay of {} complete windows ==", ends.len());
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
            "  all: MAE predictor {:.1}  linear {:.1}  ({} points)",
            s.predictor, s.linear, s.points
        );
        println!("  by day into the window:");
        for (from, s) in score_by_hours(&points, 24.0) {
            println!(
                "    day {}: predictor {:5.1}  linear {:5.1}  ({} points)",
                from / 24.0 + 1.0,
                s.predictor,
                s.linear,
                s.points
            );
        }
    }

    let now = Timestamp::now();
    println!("\n== Forecasts now ({now}) ==");
    for (name, usage, percent) in &limits {
        let usage = (*usage).clone().with_coverage_start(coverage);
        print_forecast(name, now, reading_at, reset, *percent, &usage);
    }

    // weekly_scoped_shares said Fable used 50% of the weekly limit when weekly_all was 77, which
    // gives Fable's weight relative to the other models. Shows how much the forecast moves.
    let fable_dollars = fable.between(window_start, reading_at);
    let other_dollars = all.between(window_start, reading_at) - fable_dollars;
    let factor = (50.0 / fable_dollars) / (27.0 / other_dollars);
    let mut reweighted = weights.clone();
    for (model, price) in &mut reweighted.models {
        if model.contains("fable") || model.contains("mythos") {
            *price *= factor;
        }
    }
    let all2 =
        Usage::from_buckets(&batch.buckets, &reweighted, &Scope::All).with_coverage_start(coverage);
    let last_fable = batch
        .buckets
        .iter()
        .rev()
        .find(|b| b.model.contains("fable"))
        .map(|b| b.minute);
    let recent = |u: &Usage| u.between(now - SignedDuration::from_hours(48), now);
    println!(
        "  last Fable use {}; Fable's share of the last 48h of usage: {:.0}% (list prices)",
        last_fable.map_or("never".into(), |t| t.to_string()),
        100.0 * recent(&fable) / recent(&all),
    );
    println!("  with Fable weighted {factor:.2}x its list-price ratio (from the 50% share):");
    print_forecast("weekly_all", now, reading_at, reset, 77.0, &all2);
    Ok(())
}

fn print_forecast(
    name: &str,
    now: Timestamp,
    reading_at: Timestamp,
    reset: Timestamp,
    percent: f64,
    usage: &Usage,
) {
    let readings = [Reading {
        at: reading_at,
        percent,
        resets_at: reset,
        unattributed: Some(0.0),
    }];
    match forecast(
        now,
        &LimitSpec::default(),
        &readings,
        usage,
        &Params::default(),
    ) {
        Some(Forecast::Blocked { until }) => println!("  {name}: blocked until {until}"),
        Some(Forecast::Projected(p)) => println!(
            "  {name}: now {:.1}%, at reset {:.1}% ± {:.1} ({} residuals), crosses {}, \
             budget {:.1}%/day, {:?}",
            p.current,
            p.expected_at_reset,
            p.spread,
            p.residuals,
            p.crosses_at.map_or("never".into(), |t| t.to_string()),
            p.daily_budget,
            p.method,
        ),
        None => println!("  {name}: no forecast"),
    }
}
