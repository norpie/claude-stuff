//! The inbox: every open question on every hub, oldest first.

use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{Length, Style};
use tuidom_components::{
    Column, Fact, FactLine, FactLineProps, KeyHint, KeyHintProps, Label, LabelProps, LabelTone,
    StatusBar, StatusBarProps, Table, TableProps,
};
use tuidom_ui::{NodeRef, Signal, View, derived, fragment, node_ref, on_mount, state, view};

use crate::hubs::{self, SharedSessions};
use crate::nav;
use crate::session_ui::Session;
use crate::sessions::InboxRow;
use crate::ui::{bold, centered, group, grow, main_column, no_padding};

/// How long ago `asked_ms` was at `now_ms`: `now`, `5m`, `3h` or `2d`.
pub fn age_text(asked_ms: u64, now_ms: u64) -> String {
    let secs = now_ms.saturating_sub(asked_ms) / 1000;
    match secs {
        0..=59 => "now".to_string(),
        60..=3599 => format!("{}m", secs / 60),
        3600..=172_799 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

/// The board title's count of open questions; empty when there are none.
pub fn questions_text(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "1 open question".to_string(),
        n => format!("{n} open questions"),
    }
}

/// The inbox's columns, with `Question` the wide one.
pub fn columns() -> Vec<Column> {
    vec![
        Column::new("Machine", 10),
        Column::new("Project", 14),
        Column::new("Branch", 12),
        Column::new("Session", 16),
        Column::new("Agent", 18),
        Column::new("Question", 40).grow(),
        Column::new("Age", 9),
    ]
}

/// The text of one cell of a row: machine, project, branch, the session's name, the agent
/// (`type description`), `header: question` with ` (+N more)` for a card of several, and the age
/// (`sending…` while the answer is on its way).
pub fn cell_text(row: &InboxRow, column: usize, now_ms: u64) -> String {
    match column {
        0 => row.machine.clone(),
        1 => row.project.clone(),
        2 => row.branch.clone().unwrap_or_default(),
        3 => row.name.clone().unwrap_or_default(),
        4 => if row.agent_description.is_empty() {
            row.agent_type.clone()
        } else {
            format!("{} {}", row.agent_type, row.agent_description)
        }
        .replace('\n', " "),
        5 => {
            let question = if row.header.is_empty() {
                row.text.clone()
            } else {
                format!("{}: {}", row.header, row.text)
            };
            let mut question = question.replace('\n', " ");
            if row.questions > 1 {
                question.push_str(&format!(" (+{} more)", row.questions - 1));
            }
            question
        }
        _ if row.sending => "sending…".to_string(),
        _ => age_text(row.asked_ms, now_ms),
    }
}

/// Stale rows read muted: their hub isn't connected.
pub fn row_tone(row: &InboxRow) -> LabelTone {
    if row.stale {
        LabelTone::Muted
    } else {
        LabelTone::Default
    }
}

/// The inbox screen.
#[derive(Clone)]
pub struct Inbox {
    sessions: SharedSessions,
    session: Session,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    wrap: NodeRef,
}

impl Inbox {
    pub fn new(sessions: SharedSessions, session: Session) -> Inbox {
        Inbox {
            sessions,
            session,
            open: state(false),
            selected: state(0),
            wrap: node_ref(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.open.set(true);
    }

    fn rows(&self) -> Vec<InboxRow> {
        self.sessions.revision().get();
        self.sessions.read(|s| s.inbox())
    }

    /// Opens the session on the question in row `at`.
    fn activate(&self, at: usize) {
        if let Some(row) = self.rows().get(at) {
            self.open.set(false);
            self.session.show_question(
                &row.hub_id,
                &row.session_id,
                row.agent_id.clone(),
                &row.question_id,
            );
        }
    }

    /// Handles the keys the table leaves to the screen (it takes the arrows, Page keys and
    /// Enter itself).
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
        let facts = {
            let this = this.clone();
            derived(move || {
                let n = this.rows().len();
                let text = if n == 0 {
                    "0 open questions".to_string()
                } else {
                    questions_text(n)
                };
                let tone = if n == 0 {
                    LabelTone::Muted
                } else {
                    LabelTone::Warning
                };
                vec![Fact::new(text).tone(tone)]
            })
        };
        let count = {
            let this = this.clone();
            derived(move || this.rows().len())
        };
        // Reached through a `Copy` handle, since the table's callbacks are rebuilt from `Fn` closures.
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
                            let this = handle.get().expect("the inbox handle is set");
                            this.rows()
                                .get(row)
                                .map(|r| cell_text(r, column, hubs::now_ms()))
                                .unwrap_or_default()
                        },
                        row_tone: move |row: usize| {
                            let this = handle.get().expect("the inbox handle is set");
                            this.rows().get(row).map_or(LabelTone::Default, row_tone)
                        },
                        selected: selected,
                        on_activate: move |at: usize| {
                            handle.get().expect("the inbox handle is set").activate(at)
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
                    Label { text: "No open questions".to_string(), tone: LabelTone::Muted },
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
                    text("Inbox") { style: bold() },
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
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(header: &str, text: &str, asked_ms: u64) -> InboxRow {
        InboxRow {
            hub_id: "h".into(),
            session_id: "s".into(),
            question_id: "q".into(),
            agent_id: None,
            agent_type: "main".into(),
            project: "claude".into(),
            machine: "jupiter".into(),
            header: header.into(),
            text: text.into(),
            questions: 1,
            asked_ms,
            branch: None,
            name: None,
            agent_description: String::new(),
            sending: false,
            stale: false,
        }
    }

    #[test]
    fn ages_are_short() {
        assert_eq!(age_text(1_000, 30_000), "now");
        assert_eq!(age_text(0, 180_000), "3m");
        assert_eq!(age_text(0, 3 * 3_600_000), "3h");
        assert_eq!(age_text(0, 3 * 86_400_000), "3d");
        assert_eq!(age_text(10, 5), "now", "a clock behind the hub's");
    }

    #[test]
    fn the_title_counts_open_questions() {
        assert_eq!(questions_text(0), "");
        assert_eq!(questions_text(1), "1 open question");
        assert_eq!(questions_text(3), "3 open questions");
    }

    #[test]
    fn cells_are_machine_project_branch_session_agent_question_and_age() {
        let mut r = row("Colour", "Which colour?", 0);
        r.branch = Some("main".into());
        r.name = Some("Fix it".into());
        let cells: Vec<String> = (0..7).map(|c| cell_text(&r, c, 180_000)).collect();
        assert_eq!(
            cells,
            [
                "jupiter",
                "claude",
                "main",
                "Fix it",
                "main",
                "Colour: Which colour?",
                "3m"
            ]
        );
        assert_eq!(cell_text(&row("", "plain", 0), 5, 0), "plain");
        assert_eq!(cell_text(&row("", "a\nb", 0), 5, 0), "a b");
        let bare = row("", "q", 0);
        assert_eq!(
            (cell_text(&bare, 2, 0), cell_text(&bare, 3, 0)),
            (String::new(), String::new())
        );
    }

    #[test]
    fn an_agent_cell_says_its_type_and_description() {
        let mut r = row("", "q", 0);
        r.agent_type = "Explore".into();
        assert_eq!(cell_text(&r, 4, 0), "Explore");
        r.agent_description = "read the logs".into();
        assert_eq!(cell_text(&r, 4, 0), "Explore read the logs");
    }

    #[test]
    fn a_card_of_several_questions_says_how_many_more() {
        let mut r = row("Pick", "Which?", 0);
        r.questions = 3;
        assert_eq!(cell_text(&r, 5, 0), "Pick: Which? (+2 more)");
        r.questions = 1;
        assert_eq!(cell_text(&r, 5, 0), "Pick: Which?");
    }

    #[test]
    fn the_age_reads_sending_while_the_answer_goes_and_stale_rows_are_muted() {
        let mut r = row("", "q", 0);
        r.sending = true;
        assert_eq!(cell_text(&r, 6, 180_000), "sending…");
        r.sending = false;
        assert_eq!(cell_text(&r, 6, 180_000), "3m");
        assert_eq!(row_tone(&r), LabelTone::Default);
        r.stale = true;
        assert_eq!(row_tone(&r), LabelTone::Muted);
    }
}
