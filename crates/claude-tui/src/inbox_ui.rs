//! The inbox: every open question on every hub, oldest first. It is the drawer's Questions tab.

use tuidom::event::KeyEvent;
use tuidom::style::{FlexDirection, Length, Style};
use tuidom_components::{Fact, List, ListProps};
use tuidom_ui::{Callback, NodeRef, Signal, View, derived, node_ref, on_mount, state, view};

use crate::drawer_ui::{empty, fit, fit_facts, row2};
use crate::hubs::{self, SharedSessions};
use crate::nav;
use crate::session_ui::Session;
use crate::sessions::InboxRow;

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

/// Line 1 of a row: `header: question` on one line, with ` (+N more)` for a card of several.
pub fn title_text(row: &InboxRow) -> String {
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

/// The pieces of line 2: `project › session name` (the branch when it has no name), the agent
/// (`type description`) when it isn't the main conversation, the machine, and the age
/// (`sending…` while the answer is on its way).
pub fn fact_texts(row: &InboxRow, now_ms: u64) -> Vec<String> {
    let place = match row.name.as_ref().or(row.branch.as_ref()) {
        Some(name) => format!("{} › {name}", row.project),
        None => row.project.clone(),
    };
    let mut facts = vec![place];
    if row.agent_id.is_some() || row.agent_type != "main" {
        facts.push(
            if row.agent_description.is_empty() {
                row.agent_type.clone()
            } else {
                format!("{} {}", row.agent_type, row.agent_description)
            }
            .replace('\n', " "),
        );
    }
    facts.push(row.machine.clone());
    facts.push(if row.sending {
        "sending…".to_string()
    } else {
        age_text(row.asked_ms, now_ms)
    });
    facts
}

/// The inbox: the drawer's Questions tab.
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

    /// How many questions are open (tracked).
    pub fn count(&self) -> usize {
        self.rows().len()
    }

    /// Gives the keyboard to the list.
    pub fn focus(&self) {
        nav::focus_wrapped(self.wrap);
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

    /// Handles the keys the list leaves to the tab (it takes the arrows, Page keys and Enter
    /// itself).
    pub fn key(&self, _key: &KeyEvent) -> bool {
        false
    }

    /// The question list, or the empty line.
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
                let this = handle.get().expect("the inbox handle is set");
                let room = usize::from(width.get()).saturating_sub(3).max(8);
                match this.rows().get(at) {
                    Some(row) => {
                        let facts = fact_texts(row, hubs::now_ms())
                            .into_iter()
                            .map(Fact::new)
                            .collect();
                        row2(
                            fit(&title_text(row), room),
                            fit_facts(facts, room - 2),
                            row.stale,
                        )
                    }
                    None => view! { box {} },
                }
            });
            let activate = Callback::new(move |at: usize| {
                handle.get().expect("the inbox handle is set").activate(at)
            });
            view! {
                box {
                    ref: wrap,
                    style: area(),
                    on_size_change: move |ev| width.set(ev.width),
                    List {
                        count: count.get(),
                        selected: selected,
                        render: render,
                        on_activate: activate,
                        row_height: 2,
                        style: area(),
                    },
                }
            }
        };
        let has_rows = derived(move || count.get() > 0);
        view! {
            box {
                style: area(),
                match has_rows.get() {
                    true => { list() },
                    false => { empty("No open questions", "A") },
                },
            }
        }
    }
}

pub(crate) fn area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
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
    fn line_two_is_the_place_the_machine_and_the_age() {
        let mut r = row("Colour", "Which colour?", 0);
        assert_eq!(fact_texts(&r, 180_000), ["claude", "jupiter", "3m"]);
        r.branch = Some("main".into());
        assert_eq!(fact_texts(&r, 180_000)[0], "claude › main");
        r.name = Some("Fix it".into());
        assert_eq!(fact_texts(&r, 180_000)[0], "claude › Fix it");
    }

    #[test]
    fn line_one_is_the_header_and_the_question_on_one_line() {
        assert_eq!(
            title_text(&row("Colour", "Which colour?", 0)),
            "Colour: Which colour?"
        );
        assert_eq!(title_text(&row("", "plain", 0)), "plain");
        assert_eq!(title_text(&row("", "a\nb", 0)), "a b");
    }

    #[test]
    fn an_agent_fact_says_its_type_and_description() {
        let mut r = row("", "q", 0);
        r.agent_type = "Explore".into();
        assert_eq!(fact_texts(&r, 0)[1], "Explore");
        r.agent_description = "read the logs".into();
        assert_eq!(fact_texts(&r, 0)[1], "Explore read the logs");
    }

    #[test]
    fn a_card_of_several_questions_says_how_many_more() {
        let mut r = row("Pick", "Which?", 0);
        r.questions = 3;
        assert_eq!(title_text(&r), "Pick: Which? (+2 more)");
        r.questions = 1;
        assert_eq!(title_text(&r), "Pick: Which?");
    }

    #[test]
    fn the_age_reads_sending_while_the_answer_goes() {
        let mut r = row("", "q", 0);
        r.sending = true;
        assert_eq!(fact_texts(&r, 180_000).last().unwrap(), "sending…");
        r.sending = false;
        assert_eq!(fact_texts(&r, 180_000).last().unwrap(), "3m");
    }
}
