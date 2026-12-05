//! The start screen: pick a hub and a root, browse folders, make one, choose a model and an agent
//! and start a session there; below, this client's starts and what became of them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{FolderListing, ServerMsg, StartOptions};
use claude_transcript::starts::{StartState, StartView, Want};
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, Length, Overflow, Style};
use tuidom_components::{KeyHint, KeyHintProps, StatusBar, StatusBarProps};
use tuidom_ui::{Signal, View, derived, dyn_spans, effect, fragment, state, view};

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::requests::Reply;
use crate::session_ui::Session;
use crate::toasts::Toasts;
use crate::ui::{bold, fixed, grow};

/// How far into starting a session the screen is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Hub,
    Root,
    Browse,
    Form,
}

/// What a request has come to, for the screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Load<T> {
    Loading,
    Failed(String),
    Ready(T),
}

/// A form choice: its value (None: the default or no agent) and its label.
type Choice = (Option<String>, String);

/// One line of the folder list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRow {
    /// None for `..`.
    pub name: Option<String>,
    pub label: String,
}

/// `..` (below the root) and the subfolders with their branch.
pub fn folder_rows(listing: &FolderListing) -> Vec<FolderRow> {
    let mut rows = Vec::new();
    if !listing.path.is_empty() {
        rows.push(FolderRow {
            name: None,
            label: "..".to_string(),
        });
    }
    for f in &listing.folders {
        let label = match (&f.branch, f.git) {
            (Some(branch), _) => format!("{}/  {branch}", f.name),
            (None, true) => format!("{}/  git", f.name),
            (None, false) => format!("{}/", f.name),
        };
        rows.push(FolderRow {
            name: Some(f.name.clone()),
            label,
        });
    }
    rows
}

/// `a/b` joined with `c`.
pub fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{path}/{name}")
    }
}

/// The parent of a `/`-separated path.
pub fn parent(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(up, _)| up.to_string())
        .unwrap_or_default()
}

/// A start's state as the list shows it.
pub fn state_text(view: &StartView) -> String {
    match view.state {
        StartState::Sending => "sending".to_string(),
        StartState::Starting => "starting".to_string(),
        StartState::Launched => "launched".to_string(),
        StartState::Ready => "ready".to_string(),
        StartState::Failed => format!("failed: {}", view.reason.as_deref().unwrap_or("unknown")),
        StartState::Lost => "lost".to_string(),
    }
}

/// The first line to show so that `selected` is in a window of `height` lines.
pub fn window_top(selected: usize, height: usize) -> usize {
    if height == 0 {
        0
    } else {
        (selected + 1).saturating_sub(height)
    }
}

#[derive(Clone)]
pub struct Starter {
    sessions: SharedSessions,
    board: SharedBoard,
    links: Links,
    session: Session,
    toasts: Toasts,
    pub open: Signal<bool>,
    stage: Signal<Stage>,
    hub: Signal<Option<String>>,
    root: Signal<Option<String>>,
    path: Signal<String>,
    sel: Signal<usize>,
    /// The name being typed for a new folder.
    naming: Signal<Option<String>>,
    /// Progress only (`Making the folder…`); results are toasts.
    note: Signal<String>,
    model_sel: Signal<usize>,
    agent_sel: Signal<usize>,
    /// 0: the model list has the keys, 1: the agent list.
    field: Signal<u8>,
    /// Starts sent from here, to open once ready: hub and start id.
    watched: Arc<Mutex<Vec<(String, String)>>>,
    /// Watched starts whose failure has been shown as a toast.
    toasted: Arc<Mutex<Vec<String>>>,
    /// A folder being made, waiting for the hub's word.
    creating: Arc<Mutex<Option<Want>>>,
    counter: Arc<AtomicU64>,
    size: Signal<(u16, u16)>,
}

impl Starter {
    pub fn new(
        sessions: SharedSessions,
        board: SharedBoard,
        links: Links,
        session: Session,
        toasts: Toasts,
    ) -> Starter {
        let starter = Starter {
            sessions,
            board,
            links,
            session,
            toasts,
            open: state(false),
            stage: state(Stage::Hub),
            hub: state(None),
            root: state(None),
            path: state(String::new()),
            sel: state(0),
            naming: state(None),
            note: state(String::new()),
            model_sel: state(0),
            agent_sel: state(0),
            field: state(0),
            watched: Arc::new(Mutex::new(Vec::new())),
            toasted: Arc::new(Mutex::new(Vec::new())),
            creating: Arc::new(Mutex::new(None)),
            counter: Arc::new(AtomicU64::new(0)),
            size: state((0, 0)),
        };
        let driven = starter.clone();
        effect(move || driven.drive());
        starter
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// The connected hubs: id and machine.
    fn hubs(&self) -> Vec<(String, String)> {
        self.board.read(|b| {
            b.hubs()
                .filter(|(_, h)| matches!(h.status, HubStatus::Connected { .. }))
                .map(|(id, h)| (id.to_string(), h.machine.clone()))
                .collect()
        })
    }

    fn reset(&self) {
        self.watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.sel.set(0);
        self.naming.set(None);
        self.note.set(String::new());
        self.model_sel.set(0);
        self.agent_sel.set(0);
        self.field.set(0);
        self.path.set(String::new());
        self.root.set(None);
    }

    /// Opens the screen on the first step.
    pub fn begin(&self) {
        self.reset();
        let hubs = self.hubs();
        if hubs.len() == 1 {
            self.hub.set(Some(hubs[0].0.clone()));
            self.stage.set(Stage::Root);
        } else {
            self.hub.set(None);
            self.stage.set(Stage::Hub);
        }
        self.open.set(true);
    }

    /// Opens the screen in a folder, on the form or (to show the starts) the folder list.
    pub fn begin_at(&self, hub: &str, root: &str, path: &str, stage: Stage) {
        let keep = self
            .watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        self.reset();
        *self.watched.lock().unwrap_or_else(|e| e.into_inner()) = keep;
        self.hub.set(Some(hub.to_string()));
        self.root.set(Some(root.to_string()));
        self.path.set(path.to_string());
        self.stage.set(stage);
        self.open.set(true);
    }

    pub fn close(&self) {
        self.watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.open.set(false);
    }

    /// Sends a start and watches it, to open its session once it is ready.
    pub fn send_start(
        &self,
        hub: &str,
        root: &str,
        path: &str,
        model: Option<String>,
        agent: Option<String>,
        resume: Option<String>,
    ) -> bool {
        let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let id = format!("tui-start-{}-{n}", hubs::now_ms());
        let msg = self.sessions.change(|s| {
            (
                true,
                s.start(hub, &id, root, path, model, agent, resume, hubs::now_ms()),
            )
        });
        if !self.links.send(hub, msg) {
            self.sessions.change(|s| {
                s.start_not_sent(hub, &id);
                (true, ())
            });
            self.toasts.fail("Not sent", "machine offline");
            return false;
        }
        self.watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((hub.to_string(), id));
        true
    }

    fn reply(&self, hub: &str, want: &Want) -> Option<Reply> {
        self.sessions.read(|s| s.request(hub, want).cloned())
    }

    /// Asks again, unless the same ask is out.
    fn ask(&self, hub: &str, want: Want) {
        let msg = self
            .sessions
            .change(|s| (false, s.ask(hub, want, hubs::now_ms(), None)));
        if let Some(msg) = msg {
            self.links.send(hub, msg);
        }
    }

    /// Asks once: nothing is sent when the want has been asked before.
    fn ensure(&self, hub: &str, want: &Want) {
        if self.reply(hub, want).is_none() {
            self.ask(hub, want.clone());
        }
    }

    fn roots(&self, hub: &str) -> Load<StartOptions> {
        match self.reply(hub, &Want::Roots) {
            None | Some(Reply::Waiting) => Load::Loading,
            Some(Reply::Failed(r)) => Load::Failed(r),
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::Roots(o) => Load::Ready(o),
                _ => Load::Loading,
            },
        }
    }

    fn folder(&self, hub: &str, root: &str, path: &str) -> Load<FolderListing> {
        let want = Want::Folder {
            root: root.to_string(),
            path: path.to_string(),
        };
        match self.reply(hub, &want) {
            None | Some(Reply::Waiting) => Load::Loading,
            Some(Reply::Failed(r)) => Load::Failed(r),
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::Folder(l) => match l.reason {
                    Some(reason) => Load::Failed(reason),
                    None => Load::Ready(l),
                },
                _ => Load::Loading,
            },
        }
    }

    /// Asks for what the screen shows, picks the only root, notes a made folder and opens the
    /// session of a start that is ready.
    fn drive(&self) {
        if !self.open.get() {
            return;
        }
        self.sessions.revision().get();
        let stage = self.stage.get();
        let hub = self.hub.get();
        let root = self.root.get();
        let path = self.path.get();
        let Some(hub) = hub else {
            return;
        };
        self.ensure(&hub, &Want::Roots);
        if stage == Stage::Root
            && let Load::Ready(options) = self.roots(&hub)
            && options.roots.len() == 1
        {
            self.root.set(Some(options.roots[0].clone()));
            self.path.set(String::new());
            self.stage.set(Stage::Browse);
            self.sel.set(0);
            return;
        }
        if let Some(root) = &root
            && matches!(stage, Stage::Browse | Stage::Form)
        {
            self.ensure(
                &hub,
                &Want::Folder {
                    root: root.clone(),
                    path: path.clone(),
                },
            );
        }
        self.settle_creating(&hub);
        self.open_ready(&hub);
    }

    fn settle_creating(&self, hub: &str) {
        let want = self
            .creating
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(want) = want else {
            return;
        };
        let Some(Reply::Answered(msg)) = self.reply(hub, &want) else {
            if matches!(self.reply(hub, &want), Some(Reply::Failed(_))) {
                *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.note.set(String::new());
                self.toasts.fail("Couldn't make the folder", "");
            }
            return;
        };
        *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.note.set(String::new());
        let ServerMsg::FolderCreated(c) = *msg else {
            return;
        };
        match c.reason {
            Some(reason) => self
                .toasts
                .fail(&format!("Couldn't make {}", c.name), &reason),
            None => {
                self.toasts.info(&format!("Made {}", c.name));
                self.ask(
                    hub,
                    Want::Folder {
                        root: c.root,
                        path: c.path,
                    },
                );
            }
        }
    }

    /// Opens the session of a watched start once it is ready and on the board, whichever came
    /// first.
    fn open_ready(&self, hub: &str) {
        let watched = self
            .watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if watched.is_empty() {
            return;
        }
        let starts = self.sessions.read(|s| s.starts(hub));
        for (h, id) in watched {
            if h != hub {
                continue;
            }
            let failed = starts
                .iter()
                .find(|v| v.start_id == id && v.state == StartState::Failed);
            if let Some(v) = failed {
                let first = {
                    let mut toasted = self.toasted.lock().unwrap_or_else(|e| e.into_inner());
                    let first = !toasted.contains(&id);
                    if first {
                        toasted.push(id.clone());
                    }
                    first
                };
                if first {
                    self.toasts
                        .fail("Start failed", v.reason.as_deref().unwrap_or("unknown"));
                }
            }
            let ready = starts
                .iter()
                .find(|v| v.start_id == id && v.state == StartState::Ready && v.on_board);
            if let Some(session_id) = ready.and_then(|v| v.session_id.clone()) {
                self.close();
                self.session.show(hub, &session_id, None);
                return;
            }
        }
    }

    fn back(&self) {
        match self.stage.get() {
            Stage::Form => {
                self.stage.set(Stage::Browse);
                self.sel.set(0);
            }
            Stage::Browse => {
                let hub = self.hub.get();
                let roots = hub
                    .as_deref()
                    .map(|h| match self.roots(h) {
                        Load::Ready(o) => o.roots.len(),
                        _ => 0,
                    })
                    .unwrap_or(0);
                if roots > 1 {
                    self.root.set(None);
                    self.stage.set(Stage::Root);
                    self.sel.set(0);
                } else {
                    self.close();
                }
            }
            _ => self.close(),
        }
    }

    fn go_up(&self) {
        let path = self.path.get();
        if path.is_empty() {
            self.back();
        } else {
            self.path.set(parent(&path));
            self.sel.set(0);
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
        if let Some(name) = self.naming.get() {
            self.naming_key(key.code, name);
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                if self.stage.get() == Stage::Form {
                    self.back();
                } else {
                    self.close();
                }
                return;
            }
            KeyCode::Char(':') => {
                palette.set(true);
                return;
            }
            KeyCode::Char('?') => {
                help.set(true);
                return;
            }
            _ => {}
        }
        match self.stage.get() {
            Stage::Hub => self.list_key(key.code),
            Stage::Root => self.list_key(key.code),
            Stage::Browse => self.browse_key(key.code),
            Stage::Form => self.form_key(key.code),
        }
    }

    fn naming_key(&self, code: KeyCode, mut name: String) {
        match code {
            KeyCode::Esc => self.naming.set(None),
            KeyCode::Backspace => {
                name.pop();
                self.naming.set(Some(name));
            }
            KeyCode::Char(c) => {
                name.push(c);
                self.naming.set(Some(name));
            }
            KeyCode::Enter => {
                let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
                    return;
                };
                if name.trim().is_empty() {
                    self.naming.set(None);
                    return;
                }
                let want = Want::Created {
                    root,
                    path: self.path.get(),
                    name: name.trim().to_string(),
                };
                *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = Some(want.clone());
                self.ask(&hub, want);
                self.note.set("Making the folder…".to_string());
                self.naming.set(None);
            }
            _ => {}
        }
    }

    fn move_sel(&self, code: KeyCode, len: usize) -> bool {
        let at = self.sel.get().min(len.saturating_sub(1));
        let to = match code {
            KeyCode::Char('j') | KeyCode::Down => (at + 1).min(len.saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => at.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => len.saturating_sub(1),
            _ => return false,
        };
        self.sel.set(to);
        true
    }

    /// The hub or root list.
    fn list_key(&self, code: KeyCode) {
        let items = self.pick_items();
        if self.move_sel(code, items.len()) {
            return;
        }
        match code {
            KeyCode::Enter | KeyCode::Char('l') => {
                let Some(item) = items.get(self.sel.get().min(items.len().saturating_sub(1)))
                else {
                    return;
                };
                if self.stage.get() == Stage::Hub {
                    self.hub.set(Some(item.0.clone()));
                    self.stage.set(Stage::Root);
                } else {
                    self.root.set(Some(item.0.clone()));
                    self.path.set(String::new());
                    self.stage.set(Stage::Browse);
                }
                self.sel.set(0);
            }
            KeyCode::Char('r') => {
                if let Some(hub) = self.hub.get() {
                    self.ask(&hub, Want::Roots);
                }
            }
            KeyCode::Char('h') | KeyCode::Backspace => {
                if self.stage.get() == Stage::Root && self.hubs().len() > 1 {
                    self.hub.set(None);
                    self.stage.set(Stage::Hub);
                    self.sel.set(0);
                } else {
                    self.close();
                }
            }
            _ => {}
        }
    }

    /// What the hub or root list holds: the value and its label.
    fn pick_items(&self) -> Vec<(String, String)> {
        match self.stage.get() {
            Stage::Hub => self.hubs(),
            Stage::Root => match self.hub.get().map(|h| self.roots(&h)) {
                Some(Load::Ready(o)) => o.roots.into_iter().map(|r| (r.clone(), r)).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn browse_key(&self, code: KeyCode) {
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return;
        };
        let path = self.path.get();
        let listing = match self.folder(&hub, &root, &path) {
            Load::Ready(l) => Some(l),
            _ => None,
        };
        let rows = listing.as_ref().map(folder_rows).unwrap_or_default();
        if self.move_sel(code, rows.len()) {
            return;
        }
        match code {
            KeyCode::Enter | KeyCode::Char('l') => {
                let Some(row) = rows.get(self.sel.get().min(rows.len().saturating_sub(1))) else {
                    return;
                };
                match &row.name {
                    None => self.go_up(),
                    Some(name) => {
                        self.path.set(join(&path, name));
                        self.sel.set(0);
                    }
                }
            }
            KeyCode::Char('h') | KeyCode::Backspace => self.go_up(),
            KeyCode::Char('N') => self.naming.set(Some(String::new())),
            KeyCode::Char('s') => {
                if listing.is_some() {
                    self.stage.set(Stage::Form);
                    self.model_sel.set(0);
                    self.agent_sel.set(0);
                    self.field.set(0);
                    self.note.set(String::new());
                } else {
                    self.toasts.fail("The folder isn't loaded yet", "");
                }
            }
            KeyCode::Char('r') => self.ask(&hub, Want::Folder { root, path }),
            _ => {}
        }
    }

    /// The model choices (None is the hub's default) and the agent choices (None: no agent).
    fn choices(&self) -> (Vec<Choice>, Vec<Choice>) {
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return (Vec::new(), Vec::new());
        };
        let mut models = vec![(None, "default".to_string())];
        if let Load::Ready(o) = self.roots(&hub) {
            for m in o.models {
                let label = if o.default_model.as_deref() == Some(m.as_str()) {
                    format!("{m}  (default)")
                } else {
                    m.clone()
                };
                models.push((Some(m), label));
            }
        }
        let mut agents = vec![(None, "none".to_string())];
        if let Load::Ready(l) = self.folder(&hub, &root, &self.path.get()) {
            for a in l.agents {
                agents.push((Some(a.name.clone()), format!("{}  ({})", a.name, a.source)));
            }
        }
        (models, agents)
    }

    fn form_key(&self, code: KeyCode) {
        let (models, agents) = self.choices();
        let field = self.field.get();
        match code {
            KeyCode::Tab => self.field.set(1 - field.min(1)),
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Char('k') | KeyCode::Up => {
                let (sel, len) = if field == 0 {
                    (self.model_sel, models.len())
                } else {
                    (self.agent_sel, agents.len())
                };
                let at = sel.get().min(len.saturating_sub(1));
                let to = if matches!(code, KeyCode::Char('j') | KeyCode::Down) {
                    (at + 1).min(len.saturating_sub(1))
                } else {
                    at.saturating_sub(1)
                };
                sel.set(to);
            }
            KeyCode::Enter => {
                let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
                    return;
                };
                let model = models
                    .get(self.model_sel.get().min(models.len().saturating_sub(1)))
                    .and_then(|m| m.0.clone());
                let agent = agents
                    .get(self.agent_sel.get().min(agents.len().saturating_sub(1)))
                    .and_then(|a| a.0.clone());
                self.send_start(&hub, &root, &self.path.get(), model, agent, None);
            }
            _ => {}
        }
    }

    fn title(&self) -> String {
        let hub = self.hub.get();
        let machine = hub.as_ref().and_then(|h| {
            self.hubs()
                .into_iter()
                .find(|(id, _)| id == h)
                .map(|(_, m)| m)
        });
        match self.stage.get() {
            Stage::Hub => "New session  pick a machine".to_string(),
            Stage::Root => format!(
                "New session  {}  pick a folder root",
                machine.unwrap_or_default()
            ),
            Stage::Browse => format!("New session  {}  folders", machine.unwrap_or_default()),
            Stage::Form => format!("New session  {}  start here", machine.unwrap_or_default()),
        }
    }

    /// The list's lines, the one the selection is on, and the lines kept under the list (the new
    /// folder's name, the note and the starts), which stay on screen however long the list is.
    fn lines(&self) -> (Vec<Vec<Span>>, usize, Vec<Vec<Span>>) {
        self.sessions.revision().get();
        let plain = SpanStyle::default();
        let dim = SpanStyle::default().color(Color::var("--muted-foreground"));
        let bad = SpanStyle::default().color(Color::var("--destructive"));
        let picked = SpanStyle::default().background(Color::var("--accent"));
        let line = |text: String, style: SpanStyle| vec![Span::new(text, style)];
        let mut out: Vec<Vec<Span>> = Vec::new();
        let mut at = 0;
        let hub = self.hub.get();
        let stage = self.stage.get();
        let sel = self.sel.get();
        let mark = |on: bool| if on { "> " } else { "  " };
        match stage {
            Stage::Hub | Stage::Root => {
                let items = self.pick_items();
                if stage == Stage::Root {
                    match hub.as_deref().map(|h| self.roots(h)) {
                        Some(Load::Loading) | None => {
                            out.push(line("Loading…".into(), dim.clone()))
                        }
                        Some(Load::Failed(r)) => out.push(line(
                            format!("Couldn't load ({r})  r asks again"),
                            bad.clone(),
                        )),
                        Some(Load::Ready(o)) if o.roots.is_empty() => out.push(line(
                            "Starting is off on this hub (no roots)".into(),
                            dim.clone(),
                        )),
                        Some(Load::Ready(_)) => {}
                    }
                } else if items.is_empty() {
                    out.push(line("No hub is connected".into(), dim.clone()));
                }
                let sel = sel.min(items.len().saturating_sub(1));
                for (i, (_, label)) in items.iter().enumerate() {
                    if i == sel {
                        at = out.len();
                    }
                    out.push(line(
                        format!("{}{label}", mark(i == sel)),
                        if i == sel {
                            picked.clone()
                        } else {
                            plain.clone()
                        },
                    ));
                }
            }
            Stage::Browse | Stage::Form => {
                let (Some(h), Some(root)) = (hub.as_deref(), self.root.get()) else {
                    return (out, 0, Vec::new());
                };
                let path = self.path.get();
                let here = if path.is_empty() {
                    root.clone()
                } else {
                    format!("{root}/{path}")
                };
                match self.folder(h, &root, &path) {
                    Load::Loading => {
                        out.push(line(here, bold_span()));
                        out.push(line("Loading…".into(), dim.clone()));
                    }
                    Load::Failed(r) => {
                        out.push(line(here, bold_span()));
                        out.push(line(
                            format!("Couldn't load ({r})  r asks again"),
                            bad.clone(),
                        ));
                    }
                    Load::Ready(l) => {
                        let branch = l
                            .branch
                            .as_deref()
                            .map(|b| format!("  {b}"))
                            .unwrap_or_default();
                        out.push(line(format!("{here}{branch}"), bold_span()));
                        if stage == Stage::Browse {
                            let rows = folder_rows(&l);
                            let sel = sel.min(rows.len().saturating_sub(1));
                            if rows.is_empty() {
                                out.push(line("No folders here".into(), dim.clone()));
                            }
                            for (i, row) in rows.iter().enumerate() {
                                if i == sel {
                                    at = out.len();
                                }
                                out.push(line(
                                    format!("{}{}", mark(i == sel), row.label),
                                    if i == sel {
                                        picked.clone()
                                    } else {
                                        plain.clone()
                                    },
                                ));
                            }
                        } else {
                            let (models, agents) = self.choices();
                            let field = self.field.get();
                            for (title, items, sel, mine) in [
                                ("Model", &models, self.model_sel.get(), field == 0),
                                ("Agent", &agents, self.agent_sel.get(), field == 1),
                            ] {
                                out.push(line(
                                    format!(
                                        "{title}{}",
                                        if mine {
                                            "  (j/k, Tab for the other)"
                                        } else {
                                            ""
                                        }
                                    ),
                                    dim.clone(),
                                ));
                                let sel = sel.min(items.len().saturating_sub(1));
                                for (i, (_, label)) in items.iter().enumerate() {
                                    if i == sel && mine {
                                        at = out.len();
                                    }
                                    out.push(line(
                                        format!("{}{label}", mark(i == sel)),
                                        if i == sel && mine {
                                            picked.clone()
                                        } else {
                                            plain.clone()
                                        },
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        let list_end = out.len();
        if matches!(stage, Stage::Browse | Stage::Form)
            && let Some(name) = self.naming.get()
        {
            out.push(line(
                format!("New folder: {name}_   Enter makes it, Esc cancels"),
                plain.clone(),
            ));
        }
        let note = self.note.get();
        if !note.is_empty() {
            out.push(line(note, dim.clone()));
        }
        if let Some(h) = hub.as_deref() {
            let starts = self.sessions.read(|s| s.starts(h));
            if !starts.is_empty() {
                out.push(line(String::new(), plain.clone()));
                out.push(line("Starts".into(), bold_span()));
            }
            for v in starts.iter().rev().take(6) {
                let place = if v.path.is_empty() {
                    "(root)".to_string()
                } else {
                    v.path.clone()
                };
                let what = match (&v.resume, &v.model) {
                    (Some(_), _) => "resume".to_string(),
                    (None, Some(m)) => m.clone(),
                    (None, None) => "default".to_string(),
                };
                let style = if v.state == StartState::Failed {
                    bad.clone()
                } else {
                    plain.clone()
                };
                out.push(line(format!("  {place}  {what}  {}", state_text(v)), style));
                if v.state == StartState::Failed
                    && let Some(output) = &v.output
                {
                    for l in output
                        .lines()
                        .rev()
                        .take(4)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                    {
                        out.push(line(format!("    {l}"), dim.clone()));
                    }
                }
            }
        }
        let tail = out.split_off(list_end);
        (out, at, tail)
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
                let (lines, at, tail) = this.lines();
                let height = usize::from(this.size.get().1).max(1);
                let body = height.saturating_sub(tail.len()).max(height.min(3));
                let top = window_top(at, body);
                lines
                    .into_iter()
                    .skip(top)
                    .take(body)
                    .chain(tail)
                    .take(height)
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
                        view! { KeyHint { key: "Enter".to_string(), label: "in/start".to_string() } },
                        view! { KeyHint { key: "h".to_string(), label: "up".to_string() } },
                        view! { KeyHint { key: "N".to_string(), label: "new folder".to_string() } },
                        view! { KeyHint { key: "s".to_string(), label: "start here".to_string() } },
                        view! { KeyHint { key: "Esc".to_string(), label: "back".to_string() } },
                    ]),
                },
            }
        }
    }
}

fn bold_span() -> SpanStyle {
    SpanStyle::default().bold()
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
    use claude_hub::protocol::FolderEntry;

    use super::*;

    fn listing(path: &str, folders: &[(&str, bool, Option<&str>)]) -> FolderListing {
        FolderListing {
            root: "/r".into(),
            path: path.into(),
            folders: folders
                .iter()
                .map(|(name, git, branch)| FolderEntry {
                    name: name.to_string(),
                    git: *git,
                    branch: branch.map(str::to_string),
                })
                .collect(),
            git: false,
            branch: None,
            agents: Vec::new(),
            reason: None,
        }
    }

    #[test]
    fn the_root_has_no_up_row_and_a_subfolder_has() {
        let folders = [("proj", true, Some("dev")), ("plain", false, None)];
        let rows = folder_rows(&listing("", &folders));
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["proj/  dev", "plain/"]);
        let rows = folder_rows(&listing("a", &folders));
        assert_eq!(rows[0].name, None);
        assert_eq!(rows[0].label, "..");
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn paths_join_and_go_up() {
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("a/b", "c"), "a/b/c");
        assert_eq!(parent("a/b/c"), "a/b");
        assert_eq!(parent("a"), "");
        assert_eq!(parent(""), "");
    }

    #[test]
    fn the_window_keeps_the_selection_in_view() {
        assert_eq!(window_top(0, 5), 0);
        assert_eq!(window_top(4, 5), 0);
        assert_eq!(window_top(5, 5), 1);
        assert_eq!(window_top(9, 0), 0);
    }
}
