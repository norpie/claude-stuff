//! What the usage window draws: `state.json` and the history from the store, in one JSON shape.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::api::LimitKind;
use crate::daemon::{self, STATE_FILE, State, limit_key};
use crate::jsonl::ProjectBucket;
use crate::mcp::Pricing;
use crate::predict::{ElsewhereRise, WEEK};
use crate::store::{DB_FILE, Store};

pub const STEP: SignedDuration = SignedDuration::from_hours(1);
const UNKNOWN_PROJECT: &str = "(unknown)";

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub generated_at: Timestamp,
    pub state: State,
    pub history: History,
}

#[derive(Debug, Clone, Serialize)]
pub struct History {
    /// The start of the oldest window shown; `values` start here, one per `step_seconds`.
    pub from: Timestamp,
    /// The current window's reset.
    pub to: Timestamp,
    pub step_seconds: i64,
    /// `percent` (of `weekly_all`, with the fitted scale) or `usd` (list price) before a scale
    /// has been fitted.
    pub unit: &'static str,
    /// Weekly windows, oldest first; the last is the current one.
    pub windows: Vec<Window>,
    /// Per model, largest total first.
    pub models: Vec<ModelSeries>,
    /// What the limit counted that the logs don't explain, per step like a model's `values` (in
    /// percent; all zeros in `usd` or without a fit).
    pub elsewhere: Vec<f64>,
    /// Each limit's API readings in the range, keyed like `state.forecasts`.
    pub readings: BTreeMap<String, Vec<(Timestamp, f64)>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Window {
    pub start: Timestamp,
    pub end: Timestamp,
    /// Usage per project in this window, largest first.
    pub projects: Vec<Share>,
    /// Usage per model in this window, largest first.
    pub models: Vec<Share>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Share {
    pub name: String,
    pub value: f64,
    pub tokens: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelSeries {
    /// The model id, e.g. `claude-opus-5-5`.
    pub id: String,
    /// e.g. `Opus 5.5`.
    pub name: String,
    pub total: f64,
    /// Usage per step from `from` up to now.
    pub values: Vec<f64>,
}

/// Reads `state.json` and the store (read-only) from `state_dir`, with `windows` weekly windows
/// of history counting the current one.
pub fn load(state_dir: &Path, windows: usize, now: Timestamp) -> anyhow::Result<View> {
    let state = daemon::read_state(&state_dir.join(STATE_FILE))?;
    let store = Store::open_read_only(&state_dir.join(DB_FILE))?;
    build(state, &store, windows, now)
}

pub fn build(state: State, store: &Store, windows: usize, now: Timestamp) -> anyhow::Result<View> {
    let limits = state
        .snapshot
        .as_ref()
        .map(|s| s.limits.clone())
        .unwrap_or_default();
    let end = limits
        .iter()
        .find(|l| l.kind == LimitKind::WeeklyAll)
        .and_then(|l| l.resets_at)
        .map(|t| t.round(jiff::Unit::Minute))
        .transpose()?
        .unwrap_or(now);
    let mut bounds = vec![end];
    for _ in 0..windows.max(1) {
        let last = *bounds.last().expect("not empty");
        bounds.push(last.checked_sub(WEEK)?);
    }
    bounds.reverse();
    // A weekly reset inside the current window (an early one, given back) starts a new window.
    let current_start = bounds[bounds.len() - 2];
    let early: Vec<Timestamp> = state
        .resets
        .get("weekly_all")
        .into_iter()
        .flatten()
        .filter(|r| r.kind == "weekly" && r.at > current_start && r.at < end)
        .map(|r| r.at)
        .collect();
    let last = bounds.pop().expect("not empty");
    bounds.extend(early);
    bounds.push(last);
    let from = bounds[0];

    let pricing = Pricing::from_state(&state);
    let value = |model: &str, b: &ProjectBucket| match pricing.scale {
        Some(s) => s * pricing.weights.weigh_at(model, &b.counts, b.minute),
        None => pricing.list.weigh(model, &b.counts),
    };
    let unit = if pricing.scale.is_some() {
        "percent"
    } else {
        "usd"
    };

    let buckets = store.project_buckets(from, now.min(end))?;
    let steps = (now.min(end).duration_since(from).as_secs() / STEP.as_secs()).max(0) as usize + 1;
    let mut series: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for b in &buckets {
        let i = (b.minute.duration_since(from).as_secs() / STEP.as_secs()) as usize;
        let v = series
            .entry(b.model.clone())
            .or_insert_with(|| vec![0.0; steps]);
        if let Some(slot) = v.get_mut(i) {
            *slot += value(&b.model, b);
        }
    }
    let mut models: Vec<ModelSeries> = series
        .into_iter()
        .map(|(id, values)| ModelSeries {
            name: display_name(&id),
            total: values.iter().sum(),
            id,
            values,
        })
        .collect();
    models.sort_by(|a, b| b.total.total_cmp(&a.total));
    let elsewhere = if unit == "percent" {
        bin_rises(&state.elsewhere, from, now.min(end), steps)
    } else {
        vec![0.0; steps]
    };

    let windows = bounds
        .windows(2)
        .map(|w| {
            let inside = || {
                buckets
                    .iter()
                    .filter(|b| b.minute >= w[0] && b.minute < w[1])
            };
            let shares = |key: &dyn Fn(&ProjectBucket) -> String| {
                let mut by: BTreeMap<String, (f64, u64)> = BTreeMap::new();
                for b in inside() {
                    let e = by.entry(key(b)).or_default();
                    e.0 += value(&b.model, b);
                    e.1 += b.counts.total();
                }
                let mut v: Vec<Share> = by
                    .into_iter()
                    .map(|(name, (value, tokens))| Share {
                        name,
                        value,
                        tokens,
                    })
                    .collect();
                v.sort_by(|a, b| b.value.total_cmp(&a.value));
                v
            };
            Window {
                start: w[0],
                end: w[1],
                projects: shares(&|b| project_name(b.project.as_deref())),
                models: shares(&|b| display_name(&b.model)),
            }
        })
        .collect();

    let mut readings = BTreeMap::new();
    for l in &limits {
        let rows = store.readings(&l.kind, l.model.as_deref(), from, now)?;
        readings.insert(
            limit_key(l),
            rows.into_iter()
                .map(|r| (r.fetched_at, r.limit.percent))
                .collect(),
        );
    }

    Ok(View {
        generated_at: now,
        state,
        history: History {
            from,
            to: end,
            step_seconds: STEP.as_secs(),
            unit,
            windows,
            models,
            elsewhere,
            readings,
        },
    })
}

/// `rises` spread evenly over their spans and binned into `steps` steps of [`STEP`] from `from`,
/// each rise clipped to `[from, upto]` and keeping its share of the span that is left. A rise
/// with no span goes whole to the step holding its end.
pub fn bin_rises(
    rises: &[ElsewhereRise],
    from: Timestamp,
    upto: Timestamp,
    steps: usize,
) -> Vec<f64> {
    let mut out = vec![0.0; steps];
    let step = STEP.as_secs();
    let (from_s, upto_s) = (from.as_second(), upto.as_second());
    for r in rises {
        let (a, b) = (r.from.as_second(), r.at.as_second());
        if b <= a {
            if (from_s..=upto_s).contains(&b)
                && let Some(slot) = out.get_mut(((b - from_s) / step) as usize)
            {
                *slot += r.percent;
            }
            continue;
        }
        let (lo, hi) = (a.max(from_s), b.min(upto_s));
        if lo >= hi {
            continue;
        }
        let per_second = r.percent / (b - a) as f64;
        let first = (lo - from_s) / step;
        let last = (hi - 1 - from_s) / step;
        for i in first..=last {
            let start = from_s + i * step;
            let overlap = hi.min(start + step) - lo.max(start);
            if let Some(slot) = out.get_mut(i as usize) {
                *slot += per_second * overlap as f64;
            }
        }
    }
    out
}

/// `claude-opus-5-5` → `Opus 5.5`; ids of another shape are kept.
pub fn display_name(id: &str) -> String {
    let Some(rest) = id.strip_prefix("claude-") else {
        return id.to_string();
    };
    let mut parts = rest.split('-');
    let Some(family) = parts.next() else {
        return id.to_string();
    };
    let version: Vec<&str> = parts.collect();
    if version.is_empty()
        || !version
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_digit()))
    {
        return id.to_string();
    }
    let mut name: String = family
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    name.push_str(&family[family.chars().next().map_or(0, char::len_utf8)..]);
    format!("{name} {}", version.join("."))
}

fn project_name(path: Option<&str>) -> String {
    match path {
        None | Some("") => UNKNOWN_PROJECT.into(),
        Some(p) => p.rsplit('/').next().unwrap_or(p).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names() {
        assert_eq!(display_name("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(display_name("claude-fable-5-2"), "Fable 5.2");
        assert_eq!(display_name("claude-haiku-5"), "Haiku 5");
        assert_eq!(display_name("<synthetic>"), "<synthetic>");
        assert_eq!(display_name("claude-opus-latest"), "claude-opus-latest");
    }

    fn t(s: i64) -> Timestamp {
        Timestamp::from_second(1_000_000 + s).unwrap()
    }

    fn rise(from: i64, at: i64, percent: f64) -> ElsewhereRise {
        ElsewhereRise {
            from: t(from),
            at: t(at),
            percent,
        }
    }

    fn close(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9, "{got:?} against {want:?}");
        }
    }

    #[test]
    fn a_rise_inside_one_step_lands_in_it() {
        let h = STEP.as_secs();
        let got = bin_rises(&[rise(h + 60, h + 600, 2.0)], t(0), t(4 * h), 5);
        close(&got, &[0.0, 2.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_rise_across_three_steps_splits_by_overlap() {
        let h = STEP.as_secs();
        // A quarter step into step 0, all of step 1, a quarter step into step 2.
        let (a, b) = (3 * h / 4, 2 * h + h / 4);
        let got = bin_rises(&[rise(a, b, 6.0)], t(0), t(4 * h), 5);
        close(&got, &[1.0, 4.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_rise_before_the_start_is_dropped_and_one_straddling_it_is_cut() {
        let h = STEP.as_secs();
        let before = rise(-3 * h, -h, 5.0);
        let straddle = rise(-h, h, 4.0);
        let got = bin_rises(&[before, straddle], t(0), t(2 * h), 3);
        close(&got, &[2.0, 0.0, 0.0]);
    }

    #[test]
    fn a_rise_after_the_end_is_cut_and_an_instant_one_goes_to_its_step() {
        let h = STEP.as_secs();
        let got = bin_rises(
            &[rise(h, 3 * h, 4.0), rise(h / 2, h / 2, 1.0)],
            t(0),
            t(2 * h),
            3,
        );
        close(&got, &[1.0, 2.0, 0.0]);
    }

    #[test]
    fn no_rises_is_all_zero() {
        close(&bin_rises(&[], t(0), t(100 * STEP.as_secs()), 4), &[0.0; 4]);
    }

    #[test]
    fn the_bins_sum_to_the_rises_inside_the_range() {
        let h = STEP.as_secs();
        let rises = [
            rise(10, 5 * h + 77, 3.0),
            rise(5 * h + 77, 6 * h, 1.5),
            rise(7 * h, 7 * h + 1, 0.25),
        ];
        let got: f64 = bin_rises(&rises, t(0), t(8 * h), 9).iter().sum();
        assert!((got - 4.75).abs() < 1e-9, "{got}");
    }

    #[test]
    fn project_names() {
        assert_eq!(project_name(None), UNKNOWN_PROJECT);
        assert_eq!(project_name(Some("")), UNKNOWN_PROJECT);
        assert_eq!(project_name(Some("/home/u/repos/claude")), "claude");
    }
}
