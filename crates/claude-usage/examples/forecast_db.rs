//! Forecasts from a copy of the daemon's database, as the daemon would at the given times (now by
//! default), with the default parameters and a few intensity half-lives beside them.
//!
//! `cargo run --example forecast_db -- <usage.db copy> [<RFC 3339 time>...]`. Opening the store
//! runs its migrations, so give it a copy, never the live file.

use std::path::PathBuf;

use anyhow::Context;
use claude_usage::daemon::HISTORY;
use claude_usage::predict::{
    self, Forecast, Params, Scope, Weights, forecast_limits, list_price_scale,
};
use claude_usage::store::Store;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let db = PathBuf::from(args.next().context("give the path of a copy of usage.db")?);
    let times: Vec<Timestamp> = args
        .map(|a| a.to_string_lossy().parse())
        .collect::<Result<_, _>>()?;
    let times = if times.is_empty() {
        vec![Timestamp::now()]
    } else {
        times
    };
    let store = Store::open(&db)?;
    let tz = TimeZone::system();
    let show = |t: Timestamp| {
        t.to_zoned(tz.clone())
            .strftime("%a %-d %b %H:%M")
            .to_string()
    };

    for now in times {
        let from = now.checked_sub(HISTORY)?;
        let snapshots = store.snapshots(from, now)?;
        let buckets = store.buckets(from)?;
        let buckets: Vec<_> = buckets.into_iter().filter(|b| b.minute < now).collect();
        let coverage = store.bucket_span()?.map(|(first, _)| first.max(from));
        let shares: Vec<_> = snapshots
            .iter()
            .filter(|s| !s.scoped_shares.is_empty())
            .filter_map(predict::share_reading)
            .collect();
        println!("== at {} ({} readings) ==", show(now), snapshots.len());
        let base = Params::default();
        let mut variants = vec![("default".to_string(), base.clone())];
        for h in [6, 12, 24, 48] {
            variants.push((
                format!("half-life {h} h"),
                Params {
                    intensity_half_life: SignedDuration::from_hours(h),
                    ..base.clone()
                },
            ));
        }
        for (label, params) in variants {
            let f = forecast_limits(
                now,
                &snapshots,
                &shares,
                &buckets,
                coverage,
                &Weights::limits(),
                &params,
            );
            for l in &f.limits {
                let name = match &l.model {
                    Some(m) => format!("{:?} {m}", l.kind),
                    None => format!("{:?}", l.kind),
                };
                match &l.forecast {
                    Some(Forecast::Blocked { until }) => {
                        println!("  {label:>14}  {name}: blocked until {}", show(*until))
                    }
                    Some(Forecast::Projected(p)) => println!(
                        "  {label:>14}  {name}: now {:.1}%, at reset {:.1}% ± {:.1}, crosses {}, \
                         could cross {}, elsewhere {:.1}% (at least {:.1}), 1% = ${:.2} at list \
                         price (scale {:.4}), \
                         pace {}/h crossing {}, {:?}, excluding {:?}",
                        p.current,
                        p.expected_at_reset,
                        p.spread,
                        p.crosses_at.map_or("never".into(), show),
                        p.upper_crosses_at.map_or("never".into(), show),
                        p.elsewhere,
                        p.unattributed,
                        p.calibration
                            .as_ref()
                            .and_then(|c| {
                                let w = Weights::limits().with_factors(&f.factors);
                                let scope = match &l.model {
                                    Some(m) => Scope::Model(m.to_lowercase()),
                                    None => Scope::All,
                                };
                                list_price_scale(c.scale, &w, &scope, &buckets, now)
                            })
                            .map_or(f64::NAN, |s| 1.0 / s),
                        p.calibration.as_ref().map_or(f64::NAN, |c| c.scale),
                        p.pace_per_hour.map_or("-".into(), |r| format!("{r:.2}%")),
                        p.pace_crosses_at.map_or("never".into(), show),
                        p.method,
                        l.excluded,
                    ),
                    None => println!("  {label:>14}  {name}: no forecast"),
                }
                for r in &l.resets {
                    println!(
                        "  {label:>14}  {name}: {:?} reset near {} ({}% to {}%), dropped {:?}{}",
                        r.event.kind,
                        show(r.event.at),
                        r.from,
                        r.to,
                        r.zeroed,
                        if r.event.ambiguous { ", ambiguous" } else { "" }
                    );
                }
            }
        }
    }
    Ok(())
}
