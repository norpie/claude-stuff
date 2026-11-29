//! Per-model factors on top of the list-price weights, from `weekly_scoped_shares`.
//!
//! A share says how much of the weekly limit a scoped model has used. With the weekly percent at
//! the same time, that splits the weekly limit into the scoped models and the rest, and the ratio
//! of their percent per weighted unit is the scoped model's factor relative to the rest.

use jiff::Timestamp;

use super::{LimitSpec, Scope, Usage, Weights, readings};
use crate::api::{LimitKind, ScopedShare, Snapshot};
use crate::jsonl::Bucket;

/// The weekly limit and the scoped shares from one response.
#[derive(Clone, Debug, PartialEq)]
pub struct ShareReading {
    pub at: Timestamp,
    pub resets_at: Timestamp,
    /// `weekly_all`'s percent.
    pub weekly: f64,
    /// Percent of `weekly` from outside Claude Code, from the breakdown.
    pub unattributed: f64,
    /// Each scoped model's usage as a percent of the weekly limit.
    pub shares: Vec<(Scope, f64)>,
}

/// The share reading of one response, or `None` without a `weekly_all` limit with a reset time.
/// Shares without a model or a percent are left out.
pub fn share_reading(snapshot: &Snapshot, shares: &[ScopedShare]) -> Option<ShareReading> {
    let weekly = readings(std::slice::from_ref(snapshot), &LimitKind::WeeklyAll, None).pop()?;
    Some(ShareReading {
        at: weekly.at,
        resets_at: weekly.resets_at,
        weekly: weekly.percent,
        unattributed: weekly.unattributed.unwrap_or(0.0),
        shares: shares
            .iter()
            .filter_map(|s| {
                Some((
                    Scope::Model(s.model.as_ref()?.to_lowercase()),
                    s.used_percent_of_weekly?,
                ))
            })
            .collect(),
    })
}

/// A scoped model's weight relative to the models no share covers.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFactor {
    pub scope: Scope,
    pub factor: f64,
    pub readings_used: usize,
}

/// Fits a factor per scoped model from the share readings up to `now`: the scoped model's percent
/// per weighted unit over that of the models no share covers, each pooled over the readings, with
/// usage counted from each reading's window start. `weights`' own factors are ignored, so the
/// result is relative to the list prices. A model with no usage or no share yet gets no factor,
/// and neither does any when the rest has none. Readings with `weekly_all` at 100% are left out,
/// since the percent stops there.
pub fn fit_factors(
    share_readings: &[ShareReading],
    buckets: &[Bucket],
    weights: &Weights,
    spec: &LimitSpec,
    now: Timestamp,
) -> Vec<ModelFactor> {
    let base = Weights {
        factors: Vec::new(),
        ..weights.clone()
    };
    let mut scopes: Vec<Scope> = Vec::new();
    for r in share_readings {
        for (s, _) in &r.shares {
            if !scopes.contains(s) {
                scopes.push(s.clone());
            }
        }
    }
    let names: Vec<String> = scopes
        .iter()
        .filter_map(|s| match s {
            Scope::Model(m) => Some(m.clone()),
            _ => None,
        })
        .collect();
    let rest = Usage::from_buckets(buckets, &base, &Scope::Except(names));
    let scoped: Vec<Usage> = scopes
        .iter()
        .map(|s| Usage::from_buckets(buckets, &base, s))
        .collect();

    // The latest reading per window: whole percents make the rest's part, a difference of two of
    // them, coarse early in a window, and later readings in the same window add little else.
    let mut latest: Vec<&ShareReading> = Vec::new();
    for r in share_readings {
        let (at, end) = (r.at.as_second(), r.resets_at.as_second());
        if r.at > now || at < end - spec.window_s() || at >= end || r.weekly >= 100.0 {
            continue;
        }
        match latest.iter_mut().find(|l| l.resets_at == r.resets_at) {
            Some(l) if l.at < r.at => *l = r,
            Some(_) => {}
            None => latest.push(r),
        }
    }

    // Per scope: (share sum, usage sum, readings); the same for the rest.
    let mut sums = vec![(0.0, 0.0, 0usize); scopes.len()];
    let mut rest_sums = (0.0, 0.0);
    for r in latest {
        let (at, end) = (r.at.as_second(), r.resets_at.as_second());
        let start = end - spec.window_s();
        let mut scoped_total = 0.0;
        for (scope, share) in &r.shares {
            let i = scopes
                .iter()
                .position(|s| s == scope)
                .expect("collected above");
            sums[i].0 += share;
            sums[i].1 += scoped[i].between_s(start, at);
            sums[i].2 += 1;
            scoped_total += share;
        }
        rest_sums.0 += (r.weekly - r.unattributed - scoped_total).max(0.0);
        rest_sums.1 += rest.between_s(start, at);
    }
    let (rest_share, rest_usage) = rest_sums;
    if rest_share <= 0.0 || rest_usage <= 0.0 {
        return Vec::new();
    }
    let rest_scale = rest_share / rest_usage;
    scopes
        .into_iter()
        .zip(sums)
        .filter(|(_, (share, usage, _))| *share > 0.0 && *usage > 0.0)
        .map(|(scope, (share, usage, n))| ModelFactor {
            scope,
            factor: share / usage / rest_scale,
            readings_used: n,
        })
        .collect()
}
