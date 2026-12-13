//! The notifications screen: what the hubs have standing for this device, newest first. Enter goes
//! to what the notification is about.

use std::collections::HashSet;
use std::sync::Mutex;

use claude_hub::protocol::NotificationKind;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{FlexDirection, Length, Style};
use tuidom_components::{
    Column, Fact, FactLine, FactLineProps, KeyHint, KeyHintProps, Label, LabelProps, LabelTone,
    StatusBar, StatusBarProps, Table, TableProps,
};
use tuidom_ui::{
    NodeRef, Signal, View, derived, effect, fragment, node_ref, on_mount, state, untracked, view,
};

use crate::hubs::{self, SharedSessions};
use crate::inbox_ui::age_text;
use crate::nav;
use crate::queue_ui::Queue;
use crate::session_ui::Session;
use crate::sessions::NoticeRow;
use crate::toasts::Toasts;
use crate::ui::{bold, centered, group, grow, main_column, no_padding};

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
        NotificationKind::Question => LabelTone::Warning,
        _ => LabelTone::Default,
    }
}

/// The count under the title.
pub fn count_text(n: usize) -> String {
    match n {
        0 => "no notifications".to_string(),
        1 => "1 notification".to_string(),
        n => format!("{n} notifications"),
    }
}

pub fn columns() -> Vec<Column> {
    vec![
        Column::new("Kind", 9),
        Column::new("Project", 14),
        Column::new("Title", 24),
        Column::new("Text", 34),
        Column::new("Machine", 10),
        Column::new("Age", 7),
    ]
}

/// The text of one cell: kind, project, title, the first line of the text, machine and age.
pub fn cell_text(row: &NoticeRow, column: usize, now_ms: u64) -> String {
    let n = &row.notification;
    match column {
        0 => kind_word(n.kind).to_string(),
        1 => row.project.clone(),
        2 => n.title.replace('\n', " "),
        3 => n.text.lines().next().unwrap_or("").to_string(),
        4 => row.machine.clone(),
        _ => age_text(n.at_ms, now_ms),
    }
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
                    toasts.info(&format!(
                        "{} · {}: {}",
                        kind_word(n.kind),
                        r.project,
                        n.title.replace('\n', " ")
                    ));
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
        self.open.set(false);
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
            NotificationKind::Review => match &n.item_id {
                Some(item) => self.queue.show_item(&row.hub_id, item),
                None => self.queue.show(),
            },
            _ => self.session.show(&row.hub_id, &n.session_id, None),
        }
    }

    pub fn key(&self, key: &KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                palette.set(true);
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.open.set(false),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            _ => {}
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let count = {
            let this = this.clone();
            derived(move || this.rows().len())
        };
        let facts = derived(move || {
            let n = count.get();
            vec![Fact::new(count_text(n)).tone(if n == 0 {
                LabelTone::Muted
            } else {
                LabelTone::Default
            })]
        });
        let handle = state(Some(this.clone()));
        let selected = self.selected;
        let wrap = self.wrap;
        let table = move || {
            on_mount(move || nav::focus_wrapped(wrap));
            view! {
                box {
                    ref: wrap,
                    style: area(),
                    Table {
                        columns: columns(),
                        count: count.get(),
                        cell: move |(row, column): (usize, usize)| {
                            let this = handle.get().expect("the notifications handle is set");
                            this.rows()
                                .get(row)
                                .map(|r| cell_text(r, column, hubs::now_ms()))
                                .unwrap_or_default()
                        },
                        row_tone: move |row: usize| {
                            handle
                                .get()
                                .expect("the notifications handle is set")
                                .rows()
                                .get(row)
                                .map_or(LabelTone::Default, |r| kind_tone(r.notification.kind))
                        },
                        selected: selected,
                        on_activate: move |at: usize| {
                            handle.get().expect("the notifications handle is set").activate(at)
                        },
                        style: grow(),
                    },
                }
            }
        };
        let empty = move || {
            view! {
                box {
                    style: centered(),
                    Label { text: "No notifications".to_string(), tone: LabelTone::Muted },
                    Label { text: "esc back to the board".to_string(), tone: LabelTone::Muted },
                }
            }
        };
        let has_rows = derived(move || count.get() > 0);
        view! {
            box {
                style: main_column(),
                box {
                    style: group(),
                    text("Notifications") { style: bold() },
                    FactLine { facts: facts.get() },
                },
                match has_rows.get() {
                    true => { table() },
                    false => { empty() },
                },
                StatusBar { right: hints(), style: no_padding() },
            }
        }
    }
}

fn hints() -> View {
    fragment([
        view! { KeyHint { key: "enter".to_string(), label: "open".to_string() } },
        view! { KeyHint { key: "esc".to_string(), label: "board".to_string() } },
        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
    ])
}

fn area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style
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
    fn kinds_have_a_word_and_only_a_question_is_toned() {
        assert_eq!(kind_word(NotificationKind::Turn), "turn");
        assert_eq!(kind_tone(NotificationKind::Question), LabelTone::Warning);
        assert_eq!(kind_tone(NotificationKind::Notify), LabelTone::Default);
    }

    #[test]
    fn cells_are_kind_project_title_first_line_machine_and_age() {
        let r = row(NotificationKind::Notify, "first\nsecond");
        let cells: Vec<String> = (0..6).map(|c| cell_text(&r, c, 180_000)).collect();
        assert_eq!(
            cells,
            ["notify", "claude", "Done", "first", "jupiter", "3m"]
        );
    }

    #[test]
    fn the_count_is_worded() {
        assert_eq!(count_text(0), "no notifications");
        assert_eq!(count_text(1), "1 notification");
        assert_eq!(count_text(4), "4 notifications");
    }
}
