//! The palette's commands, built from the state each time it opens.

use claude_transcript::transcript::{Item, QuestionState};
use tuidom_components::MenuItem;

use crate::data::{Standing, Status};
use crate::keys::{Action, Confirm, Screen, Tab, Ui, hint_for};

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub item: MenuItem,
    pub action: Action,
}

struct Builder {
    entries: Vec<Entry>,
    heading: Option<&'static str>,
}

impl Builder {
    fn group(&mut self, heading: &'static str) {
        self.heading = Some(heading);
    }

    fn add(&mut self, label: impl Into<String>, hint: impl Into<String>, action: Action) {
        let mut item = MenuItem::new(label).hint(hint);
        if let Some(heading) = self.heading.take() {
            item.heading = heading.to_string();
        }
        self.entries.push(Entry { item, action });
    }

    fn key(&mut self, label: &str, action: Action) {
        self.add(label, hint_for(action), action);
    }
}

fn head(text: &str, width: usize) -> String {
    let mut out: String = text.chars().take(width).collect();
    if text.chars().count() > width {
        out.push('…');
    }
    out
}

/// The first question of the session's open call.
fn open_question(ui: &Ui, session: usize) -> Option<String> {
    let demo = ui.demo();
    let open = ui.open_ids(session);
    demo.sessions[session]
        .transcript
        .iter()
        .find_map(|i| match i {
            Item::Question {
                id,
                questions,
                state: QuestionState::Open,
                ..
            } if open.contains(id) => questions.first().map(|q| q.question.clone()),
            _ => None,
        })
}

pub fn entries(ui: &Ui) -> Vec<Entry> {
    let demo = ui.demo();
    let shown = ui.shown.get();
    let session = &demo.sessions[shown];
    let unseen = demo
        .review
        .iter()
        .filter(|r| r.standing == Standing::Unseen)
        .count();
    let open = (0..demo.sessions.len()).any(|i| ui.open_in(i) > 0);
    let mut b = Builder {
        entries: Vec::new(),
        heading: None,
    };

    b.group("Suggested");
    let mut asked = 0;
    for (i, s) in demo.sessions.iter().enumerate() {
        if asked == 3 {
            break;
        }
        if let Some(q) = open_question(ui, i) {
            asked += 1;
            b.add(
                format!(
                    "Answer: {} › {} — {}",
                    demo.projects[s.project].name,
                    s.name,
                    head(&q, 36)
                ),
                "",
                Action::Show(i),
            );
        }
    }
    b.key("New session", Action::New);
    if unseen > 0 {
        b.add(
            format!("Review queue ({unseen} unseen)"),
            hint_for(Action::Drawer(Tab::Review)),
            Action::Drawer(Tab::Review),
        );
    }

    b.group("Sessions");
    for (i, s) in demo.sessions.iter().enumerate() {
        if s.status != Status::Ended && ui.listed(i) {
            b.add(
                format!("{} › {}", demo.projects[s.project].name, s.name),
                demo.hubs[s.hub].name,
                Action::Show(i),
            );
        }
    }

    b.group("This session");
    if session.status != Status::Ended {
        b.key("Write a message", Action::Write);
    }
    if session.status == Status::Running {
        b.key("Stop the turn", Action::Ask(Confirm::Stop));
    }
    if session.status != Status::Ended {
        b.key("Clear the conversation", Action::Ask(Confirm::Clear));
        b.key("End the session", Action::Ask(Confirm::End));
    }
    let watching = ui.watched.get().get(shown).copied().unwrap_or(false);
    b.key(if watching { "Unwatch" } else { "Watch" }, Action::Watch);
    b.key("Load earlier rows", Action::LoadEarlier);
    b.key("Git of this session", Action::Open(Screen::Git));

    b.group("Open");
    b.key("New session", Action::New);
    if open {
        b.key("Open questions", Action::Drawer(Tab::Questions));
    }
    b.key("Review queue", Action::Drawer(Tab::Review));
    b.key("Notifications", Action::Drawer(Tab::Notifications));

    b.group("Views");
    b.key("Projects", Action::Open(Screen::Projects));
    b.key("Usage", Action::Open(Screen::Usage));
    b.key("Hubs", Action::Open(Screen::Hubs));
    b.key("Locks and landings", Action::Open(Screen::Locks));
    b.key("Keys", Action::Keys);

    b.group("App");
    b.add(
        "Reconnect all",
        "",
        Action::Info("prototype: would reconnect every hub"),
    );
    b.add(
        "Running tasks in full",
        "",
        Action::Info("prototype: would show the running tasks"),
    );
    b.key("Quit", Action::Quit);
    b.entries
}
