//! Diagnostics for the weekly_all JSONL replay: every point with the default parameters (with
//! `points` as the first argument), or the overall scores over a small grid of parameters. The
//! scale is the one `examples/backtest.rs` fits (1% = $29.74 at list price on 2026-11-29).

use std::path::PathBuf;

use anyhow::Context;
use claude_usage::jsonl::Ingester;
use claude_usage::predict::backtest::{Point, replay, score, synthetic_readings};
use claude_usage::predict::{LimitSpec, Params, Scope, Usage, Weights};
use jiff::{SignedDuration, Timestamp};

fn main() -> anyhow::Result<()> {
    let root = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?)
        .join(".claude/projects");
    let batch = Ingester::new().ingest(&root)?;
    let first = batch.buckets.first().context("no buckets")?.minute;
    let spec = LimitSpec::default();
    let usage = Usage::from_buckets(&batch.buckets, &Weights::default(), &Scope::All);
    let reset: Timestamp = "2026-12-02T22:59:59Z".parse()?;
    let scale = 1.0 / 29.74;
    let mut ends = Vec::new();
    let mut end = reset - spec.window;
    while end - spec.window >= first {
        ends.push(end);
        end -= spec.window;
    }
    ends.reverse();
    let readings = synthetic_readings(&usage, scale, &ends, &spec, SignedDuration::from_hours(1));
    let run = |params: &Params| -> Vec<Point> {
        replay(
            &readings,
            &usage,
            &spec,
            params,
            SignedDuration::from_hours(6),
            SignedDuration::from_hours(2),
        )
    };

    if std::env::args().nth(1).as_deref() == Some("points") {
        for p in run(&Params::default()) {
            println!(
                "{} {:5.0}h  now {:5.1}  pred {:5.1}  lin {:5.1}  actual {:5.1}",
                p.window_end, p.hours_in, p.percent, p.predicted, p.linear, p.actual
            );
        }
        return Ok(());
    }

    sweep(&run);
    Ok(())
}

fn sweep(run: &dyn Fn(&Params) -> Vec<Point>) {
    println!("weekly daily half-life(h) prior(h)   MAE pred  MAE lin");
    for (weekly, daily) in [(1.0, 0.0), (0.5, 0.3), (0.2, 0.4), (0.0, 0.5), (0.0, 0.0)] {
        for half_life in [24, 48, 96] {
            for prior in [0.0, 24.0, 48.0] {
                let params = Params {
                    shape_weekly: weekly,
                    shape_daily: daily,
                    intensity_half_life: SignedDuration::from_hours(half_life),
                    intensity_prior_hours: prior,
                    ..Params::default()
                };
                let s = score(&run(&params));
                println!(
                    "{weekly:6.1} {daily:5.1} {half_life:12} {prior:8.0}   {:8.2} {:8.2}",
                    s.predictor, s.linear
                );
            }
        }
    }
}
