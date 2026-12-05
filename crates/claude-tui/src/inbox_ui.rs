//! The inbox: every open question on every hub, oldest first.

use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, Length, Overflow, Style};
use tuidom_components::{KeyHint, KeyHintProps, StatusBar, StatusBarProps};
use tuidom_ui::{Signal, View, derived, dyn_spans, fragment, state, view};

use crate::hubs::{self, SharedSessions};
use crate::session_ui::Session;
use crate::sessions::InboxRow;
use crate::ui::{bold, cell, fixed, grow, muted};

const MACHINE_WIDTH: usize = 10;
const PROJECT_WIDTH: usize = 16;
const AGENT_WIDTH: usize = 12;
const AGE_WIDTH: usize = 5;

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

/// One inbox line: machine, project, agent type, `header: question` cut to fit and the age.
pub fn row_text(row: &InboxRow, now_ms: u64, width: usize) -> String {
    let head = format!(
        "{} {} {} ",
        cell(&row.machine, MACHINE_WIDTH),
        cell(&row.project, PROJECT_WIDTH),
        cell(&row.agent_type, AGENT_WIDTH),
    );
    let question = if row.header.is_empty() {
        row.text.clone()
    } else {
        format!("{}: {}", row.header, row.text)
    };
    let question = question.replace('\n', " ");
    let room = width.saturating_sub(head.chars().count() + AGE_WIDTH + 1);
    format!(
        "{head}{} {}",
        cell(&question, room),
        cell(&age_text(row.asked_ms, now_ms), AGE_WIDTH)
    )
}

/// The inbox screen.
#[derive(Clone)]
pub struct Inbox {
    sessions: SharedSessions,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    size: Signal<(u16, u16)>,
}

impl Inbox {
    pub fn new(sessions: SharedSessions) -> Inbox {
        Inbox {
            sessions,
            open: state(false),
            selected: state(0),
            size: state((0, 0)),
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

    /// The selected index, kept within the rows.
    fn at(&self, rows: &[InboxRow]) -> usize {
        self.selected.get().min(rows.len().saturating_sub(1))
    }

    /// Handles a key on the inbox screen; Enter opens the question's session through `session`.
    pub fn key(
        &self,
        key: &KeyEvent,
        session: &Session,
        palette: Signal<bool>,
        help: Signal<bool>,
    ) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                palette.set(true);
            }
            return;
        }
        let rows = self.rows();
        let at = self.at(&rows);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.open.set(false),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Char('j') | KeyCode::Down => self
                .selected
                .set((at + 1).min(rows.len().saturating_sub(1))),
            KeyCode::Char('k') | KeyCode::Up => self.selected.set(at.saturating_sub(1)),
            KeyCode::Char('g') | KeyCode::Home => self.selected.set(0),
            KeyCode::Char('G') | KeyCode::End => self.selected.set(rows.len().saturating_sub(1)),
            KeyCode::Enter => {
                if let Some(row) = rows.get(at) {
                    self.open.set(false);
                    session.show_question(
                        &row.hub_id,
                        &row.session_id,
                        row.agent_id.clone(),
                        &row.question_id,
                    );
                }
            }
            _ => {}
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let size = self.size;
        let title = {
            let this = this.clone();
            derived(move || {
                let n = this.rows().len();
                format!("Inbox  {}", questions_text(n))
            })
        };
        let empty = {
            let this = this.clone();
            derived(move || {
                if this.rows().is_empty() {
                    "No open questions".to_string()
                } else {
                    String::new()
                }
            })
        };
        let lines = {
            let this = this.clone();
            derived(move || {
                let rows = this.rows();
                let at = this.at(&rows);
                let width = usize::from(this.size.get().0).max(20);
                let now = hubs::now_ms();
                rows.iter()
                    .enumerate()
                    .map(|(i, row)| {
                        let mut style = SpanStyle::default().color(Color::var("--warning"));
                        if i == at {
                            style = style.background(Color::var("--accent"));
                        }
                        let marker = if i == at { "> " } else { "  " };
                        vec![Span::new(
                            cell(
                                &format!("{marker}{}", row_text(row, now, width.saturating_sub(2))),
                                width,
                            ),
                            style,
                        )]
                    })
                    .collect::<Vec<_>>()
            })
        };
        let indexes = derived(move || (0..lines.with(Vec::len)).collect::<Vec<_>>());
        view! {
            box {
                style: grow(),
                box {
                    style: fixed(),
                    text(title.get()) { style: bold() },
                },
                text(empty.get()) { style: muted() },
                box {
                    style: area(),
                    on_size_change: move |ev| size.set((ev.width, ev.height)),
                    each _, i in indexes.get() key = i {
                        box {
                            style: one_line(),
                            { dyn_spans(move || lines.with(|l| l.get(i).cloned().unwrap_or_default())) },
                        }
                    },
                },
                StatusBar {
                    left: fragment([
                        view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                        view! { KeyHint { key: "Enter".to_string(), label: "open".to_string() } },
                        view! { KeyHint { key: "Esc".to_string(), label: "board".to_string() } },
                        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
                    ]),
                },
            }
        }
    }
}

fn area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style.overflow(Overflow::Clip);
    style
}

fn one_line() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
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
    fn a_line_has_machine_project_agent_question_and_age() {
        let line = row_text(&row("Colour", "Which colour?", 0), 180_000, 80);
        assert!(
            line.starts_with("jupiter    claude           main "),
            "{line:?}"
        );
        assert!(line.contains("Colour: Which colour?"), "{line:?}");
        assert!(line.ends_with("3m   "), "{line:?}");
        assert_eq!(line.chars().count(), 80);
    }

    #[test]
    fn a_long_question_is_cut_to_fit() {
        let line = row_text(&row("", &"word ".repeat(40), 0), 0, 60);
        assert_eq!(line.chars().count(), 60);
        assert!(line.contains('…'), "{line:?}");
    }
}
