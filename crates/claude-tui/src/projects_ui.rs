//! The project list: the folders under the hubs' roots that have sessions, and each one's past
//! sessions, to open a live one or continue a past one.

use claude_hub::protocol::{KnownProject, PastSession, ServerMsg};
use claude_transcript::backends;
use claude_transcript::starts::Want;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};

use tuidom_components::{Column, Fact, LabelTone, Table};
use tuidom_ui::{NodeRef, Signal, View, derived, effect, node_ref, on_mount, state, view};

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::inbox_ui::age_text;
use crate::nav;
use crate::requests::Reply;
use crate::session_ui::Session;
use crate::start_ui::{Stage, Starter};
use crate::style::{empty, failure, full_footer, full_header, group, grow, main_column, muted};

/// A known project with the hub it is on.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
    pub hub_id: String,
    pub machine: String,
    pub project: KnownProject,
}

/// The project list's columns; `multi` puts the machine first.
pub fn project_columns(multi: bool) -> Vec<Column> {
    let mut columns = Vec::new();
    if multi {
        columns.push(Column::new("Machine", 10));
    }
    columns.extend([
        Column::new("Project", 20),
        Column::new("Path", 24).grow(),
        Column::new("Sessions", 12),
        Column::new("Live", 8),
        Column::new("Last", 6),
    ]);
    columns
}

/// The cells of a project row: machine (when `multi`), name, path, sessions, live count, last used.
pub fn project_cells(row: &ProjectRow, now_ms: u64, multi: bool) -> Vec<String> {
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
    let mut cells = Vec::new();
    if multi {
        cells.push(row.machine.clone());
    }
    cells.extend([
        p.name.clone(),
        path.to_string(),
        format!("{} sessions", p.sessions),
        live,
        age_text(p.last_ms, now_ms),
    ]);
    cells
}

/// A past session's columns.
pub fn past_columns() -> Vec<Column> {
    vec![
        Column::new("When", 6),
        Column::new("Name", 70).grow(),
        Column::new("", 6),
    ]
}

/// The cells of a past session: when, title, `live`.
pub fn past_cells(past: &PastSession, now_ms: u64) -> Vec<String> {
    vec![
        age_text(past.last_ms, now_ms),
        past.title.replace('\n', " "),
        if past.live { "live" } else { "" }.to_string(),
    ]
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
    /// The model chosen for resumes (None: not chosen, so the hub's default applies).
    model: Signal<Option<String>>,
    sel: Signal<usize>,
    wrap: NodeRef,
    wrap_past: NodeRef,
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
            model: state(None),
            sel: state(0),
            wrap: node_ref(),
            wrap_past: node_ref(),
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
            Some(p) => {
                self.ensure(&p.hub_id, &Want::Roots);
                self.ensure(
                    &p.hub_id,
                    &Want::ProjectSessions {
                        root: p.root,
                        path: p.path,
                    },
                );
            }
        }
    }

    /// The models a resume on `hub` may take on `backend`, with None ("default") first when it
    /// names no default model, and its default.
    fn model_choices(
        &self,
        hub: &str,
        backend: Option<&str>,
    ) -> (Vec<Option<String>>, Option<String>) {
        let Some(o) = self.starter.options(hub) else {
            return (Vec::new(), None);
        };
        let offer = backends::offer(&o, backend);
        let mut choices = Vec::new();
        if offer.default_model.is_none() {
            choices.push(None);
        }
        choices.extend(offer.models.into_iter().map(Some));
        (choices, offer.default_model)
    }

    /// The model the next resume takes: the one chosen if the backend has it, else its default.
    fn model_now(&self, hub: &str, backend: Option<&str>) -> Option<String> {
        let (choices, default) = self.model_choices(hub, backend);
        let chosen = self.model.get();
        if chosen.is_some() && choices.contains(&chosen) {
            chosen
        } else {
            default
        }
    }

    fn cycle_model(&self, hub: &str, backend: Option<&str>) {
        let (choices, _) = self.model_choices(hub, backend);
        if choices.is_empty() {
            return;
        }
        let now = self.model_now(hub, backend);
        let next = choices
            .iter()
            .position(|c| *c == now)
            .map_or(0, |i| (i + 1) % choices.len());
        self.model.set(choices[next].clone());
    }

    /// The backend of the past session in the selected row, when it isn't Claude's.
    fn selected_backend(&self, p: &Picked) -> Option<String> {
        let pasts = self.pasts(p).ok()?;
        let at = self.sel.get().min(pasts.len().checked_sub(1)?);
        backends::other(pasts[at].backend.as_deref()).map(str::to_string)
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

    /// What Enter does on row `at` of the list in view.
    fn activate(&self, at: usize) {
        let picked = self.past.get();
        match &picked {
            None => {
                let (rows, _) = self.projects();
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
                    self.ensure(&picked.hub_id, &Want::Roots);
                    self.model.set(None);
                    self.past.set(Some(picked));
                    self.sel.set(0);
                }
            }
            Some(p) => {
                let pasts = self.pasts(p).unwrap_or_default();
                let Some(past) = pasts.get(at) else {
                    return;
                };
                self.open.set(false);
                let backend = backends::other(past.backend.as_deref());
                let model = self.model_now(&p.hub_id, backend);
                if past.live {
                    self.session.show(&p.hub_id, &past.session_id, None);
                } else {
                    self.starter.send_start(
                        &p.hub_id,
                        &p.root,
                        &p.path,
                        model,
                        None,
                        Some(past.session_id.clone()),
                        backend.map(str::to_string),
                    );
                }
            }
        }
    }

    /// Handles the keys the table leaves to the screen (it takes the arrows, Page keys and
    /// Enter itself).
    pub fn key(&self, key: &KeyEvent) -> bool {
        let picked = self.past.get();
        let (rows, _) = self.projects();
        let len = match &picked {
            None => rows.len(),
            Some(p) => self.pasts(p).map(|l| l.len()).unwrap_or(0),
        };
        let at = self.sel.get().min(len.saturating_sub(1));
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') | KeyCode::Char('h') => {
                if picked.is_some() {
                    self.past.set(None);
                    self.sel.set(0);
                } else {
                    self.open.set(false);
                }
            }
            KeyCode::Char('m') => {
                if let Some(p) = &picked {
                    self.cycle_model(&p.hub_id, self.selected_backend(p).as_deref());
                }
            }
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
                    self.starter.begin_at(&hub, &root, &path, Stage::Form);
                }
            }
            _ => return false,
        }
        true
    }

    /// The counts under the title.
    fn facts(&self) -> Vec<Fact> {
        self.sessions.revision().get();
        match self.past.get() {
            None => {
                let rows = self.projects().0;
                let live: u32 = rows.iter().map(|r| r.project.live).sum();
                let noun = if rows.len() == 1 {
                    "project"
                } else {
                    "projects"
                };
                let mut facts = vec![Fact::new(format!("{} {noun}", rows.len()))];
                if live > 0 {
                    facts.push(Fact::new(format!("{live} live")).tone(LabelTone::Warning));
                }
                facts
            }
            Some(p) => {
                let n = self.past_count();
                let noun = if n == 1 {
                    "past session"
                } else {
                    "past sessions"
                };
                let mut facts = vec![Fact::new(p.name.clone()), Fact::new(format!("{n} {noun}"))];
                if self.starter.options(&p.hub_id).is_some() {
                    let label = self
                        .model_now(&p.hub_id, self.selected_backend(&p).as_deref())
                        .unwrap_or_else(|| "default".to_string());
                    facts.push(Fact::new(format!("model {label}")));
                }
                facts
            }
        }
    }

    fn row_count(&self) -> usize {
        if self.past.get().is_none() {
            self.project_count()
        } else {
            self.past_count()
        }
    }

    /// Lines above the table: what is loading, what failed, or that there is nothing.
    fn notes(&self) -> Vec<String> {
        self.sessions.revision().get();
        match self.past.get() {
            None => {
                let (rows, mut notes) = self.projects();
                if rows.is_empty() && notes.is_empty() {
                    notes.push("No projects".to_string());
                }
                notes
            }
            Some(p) => match self.pasts(&p) {
                Err(note) => vec![note],
                Ok(pasts) if pasts.is_empty() => vec!["No past sessions".to_string()],
                Ok(_) => Vec::new(),
            },
        }
    }

    fn multi(&self) -> bool {
        self.hubs().len() > 1
    }

    fn project_count(&self) -> usize {
        self.sessions.revision().get();
        self.projects().0.len()
    }

    fn past_count(&self) -> usize {
        self.sessions.revision().get();
        self.past
            .get()
            .and_then(|p| self.pasts(&p).ok())
            .map_or(0, |l| l.len())
    }

    fn project_cell(&self, row: usize, column: usize) -> String {
        self.sessions.revision().get();
        let multi = self.multi();
        self.projects()
            .0
            .get(row)
            .and_then(|r| project_cells(r, hubs::now_ms(), multi).get(column).cloned())
            .unwrap_or_default()
    }

    fn past_cell(&self, row: usize, column: usize) -> String {
        self.sessions.revision().get();
        let Some(picked) = self.past.get() else {
            return String::new();
        };
        let Ok(pasts) = self.pasts(&picked) else {
            return String::new();
        };
        let Some(past) = pasts.get(row) else {
            return String::new();
        };
        let cell = past_cells(past, hubs::now_ms())
            .get(column)
            .cloned()
            .unwrap_or_default();
        match backends::other(past.backend.as_deref()) {
            // The title's column.
            Some(id) if column == 1 => {
                let name = backends::name(self.starter.options(&picked.hub_id).as_ref(), id);
                format!("{name} · {cell}")
            }
            _ => cell,
        }
    }

    fn projects_table(&self) -> View {
        let wrap = self.wrap;
        on_mount(move || nav::focus_wrapped(wrap));
        let handle = {
            let this = self.clone();
            state(Some(this.clone()))
        };
        let multi = {
            let this = self.clone();
            derived(move || this.multi())
        };
        let count = {
            let this = self.clone();
            derived(move || this.project_count())
        };
        let selected = self.sel;
        view! {
            box {
                ref: wrap,
                style: grow(),
            Table {
                columns: project_columns(multi.get()),
                count: count.get(),
                cell: move |(row, column): (usize, usize)| {
                    handle.get().expect("the projects handle is set").project_cell(row, column)
                },
                selected: selected,
                on_activate: move |at: usize| {
                    handle.get().expect("the projects handle is set").activate(at)
                },
                style: grow(),
            }
            }
        }
    }

    fn pasts_table(&self) -> View {
        let wrap = self.wrap_past;
        on_mount(move || nav::focus_wrapped(wrap));
        let handle = {
            let this = self.clone();
            state(Some(this.clone()))
        };
        let count = {
            let this = self.clone();
            derived(move || this.past_count())
        };
        let selected = self.sel;
        view! {
            box {
                ref: wrap,
                style: grow(),
            Table {
                columns: past_columns(),
                count: count.get(),
                cell: move |(row, column): (usize, usize)| {
                    handle.get().expect("the projects handle is set").past_cell(row, column)
                },
                selected: selected,
                on_activate: move |at: usize| {
                    handle.get().expect("the projects handle is set").activate(at)
                },
                style: grow(),
            }
            }
        }
    }

    fn table_area(&self) -> View {
        let this = self.clone();
        let at_list = {
            let this = this.clone();
            derived(move || this.past.get().is_none())
        };
        let handle = state(Some(this.clone()));
        view! {
            box {
                style: grow(),
                match at_list.get() {
                    true => { { handle.get().expect("the projects handle is set").projects_table() } },
                    false => { { handle.get().expect("the projects handle is set").pasts_table() } },
                },
            }
        }
    }

    /// The pane when there is nothing to list: what is loading, what failed, or that it is empty.
    fn empty_area(&self) -> View {
        let headline = self.notes().into_iter().next().unwrap_or_default();
        if headline.starts_with("Couldn't load") {
            let words = headline
                .trim_end_matches("r asks again")
                .trim_end()
                .to_string();
            failure(&words, Some(("r", "ask again")))
        } else if headline.starts_with("Loading") {
            empty(&headline, None)
        } else {
            empty(&headline, Some(("n", "new session")))
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let facts = {
            let this = this.clone();
            derived(move || this.facts())
        };
        let notes = {
            let this = this.clone();
            derived(move || {
                if this.row_count() > 0 {
                    this.notes()
                } else {
                    Vec::new()
                }
            })
        };
        let has_rows = {
            let this = this.clone();
            derived(move || {
                this.sessions.revision().get();
                this.row_count() > 0
            })
        };
        let at_list = {
            let this = this.clone();
            derived(move || this.past.get().is_none())
        };
        // Reached through a `Copy` handle, since the arms are rebuilt from `Fn` closures.
        let handle = state(Some(this.clone()));
        view! {
            box {
                style: main_column(),
                box {
                    style: group(),
                    { full_header("Projects", facts.get()) },
                    each i, note in notes.get() key = format!("{i}:{note}") {
                        text(note.clone()) { style: muted() }
                    },
                },
                match has_rows.get() {
                    true => { { handle.get().expect("the projects handle is set").table_area() } },
                    false => { { handle.get().expect("the projects handle is set").empty_area() } },
                },
                match at_list.get() {
                    true => { { project_bar(true) } },
                    false => { { project_bar(false) } },
                },
            }
        }
    }
}

fn project_bar(list: bool) -> View {
    let own: &[(&str, &str)] = if list {
        &[("enter", "past sessions"), ("n", "new session")]
    } else {
        &[("enter", "open"), ("m", "model"), ("n", "new session")]
    };
    full_footer(own, true)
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
    fn a_project_row_has_name_path_sessions_live_and_age() {
        let cells = project_cells(&row(2), 180_000, false);
        assert_eq!(cells, ["proj", "a/proj", "3 sessions", "2 live", "3m"]);
        let cells = project_cells(&row(0), 0, true);
        assert_eq!(cells[0], "jupiter");
        assert_eq!(cells[4], "");
        assert_eq!(project_columns(true).len(), 6);
        assert_eq!(project_columns(false).len(), 5);
    }

    #[test]
    fn a_past_session_row_marks_a_live_one() {
        let past = PastSession {
            backend: None,
            session_id: "s".into(),
            title: "Tidy\nup".into(),
            last_ms: 0,
            live: true,
        };
        assert_eq!(past_cells(&past, 3_600_000), ["1h", "Tidy up", "live"]);
        let past = PastSession {
            live: false,
            ..past
        };
        assert_eq!(past_cells(&past, 3_600_000)[2], "");
    }
}
