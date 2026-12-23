//! Backtests the weekly forecasts on a copy of the daemon's database: at each hour of every
//! weekly window with readings, the forecast is rebuilt from what the daemon had then
//! ([`replay_limits`]) and scored against the readings that followed, next to the linear pace.
//!
//! `cargo run --release --example db_backtest -- <usage.db copy> [options]`
//!
//! - `--half-life H`, `--prior H`: add a variant with the intensity half-life or prior set to `H`
//!   hours (repeatable; each flag is one variant, scored beside the defaults).
//! - `--variant H P`: add a variant with both: half-life `H` and prior `P` hours.
//! - `--spread S`: add a variant with [`Params::spread`] set to `S` percent of the limit.
//! - `--points`: also print every point of the default parameters.
//!
//! Opening the store runs its migrations, so give it a copy, never the live file: for instance
//! `python3 -c "import sqlite3; s = sqlite3.connect('file:$HOME/.local/state/claude-usage/usage.db?mode=ro', uri=True); s.backup(sqlite3.connect('/tmp/usage.db'))"`.
//!
//! A window's at-reset scores need a reading within an hour of its end; a window still running
//! gets only the horizon scores whose outcome has been read.
//!
//! The "within 1 spread / 2 spreads" rows are how often the outcome was that close to the forecast,
//! at reset per whole day left, at each horizon, and for a window still running at the last whole
//! hour read.
//!
//! The outcomes are the API's readings, which round up, while the predictor's percents are estimates
//! with a fraction: an exact forecast is half a percent under the outcome on average.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, bail};
use claude_usage::api::LimitKind;
use claude_usage::daemon::HISTORY;
use claude_usage::predict::backtest::{
    Ahead, LimitPoint, Point, Score, coverage, final_reading, reading_at, replay_limits, score,
    score_by_days_left,
};
use claude_usage::predict::{Params, Reading, readings};
use claude_usage::store::Store;
use jiff::{SignedDuration, Timestamp};

const HORIZONS: [i64; 2] = [6, 24];

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let db = PathBuf::from(args.next().context("give the path of a copy of usage.db")?);
    let mut variants = vec![("default".to_string(), Params::default())];
    let mut print_points = false;
    while let Some(flag) = args.next() {
        let mut hours =
            || -> anyhow::Result<f64> { Ok(args.next().context("give a number")?.parse()?) };
        match flag.as_str() {
            "--spread" => {
                let spread = hours()?;
                variants.push((
                    format!("spread {spread}"),
                    Params {
                        spread,
                        ..Params::default()
                    },
                ));
            }
            "--half-life" => {
                let h = hours()?;
                variants.push((
                    format!("half-life {h} h"),
                    Params {
                        intensity_half_life: SignedDuration::from_secs_f64(h * 3600.0),
                        ..Params::default()
                    },
                ));
            }
            "--prior" => {
                let h = hours()?;
                variants.push((
                    format!("prior {h} h"),
                    Params {
                        intensity_prior_hours: h,
                        ..Params::default()
                    },
                ));
            }
            "--variant" => {
                let (h, prior) = (hours()?, hours()?);
                variants.push((
                    format!("half-life {h} h, prior {prior} h"),
                    Params {
                        intensity_half_life: SignedDuration::from_secs_f64(h * 3600.0),
                        intensity_prior_hours: prior,
                        ..Params::default()
                    },
                ));
            }
            "--points" => print_points = true,
            other => bail!("unknown option {other}"),
        }
    }

    let store = Store::open(&db)?;
    let snapshots = store.snapshots(Timestamp::MIN, Timestamp::MAX)?;
    let first = snapshots.first().context("no snapshots")?.fetched_at;
    let last = snapshots.last().context("no snapshots")?.fetched_at;
    let buckets = store.buckets(first - HISTORY)?;
    // Every whole hour of a week, so any later whole hour can be scored; the tables use `HORIZONS`
    // and, for a window still running, the last whole hour read.
    let horizons: Vec<_> = (1..=168).map(SignedDuration::from_hours).collect();

    let limits: Vec<(LimitKind, Option<String>)> = {
        let mut seen = Vec::new();
        for l in snapshots.iter().flat_map(|s| &s.limits) {
            let key = (l.kind.clone(), l.model.clone());
            if matches!(l.kind, LimitKind::WeeklyAll | LimitKind::WeeklyScoped)
                && !seen.contains(&key)
            {
                seen.push(key);
            }
        }
        seen
    };
    let all_readings: BTreeMap<String, Vec<Reading>> = limits
        .iter()
        .map(|(k, m)| (name(m), readings(&snapshots, k, m.as_deref())))
        .collect();

    let hour = SignedDuration::from_hours(1);
    let mut times = Vec::new();
    let mut t = Timestamp::from_second(first.as_second().div_euclid(3600) * 3600 + 3600)?;
    while t <= last {
        times.push(t);
        t += hour;
    }
    println!(
        "Readings {} to {} UTC, {} snapshots, {} hourly points",
        show(first),
        show(last),
        snapshots.len(),
        times.len()
    );

    let mut default_points = Vec::new();
    for (label, params) in &variants {
        let points = replay_limits(&snapshots, &buckets, &times, HISTORY, &horizons, params);
        println!("\n# {label}");
        for (limit, window_end, pts) in windows(&points) {
            let readings = &all_readings[&limit];
            report(&limit, window_end, &pts, readings, last);
        }
        if default_points.is_empty() {
            default_points = points;
        }
    }

    if print_points {
        println!("\n# points (default)");
        println!(
            "| limit | at (UTC) | days left | now % | at reset % | ± | intensity | linear | actual | \
             +6 h pred | lin | act | +24 h pred | lin | act |"
        );
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
        for (limit, window_end, pts) in windows(&default_points) {
            let readings = &all_readings[&limit];
            let actual = final_reading(readings, window_end, hour);
            for p in &pts {
                let ahead = HORIZONS
                    .iter()
                    .map(|&h| SignedDuration::from_hours(h))
                    .map(|h| match p.ahead.iter().find(|a| a.horizon == h) {
                        Some(a) => format!(
                            "{:.1} | {:.1} | {}",
                            a.predicted,
                            a.linear,
                            outcome(readings, p.at + h, window_end, last)
                                .map_or("-".into(), |v| format!("{v:.0}"))
                        ),
                        None => "- | - | -".into(),
                    })
                    .collect::<Vec<_>>()
                    .join(" | ");
                println!(
                    "| {limit} | {} | {:.1} | {:.0} | {:.1} | {:.1} | {} | {:.1} | {} | {ahead} |",
                    show(p.at),
                    days_left(p),
                    p.percent,
                    p.predicted,
                    p.spread,
                    p.intensity.map_or("-".into(), |i| format!("{i:.2}")),
                    p.linear,
                    actual.map_or("-".into(), |v| format!("{v:.0}")),
                );
            }
        }
    }
    Ok(())
}

fn name(model: &Option<String>) -> String {
    model.clone().unwrap_or_else(|| "all".into())
}

fn show(t: Timestamp) -> String {
    t.strftime("%m-%d %H:%M").to_string()
}

fn days_left(p: &LimitPoint) -> f64 {
    (p.window_end.as_second() - p.at.as_second()) as f64 / 86_400.0
}

/// The reading at `at`, when the readings reach that far.
fn outcome(
    readings: &[Reading],
    at: Timestamp,
    window_end: Timestamp,
    last: Timestamp,
) -> Option<f64> {
    (at <= last).then(|| reading_at(readings, at, window_end))?
}

/// The points per limit and window, from the window's latest full reset on (known only at the end
/// of the replay, so points before it, which belong to the window before the reset, are left
/// out), blocked points dropped.
fn windows(points: &[LimitPoint]) -> Vec<(String, Timestamp, Vec<LimitPoint>)> {
    let mut groups: BTreeMap<(String, Timestamp), Vec<LimitPoint>> = BTreeMap::new();
    for p in points {
        groups
            .entry((name(&p.model), p.window_end))
            .or_default()
            .push(p.clone());
    }
    groups
        .into_iter()
        .map(|((limit, end), pts)| {
            let from = pts.iter().map(|p| p.level_from).max().unwrap_or(end);
            let pts = pts
                .into_iter()
                .filter(|p| p.at >= from && !p.blocked)
                .collect();
            (limit, end, pts)
        })
        .collect()
}

fn line(label: &str, s: &Score) -> String {
    format!(
        "| {label} | {} | {:.1} | {:.1} |",
        s.points, s.predictor, s.linear
    )
}

fn coverage_line(label: &str, points: impl IntoIterator<Item = (f64, f64, f64)>) {
    let c = coverage(points);
    println!(
        "| {label} within 1 spread / 2 spreads | {} | {:.0}% / {:.0}% | (normal: 68% / 95%) |",
        c.points,
        100.0 * c.within_one as f64 / c.points.max(1) as f64,
        100.0 * c.within_two as f64 / c.points.max(1) as f64,
    );
}

/// A forecast of the level a horizon ahead, with the outcome.
type Scored<'a> = (&'a LimitPoint, &'a Ahead, f64);

fn ahead_coverage<'a>(scored: impl IntoIterator<Item = &'a Scored<'a>>) -> Vec<(f64, f64, f64)> {
    scored
        .into_iter()
        .map(|&(_, a, actual)| (a.predicted, a.spread, actual))
        .collect()
}

fn capped(window_end: Timestamp, &(p, a, actual): &Scored) -> Point {
    Point {
        window_end,
        at: p.at,
        hours_in: 168.0 - days_left(p) * 24.0,
        percent: p.percent,
        predicted: a.predicted.min(100.0),
        linear: a.linear.min(100.0),
        actual,
    }
}

fn whole_days_left(p: &LimitPoint) -> i64 {
    days_left(p) as i64
}

fn report(
    limit: &str,
    window_end: Timestamp,
    pts: &[LimitPoint],
    readings: &[Reading],
    last: Timestamp,
) {
    let Some(first) = pts.first() else {
        return;
    };
    let final_reading = final_reading(readings, window_end, SignedDuration::from_hours(1));
    println!(
        "\n## {limit}, window ending {} (points from {}, final {})",
        show(window_end),
        show(first.at),
        final_reading.map_or("not yet".into(), |v| format!("{v:.0}%"))
    );
    println!("| what | points | predictor MAE | linear MAE |");
    println!("|---|---|---|---|");
    if let Some(actual) = final_reading {
        let at_reset: Vec<Point> = pts
            .iter()
            .map(|p| Point {
                window_end,
                at: p.at,
                hours_in: 168.0 - days_left(p) * 24.0,
                percent: p.percent,
                predicted: p.predicted.min(100.0),
                linear: p.linear.min(100.0),
                actual,
            })
            .collect();
        println!("{}", line("at reset, all", &score(&at_reset)));
        for (d, s) in score_by_days_left(&at_reset) {
            println!(
                "{}",
                line(&format!("at reset, {d}–{} days left", d + 1), &s)
            );
        }
        coverage_line(
            "at reset",
            pts.iter().map(|p| (p.predicted, p.spread, actual)),
        );
        for (d, _) in score_by_days_left(&at_reset) {
            coverage_line(
                &format!("at reset, {d}–{} days left", d + 1),
                pts.iter()
                    .filter(|p| whole_days_left(p) == d)
                    .map(|p| (p.predicted, p.spread, actual)),
            );
        }
    }
    let moves = |f: fn(&LimitPoint) -> f64| {
        let v: Vec<f64> = pts.iter().map(|p| f(p).min(100.0)).collect();
        v.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (v.len().max(2) - 1) as f64
    };
    println!(
        "| at-reset forecast's move per hour (mean of abs) | {} | {:.2} | {:.2} |",
        pts.len(),
        moves(|p| p.predicted),
        moves(|p| p.linear)
    );
    let ahead_points = |horizon: SignedDuration, from: Timestamp| -> Vec<Scored> {
        pts.iter()
            .filter(|p| p.at >= from)
            .filter_map(|p| {
                let a = p.ahead.iter().find(|a| a.horizon == horizon)?;
                let actual = outcome(readings, p.at + horizon, window_end, last)?;
                Some((p, a, actual))
            })
            .collect()
    };
    let mae = |scored: &[Scored]| {
        score(
            &scored
                .iter()
                .map(|s| capped(window_end, s))
                .collect::<Vec<_>>(),
        )
    };
    let day_in = first.at + SignedDuration::from_hours(23);
    for h in HORIZONS {
        let horizon = SignedDuration::from_hours(h);
        let all = ahead_points(horizon, first.at);
        println!("{}", line(&format!("+{h} h"), &mae(&all)));
        println!(
            "{}",
            line(
                &format!("+{h} h, from a day in"),
                &mae(&ahead_points(horizon, day_in))
            )
        );
        coverage_line(&format!("+{h} h"), ahead_coverage(&all));
    }
    if final_reading.is_none() {
        // The window is still running: score every point a day or more before the last whole
        // hour read against the reading then.
        let target =
            Timestamp::from_second(last.as_second().div_euclid(3600) * 3600).expect("a whole hour");
        let to_last: Vec<Scored> = pts
            .iter()
            .filter(|p| p.at + SignedDuration::from_hours(24) <= target)
            .filter_map(|p| {
                let a = p.ahead.iter().find(|a| p.at + a.horizon == target)?;
                Some((p, a, outcome(readings, target, window_end, last)?))
            })
            .collect();
        let actual = to_last.first().map_or(f64::NAN, |&(_, _, actual)| actual);
        let points: Vec<Point> = to_last.iter().map(|s| capped(window_end, s)).collect();
        let label = format!(
            "at {} ({actual:.0}%), from 24 h or more before",
            show(target)
        );
        println!("{}", line(&label, &score(&points)));
        coverage_line(&label, ahead_coverage(&to_last));
        for (d, s) in score_by_days_left(&points) {
            let label = format!("  {d}–{} days before the reset", d + 1);
            println!("{}", line(&label, &s));
            coverage_line(
                &label,
                ahead_coverage(to_last.iter().filter(|(p, _, _)| whole_days_left(p) == d)),
            );
        }
    }
}
