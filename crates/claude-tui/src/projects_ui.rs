//! The project list: the folders under the hubs' roots that have sessions, and each one's past
//! sessions, to open a live one or continue a past one.

use claude_hub::protocol::{KnownProject, PastSession, ServerMsg};
use claude_transcript::starts::Want;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, Length, Overflow, Style};
use tuidom_components::{KeyHint, KeyHintProps, StatusBar, StatusBarProps};
use tuidom_ui::{Signal, View, derived, dyn_spans, effect, fragment, state, view};

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::inbox_ui::age_text;
use crate::requests::Reply;
use crate::session_ui::Session;
use crate::start_ui::{Stage, Starter, window_top};
use crate::ui::{bold, cell, fixed, grow};

/// A known project with the hub it is on.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
    pub hub_id: String,
    pub machine: String,
    pub project: KnownProject,
}

/// One line of the project list: name, path, sessions, live count, last used.
pub fn project_line(row: &ProjectRow, now_ms: u64, multi: bool) -> String {
    let p = &row.project;
    let path = if p.path.is_empty() {
        "."
    } else {
        p.path.as_str()
    };
    let live = if p.live > 0 {
        format!("{} live", p.live)
    } else {
        String::new()
    };
    let machine = if multi {
        format!("{} ", cell(&row.machine, 10))
    } else {
        String::new()
    };
    format!(
        "{machine}{} {} {} {} {}",
        cell(&p.name, 20),
        cell(path, 24),
        cell(&format!("{} sessions", p.sessions), 12),
        cell(&live, 8),
        age_text(p.last_ms, now_ms)
    )
}

/// One line of a project's past sessions: title, when, `live`.
pub fn past_line(past: &PastSession, now_ms: u64) -> String {
    let live = if past.live { "  live" } else { "" };
    format!(
        "{}  {}{live}",
        cell(&past.title.replace('\n', " "), 60),
        age_text(past.last_ms, now_ms)
    )
}

enum Level {
    List,
    Past,
}

/// The project a past-session list belongs to.
#[derive(Debug, Clone, PartialEq)]
struct Picked {
    hub_id: String,
    root: String,
    path: String,
    name: String,
}

#[derive(Clone)]
pub struct Projects {
    sessions: SharedSessions,
    board: SharedBoard,
    links: Links,
    session: Session,
    starter: Starter,
    pub open: Signal<bool>,
    past: Signal<Option<Picked>>,
    sel: Signal<usize>,
    note: Signal<String>,
    size: Signal<(u16, u16)>,
}

impl Projects {
    pub fn new(
        sessions: SharedSessions,
        board: SharedBoard,
        links: Links,
        session: Session,
        starter: Starter,
    ) -> Projects {
        let projects = Projects {
            sessions,
            board,
            links,
            session,
            starter,
            open: state(false),
            past: state(None),
            sel: state(0),
            note: state(String::new()),
            size: state((0, 0)),
        };
        let driven = projects.clone();
        effect(move || driven.drive());
        projects
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn show(&self) {
        self.past.set(None);
        self.sel.set(0);
        self.note.set(String::new());
        self.open.set(true);
        for (hub, _) in self.hubs() {
            self.ask(&hub, Want::Projects);
        }
    }

    fn hubs(&self) -> Vec<(String, String)> {
        self.board.read(|b| {
            b.hubs()
                .filter(|(_, h)| matches!(h.status, HubStatus::Connected { .. }))
                .map(|(id, h)| (id.to_string(), h.machine.clone()))
                .collect()
        })
    }

    fn ask(&self, hub: &str, want: Want) {
        let msg = self
            .sessions
            .change(|s| (false, s.ask(hub, want, hubs::now_ms(), None)));
        if let Some(msg) = msg {
            self.links.send(hub, msg);
        }
    }

    fn ensure(&self, hub: &str, want: &Want) {
        if self.sessions.read(|s| s.request(hub, want).is_none()) {
            self.ask(hub, want.clone());
        }
    }

    fn drive(&self) {
        if !self.open.get() {
            return;
        }
        self.sessions.revision().get();
        match self.past.get() {
            None => {
                for (hub, _) in self.hubs() {
                    self.ensure(&hub, &Want::Projects);
                }
            }
            Some(p) => self.ensure(
                &p.hub_id,
                &Want::ProjectSessions {
                    root: p.root,
                    path: p.path,
                },
            ),
        }
    }

    /// Every hub's projects, and a line for each hub that has none to show.
    fn projects(&self) -> (Vec<ProjectRow>, Vec<String>) {
        let mut rows = Vec::new();
        let mut notes = Vec::new();
        for (hub, machine) in self.hubs() {
            match self
                .sessions
                .read(|s| s.request(&hub, &Want::Projects).cloned())
            {
                None | Some(Reply::Waiting) => notes.push(format!("Loading…  {machine}")),
                Some(Reply::Failed(r)) => {
                    notes.push(format!("Couldn't load ({r})  {machine}  r asks again"))
                }
                Some(Reply::Answered(msg)) => {
                    if let ServerMsg::Projects(list) = *msg {
                        match list.reason {
                            Some(r) => {
                                notes.push(format!("Couldn't load ({r})  {machine}  r asks again"))
                            }
                            None => {
                                for project in list.projects {
                                    rows.push(ProjectRow {
                                        hub_id: hub.clone(),
                                        machine: machine.clone(),
                                        project,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        (rows, notes)
    }

    fn pasts(&self, p: &Picked) -> Result<Vec<PastSession>, String> {
        let want = Want::ProjectSessions {
            root: p.root.clone(),
            path: p.path.clone(),
        };
        match self.sessions.read(|s| s.request(&p.hub_id, &want).cloned()) {
            None | Some(Reply::Waiting) => Err("Loading…".to_string()),
            Some(Reply::Failed(r)) => Err(format!("Couldn't load ({r})  r asks again")),
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::ProjectSessions(l) => match l.reason {
                    Some(r) => Err(format!("Couldn't load ({r})  r asks again")),
                    None => Ok(l.sessions),
                },
                _ => Err("Loading…".to_string()),
            },
        }
    }

    fn level(&self) -> Level {
        if self.past.get().is_some() {
            Level::Past
        } else {
            Level::List
        }
    }

    pub fn key(&self, key: &mut KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        key.prevent_default();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                palette.set(true);
            }
            return;
        }
        let picked = self.past.get();
        let (rows, _) = self.projects();
        let pasts = picked
            .as_ref()
            .map(|p| self.pasts(p).unwrap_or_default())
            .unwrap_or_default();
        let len = match self.level() {
            Level::List => rows.len(),
            Level::Past => pasts.len(),
        };
        let at = self.sel.get().min(len.saturating_sub(1));
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') | KeyCode::Char('h') => {
                if picked.is_some() {
                    self.past.set(None);
                    self.sel.set(0);
                } else {
                    self.open.set(false);
                }
            }
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Char('j') | KeyCode::Down => self.sel.set((at + 1).min(len.saturating_sub(1))),
            KeyCode::Char('k') | KeyCode::Up => self.sel.set(at.saturating_sub(1)),
            KeyCode::Char('g') | KeyCode::Home => self.sel.set(0),
            KeyCode::Char('G') | KeyCode::End => self.sel.set(len.saturating_sub(1)),
            KeyCode::Char('r') => match &picked {
                None => {
                    for (hub, _) in self.hubs() {
                        self.ask(&hub, Want::Projects);
                    }
                }
                Some(p) => self.ask(
                    &p.hub_id,
                    Want::ProjectSessions {
                        root: p.root.clone(),
                        path: p.path.clone(),
                    },
                ),
            },
            KeyCode::Char('n') => {
                let target = match &picked {
                    Some(p) => Some((p.hub_id.clone(), p.root.clone(), p.path.clone())),
                    None => rows.get(at).map(|r| {
                        (
                            r.hub_id.clone(),
                            r.project.root.clone(),
                            r.project.path.clone(),
                        )
                    }),
                };
                if let Some((hub, root, path)) = target {
                    self.open.set(false);
                    self.starter.begin_at(&hub, &root, &path, Stage::Form);
                }
            }
            KeyCode::Enter => match &picked {
                None => {
                    if let Some(r) = rows.get(at) {
                        let picked = Picked {
                            hub_id: r.hub_id.clone(),
                            root: r.project.root.clone(),
                            path: r.project.path.clone(),
                            name: r.project.name.clone(),
                        };
                        self.ask(
                            &picked.hub_id,
                            Want::ProjectSessions {
                                root: picked.root.clone(),
                                path: picked.path.clone(),
                            },
                        );
                        self.past.set(Some(picked));
                        self.sel.set(0);
                    }
                }
                Some(p) => {
                    let Some(past) = pasts.get(at) else {
                        return;
                    };
                    if past.live {
                        self.open.set(false);
                        self.session.show(&p.hub_id, &past.session_id, None);
                    } else {
                        self.open.set(false);
                        self.starter
                            .begin_at(&p.hub_id, &p.root, &p.path, Stage::Browse);
                        self.starter.send_start(
                            &p.hub_id,
                            &p.root,
                            &p.path,
                            None,
                            None,
                            Some(past.session_id.clone()),
                        );
                    }
                }
            },
            _ => {}
        }
    }

    fn title(&self) -> String {
        match self.past.get() {
            None => "Projects".to_string(),
            Some(p) => format!("Projects  {}  past sessions", p.name),
        }
    }

    fn lines(&self) -> (Vec<Vec<Span>>, usize) {
        self.sessions.revision().get();
        let now = hubs::now_ms();
        let dim = SpanStyle::default().color(Color::var("--muted-foreground"));
        let plain = SpanStyle::default();
        let picked_style = SpanStyle::default().background(Color::var("--accent"));
        let mut out = Vec::new();
        let sel = self.sel.get();
        let mut at = 0;
        match self.past.get() {
            None => {
                let multi = self.hubs().len() > 1;
                let (rows, notes) = self.projects();
                for note in notes {
                    out.push(vec![Span::new(note, dim.clone())]);
                }
                if rows.is_empty() && out.is_empty() {
                    out.push(vec![Span::new("No projects".to_string(), dim.clone())]);
                }
                let sel = sel.min(rows.len().saturating_sub(1));
                for (i, r) in rows.iter().enumerate() {
                    if i == sel {
                        at = out.len();
                    }
                    out.push(vec![Span::new(
                        format!(
                            "{}{}",
                            if i == sel { "> " } else { "  " },
                            project_line(r, now, multi)
                        ),
                        if i == sel {
                            picked_style.clone()
                        } else {
                            plain.clone()
                        },
                    )]);
                }
            }
            Some(p) => match self.pasts(&p) {
                Err(note) => out.push(vec![Span::new(note, dim.clone())]),
                Ok(pasts) => {
                    if pasts.is_empty() {
                        out.push(vec![Span::new("No past sessions".to_string(), dim.clone())]);
                    }
                    let sel = sel.min(pasts.len().saturating_sub(1));
                    for (i, past) in pasts.iter().enumerate() {
                        if i == sel {
                            at = out.len();
                        }
                        out.push(vec![Span::new(
                            format!(
                                "{}{}",
                                if i == sel { "> " } else { "  " },
                                past_line(past, now)
                            ),
                            if i == sel {
                                picked_style.clone()
                            } else {
                                plain.clone()
                            },
                        )]);
                    }
                }
            },
        }
        let note = self.note.get();
        if !note.is_empty() {
            out.push(vec![Span::new(note, dim)]);
        }
        (out, at)
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let size = self.size;
        let title = {
            let this = this.clone();
            derived(move || this.title())
        };
        let window = {
            let this = this.clone();
            derived(move || {
                let (lines, at) = this.lines();
                let height = usize::from(this.size.get().1);
                let top = window_top(at, height);
                lines
                    .into_iter()
                    .skip(top)
                    .take(height.max(1))
                    .collect::<Vec<_>>()
            })
        };
        let indexes = derived(move || (0..usize::from(size.get().1)).collect::<Vec<_>>());
        view! {
            box {
                style: grow(),
                box {
                    style: fixed(),
                    text(title.get()) { style: bold() },
                },
                box {
                    style: area(),
                    on_size_change: move |ev| size.set((ev.width, ev.height)),
                    each _, i in indexes.get() key = i {
                        box {
                            style: one_line(),
                            { dyn_spans(move || window.with(|l| l.get(i).cloned().unwrap_or_default())) },
                        }
                    },
                },
                StatusBar {
                    left: fragment([
                        view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                        view! { KeyHint { key: "Enter".to_string(), label: "open".to_string() } },
                        view! { KeyHint { key: "n".to_string(), label: "new session here".to_string() } },
                        view! { KeyHint { key: "r".to_string(), label: "reload".to_string() } },
                        view! { KeyHint { key: "Esc".to_string(), label: "back".to_string() } },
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

    fn row(live: u32) -> ProjectRow {
        ProjectRow {
            hub_id: "h".into(),
            machine: "jupiter".into(),
            project: KnownProject {
                root: "/r".into(),
                path: "a/proj".into(),
                name: "proj".into(),
                sessions: 3,
                last_ms: 0,
                live,
            },
        }
    }

    #[test]
    fn a_project_line_has_name_path_sessions_live_and_age() {
        let line = project_line(&row(2), 180_000, false);
        assert!(line.starts_with("proj "), "{line:?}");
        assert!(line.contains("a/proj"));
        assert!(line.contains("3 sessions"));
        assert!(line.contains("2 live"));
        assert!(line.ends_with("3m"));
        assert!(project_line(&row(0), 0, true).starts_with("jupiter "));
    }

    #[test]
    fn a_past_session_line_marks_a_live_one() {
        let past = PastSession {
            session_id: "s".into(),
            title: "Tidy up".into(),
            last_ms: 0,
            live: true,
        };
        assert!(past_line(&past, 3_600_000).ends_with("1h  live"));
        let past = PastSession {
            live: false,
            ..past
        };
        assert!(past_line(&past, 3_600_000).ends_with("1h"));
    }
}
