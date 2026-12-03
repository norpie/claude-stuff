//! Plan usage from the hubs: each hub's last `UsageInfo`, and which readings the page shows. Hubs
//! usually report the same account, so the freshest reading is shown once; readings with another
//! weekly reset time are another account and are shown beside it.

use claude_hub::protocol::UsageInfo;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::Value;

/// Readings whose weekly resets are this close are the same account's (the API's reset time
/// jitters by under a second between readings).
const SAME_RESET_MS: i64 = 10 * 60 * 1000;

/// A hub's last usage message, with the times that decide what is shown read out of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub info: UsageInfo,
    /// When the daemon read the API (`state.fetched_at`).
    fetched_ms: Option<i64>,
    /// When the weekly limit of all models resets.
    resets_ms: Option<i64>,
}

impl Reading {
    pub fn new(info: UsageInfo) -> Reading {
        let state = info.view.as_ref().map(|v| &v["state"]);
        let fetched_ms = state.and_then(|s| millis(&s["fetched_at"]));
        let resets_ms = state.and_then(|s| {
            s["snapshot"]["limits"]
                .as_array()?
                .iter()
                .find(|l| l["kind"] == "weekly_all")
                .and_then(|l| millis(&l["resets_at"]))
        });
        Reading {
            fetched_ms,
            resets_ms,
            info,
        }
    }

    fn available(&self) -> bool {
        self.info.available && self.info.view.is_some()
    }

    /// Later is fresher: the API reading's time, then when the hub read it.
    fn freshness(&self) -> (Option<i64>, u64) {
        (self.fetched_ms, self.info.updated_ms)
    }
}

fn millis(v: &Value) -> Option<i64> {
    let t: Timestamp = v.as_str()?.parse().ok()?;
    Some(t.as_millisecond())
}

/// What a hub's reading is to the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Its reading is shown.
    Shown,
    /// The same account as a shown reading, read earlier.
    Older,
    /// Its weekly window has ended while another hub's hasn't.
    Ended,
    /// The hub says it has no usage (`reason`).
    Unavailable,
    /// Nothing heard yet: not connected since it started, or a hub from before usage.
    Unheard,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageEntry {
    pub hub_id: String,
    pub machine: String,
    pub role: Role,
    /// The index in `UsageView::shown` of the reading this one is shown as.
    pub shown: Option<usize>,
    pub reason: Option<String>,
    pub updated_ms: Option<u64>,
    pub fetched_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub hub_id: String,
    pub machine: String,
    /// The desktop usage window's payload, as the hub sent it.
    pub view: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsageView {
    /// One per hub, in the order given.
    pub entries: Vec<UsageEntry>,
    /// One per account, the freshest first.
    pub shown: Vec<Shown>,
}

/// A hub as [`choose`] takes it.
pub struct HubUsage<'a> {
    pub hub_id: &'a str,
    pub machine: &'a str,
    pub reading: Option<&'a Reading>,
}

/// Picks the readings to show at `now_ms`: the freshest per account.
pub fn choose(hubs: &[HubUsage<'_>], now_ms: i64) -> UsageView {
    let mut order: Vec<usize> = (0..hubs.len())
        .filter(|&i| hubs[i].reading.is_some_and(Reading::available))
        .collect();
    let reading = |i: usize| hubs[i].reading.expect("filtered on a reading");
    order.sort_by_key(|&i| std::cmp::Reverse(reading(i).freshness()));

    // Groups of hub indices, the freshest group (by its first reading) first.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut unknown = Vec::new();
    for &i in &order {
        let Some(resets) = reading(i).resets_ms else {
            unknown.push(i);
            continue;
        };
        let near = |&j: &usize| {
            reading(j)
                .resets_ms
                .is_some_and(|r| (r - resets).abs() <= SAME_RESET_MS)
        };
        match groups.iter_mut().find(|g| g.first().is_some_and(near)) {
            Some(group) => group.push(i),
            None => groups.push(vec![i]),
        }
    }
    let ended = |g: &Vec<usize>| reading(g[0]).resets_ms.is_some_and(|r| r <= now_ms);
    if groups.iter().any(|g| !ended(g)) {
        groups.retain(|g| !ended(g));
    }
    // A reading without a weekly limit can't be told apart: it is shown only when nothing else is.
    match groups.first_mut() {
        Some(first) => first.extend(unknown),
        None if !unknown.is_empty() => {
            unknown.sort_by_key(|&i| std::cmp::Reverse(reading(i).freshness()));
            groups.push(unknown);
        }
        None => {}
    }

    let mut entries: Vec<UsageEntry> = hubs
        .iter()
        .map(|h| UsageEntry {
            hub_id: h.hub_id.to_string(),
            machine: h.machine.to_string(),
            role: match h.reading {
                None => Role::Unheard,
                Some(r) if !r.available() => Role::Unavailable,
                Some(_) => Role::Ended,
            },
            shown: None,
            reason: h.reading.and_then(|r| r.info.reason.clone()),
            updated_ms: h.reading.map(|r| r.info.updated_ms),
            fetched_ms: h.reading.and_then(|r| r.fetched_ms),
        })
        .collect();
    let mut shown = Vec::new();
    for (n, group) in groups.iter().enumerate() {
        for (k, &i) in group.iter().enumerate() {
            entries[i].role = if k == 0 { Role::Shown } else { Role::Older };
            entries[i].shown = Some(n);
        }
        let first = group[0];
        shown.push(Shown {
            hub_id: hubs[first].hub_id.to_string(),
            machine: hubs[first].machine.to_string(),
            view: reading(first).info.view.clone().expect("available"),
        });
    }
    UsageView { entries, shown }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const H: i64 = 3_600_000;
    const NOW: i64 = 1_800_000_000_000;

    fn iso(ms: i64) -> String {
        Timestamp::from_millisecond(ms).unwrap().to_string()
    }

    fn reading(fetched: i64, resets: i64, percent: f64, updated_ms: u64) -> Reading {
        Reading::new(UsageInfo {
            available: true,
            view: Some(json!({
                "generated_at": iso(fetched),
                "state": {
                    "fetched_at": iso(fetched),
                    "snapshot": {"limits": [
                        {"kind": "weekly_all", "percent": percent, "resets_at": iso(resets)},
                    ]},
                },
                "history": {},
            })),
            reason: None,
            updated_ms,
        })
    }

    fn unavailable(reason: &str) -> Reading {
        Reading::new(UsageInfo {
            available: false,
            view: None,
            reason: Some(reason.into()),
            updated_ms: 5,
        })
    }

    fn hubs<'a>(list: &'a [(&'a str, Option<&'a Reading>)]) -> Vec<HubUsage<'a>> {
        list.iter()
            .map(|(id, r)| HubUsage {
                hub_id: id,
                machine: id,
                reading: *r,
            })
            .collect()
    }

    fn percent(s: &Shown) -> f64 {
        s.view["state"]["snapshot"]["limits"][0]["percent"]
            .as_f64()
            .unwrap()
    }

    fn roles(v: &UsageView) -> Vec<(Role, Option<usize>)> {
        v.entries.iter().map(|e| (e.role, e.shown)).collect()
    }

    #[test]
    fn the_times_are_read_from_the_view() {
        let r = reading(NOW - H, NOW + 50 * H, 20.0, 1);
        assert_eq!(r.fetched_ms, Some(NOW - H));
        assert_eq!(r.resets_ms, Some(NOW + 50 * H));
        // The daemon's own format, with nanoseconds.
        let r = Reading::new(UsageInfo {
            available: true,
            view: Some(json!({"state": {
                "fetched_at": "2026-12-03T20:53:21.732791583Z",
                "snapshot": {"limits": [
                    {"kind": "weekly_scoped", "resets_at": "2026-12-01T00:00:00Z"},
                    {"kind": "weekly_all", "resets_at": "2026-12-09T22:59:59.637514Z"},
                ]},
            }})),
            reason: None,
            updated_ms: 1,
        });
        assert_eq!(r.fetched_ms, Some(1_796_331_201_732));
        assert_eq!(r.resets_ms, Some(1_796_857_199_637));
    }

    #[test]
    fn the_same_account_on_several_hubs_is_shown_once_from_the_freshest() {
        let resets = NOW + 50 * H;
        let old = reading(NOW - 10 * 60_000, resets, 18.0, 9);
        let fresh = reading(NOW - 60_000, resets + 400, 20.0, 1);
        let view = choose(
            &hubs(&[("a", Some(&old)), ("b", Some(&fresh)), ("c", None)]),
            NOW,
        );
        assert_eq!(view.shown.len(), 1);
        assert_eq!(view.shown[0].hub_id, "b");
        assert_eq!(percent(&view.shown[0]), 20.0);
        assert_eq!(
            roles(&view),
            [
                (Role::Older, Some(0)),
                (Role::Shown, Some(0)),
                (Role::Unheard, None)
            ]
        );
    }

    #[test]
    fn the_hubs_read_time_breaks_a_tie() {
        let resets = NOW + 50 * H;
        let a = reading(NOW - 60_000, resets, 20.0, 100);
        let b = reading(NOW - 60_000, resets, 21.0, 200);
        let view = choose(&hubs(&[("a", Some(&a)), ("b", Some(&b))]), NOW);
        assert_eq!(view.shown[0].hub_id, "b");
    }

    #[test]
    fn another_reset_time_is_another_account_shown_beside() {
        let a = reading(NOW - 60_000, NOW + 50 * H, 20.0, 1);
        let b = reading(NOW - 5 * 60_000, NOW + 20 * H, 70.0, 1);
        let view = choose(&hubs(&[("a", Some(&b)), ("b", Some(&a))]), NOW);
        assert_eq!(
            view.shown.iter().map(percent).collect::<Vec<_>>(),
            [20.0, 70.0]
        );
        assert_eq!(
            roles(&view),
            [(Role::Shown, Some(1)), (Role::Shown, Some(0))]
        );
    }

    #[test]
    fn a_reading_from_an_ended_window_gives_way_to_a_current_one() {
        let ended = reading(NOW - 30 * H, NOW - H, 95.0, 1);
        let current = reading(NOW - 60_000, NOW + 167 * H, 2.0, 1);
        let view = choose(&hubs(&[("a", Some(&ended)), ("b", Some(&current))]), NOW);
        assert_eq!(view.shown.len(), 1);
        assert_eq!(percent(&view.shown[0]), 2.0);
        assert_eq!(roles(&view), [(Role::Ended, None), (Role::Shown, Some(0))]);
        // Alone, it is still shown: it is the best there is.
        let view = choose(&hubs(&[("a", Some(&ended))]), NOW);
        assert_eq!(roles(&view), [(Role::Shown, Some(0))]);
    }

    #[test]
    fn unavailable_hubs_say_why_and_never_hide_a_reading() {
        let off = unavailable("off");
        let none = unavailable("no_daemon");
        let view = choose(&hubs(&[("a", Some(&off)), ("b", Some(&none))]), NOW);
        assert!(view.shown.is_empty());
        assert_eq!(
            view.entries
                .iter()
                .map(|e| (e.role, e.reason.as_deref()))
                .collect::<Vec<_>>(),
            [
                (Role::Unavailable, Some("off")),
                (Role::Unavailable, Some("no_daemon"))
            ]
        );
        let ok = reading(NOW - 60_000, NOW + H, 40.0, 1);
        let view = choose(&hubs(&[("a", Some(&none)), ("b", Some(&ok))]), NOW);
        assert_eq!(
            roles(&view),
            [(Role::Unavailable, None), (Role::Shown, Some(0))]
        );
    }

    #[test]
    fn a_reading_without_a_weekly_limit_joins_the_freshest_account() {
        let bare = Reading::new(UsageInfo {
            available: true,
            view: Some(json!({"state": {"fetched_at": iso(NOW), "snapshot": null}})),
            reason: None,
            updated_ms: 1,
        });
        let ok = reading(NOW - 60_000, NOW + H, 40.0, 1);
        let view = choose(&hubs(&[("a", Some(&bare)), ("b", Some(&ok))]), NOW);
        assert_eq!(
            roles(&view),
            [(Role::Older, Some(0)), (Role::Shown, Some(0))]
        );
        let view = choose(&hubs(&[("a", Some(&bare))]), NOW);
        assert_eq!(roles(&view), [(Role::Shown, Some(0))]);
    }
}
