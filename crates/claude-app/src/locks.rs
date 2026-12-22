//! What the page shows of the hubs' locks: each machine's resources with their holders and
//! waiters, and its landings.

use claude_hub::protocol::{LockResource, LockRun, LocksInfo, ordinal};
use serde::Serialize;

/// A hold this long is marked as long (decision 5 of the `lockview` plan).
pub const LONG_MS: u64 = 10 * 60 * 1000;
/// The same for a `--build` hold, which legitimately runs longer.
pub const LONG_BUILD_MS: u64 = 30 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocksView {
    pub machines: Vec<MachineLocks>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MachineLocks {
    pub hub_id: String,
    pub machine: String,
    pub reachable: bool,
    /// None until the hub's first `Locks`.
    pub updated_ms: Option<u64>,
    pub resources: Vec<ResourceView>,
    pub landings: Vec<RunView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResourceView {
    /// As the hub sent it: `machine` or `need-<name>`.
    pub name: String,
    pub label: String,
    pub holders: Vec<RunView>,
    pub waiters: Vec<RunView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunView {
    pub pid: u32,
    pub repo: String,
    pub session: String,
    pub session_id: Option<String>,
    pub command: String,
    pub since_ms: u64,
    pub mode: Option<String>,
    /// Landings only.
    pub branch: Option<String>,
    pub step: Option<String>,
    /// Waiters in the hub's queue: the place, from 1, and its ordinal (`1st`).
    pub place: Option<u32>,
    pub place_text: Option<String>,
    /// A `--first` waiter.
    pub first: bool,
    /// In a group of builds that share a place.
    pub together: bool,
    /// Holders only: when the hold counts as long.
    pub long_at_ms: Option<u64>,
}

/// What one hub contributes.
pub struct HubLocks<'a> {
    pub hub_id: &'a str,
    pub machine: &'a str,
    pub reachable: bool,
    pub features: &'a [String],
    pub info: Option<&'a LocksInfo>,
}

fn label(name: &str) -> String {
    name.strip_prefix("need-").unwrap_or(name).to_string()
}

fn run_view(run: &LockRun, holder: bool) -> RunView {
    let long_at_ms = holder.then(|| {
        let limit = if run.mode.as_deref() == Some("build") {
            LONG_BUILD_MS
        } else {
            LONG_MS
        };
        run.since_ms + limit
    });
    RunView {
        pid: run.pid,
        repo: run.repo.clone(),
        session: run.session.clone(),
        session_id: run.session_id.clone(),
        command: run.command.clone(),
        since_ms: run.since_ms,
        mode: run.mode.clone(),
        place: run.place,
        place_text: run.place.map(ordinal),
        first: run.first,
        together: run.together,
        branch: None,
        step: None,
        long_at_ms,
    }
}

fn resource_view(r: &LockResource) -> ResourceView {
    ResourceView {
        name: r.name.clone(),
        label: label(&r.name),
        holders: r.holders.iter().map(|h| run_view(h, true)).collect(),
        waiters: r.waiters.iter().map(|w| run_view(w, false)).collect(),
    }
}

fn machine_view(h: &HubLocks<'_>) -> MachineLocks {
    let landings = h.info.map_or_else(Vec::new, |i| {
        i.landings
            .iter()
            .map(|l| RunView {
                pid: l.pid,
                repo: l.repo.clone(),
                session: l.session.clone(),
                session_id: l.session_id.clone(),
                command: l.command.clone(),
                since_ms: l.since_ms,
                mode: None,
                place: None,
                place_text: None,
                first: false,
                together: false,
                branch: Some(l.branch.clone()),
                step: Some(l.step.clone()),
                long_at_ms: None,
            })
            .collect()
    });
    MachineLocks {
        hub_id: h.hub_id.to_string(),
        machine: h.machine.to_string(),
        reachable: h.reachable,
        updated_ms: h.info.map(|i| i.updated_ms),
        resources: h.info.map_or_else(Vec::new, |i| {
            i.resources.iter().map(resource_view).collect()
        }),
        landings,
    }
}

/// The hubs that report locks, by machine then hub id.
pub fn view(list: &[HubLocks<'_>]) -> LocksView {
    let mut machines: Vec<MachineLocks> = list
        .iter()
        .filter(|h| h.features.iter().any(|f| f == "locks"))
        .map(machine_view)
        .collect();
    machines.sort_by(|a, b| a.machine.cmp(&b.machine).then(a.hub_id.cmp(&b.hub_id)));
    LocksView { machines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_hub::protocol::LandingRun;

    fn run(pid: u32, mode: Option<&str>) -> LockRun {
        LockRun {
            pid,
            repo: "claude".into(),
            session: "s".into(),
            session_id: None,
            command: "cargo".into(),
            since_ms: 1000,
            mode: mode.map(str::to_string),
            place: None,
            first: false,
            together: false,
        }
    }

    fn info(resources: Vec<LockResource>, landings: Vec<LandingRun>) -> LocksInfo {
        LocksInfo {
            machine: "m".into(),
            resources,
            landings,
            updated_ms: 7,
        }
    }

    fn feats(on: bool) -> Vec<String> {
        if on { vec!["locks".into()] } else { vec![] }
    }

    #[test]
    fn long_thresholds() {
        let resource = |name: &str, mode| LockResource {
            name: name.into(),
            holders: vec![run(1, mode)],
            waiters: vec![run(2, Some("build"))],
        };
        let i = info(
            vec![
                resource("machine", Some("build")),
                resource("machine", Some("quiet")),
                resource("machine", Some("load")),
                resource("machine", None),
                resource("need-note20", None),
            ],
            vec![LandingRun {
                pid: 3,
                repo: "claude".into(),
                session: "s".into(),
                session_id: None,
                command: "land".into(),
                since_ms: 5,
                branch: "b".into(),
                step: "check".into(),
            }],
        );
        let f = feats(true);
        let v = view(&[HubLocks {
            hub_id: "h",
            machine: "m",
            reachable: true,
            features: &f,
            info: Some(&i),
        }]);
        let m = &v.machines[0];
        let longs: Vec<_> = m
            .resources
            .iter()
            .map(|r| r.holders[0].long_at_ms)
            .collect();
        assert_eq!(
            longs,
            vec![
                Some(1000 + LONG_BUILD_MS),
                Some(1000 + LONG_MS),
                Some(1000 + LONG_MS),
                Some(1000 + LONG_MS),
                Some(1000 + LONG_MS),
            ]
        );
        assert!(
            m.resources
                .iter()
                .all(|r| r.waiters[0].long_at_ms.is_none())
        );
        assert_eq!(m.landings[0].long_at_ms, None);
        assert_eq!(m.landings[0].branch.as_deref(), Some("b"));
        assert_eq!(m.landings[0].step.as_deref(), Some("check"));
        assert_eq!(m.resources[0].holders[0].branch, None);
        assert_eq!(m.resources[0].label, "machine");
        assert_eq!(m.resources[4].label, "note20");
        assert_eq!(m.resources[4].name, "need-note20");
    }

    #[test]
    fn places_and_flags_are_carried_and_ordinals_spelled() {
        let waiter = |pid, place, first, together| LockRun {
            place,
            first,
            together,
            ..run(pid, None)
        };
        let i = info(
            vec![LockResource {
                name: "machine".into(),
                holders: vec![],
                waiters: vec![
                    waiter(1, Some(1), true, false),
                    waiter(2, Some(2), false, true),
                    waiter(3, Some(11), false, true),
                    waiter(4, None, false, false),
                ],
            }],
            vec![],
        );
        let f = feats(true);
        let v = view(&[HubLocks {
            hub_id: "h",
            machine: "m",
            reachable: true,
            features: &f,
            info: Some(&i),
        }]);
        let w = &v.machines[0].resources[0].waiters;
        let got: Vec<_> = w
            .iter()
            .map(|r| (r.place, r.place_text.as_deref(), r.first, r.together))
            .collect();
        assert_eq!(
            got,
            [
                (Some(1), Some("1st"), true, false),
                (Some(2), Some("2nd"), false, true),
                (Some(11), Some("11th"), false, true),
                (None, None, false, false),
            ]
        );
    }

    #[test]
    fn feature_filter_order_and_no_reading() {
        let yes = feats(true);
        let no = feats(false);
        let i = info(vec![], vec![]);
        let v = view(&[
            HubLocks {
                hub_id: "z",
                machine: "a",
                reachable: false,
                features: &yes,
                info: None,
            },
            HubLocks {
                hub_id: "y",
                machine: "b",
                reachable: true,
                features: &no,
                info: Some(&i),
            },
            HubLocks {
                hub_id: "x",
                machine: "a",
                reachable: true,
                features: &yes,
                info: Some(&i),
            },
        ]);
        let ids: Vec<_> = v.machines.iter().map(|m| m.hub_id.as_str()).collect();
        assert_eq!(ids, ["x", "z"]);
        let z = &v.machines[1];
        assert!(!z.reachable);
        assert_eq!(z.updated_ms, None);
        assert!(z.resources.is_empty() && z.landings.is_empty());
        assert_eq!(v.machines[0].updated_ms, Some(7));
    }
}
