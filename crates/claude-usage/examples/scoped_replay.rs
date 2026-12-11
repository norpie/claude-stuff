//! Replays the weekly forecasts from a copy of the daemon's database at each hour between two
//! times, one line per limit, as the daemon would have made them then, with the API's last reading
//! beside the estimated percent. Also prints the scoped
//! models' share of the all-model weighted usage over a few spans, for picking the share a
//! borrowed profile uses.
//!
//! `cargo run --example scoped_replay -- <usage.db copy> <from> <to>` (RFC 3339). Opening the
//! store runs its migrations, so give it a copy, never the live file.

use std::path::PathBuf;

use anyhow::Context;
use claude_usage::api::LimitKind;
use claude_usage::daemon::HISTORY;
use claude_usage::predict::{
    self, Forecast, Params, Scope, Usage, WEEK, Weights, forecast_limits, readings,
};
use claude_usage::store::Store;
use jiff::{SignedDuration, Timestamp};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let db = PathBuf::from(args.next().context("give the path of a copy of usage.db")?);
    let from: Timestamp = args.next().context("give a start time")?.parse()?;
    let to: Timestamp = args.next().context("give an end time")?.parse()?;
    let store = Store::open(&db)?;
    let show = |t: Timestamp| t.strftime("%a %H:%M").to_string();

    let mut times = Vec::new();
    let mut t = from;
    while t < to {
        times.push(t);
        t += SignedDuration::from_hours(1);
    }
    times.push(to);

    println!(
        "| at (UTC) | limit | API % | now % | at reset % | ± | crosses | method | share window | \
         since reset | last 24 h | last 6 h |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
    for now in times {
        let history_from = now.checked_sub(HISTORY)?;
        let snapshots = store.snapshots(history_from, now)?;
        let buckets: Vec<_> = store
            .buckets(history_from)?
            .into_iter()
            .filter(|b| b.minute < now)
            .collect();
        let coverage = store
            .bucket_span()?
            .map(|(first, _)| first.max(history_from));
        let shares: Vec<_> = snapshots
            .iter()
            .filter(|s| !s.scoped_shares.is_empty())
            .filter_map(predict::share_reading)
            .collect();
        let f = forecast_limits(
            now,
            &snapshots,
            &shares,
            &buckets,
            coverage,
            &Weights::limits(),
            &Params::default(),
        );
        let weights = Weights::limits().with_factors(&f.factors);
        let all = Usage::from_buckets(&buckets, &weights, &Scope::All);
        for l in &f.limits {
            if l.kind == LimitKind::Session {
                continue;
            }
            let name = l.model.as_deref().unwrap_or("all");
            let p = match &l.forecast {
                Some(Forecast::Projected(p)) => p,
                Some(Forecast::Blocked { until }) => {
                    println!(
                        "| {} | {name} | blocked until {} |",
                        show(now),
                        show(*until)
                    );
                    continue;
                }
                None => {
                    println!("| {} | {name} | no forecast |", show(now));
                    continue;
                }
            };
            let shares = match &l.model {
                Some(m) => {
                    let own =
                        Usage::from_buckets(&buckets, &weights, &Scope::Model(m.to_lowercase()));
                    let share = |from: Timestamp| {
                        let a = all.between(from, now);
                        if a > 0.0 {
                            format!("{:.2}", own.between(from, now) / a)
                        } else {
                            "-".into()
                        }
                    };
                    let since_reset = l.resets.last().map_or(p.resets_at - WEEK, |r| r.event.at);
                    [
                        share(p.resets_at - WEEK),
                        share(since_reset),
                        share(now - SignedDuration::from_hours(24)),
                        share(now - SignedDuration::from_hours(6)),
                    ]
                    .join(" | ")
                }
                None => "| | |".into(),
            };
            let shown = readings(&snapshots, &l.kind, l.model.as_deref())
                .last()
                .map_or(f64::NAN, |r| r.percent);
            println!(
                "| {} | {name} | {shown} | {:.1} | {:.1} | {:.1} | {} | {:?} | {shares} |",
                show(now),
                p.current,
                p.expected_at_reset,
                p.spread,
                p.crosses_at.map_or("never".into(), show),
                p.method,
            );
        }
    }
    Ok(())
}
