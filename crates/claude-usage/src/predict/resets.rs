//! Limit resets used inside a window, found in the readings.
//!
//! A weekly reset puts the weekly limits back to zero at once; a reset of a scoped model (a Fable
//! reset) gives back that model's usage, in its own limit and in `weekly_all`. Neither moves the
//! reset time (support article 17007452). How the API shows one isn't documented, so a reset is
//! taken to be what the readings show: a limit's percent falling with the same reset time.

use jiff::Timestamp;

use super::{Scope, to_minute};
use crate::api::{Limit, LimitKind, Snapshot};

/// A fall of at most this many percent is put down to whole-percent rounding, or to two hosts'
/// readings a few seconds apart disagreeing.
pub const FALL_TOLERANCE: f64 = 1.5;
/// Reset times further apart than this are different windows, not the API's jitter.
const SAME_RESET_SECS: i64 = 120;
/// A reading after a reset within this many percent of what a kind of reset leaves fits that kind.
const FITS: f64 = 3.0;

/// Which usage a reset gave back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResetKind {
    /// A weekly reset: every model's.
    Weekly,
    /// A scoped model's reset, by lowercase model name (`fable`): that model's usage only.
    Model(String),
}

/// A reset found between two readings.
#[derive(Clone, Debug, PartialEq)]
pub struct ResetEvent {
    /// The midpoint between `before` and `after`. Usage before it counts as given back, so the
    /// error from not knowing the moment is split between the two sides.
    pub at: Timestamp,
    /// The last reading before the reset, and the first after it.
    pub before: Timestamp,
    pub after: Timestamp,
    pub kind: ResetKind,
    /// `weekly_all`'s fall fits neither kind of reset clearly, and `kind` is the nearer one.
    pub ambiguous: bool,
}

/// A reset as one limit saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct LimitReset {
    pub event: ResetEvent,
    /// The end of the window it happened in, rounded to the minute.
    pub resets_at: Timestamp,
    /// The limit's percent before and after.
    pub from: f64,
    pub to: f64,
    /// The models whose earlier usage in the window it gave back.
    pub zeroed: Scope,
    /// `zeroed` covers all of the limit's usage.
    pub all: bool,
}

fn same_limit(a: &Limit, b: &Limit) -> bool {
    a.kind == b.kind && a.model == b.model
}

/// `b` follows `a` in the same window and is lower by more than the tolerance.
fn fell(a: &Limit, b: &Limit) -> bool {
    match (a.resets_at, b.resets_at) {
        (Some(ra), Some(rb)) => {
            (ra.as_second() - rb.as_second()).abs() <= SAME_RESET_SECS
                && a.percent - b.percent > FALL_TOLERANCE
        }
        _ => false,
    }
}

fn share_of(s: &Snapshot, model: &str) -> Option<f64> {
    s.scoped_shares
        .iter()
        .find(|sh| {
            sh.model
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(model))
        })
        .and_then(|sh| sh.used_percent_of_weekly)
}

/// The resets in `snapshots` (any order), oldest first.
///
/// Between two consecutive readings, a fall of `weekly_all` is a weekly reset when it falls to
/// about zero, and a scoped model's reset when it falls to about its percent less that model's
/// share. The shares tell them apart; without them, a fall that leaves more than a few percent is
/// the scoped model's when its limit fell too. A scoped limit falling alone is its model's reset,
/// and any other limit falling alone is a weekly reset.
pub fn detect_resets(snapshots: &[Snapshot]) -> Vec<ResetEvent> {
    let mut sorted: Vec<&Snapshot> = snapshots.iter().collect();
    sorted.sort_by_key(|s| s.fetched_at);
    sorted.dedup_by_key(|s| s.fetched_at);
    let mut out = Vec::new();
    for pair in sorted.windows(2) {
        let (s0, s1) = (pair[0], pair[1]);
        let falls: Vec<(&Limit, &Limit)> = s1
            .limits
            .iter()
            .filter_map(|b| {
                let a = s0.limits.iter().find(|a| same_limit(a, b))?;
                fell(a, b).then_some((a, b))
            })
            .collect();
        if falls.is_empty() {
            continue;
        }
        let event = |kind, ambiguous| ResetEvent {
            at: Timestamp::from_second((s0.fetched_at.as_second() + s1.fetched_at.as_second()) / 2)
                .expect("between two readings"),
            before: s0.fetched_at,
            after: s1.fetched_at,
            kind,
            ambiguous,
        };
        let scoped: Vec<String> = falls
            .iter()
            .filter(|(a, _)| a.kind == LimitKind::WeeklyScoped)
            .filter_map(|(a, _)| a.model.clone())
            .collect();
        let Some((w0, w1)) = falls
            .iter()
            .find(|(a, _)| a.kind == LimitKind::WeeklyAll)
            .map(|(a, b)| (a.percent, b.percent))
        else {
            if scoped.is_empty() {
                out.push(event(ResetKind::Weekly, false));
            }
            for m in scoped {
                out.push(event(ResetKind::Model(m.to_lowercase()), false));
            }
            continue;
        };
        // Each candidate with how far the reading after is from what it would leave.
        let mut candidates: Vec<(ResetKind, f64)> = vec![(ResetKind::Weekly, w1.abs())];
        let mut models: Vec<String> = scoped.clone();
        for sh in &s0.scoped_shares {
            if let Some(m) = &sh.model
                && !models.iter().any(|x| x.eq_ignore_ascii_case(m))
            {
                models.push(m.clone());
            }
        }
        let mut unshared = None;
        for m in &models {
            match share_of(s0, m) {
                Some(part) if part > FALL_TOLERANCE => {
                    candidates.push((ResetKind::Model(m.to_lowercase()), (w1 - (w0 - part)).abs()))
                }
                Some(_) => {}
                None if scoped.contains(m) => unshared = Some(m.to_lowercase()),
                None => {}
            }
        }
        if let Some(m) = unshared.filter(|_| candidates.len() == 1) {
            let kind = if w1 > FITS {
                ResetKind::Model(m)
            } else {
                ResetKind::Weekly
            };
            out.push(event(kind, false));
            continue;
        }
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
        let best = candidates[0].1;
        let ambiguous = best > FITS || candidates.get(1).is_some_and(|c| c.1 - best < FITS);
        out.push(event(candidates.swap_remove(0).0, ambiguous));
    }
    out
}

/// The resets of `events` that the limit `kind`/`model` took part in, from its own readings in
/// `snapshots`.
///
/// `weekly_all` takes every reset: a scoped model's gives back that model's usage in it too. A
/// scoped limit takes its own model's resets, and a weekly reset when its percent fell; other
/// limits take the resets they fell at.
pub fn limit_resets(
    events: &[ResetEvent],
    snapshots: &[Snapshot],
    kind: &LimitKind,
    model: Option<&str>,
) -> Vec<LimitReset> {
    let find = |t: Timestamp| {
        snapshots
            .iter()
            .find(|s| s.fetched_at == t)?
            .limits
            .iter()
            .find(|l| &l.kind == kind && l.model.as_deref() == model)
    };
    events
        .iter()
        .filter_map(|e| {
            let (a, b) = (find(e.before)?, find(e.after)?);
            let resets_at = to_minute(b.resets_at?);
            let own = model.map(str::to_lowercase);
            let (zeroed, all) = match (kind, &e.kind) {
                (LimitKind::WeeklyAll, ResetKind::Weekly) => (Scope::All, true),
                (LimitKind::WeeklyAll, ResetKind::Model(m)) => (Scope::Model(m.clone()), false),
                (LimitKind::WeeklyScoped, ResetKind::Model(m)) if own.as_ref() == Some(m) => {
                    (Scope::All, true)
                }
                (LimitKind::WeeklyScoped, ResetKind::Model(_)) => return None,
                _ if fell(a, b) => (Scope::All, true),
                _ => return None,
            };
            Some(LimitReset {
                event: e.clone(),
                resets_at,
                from: a.percent,
                to: b.percent,
                zeroed,
                all,
            })
        })
        .collect()
}
