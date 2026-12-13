//! The notifications screen: what the hubs have standing for this device, newest first. Enter goes
//! to what the notification is about.

use std::collections::HashSet;
use std::sync::Mutex;

use claude_hub::protocol::NotificationKind;
use tuidom::event::KeyEvent;
use tuidom_components::{Fact, LabelTone, List, ListProps};
use tuidom_ui::{
    Callback, NodeRef, Signal, View, batch, derived, effect, node_ref, on_mount, state, untracked,
    view,
};

use crate::drawer_ui::{fit, fit_facts, row2};
use crate::hubs::{self, SharedSessions};
use crate::inbox_ui::age_text;
use crate::nav;
use crate::queue_ui::Queue;
use crate::session_ui::Session;
use crate::sessions::NoticeRow;
use crate::style::{empty, grow};
use crate::toasts::Toasts;

pub fn kind_word(kind: NotificationKind) -> &'static str {
    match kind {
        NotificationKind::Question => "question",
        NotificationKind::Turn => "turn",
        NotificationKind::Notify => "notify",
        NotificationKind::Review => "review",
        NotificationKind::Other => "other",
    }
}

pub fn kind_tone(kind: NotificationKind) -> LabelTone {
    match kind {
        NotificationKind::Question | NotificationKind::Review => LabelTone::Warning,
        _ => LabelTone::Muted,
    }
}

/// Line 1 of a row: the title on one line.
pub fn title_text(row: &NoticeRow) -> String {
    row.notification.title.replace('\n', " ")
}

/// The facts of line 2: kind (toned), project, the first line of the text, machine and age.
/// Empty pieces are left out.
pub fn facts_of(row: &NoticeRow, now_ms: u64) -> Vec<Fact> {
    let n = &row.notification;
    let mut facts = vec![Fact::new(kind_word(n.kind)).tone(kind_tone(n.kind))];
    for text in [
        row.project.clone(),
        n.text.lines().next().unwrap_or("").to_string(),
        row.machine.clone(),
        age_text(n.at_ms, now_ms),
    ] {
        if !text.is_empty() {
            facts.push(Fact::new(text));
        }
    }
    facts
}

/// The notices in `rows` not seen before and no older than `since_ms`. Every row is recorded as
/// seen, so one that is skipped now isn't returned later.
pub fn fresh(
    seen: &mut HashSet<(String, String)>,
    rows: &[NoticeRow],
    since_ms: u64,
) -> Vec<NoticeRow> {
    rows.iter()
        .filter(|r| {
            let new = seen.insert((r.hub_id.clone(), r.notification.id.clone()));
            new && r.notification.at_ms >= since_ms
        })
        .cloned()
        .collect()
}

#[derive(Clone)]
pub struct NoticesScreen {
    sessions: SharedSessions,
    session: Session,
    queue: Queue,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    wrap: NodeRef,
}

impl NoticesScreen {
    pub fn new(sessions: SharedSessions, session: Session, queue: Queue) -> NoticesScreen {
        NoticesScreen {
            sessions,
            session,
            queue,
            open: state(false),
            selected: state(0),
            wrap: node_ref(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Toasts each notification that arrives from now on, `<kind> · <project>` with its title,
    /// unless it is for the session open on screen.
    pub fn alert(&self, toasts: Toasts) {
        let sessions = self.sessions.clone();
        let open = self.session.open;
        let since_ms = hubs::now_ms();
        let seen = Mutex::new(HashSet::new());
        effect(move || {
            sessions.revision().get();
            let rows = sessions.read(|s| s.notices());
            let fresh = fresh(
                &mut seen.lock().unwrap_or_else(|e| e.into_inner()),
                &rows,
                since_ms,
            );
            let looking = untracked(|| open.get());
            for r in fresh {
                let n = &r.notification;
                let here = looking
                    .as_ref()
                    .is_some_and(|t| t.hub_id == r.hub_id && t.session_id == n.session_id);
                if !here {
                    toasts.notice(
                        &format!("{} · {}", kind_word(n.kind), r.project),
                        &n.title.replace('\n', " "),
                    );
                }
            }
        });
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.open.set(true);
    }

    /// Newest first.
    fn rows(&self) -> Vec<NoticeRow> {
        self.sessions.revision().get();
        let mut rows = self.sessions.read(|s| s.notices());
        rows.reverse();
        rows
    }

    /// Goes to what the notification in row `at` is about.
    fn activate(&self, at: usize) {
        let Some(row) = self.rows().get(at).cloned() else {
            return;
        };
        let n = &row.notification;
        if n.kind != NotificationKind::Review {
            self.open.set(false);
        }
        match n.kind {
            NotificationKind::Question => {
                let question = n.question.as_ref().map(|q| q.question_id.clone());
                let open = question.as_ref().and_then(|id| {
                    self.sessions
                        .read(|s| s.open_question(&row.hub_id, &n.session_id, id).cloned())
                });
                match (question, open) {
                    (Some(id), Some(open)) => {
                        self.session
                            .answer_question(&row.hub_id, &n.session_id, open.agent_id, &id)
                    }
                    _ => self.session.show(&row.hub_id, &n.session_id, None),
                }
            }
            NotificationKind::Review => batch(|| {
                self.open.set(false);
                match &n.item_id {
                    Some(item) => self.queue.show_item(&row.hub_id, item),
                    None => self.queue.show(),
                }
            }),
            _ => self.session.show(&row.hub_id, &n.session_id, None),
        }
    }

    /// Handles the keys the list leaves to the tab.
    pub fn key(&self, _key: &KeyEvent) -> bool {
        false
    }

    /// How many notifications stand (tracked).
    pub fn count(&self) -> usize {
        self.rows().len()
    }

    /// Gives the keyboard to the list.
    pub fn focus(&self) {
        nav::focus_wrapped(self.wrap);
    }

    /// The notification list, or the empty line.
    pub fn pane(&self) -> View {
        let count = {
            let this = self.clone();
            derived(move || this.rows().len())
        };
        let handle = state(Some(self.clone()));
        let selected = self.selected;
        let wrap = self.wrap;
        let width = state(56u16);
        let list = move || {
            on_mount(move || nav::focus_wrapped(wrap));
            let render = Callback::new(move |at: usize| -> View {
                let this = handle.get().expect("the notifications handle is set");
                let room = usize::from(width.get()).saturating_sub(3).max(8);
                match this.rows().get(at) {
                    Some(row) => row2(
                        fit(&title_text(row), room),
                        fit_facts(facts_of(row, hubs::now_ms()), room - 2),
                        false,
                    ),
                    None => view! { box {} },
                }
            });
            let activate = Callback::new(move |at: usize| {
                handle
                    .get()
                    .expect("the notifications handle is set")
                    .activate(at)
            });
            view! {
                box {
                    ref: wrap,
                    style: grow(),
                    on_size_change: move |ev| width.set(ev.width),
                    List {
                        count: count.get(),
                        selected: selected,
                        render: render,
                        on_activate: activate,
                        row_height: 2,
                        style: grow(),
                    },
                }
            }
        };
        let has_rows = derived(move || count.get() > 0);
        view! {
            box {
                style: grow(),
                match has_rows.get() {
                    true => { list() },
                    false => { empty("No notifications", None) },
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::Notification;

    use super::*;

    fn row(kind: NotificationKind, text: &str) -> NoticeRow {
        NoticeRow {
            hub_id: "h".into(),
            machine: "jupiter".into(),
            project: "claude".into(),
            notification: Notification {
                id: "n".into(),
                session_id: "s".into(),
                kind,
                title: "Done".into(),
                text: text.into(),
                at_ms: 0,
                question: None,
                item_id: None,
                devices: Vec::new(),
            },
        }
    }

    fn notice(hub: &str, id: &str, at_ms: u64) -> NoticeRow {
        let mut r = row(NotificationKind::Turn, "");
        r.hub_id = hub.into();
        r.notification.id = id.into();
        r.notification.at_ms = at_ms;
        r
    }

    #[test]
    fn fresh_gives_new_notices_since_the_start_once() {
        let mut seen = HashSet::new();
        let rows = vec![notice("h", "old", 5), notice("h", "a", 100)];
        let got = fresh(&mut seen, &rows, 50);
        let ids: Vec<_> = got.iter().map(|r| r.notification.id.as_str()).collect();
        assert_eq!(ids, ["a"]);
        assert!(fresh(&mut seen, &rows, 50).is_empty());

        let more = vec![rows[0].clone(), rows[1].clone(), notice("h", "b", 120)];
        let got = fresh(&mut seen, &more, 50);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].notification.id, "b");
    }

    #[test]
    fn an_old_notice_is_recorded_so_it_never_comes_back() {
        let mut seen = HashSet::new();
        assert!(fresh(&mut seen, &[notice("h", "old", 5)], 50).is_empty());
        assert!(fresh(&mut seen, &[notice("h", "old", 500)], 50).is_empty());
    }

    #[test]
    fn the_same_id_on_two_hubs_is_two_notices() {
        let mut seen = HashSet::new();
        let rows = vec![notice("h1", "n", 100), notice("h2", "n", 100)];
        assert_eq!(fresh(&mut seen, &rows, 0).len(), 2);
    }

    #[test]
    fn kinds_have_a_word_and_a_question_and_a_review_are_toned() {
        assert_eq!(kind_word(NotificationKind::Turn), "turn");
        assert_eq!(kind_tone(NotificationKind::Question), LabelTone::Warning);
        assert_eq!(kind_tone(NotificationKind::Review), LabelTone::Warning);
        assert_eq!(kind_tone(NotificationKind::Notify), LabelTone::Muted);
    }

    #[test]
    fn line_one_is_the_title_and_line_two_the_kind_project_text_machine_and_age() {
        let r = row(NotificationKind::Notify, "first\nsecond");
        assert_eq!(title_text(&r), "Done");
        let facts: Vec<String> = facts_of(&r, 180_000).into_iter().map(|f| f.text).collect();
        assert_eq!(facts, ["notify", "claude", "first", "jupiter", "3m"]);
        let bare = row(NotificationKind::Turn, "");
        assert_eq!(facts_of(&bare, 0).len(), 4, "an empty text is left out");
    }
}
