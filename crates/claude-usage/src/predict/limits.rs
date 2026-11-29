//! Every limit's forecast from what the daemon keeps: snapshots, share readings and buckets.

use jiff::{SignedDuration, Timestamp};

use super::{
    Exclusion, Forecast, LimitSpec, ModelFactor, Params, Scope, ShareReading, Usage, Weights,
    fit_factors, forecast_excluding, readings,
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
pub fn forecast_limits(
    now: Timestamp,
    snapshots: &[Snapshot],
    share_readings: &[ShareReading],
    buckets: &[Bucket],
    coverage_start: Option<Timestamp>,
    weights: &Weights,
    params: &Params,
) -> Forecasts {
    let factors = fit_factors(share_readings, buckets, weights, &LimitSpec::default(), now);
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
                    };
                }
            };
            let rs = readings(snapshots, &l.kind, l.model.as_deref());
            let f = forecast_excluding(now, &spec, &rs, &usage(&Scope::for_limit(l)), None, params);
            LimitForecast {
                kind: l.kind.clone(),
                model: l.model.clone(),
                forecast: f,
                excluded: Vec::new(),
            }
        })
        .collect();

    let blocked: Vec<(String, Timestamp)> = limits
        .iter()
        .filter(|l| l.kind == LimitKind::WeeklyScoped)
        .filter_map(|l| match (&l.forecast, &l.model) {
            (Some(Forecast::Blocked { until }), Some(m)) => Some((m.to_lowercase(), *until)),
            _ => None,
        })
        .collect();
    let Some(until) = blocked.iter().map(|(_, t)| *t).min() else {
        return Forecasts { factors, limits };
    };
    let names: Vec<String> = blocked.into_iter().map(|(m, _)| m).collect();
    let rest = usage(&Scope::Except(names.clone()));
    for l in limits.iter_mut().filter(|l| l.kind == LimitKind::WeeklyAll) {
        let rs = readings(snapshots, &l.kind, None);
        l.forecast = forecast_excluding(
            now,
            &LimitSpec::default(),
            &rs,
            &usage(&Scope::All),
            Some(Exclusion { rest: &rest, until }),
            params,
        );
        if let Some(Forecast::Projected(p)) = &l.forecast
            && p.excluded_until.is_some()
        {
            l.excluded = names.clone();
        }
    }
    Forecasts { factors, limits }
}
