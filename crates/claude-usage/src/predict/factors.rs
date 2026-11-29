//! Per-model factors on top of the list-price weights, from `weekly_scoped_shares`.
//!
//! A share says how much of the weekly limit a scoped model has used. With the weekly percent at
//! the same time, that splits the weekly limit into the scoped models and the rest, and the ratio
//! of their percent per weighted unit is the scoped model's factor relative to the rest.

use jiff::Timestamp;

use super::{LimitReset, LimitSpec, Scope, Usage, Weights, readings};
use crate::api::{LimitKind, Snapshot};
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
pub fn share_reading(snapshot: &Snapshot) -> Option<ShareReading> {
    let weekly = readings(std::slice::from_ref(snapshot), &LimitKind::WeeklyAll, None).pop()?;
    Some(ShareReading {
        at: weekly.at,
        resets_at: weekly.resets_at,
        weekly: weekly.percent,
        unattributed: weekly.unattributed.unwrap_or(0.0),
        shares: snapshot
            .scoped_shares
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
    fit_factors_with_resets(share_readings, buckets, weights, spec, &[], now)
}

/// [`fit_factors`] with `weekly_all`'s resets: each model's usage is counted from the latest reset
/// before the reading that gave it back, and each stretch between resets gives its own latest
/// reading.
pub fn fit_factors_with_resets(
    share_readings: &[ShareReading],
    buckets: &[Bucket],
    weights: &Weights,
    spec: &LimitSpec,
    resets: &[LimitReset],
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

    let window_resets = |r: &ShareReading| {
        let start = r.resets_at.as_second() - spec.window_s();
        let (resets_at, at) = (r.resets_at, r.at);
        resets.iter().filter(move |x| {
            x.resets_at == resets_at && x.event.at.as_second() >= start && x.event.at <= at
        })
    };
    // From when the usage of the models `scope` matches counts toward reading `r`.
    let counted_from = |r: &ShareReading, scope: &Scope| {
        let start = r.resets_at.as_second() - spec.window_s();
        window_resets(r)
            .filter(|x| x.zeroed == Scope::All || &x.zeroed == scope)
            .map(|x| x.event.at.as_second())
            .fold(start, i64::max)
    };

    // The latest reading per window and stretch between resets: whole percents make the rest's
    // part, a difference of two of them, coarse early in a window, and later readings in the same
    // stretch add little else.
    let mut latest: Vec<(&ShareReading, usize)> = Vec::new();
    for r in share_readings {
        let (at, end) = (r.at.as_second(), r.resets_at.as_second());
        if r.at > now || at < end - spec.window_s() || at >= end || r.weekly >= 100.0 {
            continue;
        }
        let stretch = window_resets(r).count();
        match latest
            .iter_mut()
            .find(|(l, n)| l.resets_at == r.resets_at && *n == stretch)
        {
            Some((l, _)) if l.at < r.at => *l = r,
            Some(_) => {}
            None => latest.push((r, stretch)),
        }
    }

    // Per scope: (share sum, usage sum, readings); the same for the rest.
    let mut sums = vec![(0.0, 0.0, 0usize); scopes.len()];
    let mut rest_sums = (0.0, 0.0);
    for (r, _) in latest {
        let at = r.at.as_second();
        let mut scoped_total = 0.0;
        for (scope, share) in &r.shares {
            let i = scopes
                .iter()
                .position(|s| s == scope)
                .expect("collected above");
            sums[i].0 += share;
            sums[i].1 += scoped[i].between_s(counted_from(r, scope), at);
            sums[i].2 += 1;
            scoped_total += share;
        }
        rest_sums.0 += (r.weekly - r.unattributed - scoped_total).max(0.0);
        rest_sums.1 += rest.between_s(counted_from(r, &Scope::All), at);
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
