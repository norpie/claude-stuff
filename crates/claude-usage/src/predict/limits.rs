//! Every limit's forecast from what the daemon keeps: snapshots, share readings and buckets.

use jiff::{SignedDuration, Timestamp};

use super::{
    Elsewhere, Exclusion, Forecast, LimitReset, LimitSpec, ModelFactor, Params, Reading, Reset,
    Scope, ShareReading, Usage, WEEK, Weights, detect_resets, elsewhere_series,
    fit_factors_with_resets, forecast_with_resets, limit_resets, readings,
};
use crate::api::{LimitKind, Snapshot};
use crate::jsonl::Bucket;

const SESSION: SignedDuration = SignedDuration::from_hours(5);

#[derive(Clone, Debug, PartialEq)]
pub struct LimitForecast {
    pub kind: LimitKind,
    pub model: Option<String>,
    /// `None` without a reading with a reset time, and for kinds the predictor doesn't know.
    pub forecast: Option<Forecast>,
    /// Scoped models left out of this projection while their limit is blocked (decision 9).
    pub excluded: Vec<String>,
    /// The limit's resets in the window forecast, oldest first.
    pub resets: Vec<LimitReset>,
    /// The usage the logs don't explain, as fitted for `forecast`; also when the limit is blocked.
    pub elsewhere: Option<Elsewhere>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecasts {
    /// The per-model factors the weights were given, from the share readings.
    pub factors: Vec<ModelFactor>,
    /// One per limit in the latest snapshot, in its order.
    pub limits: Vec<LimitForecast>,
}

/// Forecasts every limit of the latest snapshot at or before `now`.
///
/// The weights get per-model factors fitted from `share_readings` (all that are kept; none is
/// fine). `coverage_start` is from when `buckets` are complete: the first ingest, or the oldest
/// JSONL file, not the first bucket. While a scoped limit is blocked, `weekly_all`'s projection
/// leaves that model's usage out until the earliest such reset. The session limit is projected
/// over a fixed 5-hour window like the weekly ones, which is rough for a window that starts at
/// first use.
///
/// Limit resets are found in the snapshots ([`detect_resets`]), so they apply to stored readings
/// as much as to new ones.
pub fn forecast_limits(
    now: Timestamp,
    snapshots: &[Snapshot],
    share_readings: &[ShareReading],
    buckets: &[Bucket],
    coverage_start: Option<Timestamp>,
    weights: &Weights,
    params: &Params,
) -> Forecasts {
    let seen: Vec<Snapshot> = snapshots
        .iter()
        .filter(|s| s.fetched_at <= now)
        .cloned()
        .collect();
    let events = detect_resets(&seen);
    let resets_of =
        |kind: &LimitKind, model: Option<&str>| limit_resets(&events, &seen, kind, model);
    let factors = fit_factors_with_resets(
        share_readings,
        buckets,
        weights,
        &LimitSpec::default(),
        &resets_of(&LimitKind::WeeklyAll, None),
        now,
    );
    let weights = weights.with_factors(&factors);
    let usage = |scope: &Scope| {
        let u = Usage::from_buckets(buckets, &weights, scope);
        match coverage_start {
            Some(c) => u.with_coverage_start(c),
            None => u,
        }
    };
    let Some(latest) = snapshots
        .iter()
        .filter(|s| s.fetched_at <= now)
        .max_by_key(|s| s.fetched_at)
    else {
        return Forecasts {
            factors,
            limits: Vec::new(),
        };
    };

    let mut limits: Vec<LimitForecast> = latest
        .limits
        .iter()
        .map(|l| {
            let spec = match l.kind {
                LimitKind::Session => LimitSpec { window: SESSION },
                LimitKind::WeeklyAll | LimitKind::WeeklyScoped => LimitSpec::default(),
                LimitKind::Other(_) => {
                    return LimitForecast {
                        kind: l.kind.clone(),
                        model: l.model.clone(),
                        forecast: None,
                        excluded: Vec::new(),
                        resets: Vec::new(),
                        elsewhere: None,
                    };
                }
            };
            let rs = readings(snapshots, &l.kind, l.model.as_deref());
            let scope = Scope::for_limit(l);
            let found = resets_of(&l.kind, l.model.as_deref());
            let given = given_back(&found, buckets, &weights, &scope, &spec);
            let all = (l.kind == LimitKind::WeeklyScoped).then(|| usage(&Scope::All));
            let f = forecast_with_resets(
                now,
                &spec,
                &rs,
                &usage(&scope),
                None,
                &given,
                all.as_ref(),
                params,
            );
            let elsewhere = elsewhere_series(&rs, &usage(&scope), &spec, &given, now);
            LimitForecast {
                kind: l.kind.clone(),
                model: l.model.clone(),
                elsewhere,
                resets: in_window(found, f.as_ref()),
                forecast: f,
                excluded: Vec::new(),
            }
        })
        .collect();

    let blocked: Vec<(String, Timestamp, Option<Timestamp>)> = limits
        .iter()
        .filter(|l| l.kind == LimitKind::WeeklyScoped)
        .filter_map(|l| match (&l.forecast, &l.model) {
            (Some(Forecast::Blocked { until }), Some(m)) => {
                let name = m.to_lowercase();
                let rs = readings(snapshots, &l.kind, Some(m));
                let after_reset = l.resets.last().map(|r| r.event.at);
                let since = block_start(&rs, *until, after_reset, buckets, &name, now);
                Some((name, *until, since))
            }
            _ => None,
        })
        .collect();
    let Some(until) = blocked.iter().map(|(_, t, _)| *t).min() else {
        return Forecasts { factors, limits };
    };
    // The rest is every model none of the blocked ones, which holds from the last block on.
    let since = blocked.iter().map(|(_, _, s)| *s).max().flatten();
    let names: Vec<String> = blocked.into_iter().map(|(m, _, _)| m).collect();
    let rest = usage(&Scope::Except(names.clone()));
    let demand = moved_demand(buckets, &weights, &names, until, now, coverage_start);
    for l in limits.iter_mut().filter(|l| l.kind == LimitKind::WeeklyAll) {
        let rs = readings(snapshots, &l.kind, None);
        let spec = LimitSpec::default();
        let found = resets_of(&l.kind, None);
        let given = given_back(&found, buckets, &weights, &Scope::All, &spec);
        l.forecast = forecast_with_resets(
            now,
            &spec,
            &rs,
            &usage(&Scope::All),
            Some(Exclusion {
                rest: &rest,
                until,
                since,
                demand: Some(&demand),
            }),
            &given,
            None,
            params,
        );
        l.resets = in_window(found, l.forecast.as_ref());
        if let Some(Forecast::Projected(p)) = &l.forecast
            && p.excluded_until.is_some()
        {
            l.excluded = names.clone();
        }
    }
    Forecasts { factors, limits }
}

/// `resets` in the window `forecast` is for.
fn in_window(resets: Vec<LimitReset>, forecast: Option<&Forecast>) -> Vec<LimitReset> {
    let end = match forecast {
        Some(Forecast::Blocked { until }) => *until,
        Some(Forecast::Projected(p)) => p.resets_at,
        None => return Vec::new(),
    };
    resets.into_iter().filter(|r| r.resets_at == end).collect()
}

/// `found` (oldest first) as the forecast takes them, for a limit counting the models `scope`
/// matches: each with the usage it gave back, the models it zeroed in its window before it, less
/// what an earlier reset in the window already gave back.
fn given_back(
    found: &[LimitReset],
    buckets: &[Bucket],
    weights: &Weights,
    scope: &Scope,
    spec: &LimitSpec,
) -> Vec<Reset> {
    found
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let start = r.resets_at - spec.window;
            let earlier = &found[..i];
            let dropped = buckets
                .iter()
                .filter(|b| {
                    b.minute >= start
                        && b.minute < r.event.at
                        && scope.matches(&b.model)
                        && r.zeroed.matches(&b.model)
                        && !earlier.iter().any(|e| {
                            e.resets_at == r.resets_at
                                && b.minute < e.event.at
                                && e.zeroed.matches(&b.model)
                        })
                })
                .map(|b| weights.weigh_at(&b.model, &b.counts, b.minute))
                .sum();
            Reset {
                at: r.event.at,
                resets_at: r.resets_at,
                dropped,
                all: r.all,
            }
        })
        .collect()
}

/// When the block of the scoped limit whose readings are `rs` (oldest first) began, for the window
/// ending `until`: just after the model's last use before the first reading at 100%, and not before
/// the reading below 100% that preceded it. Without use in that span, the first reading at 100%.
/// Only readings after `after_reset`, the limit's latest reset in the window, count.
fn block_start(
    rs: &[Reading],
    until: Timestamp,
    after_reset: Option<Timestamp>,
    buckets: &[Bucket],
    model: &str,
    now: Timestamp,
) -> Option<Timestamp> {
    let window_start = after_reset.map_or(until - WEEK, |t| t.max(until - WEEK));
    let in_window: Vec<&Reading> = rs
        .iter()
        .filter(|r| r.resets_at == until && r.at >= window_start && r.at <= now)
        .collect();
    let first_full = in_window.iter().position(|r| r.percent >= 100.0)?;
    let blocked_at = in_window[first_full].at;
    let after = match first_full {
        0 => window_start,
        i => in_window[i - 1].at,
    };
    let scope = Scope::Model(model.to_string());
    let last_use = buckets
        .iter()
        .filter(|b| b.minute >= after && b.minute <= blocked_at && scope.matches(&b.model))
        .map(|b| b.minute)
        .max();
    Some(match last_use {
        Some(m) => (m + SignedDuration::from_mins(1)).min(blocked_at),
        None => blocked_at,
    })
}

/// The usage of every model but `blocked`, plus the blocked models' tokens in the window ending
/// `until` weighed at the price and factor of the rest's most used model there: their work, done
/// by the rest.
fn moved_demand(
    buckets: &[Bucket],
    weights: &Weights,
    blocked: &[String],
    until: Timestamp,
    now: Timestamp,
    coverage_start: Option<Timestamp>,
) -> Usage {
    let rest = Scope::Except(blocked.to_vec());
    let window_start = until - WEEK;
    let mut by_model: Vec<(&str, f64)> = Vec::new();
    for b in buckets
        .iter()
        .filter(|b| b.minute >= window_start && b.minute < now && rest.matches(&b.model))
    {
        let w = weights.weigh_at(&b.model, &b.counts, b.minute);
        match by_model.iter_mut().find(|(m, _)| *m == b.model) {
            Some((_, total)) => *total += w,
            None => by_model.push((&b.model, w)),
        }
    }
    let substitute = by_model
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(m, _)| *m);
    let points = buckets.iter().filter_map(|b| {
        if rest.matches(&b.model) {
            Some((b.minute, weights.weigh_at(&b.model, &b.counts, b.minute)))
        } else {
            let m = substitute.filter(|_| b.minute >= window_start)?;
            Some((b.minute, weights.weigh_at(m, &b.counts, b.minute)))
        }
    });
    let demand = Usage::from_points(points);
    match coverage_start {
        Some(c) => demand.with_coverage_start(c),
        None => demand,
    }
}
