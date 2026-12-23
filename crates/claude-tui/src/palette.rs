//! The command palette's entries, built from the state each time it opens.

use tuidom_components::MenuItem;
use tuidom_ui::untracked;

use crate::board::{State, group_rows};
use crate::hubs;
use crate::keys::{self, Action, App};
use crate::overlay::{FullView, Tab};

/// What a palette entry does.
#[derive(Clone, PartialEq, Debug)]
pub enum Command {
    Key(Action),
    Show {
        hub: String,
        session: String,
    },
    Answer {
        hub: String,
        session: String,
        agent: Option<String>,
        question: String,
    },
    ReconnectAll,
    RunningFull,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub item: MenuItem,
    pub command: Command,
}

/// An open question, as the palette offers to answer it.
#[derive(Clone, PartialEq, Debug)]
pub struct QuestionRef {
    pub hub: String,
    pub session: String,
    pub agent: Option<String>,
    pub question: String,
    pub project: String,
    pub label: String,
    pub text: String,
}

/// A live session, as the palette offers to show it.
#[derive(Clone, PartialEq, Debug)]
pub struct SessionRef {
    pub hub: String,
    pub session: String,
    pub project: String,
    pub label: String,
    pub machine: String,
}

/// The shown session, as far as the palette's entries depend on it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Shown {
    pub ended: bool,
    pub busy: bool,
    pub watch_offered: bool,
    pub watched: bool,
    pub cleared_to: bool,
    /// The selected transcript item has images to open.
    pub images: bool,
}

/// What the entries are built from.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PaletteState {
    pub questions: Vec<QuestionRef>,
    pub sessions: Vec<SessionRef>,
    pub hubs: usize,
    pub unseen: usize,
    pub shown: Option<Shown>,
}

/// How many open questions the Suggested group offers.
const SUGGESTED_ANSWERS: usize = 3;

/// The question's text cut to this many characters.
const QUESTION_WIDTH: usize = 36;

fn cut(text: &str, width: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= width {
        return text;
    }
    let mut out: String = text.chars().take(width).collect();
    out.push('…');
    out
}

struct Builder {
    entries: Vec<Entry>,
    heading: Option<&'static str>,
}

impl Builder {
    fn group(&mut self, heading: &'static str) {
        self.heading = Some(heading);
    }

    fn add(&mut self, label: impl Into<String>, hint: impl Into<String>, command: Command) {
        let mut item = MenuItem::new(label).hint(hint);
        if let Some(heading) = self.heading.take() {
            item.heading = heading.to_string();
        }
        self.entries.push(Entry { item, command });
    }

    fn key(&mut self, label: &str, action: Action) {
        self.add(label, keys::hint_for(action), Command::Key(action));
    }
}

/// The entries for `state`, grouped as `docs/tui-design.md` § Palette says. Those that can't act
/// now are left out.
pub fn entries(state: &PaletteState) -> Vec<Entry> {
    let mut b = Builder {
        entries: Vec::new(),
        heading: None,
    };

    b.group("Suggested");
    for q in state.questions.iter().take(SUGGESTED_ANSWERS) {
        b.add(
            format!(
                "Answer: {} › {} — {}",
                q.project,
                q.label,
                cut(&q.text, QUESTION_WIDTH)
            ),
            "",
            Command::Answer {
                hub: q.hub.clone(),
                session: q.session.clone(),
                agent: q.agent.clone(),
                question: q.question.clone(),
            },
        );
    }
    b.key("New session", Action::New);
    if state.unseen > 0 {
        b.add(
            format!("Review queue ({} unseen)", state.unseen),
            keys::hint_for(Action::Drawer(Tab::Review)),
            Command::Key(Action::Drawer(Tab::Review)),
        );
    }

    b.group("Sessions");
    for s in &state.sessions {
        let hint = if state.hubs >= 2 {
            s.machine.as_str()
        } else {
            ""
        };
        b.add(
            format!("{} › {}", s.project, s.label),
            hint,
            Command::Show {
                hub: s.hub.clone(),
                session: s.session.clone(),
            },
        );
    }

    if let Some(shown) = &state.shown {
        b.group("This session");
        if !shown.ended {
            b.key("Write a message", Action::Write);
            b.key("Model and effort", Action::Model);
        }
        if shown.busy && !shown.ended {
            b.key("Stop the turn", Action::Stop);
        }
        if !shown.ended {
            b.key("Clear the conversation", Action::Clear);
            b.key("End the session", Action::End);
        }
        if shown.watch_offered {
            b.key(
                if shown.watched { "Unwatch" } else { "Watch" },
                Action::Watch,
            );
        }
        if shown.cleared_to {
            b.key("Open the cleared-to session", Action::OpenCleared);
        }
        if shown.images {
            b.key("Images of the selected item", Action::Images);
        }
        b.key("Load earlier rows", Action::LoadEarlier);
        b.key("Git of this session", Action::Open(FullView::Git));
    }

    b.group("Open");
    b.key("New session", Action::New);
    if !state.questions.is_empty() {
        b.key("Open questions", Action::Drawer(Tab::Questions));
    }
    b.key("Review queue", Action::Drawer(Tab::Review));
    b.key("Notifications", Action::Drawer(Tab::Notifications));

    b.group("Views");
    b.key("Projects", Action::Open(FullView::Projects));
    b.key("Usage", Action::Open(FullView::Usage));
    b.key("Hubs", Action::Open(FullView::Hubs));
    b.key("Locks and landings", Action::Open(FullView::Locks));
    b.key("Keys", Action::Keys);

    b.group("App");
    b.add("Reconnect all", "", Command::ReconnectAll);
    b.add("Running tasks in full", "", Command::RunningFull);
    b.key("Quit", Action::Quit);
    b.entries
}

/// Gathers what the entries depend on from the app as it is now.
pub fn state(app: &App) -> PaletteState {
    untracked(|| {
        let questions = app
            .sessions
            .read(|s| s.inbox())
            .into_iter()
            .map(|r| {
                let label = r
                    .name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .or_else(|| r.branch.clone().filter(|b| !b.is_empty()))
                    .unwrap_or_else(|| r.session_id.chars().take(8).collect());
                QuestionRef {
                    hub: r.hub_id,
                    session: r.session_id,
                    agent: r.agent_id,
                    question: r.question_id,
                    project: r.project,
                    label,
                    text: r.text,
                }
            })
            .collect();
        let (rows, hubs) = app.board.read(|b| (group_rows(b.rows()), b.hub_count()));
        let sessions = rows
            .into_iter()
            .flat_map(|g| g.rows)
            .map(|r| SessionRef {
                label: r.label(),
                hub: r.hub_id,
                session: r.session_id,
                project: r.project,
                machine: r.machine,
            })
            .collect();
        let unseen = app
            .sessions
            .read(|s| s.queue_view(hubs::now_ms()).unseen.len());
        let shown = app.layers.session.open.get().and_then(|t| {
            app.sessions.read(|s| {
                let head = s.head(&t.hub_id, &t.session_id)?;
                Some(Shown {
                    ended: head.state == State::Ended,
                    busy: s.main_busy(&t.hub_id, &t.session_id),
                    watch_offered: s.features(&t.hub_id).iter().any(|f| f == "notifications"),
                    watched: head.watched,
                    cleared_to: s.cleared_to(&t.hub_id, &t.session_id).is_some(),
                    images: app.layers.session.selected_has_images(),
                })
            })
        });
        PaletteState {
            questions,
            sessions,
            hubs,
            unseen,
            shown,
        }
    })
}

/// Does what `command` says.
pub fn run(app: &App, command: &Command) {
    let layers = &app.layers;
    match command {
        Command::Key(action) => keys::run(app, *action),
        Command::Show { hub, session } => {
            layers.home();
            layers.session.show(hub, session, None);
        }
        Command::Answer {
            hub,
            session,
            agent,
            question,
        } => {
            layers.home();
            layers
                .session
                .answer_question(hub, session, agent.clone(), question);
        }
        Command::ReconnectAll => app.links.reconnect_all(),
        Command::RunningFull => layers.session.running_full.update(|full| *full = !*full),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(n: usize) -> QuestionRef {
        QuestionRef {
            hub: "h".into(),
            session: format!("s{n}"),
            agent: None,
            question: format!("q{n}"),
            project: "claude".into(),
            label: format!("work{n}"),
            text: "Which model should the redesign study use for the long run?".into(),
        }
    }

    fn session(n: usize, machine: &str) -> SessionRef {
        SessionRef {
            hub: "h".into(),
            session: format!("s{n}"),
            project: "claude".into(),
            label: format!("work{n}"),
            machine: machine.into(),
        }
    }

    fn labels(entries: &[Entry]) -> Vec<String> {
        entries.iter().map(|e| e.item.label.clone()).collect()
    }

    fn headings(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .filter(|e| !e.item.heading.is_empty())
            .map(|e| e.item.heading.clone())
            .collect()
    }

    fn idle() -> Shown {
        Shown::default()
    }

    #[test]
    fn a_bare_state_has_the_groups_that_always_apply() {
        let entries = entries(&PaletteState::default());
        assert_eq!(headings(&entries), ["Suggested", "Open", "Views", "App"]);
        assert_eq!(
            labels(&entries),
            [
                "New session",
                "New session",
                "Review queue",
                "Notifications",
                "Projects",
                "Usage",
                "Hubs",
                "Locks and landings",
                "Keys",
                "Reconnect all",
                "Running tasks in full",
                "Quit",
            ]
        );
    }

    #[test]
    fn every_group_shows_in_order_with_a_session_open() {
        let state = PaletteState {
            questions: vec![question(1)],
            sessions: vec![session(1, "mars")],
            hubs: 1,
            unseen: 2,
            shown: Some(idle()),
        };
        let entries = entries(&state);
        assert_eq!(
            headings(&entries),
            [
                "Suggested",
                "Sessions",
                "This session",
                "Open",
                "Views",
                "App"
            ]
        );
        let labels = labels(&entries);
        assert!(labels[0].starts_with("Answer: claude › work1 — Which model"));
        assert_eq!(labels[1], "New session");
        assert_eq!(labels[2], "Review queue (2 unseen)");
        assert_eq!(labels[3], "claude › work1");
    }

    #[test]
    fn at_most_three_questions_are_offered_and_their_text_is_cut() {
        let state = PaletteState {
            questions: (1..=5).map(question).collect(),
            ..PaletteState::default()
        };
        let entries = entries(&state);
        let answers: Vec<_> = entries
            .iter()
            .filter(|e| matches!(e.command, Command::Answer { .. }))
            .collect();
        assert_eq!(answers.len(), 3);
        let text = answers[0].item.label.split(" — ").nth(1).unwrap();
        assert_eq!(text.chars().count(), QUESTION_WIDTH + 1);
        assert!(text.ends_with('…'));
        assert!(labels(&entries).contains(&"Open questions".to_string()));
    }

    #[test]
    fn open_questions_are_left_out_when_there_are_none() {
        let entries = entries(&PaletteState::default());
        assert!(!labels(&entries).contains(&"Open questions".to_string()));
        assert!(
            !labels(&entries)
                .iter()
                .any(|l| l.starts_with("Review queue ("))
        );
    }

    #[test]
    fn this_session_follows_what_the_session_can_do() {
        let with = |shown: Shown| {
            let state = PaletteState {
                shown: Some(shown),
                ..PaletteState::default()
            };
            labels(&entries(&state))
        };
        let plain = with(idle());
        assert!(plain.contains(&"Write a message".to_string()));
        assert!(plain.contains(&"Clear the conversation".to_string()));
        assert!(plain.contains(&"End the session".to_string()));
        assert!(!plain.contains(&"Stop the turn".to_string()));
        assert!(!plain.iter().any(|l| l.contains("atch")));
        assert!(!plain.contains(&"Open the cleared-to session".to_string()));

        let busy = with(Shown {
            busy: true,
            watch_offered: true,
            cleared_to: true,
            images: false,
            ..idle()
        });
        assert!(busy.contains(&"Stop the turn".to_string()));
        assert!(busy.contains(&"Watch".to_string()));
        assert!(busy.contains(&"Open the cleared-to session".to_string()));

        let watched = with(Shown {
            watch_offered: true,
            watched: true,
            ..idle()
        });
        assert!(watched.contains(&"Unwatch".to_string()));

        let ended = with(Shown {
            ended: true,
            busy: true,
            ..idle()
        });
        for gone in [
            "Write a message",
            "Stop the turn",
            "Clear the conversation",
            "End the session",
        ] {
            assert!(!ended.contains(&gone.to_string()), "{gone}");
        }
        assert!(ended.contains(&"Load earlier rows".to_string()));
        assert!(ended.contains(&"Git of this session".to_string()));
    }

    #[test]
    fn without_a_shown_session_there_is_no_group_for_it() {
        let entries = entries(&PaletteState::default());
        assert!(!headings(&entries).contains(&"This session".to_string()));
        assert!(!labels(&entries).contains(&"Write a message".to_string()));
    }

    #[test]
    fn a_session_names_its_machine_only_with_two_hubs() {
        let hint = |hubs: usize| {
            let state = PaletteState {
                sessions: vec![session(1, "mars")],
                hubs,
                ..PaletteState::default()
            };
            entries(&state)
                .into_iter()
                .find(|e| matches!(e.command, Command::Show { .. }))
                .unwrap()
                .item
                .hint
        };
        assert_eq!(hint(1), "");
        assert_eq!(hint(2), "mars");
    }

    #[test]
    fn hints_come_from_the_key_table() {
        let state = PaletteState {
            shown: Some(idle()),
            ..PaletteState::default()
        };
        let entries = entries(&state);
        let hint = |label: &str| {
            entries
                .iter()
                .find(|e| e.item.label == label)
                .unwrap()
                .item
                .hint
                .clone()
        };
        assert_eq!(hint("New session"), "n");
        assert_eq!(hint("Write a message"), "i");
        assert_eq!(hint("Clear the conversation"), "C");
        assert_eq!(hint("Git of this session"), "L");
        assert_eq!(hint("Locks and landings"), "K");
        assert_eq!(hint("Keys"), "?");
        assert_eq!(hint("Quit"), "q");
        assert_eq!(hint("Reconnect all"), "");
    }
}
