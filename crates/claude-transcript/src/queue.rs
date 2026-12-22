//! The review queue of every paired hub, merged into the one list the page draws.
//!
//! Each hub's items come from `ServerMsg::Queue` and `QueueChanged`. What this app sent and the hub
//! hasn't answered applies to the view at once; the hub's refusals stay on the item.

use std::collections::{BTreeMap, BTreeSet};

use claude_hub::protocol::{QueueFile, QueueItem, QueueKind, QueueMark, ServerMsg};
use serde::Serialize;

/// The hub keeps cleared items this long; history shows no older ones.
const HISTORY_MS: u64 = 48 * 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Mark(QueueMark, u64),
    Answer,
}

/// One hub's queue and what this app has in flight on it.
#[derive(Debug, Clone, Default)]
pub struct HubQueue {
    items: BTreeMap<String, QueueItem>,
    last_opened_ms: Option<u64>,
    pending: BTreeMap<String, Pending>,
    /// Items whose pending mark or answer the hub accepted. The hub sends its result before the
    /// change that carries the effect, so the pending one stays until that change comes.
    accepted: BTreeSet<String>,
    refused: BTreeMap<String, String>,
    loaded: bool,
}

impl HubQueue {
    /// Whether a `Queue` message has arrived.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Applies a message from the hub; true when the view may have changed.
    pub fn apply(&mut self, msg: &ServerMsg) -> bool {
        match msg {
            ServerMsg::Queue(list) => {
                self.loaded = true;
                let mut old = std::mem::take(&mut self.items);
                for item in &list.items {
                    if old.remove(&item.id).as_ref() != Some(item) {
                        self.refused.remove(&item.id);
                    }
                    self.settle(&item.id);
                    self.items.insert(item.id.clone(), item.clone());
                }
                for id in old.keys() {
                    self.forget(id);
                }
                self.last_opened_ms = list.last_opened_ms;
                true
            }
            ServerMsg::QueueChanged {
                items,
                removed,
                last_opened_ms,
            } => {
                for item in items {
                    if self.items.get(&item.id) != Some(item) {
                        self.refused.remove(&item.id);
                    }
                    self.settle(&item.id);
                    self.items.insert(item.id.clone(), item.clone());
                }
                for id in removed {
                    self.items.remove(id);
                    self.forget(id);
                }
                self.last_opened_ms = *last_opened_ms;
                true
            }
            ServerMsg::QueueResult {
                item_id,
                accepted,
                reason,
                ..
            } => {
                if *accepted {
                    if self.pending.contains_key(item_id) {
                        self.accepted.insert(item_id.clone());
                    }
                    self.refused.remove(item_id);
                } else {
                    self.pending.remove(item_id);
                    self.accepted.remove(item_id);
                    self.refused.insert(
                        item_id.clone(),
                        reason.clone().unwrap_or_else(|| "refused".into()),
                    );
                }
                true
            }
            _ => false,
        }
    }

    fn forget(&mut self, id: &str) {
        self.pending.remove(id);
        self.accepted.remove(id);
        self.refused.remove(id);
    }

    fn settle(&mut self, id: &str) {
        if self.accepted.remove(id) {
            self.pending.remove(id);
        }
    }

    /// A mark is on its way to the hub.
    pub fn sending_mark(&mut self, item_id: &str, mark: QueueMark, now_ms: u64) {
        self.refused.remove(item_id);
        self.accepted.remove(item_id);
        self.pending
            .insert(item_id.into(), Pending::Mark(mark, now_ms));
    }

    /// An answer is on its way to the hub. Its text isn't kept: the hub's change shows it.
    pub fn sending_answer(&mut self, item_id: &str) {
        self.refused.remove(item_id);
        self.accepted.remove(item_id);
        self.pending.insert(item_id.into(), Pending::Answer);
    }

    /// The connection dropped: what was in flight gets no result.
    pub fn connection_lost(&mut self) {
        self.pending.clear();
        self.accepted.clear();
    }

    /// The file at `index` of the item, as the hub last sent it.
    pub fn file(&self, item_id: &str, index: u32) -> Option<QueueFile> {
        self.items.get(item_id)?.files.get(index as usize).cloned()
    }

    pub fn has_item(&self, item_id: &str) -> bool {
        self.items.contains_key(item_id)
    }
}

/// An item as the page draws it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemView {
    #[serde(flatten)]
    pub item: QueueItem,
    pub hub_id: String,
    /// The hub's machine, which may differ from `item.machine` (the poster's).
    pub hub_machine: String,
    /// The project's name, one for the project across hubs.
    pub project_name: String,
    pub can_answer: bool,
    /// `seen`, `back`, `done` or `answer`, while this app waits for the hub.
    pub pending: Option<&'static str>,
    pub refused: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct QueueView {
    /// Not yet seen, oldest first.
    pub unseen: Vec<ItemView>,
    /// Actions seen and not done, the earliest seen first.
    pub open: Vec<ItemView>,
    /// Cleared within 48 hours, the newest first.
    pub history: Vec<ItemView>,
    /// The user's latest look at the queue, on any hub.
    pub last_opened_ms: Option<u64>,
}

/// One hub as `view` reads it.
pub struct QueueSource<'a> {
    pub hub_id: &'a str,
    pub machine: &'a str,
    pub connected: bool,
    /// From `HubBoard::live_projects`.
    pub live_projects: &'a BTreeSet<String>,
    pub queue: &'a HubQueue,
}

/// The item as it will be once the hub has taken what this app sent.
fn with_pending(mut item: QueueItem, pending: Option<Pending>) -> QueueItem {
    let Some(Pending::Mark(mark, at)) = pending else {
        return item;
    };
    match mark {
        QueueMark::Seen if item.seen_ms.is_none() && item.cleared_ms.is_none() => {
            item.seen_ms = Some(at);
            if item.kind != QueueKind::Action {
                item.cleared_ms = Some(at);
            }
        }
        QueueMark::Back => item.order_ms = at,
        QueueMark::Done if item.cleared_ms.is_none() => {
            item.done_ms = Some(at);
            item.cleared_ms = Some(at);
        }
        _ => {}
    }
    item
}

pub fn view(hubs: &[QueueSource<'_>], now_ms: u64) -> QueueView {
    let mut names: BTreeMap<&str, (u64, &str)> = BTreeMap::new();
    for hub in hubs {
        for item in hub.queue.items.values() {
            let known = names.get(item.project.id.as_str()).map(|n| n.0);
            if known.is_none_or(|u| item.updated_ms > u) {
                names.insert(&item.project.id, (item.updated_ms, &item.project.name));
            }
        }
    }

    let mut out = QueueView::default();
    for hub in hubs {
        let queue = hub.queue;
        out.last_opened_ms = out.last_opened_ms.max(queue.last_opened_ms);
        for (id, raw) in &queue.items {
            let pending = queue.pending.get(id).copied();
            let item = with_pending(raw.clone(), pending);
            let can_answer = hub.connected
                && item.kind == QueueKind::Decision
                && hub.live_projects.contains(&item.project.id);
            let project_name = names
                .get(item.project.id.as_str())
                .map_or_else(|| item.project.name.clone(), |n| n.1.to_string());
            let view = ItemView {
                hub_id: hub.hub_id.into(),
                hub_machine: hub.machine.into(),
                project_name,
                can_answer,
                pending: pending.map(|p| match p {
                    Pending::Mark(QueueMark::Seen, _) => "seen",
                    Pending::Mark(QueueMark::Back, _) => "back",
                    Pending::Mark(QueueMark::Done, _) => "done",
                    Pending::Answer => "answer",
                }),
                refused: queue.refused.get(id).map(|r| format!("refused: {r}")),
                item,
            };
            let item = &view.item;
            match (item.cleared_ms, item.seen_ms) {
                (Some(cleared), _) => {
                    if now_ms.saturating_sub(cleared) <= HISTORY_MS {
                        out.history.push(view);
                    }
                }
                (None, None) => out.unseen.push(view),
                (None, Some(_)) if item.kind == QueueKind::Action => out.open.push(view),
                (None, Some(_)) => {}
            }
        }
    }
    out.unseen.sort_by(|a, b| {
        (a.item.order_ms, &a.hub_id, &a.item.id).cmp(&(b.item.order_ms, &b.hub_id, &b.item.id))
    });
    out.open.sort_by(|a, b| {
        (a.item.seen_ms, &a.hub_id, &a.item.id).cmp(&(b.item.seen_ms, &b.hub_id, &b.item.id))
    });
    out.history.sort_by(|a, b| {
        (b.item.cleared_ms, &a.hub_id, &a.item.id).cmp(&(a.item.cleared_ms, &b.hub_id, &b.item.id))
    });
    out
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{QueueList, QueueProject};

    use super::*;

    fn item(id: &str, kind: QueueKind, project: &str, order: u64) -> QueueItem {
        QueueItem {
            files: vec![],
            id: id.into(),
            project: QueueProject {
                id: project.into(),
                name: project.rsplit('/').next().unwrap().into(),
                path: format!("/w/{project}"),
            },
            key: id.into(),
            kind,
            title: format!("title {id}"),
            lines: Vec::new(),
            new_lines: Vec::new(),
            links: Vec::new(),
            default: None,
            options: Vec::new(),
            session_id: "s1".into(),
            machine: "m".into(),
            posted_ms: order,
            updated_ms: order,
            updates: 1,
            order_ms: order,
            seen_ms: None,
            done_ms: None,
            done_by: None,
            answer: None,
            cleared_ms: None,
        }
    }

    fn snapshot(items: Vec<QueueItem>, opened: Option<u64>) -> ServerMsg {
        ServerMsg::Queue(QueueList {
            items,
            last_opened_ms: opened,
        })
    }

    fn queue(items: Vec<QueueItem>) -> HubQueue {
        let mut q = HubQueue::default();
        q.apply(&snapshot(items, None));
        q
    }

    fn one(q: &HubQueue, live: &BTreeSet<String>, connected: bool, now: u64) -> QueueView {
        view(
            &[QueueSource {
                hub_id: "h1",
                machine: "jupiter",
                connected,
                live_projects: live,
                queue: q,
            }],
            now,
        )
    }

    fn ids(items: &[ItemView]) -> Vec<&str> {
        items.iter().map(|i| i.item.id.as_str()).collect()
    }

    fn result(id: &str, accepted: bool, reason: Option<&str>) -> ServerMsg {
        ServerMsg::QueueResult {
            item_id: id.into(),
            accepted,
            reason: reason.map(Into::into),
            session_id: None,
        }
    }

    const NOW: u64 = 1_000_000_000;

    #[test]
    fn snapshot_then_changes() {
        let mut q = HubQueue::default();
        assert!(q.apply(&snapshot(
            vec![
                item("a", QueueKind::Done, "g/r", 1),
                item("b", QueueKind::Done, "g/r", 2)
            ],
            Some(5)
        )));
        let none = BTreeSet::new();
        let v = one(&q, &none, true, NOW);
        assert_eq!(ids(&v.unseen), ["a", "b"]);
        assert_eq!(v.last_opened_ms, Some(5));

        let mut a = item("a", QueueKind::Done, "g/r", 1);
        a.title = "new title".into();
        assert!(q.apply(&ServerMsg::QueueChanged {
            items: vec![a, item("c", QueueKind::Done, "g/r", 3)],
            removed: vec!["b".into()],
            last_opened_ms: Some(9),
        }));
        let v = one(&q, &none, true, NOW);
        assert_eq!(ids(&v.unseen), ["a", "c"]);
        assert_eq!(v.unseen[0].item.title, "new title");
        assert_eq!(v.last_opened_ms, Some(9));
        assert!(!q.apply(&ServerMsg::Watching {
            session_ids: Vec::new()
        }));
    }

    #[test]
    fn hubs_merge_by_order_and_project_name() {
        let mut a = item("a", QueueKind::Done, "g/r", 5);
        a.project.name = "old name".into();
        let mut b = item("b", QueueKind::Done, "g/r", 3);
        b.project.name = "new name".into();
        b.updated_ms = 50;
        let qa = queue(vec![a, item("c", QueueKind::Done, "g/other", 9)]);
        let qb = queue(vec![b]);
        let none = BTreeSet::new();
        let v = view(
            &[
                QueueSource {
                    hub_id: "h1",
                    machine: "jupiter",
                    connected: true,
                    live_projects: &none,
                    queue: &qa,
                },
                QueueSource {
                    hub_id: "h2",
                    machine: "mars",
                    connected: true,
                    live_projects: &none,
                    queue: &qb,
                },
            ],
            NOW,
        );
        assert_eq!(ids(&v.unseen), ["b", "a", "c"]);
        assert_eq!(v.unseen[0].hub_id, "h2");
        assert_eq!(v.unseen[0].hub_machine, "mars");
        assert_eq!(v.unseen[0].project_name, "new name");
        assert_eq!(v.unseen[1].project_name, "new name");
        assert_eq!(v.unseen[2].project_name, "other");
    }

    #[test]
    fn three_lists() {
        let mut seen_action = item("act", QueueKind::Action, "g/r", 2);
        seen_action.seen_ms = Some(100);
        let mut done_action = item("done", QueueKind::Action, "g/r", 3);
        done_action.seen_ms = Some(50);
        done_action.done_ms = Some(NOW - 10);
        done_action.cleared_ms = Some(NOW - 10);
        let mut seen_note = item("note", QueueKind::Done, "g/r", 4);
        seen_note.seen_ms = Some(NOW - 20);
        seen_note.cleared_ms = Some(NOW - 20);
        let mut old = item("old", QueueKind::Done, "g/r", 5);
        old.cleared_ms = Some(NOW - HISTORY_MS - 1);
        let mut edge = item("edge", QueueKind::Done, "g/r", 6);
        edge.cleared_ms = Some(NOW - HISTORY_MS);
        let mut early = item("early", QueueKind::Action, "g/r", 7);
        early.seen_ms = Some(40);
        let q = queue(vec![
            item("new", QueueKind::Problem, "g/r", 1),
            seen_action,
            done_action,
            seen_note,
            old,
            edge,
            early,
        ]);
        let v = one(&q, &BTreeSet::new(), true, NOW);
        assert_eq!(ids(&v.unseen), ["new"]);
        assert_eq!(ids(&v.open), ["early", "act"]);
        assert_eq!(ids(&v.history), ["done", "note", "edge"]);
    }

    #[test]
    fn marks_in_flight() {
        let mut q = queue(vec![
            item("n", QueueKind::Done, "g/r", 1),
            item("a", QueueKind::Action, "g/r", 2),
            item("b", QueueKind::Done, "g/r", 3),
        ]);
        let none = BTreeSet::new();
        q.sending_mark("n", QueueMark::Seen, 500);
        q.sending_mark("a", QueueMark::Seen, 501);
        q.sending_mark("b", QueueMark::Back, 502);
        let v = one(&q, &none, true, 600);
        assert_eq!(ids(&v.unseen), ["b"]);
        assert_eq!(v.unseen[0].item.order_ms, 502);
        assert_eq!(v.unseen[0].pending, Some("back"));
        assert_eq!(ids(&v.open), ["a"]);
        assert_eq!(ids(&v.history), ["n"]);
        assert_eq!(v.history[0].pending, Some("seen"));

        q.sending_mark("a", QueueMark::Done, 510);
        let v = one(&q, &none, true, 600);
        assert!(v.open.is_empty());
        assert_eq!(ids(&v.history), ["a", "n"]);

        // The hub's result comes before its change: the mark holds until the change.
        q.apply(&result("n", true, None));
        let v = one(&q, &none, true, 600);
        assert_eq!(ids(&v.history), ["a", "n"]);
        assert_eq!(v.history[1].pending, Some("seen"));
        let mut seen = item("n", QueueKind::Done, "g/r", 1);
        seen.seen_ms = Some(505);
        seen.cleared_ms = Some(505);
        q.apply(&ServerMsg::QueueChanged {
            items: vec![seen],
            removed: Vec::new(),
            last_opened_ms: None,
        });
        let v = one(&q, &none, true, 600);
        assert_eq!(ids(&v.history), ["a", "n"]);
        assert_eq!(v.history[1].pending, None);
        assert_eq!(v.history[1].item.seen_ms, Some(505));

        q.connection_lost();
        let v = one(&q, &none, true, 600);
        assert_eq!(ids(&v.unseen), ["a", "b"]);
        assert!(v.unseen.iter().all(|i| i.pending.is_none()));
    }

    #[test]
    fn refusal_stays_until_the_item_changes() {
        let mut q = queue(vec![item("a", QueueKind::Done, "g/r", 1)]);
        let none = BTreeSet::new();
        q.sending_mark("a", QueueMark::Done, 5);
        q.apply(&result("a", false, Some("not_action")));
        let v = one(&q, &none, true, 10);
        assert_eq!(ids(&v.unseen), ["a"]);
        assert_eq!(v.unseen[0].pending, None);
        assert_eq!(v.unseen[0].refused.as_deref(), Some("refused: not_action"));

        q.apply(&snapshot(vec![item("a", QueueKind::Done, "g/r", 1)], None));
        assert!(one(&q, &none, true, 10).unseen[0].refused.is_some());

        let mut changed = item("a", QueueKind::Done, "g/r", 1);
        changed.updates = 2;
        q.apply(&ServerMsg::QueueChanged {
            items: vec![changed],
            removed: Vec::new(),
            last_opened_ms: None,
        });
        assert!(one(&q, &none, true, 10).unseen[0].refused.is_none());
    }

    #[test]
    fn answers() {
        let mut q = queue(vec![item("d", QueueKind::Decision, "g/r", 1)]);
        let live = BTreeSet::from(["g/r".to_string()]);
        q.sending_answer("d");
        let v = one(&q, &live, true, 10);
        assert_eq!(v.unseen[0].pending, Some("answer"));

        q.apply(&result("d", true, None));
        let v = one(&q, &live, true, 10);
        assert_eq!(v.unseen[0].pending, Some("answer"));
        assert_eq!(v.unseen[0].refused, None);

        let mut answered = item("d", QueueKind::Decision, "g/r", 1);
        answered.updates = 2;
        q.apply(&snapshot(vec![answered], None));
        let v = one(&q, &live, true, 10);
        assert_eq!(v.unseen[0].pending, None);

        q.sending_answer("d");
        q.apply(&result("d", false, Some("no_session")));
        let v = one(&q, &live, true, 10);
        assert_eq!(v.unseen[0].pending, None);
        assert_eq!(v.unseen[0].refused.as_deref(), Some("refused: no_session"));
    }

    #[test]
    fn can_answer() {
        let q = queue(vec![
            item("d", QueueKind::Decision, "g/r", 1),
            item("n", QueueKind::Done, "g/r", 2),
        ]);
        let live = BTreeSet::from(["g/r".to_string()]);
        let can =
            |live: &BTreeSet<String>, connected| one(&q, live, connected, 10).unseen[0].can_answer;
        assert!(can(&live, true));
        assert!(!can(&live, false));
        assert!(!can(&BTreeSet::new(), true));
        assert!(!can(&BTreeSet::from(["g/other".to_string()]), true));
        assert!(!one(&q, &live, true, 10).unseen[1].can_answer);
    }
}
