//! The start screen: pick a hub and a root, browse folders, make one, choose a model and an agent
//! and start a session there; below, this client's starts and what became of them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{FolderListing, ServerMsg, StartOptions};
use claude_transcript::starts::{StartState, StartView, Want};
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, Length, Overflow, Style};
use tuidom_components::{
    Button, ButtonProps, Combobox, ComboboxProps, KeyHint, KeyHintProps, Label, LabelProps,
    LabelTone, List, ListProps, Modal, ModalProps, SegmentedControl, SegmentedControlProps,
    StatusBar, StatusBarProps, TextInput, TextInputProps,
};
use tuidom_ui::{
    NodeRef, Signal, View, derived, dyn_spans, effect, fragment, node_ref, on_mount, state, view,
};

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::nav;
use crate::requests::Reply;
use crate::session_ui::Session;
use crate::toasts::Toasts;
use crate::ui::{bold, fixed, grow, muted};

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
    /// The new-folder dialog is open, and the name typed in it.
    naming: Signal<bool>,
    name: Signal<String>,
    /// Progress only (`Making the folder…`); results are toasts.
    note: Signal<String>,
    model_sel: Signal<usize>,
    agent_sel: Signal<Option<usize>>,
    /// Starts sent from here, to open once ready: hub and start id.
    watched: Arc<Mutex<Vec<(String, String)>>>,
    /// Watched starts whose failure has been shown as a toast.
    toasted: Arc<Mutex<Vec<String>>>,
    /// A folder being made, waiting for the hub's word.
    creating: Arc<Mutex<Option<Want>>>,
    counter: Arc<AtomicU64>,
    size: Signal<(u16, u16)>,
    /// One per stage: the arms of the screen are rebuilt as the stage changes.
    wrap_hub: NodeRef,
    wrap_root: NodeRef,
    wrap_browse: NodeRef,
    wrap_form: NodeRef,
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
            naming: state(false),
            name: state(String::new()),
            note: state(String::new()),
            model_sel: state(0),
            agent_sel: state(Some(0)),
            watched: Arc::new(Mutex::new(Vec::new())),
            toasted: Arc::new(Mutex::new(Vec::new())),
            creating: Arc::new(Mutex::new(None)),
            counter: Arc::new(AtomicU64::new(0)),
            size: state((0, 0)),
            wrap_hub: node_ref(),
            wrap_root: node_ref(),
            wrap_browse: node_ref(),
            wrap_form: node_ref(),
        };
        let driven = starter.clone();
        effect(move || driven.drive());
        starter
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// The new-folder dialog has the keys.
    pub fn modal_open(&self) -> bool {
        self.naming.get()
    }

    /// The form is showing: its controls take `j`/`k` as focus moves.
    pub fn in_form(&self) -> bool {
        self.stage.get() == Stage::Form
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
        self.naming.set(false);
        self.note.set(String::new());
        self.model_sel.set(0);
        self.agent_sel.set(Some(0));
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

    fn wrap_of(&self, stage: Stage) -> NodeRef {
        match stage {
            Stage::Hub => self.wrap_hub,
            Stage::Root => self.wrap_root,
            Stage::Browse => self.wrap_browse,
            Stage::Form => self.wrap_form,
        }
    }

    /// How many rows the list of the stage in view has.
    fn list_len(&self) -> usize {
        self.sessions.revision().get();
        match self.stage.get() {
            Stage::Hub | Stage::Root => self.pick_items().len(),
            Stage::Browse => self.browse_rows().len(),
            Stage::Form => 0,
        }
    }

    fn browse_rows(&self) -> Vec<FolderRow> {
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return Vec::new();
        };
        match self.folder(&hub, &root, &self.path.get()) {
            Load::Ready(l) => folder_rows(&l),
            _ => Vec::new(),
        }
    }

    fn row_label(&self, i: usize) -> String {
        match self.stage.get() {
            Stage::Hub | Stage::Root => self.pick_items().get(i).map(|r| r.1.clone()),
            Stage::Browse => self.browse_rows().get(i).map(|r| r.label.clone()),
            Stage::Form => None,
        }
        .unwrap_or_default()
    }

    /// Goes into row `at` of the list in view: a hub, a root or a folder.
    fn activate(&self, at: usize) {
        match self.stage.get() {
            Stage::Hub | Stage::Root => {
                let items = self.pick_items();
                let Some(item) = items.get(at) else {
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
            Stage::Browse => {
                let rows = self.browse_rows();
                match rows.get(at).map(|r| r.name.clone()) {
                    Some(None) => self.go_up(),
                    Some(Some(name)) => {
                        self.path.set(join(&self.path.get(), &name));
                        self.sel.set(0);
                    }
                    None => {}
                }
            }
            Stage::Form => {}
        }
    }

    /// The keys the screen's components leave to it. In the form only the keys that no control
    /// takes get here, so `j` and `k` are left to move focus.
    pub fn key(&self, key: &mut KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        let stage = self.stage.get();
        if stage != Stage::Form {
            key.prevent_default();
            let len = self.list_len();
            let page = usize::from(self.size.get().1).saturating_sub(1).max(2);
            if len > 0
                && let Some(to) = nav::vim_move(
                    key.code,
                    key.modifiers,
                    self.sel.get().min(len - 1),
                    len - 1,
                    page,
                )
            {
                self.sel.set(to);
                nav::scroll_wrapped(self.wrap_of(stage), to);
                return;
            }
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                key.prevent_default();
                palette.set(true);
            } else if key.code == KeyCode::Char('s') && stage == Stage::Form {
                key.prevent_default();
                self.start_from_form();
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                key.prevent_default();
                if stage == Stage::Form {
                    self.back();
                } else {
                    self.close();
                }
                return;
            }
            KeyCode::Char(':') => {
                key.prevent_default();
                palette.set(true);
                return;
            }
            KeyCode::Char('?') => {
                key.prevent_default();
                help.set(true);
                return;
            }
            _ => {}
        }
        match stage {
            Stage::Hub | Stage::Root => self.list_key(key.code),
            Stage::Browse => self.browse_key(key.code),
            Stage::Form => {}
        }
    }

    fn make_folder(&self) {
        let name = self.name.get();
        self.naming.set(false);
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return;
        };
        if name.trim().is_empty() {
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
    }

    /// The hub or root list.
    fn list_key(&self, code: KeyCode) {
        match code {
            KeyCode::Char('l') => self.activate(self.sel.get()),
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
        match code {
            KeyCode::Char('l') => self.activate(self.sel.get()),
            KeyCode::Char('h') | KeyCode::Backspace => self.go_up(),
            KeyCode::Char('N') => {
                self.name.set(String::new());
                self.naming.set(true);
            }
            KeyCode::Char('s') => {
                if matches!(self.folder(&hub, &root, &path), Load::Ready(_)) {
                    self.stage.set(Stage::Form);
                    self.model_sel.set(0);
                    self.agent_sel.set(Some(0));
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

    fn model_labels(&self) -> Vec<String> {
        self.sessions.revision().get();
        self.choices().0.into_iter().map(|c| c.1).collect()
    }

    fn agent_labels(&self) -> Vec<String> {
        self.sessions.revision().get();
        self.choices().1.into_iter().map(|c| c.1).collect()
    }

    /// Starts a session in the folder with the form's choices.
    fn start_from_form(&self) {
        let (models, agents) = self.choices();
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return;
        };
        let model = models
            .get(self.model_sel.get().min(models.len().saturating_sub(1)))
            .and_then(|m| m.0.clone());
        let agent = self
            .agent_sel
            .get()
            .and_then(|i| agents.get(i))
            .and_then(|a| a.0.clone());
        self.send_start(&hub, &root, &self.path.get(), model, agent, None);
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

    /// The lines above the controls: where we are, and what is loading, failed or empty. The
    /// second is `Bold`, `Dim` or `Bad`.
    fn head_lines(&self) -> Vec<(String, Head)> {
        self.sessions.revision().get();
        let hub = self.hub.get();
        let stage = self.stage.get();
        let mut out = Vec::new();
        match stage {
            Stage::Hub => {
                if self.pick_items().is_empty() {
                    out.push(("No hub is connected".to_string(), Head::Dim));
                }
            }
            Stage::Root => match hub.as_deref().map(|h| self.roots(h)) {
                Some(Load::Loading) | None => out.push(("Loading…".to_string(), Head::Dim)),
                Some(Load::Failed(r)) => {
                    out.push((format!("Couldn't load ({r})  r asks again"), Head::Bad))
                }
                Some(Load::Ready(o)) if o.roots.is_empty() => out.push((
                    "Starting is off on this hub (no roots)".to_string(),
                    Head::Dim,
                )),
                Some(Load::Ready(_)) => {}
            },
            Stage::Browse | Stage::Form => {
                let (Some(h), Some(root)) = (hub.as_deref(), self.root.get()) else {
                    return out;
                };
                let path = self.path.get();
                let here = if path.is_empty() {
                    root.clone()
                } else {
                    format!("{root}/{path}")
                };
                match self.folder(h, &root, &path) {
                    Load::Loading => {
                        out.push((here, Head::Bold));
                        out.push(("Loading…".to_string(), Head::Dim));
                    }
                    Load::Failed(r) => {
                        out.push((here, Head::Bold));
                        out.push((format!("Couldn't load ({r})  r asks again"), Head::Bad));
                    }
                    Load::Ready(l) => {
                        let branch = l
                            .branch
                            .as_deref()
                            .map(|b| format!("  {b}"))
                            .unwrap_or_default();
                        out.push((format!("{here}{branch}"), Head::Bold));
                        if stage == Stage::Browse && folder_rows(&l).is_empty() {
                            out.push(("No folders here".to_string(), Head::Dim));
                        }
                    }
                }
            }
        }
        out
    }

    /// The lines kept under the controls: the note and this client's starts.
    fn tail_lines(&self) -> Vec<Vec<Span>> {
        self.sessions.revision().get();
        let plain = SpanStyle::default();
        let dim = SpanStyle::default().color(Color::var("--muted-foreground"));
        let bad = SpanStyle::default().color(Color::var("--destructive"));
        let line = |text: String, style: SpanStyle| vec![Span::new(text, style)];
        let mut out: Vec<Vec<Span>> = Vec::new();
        let note = self.note.get();
        if !note.is_empty() {
            out.push(line(note, dim.clone()));
        }
        if let Some(h) = self.hub.get() {
            let starts = self.sessions.read(|s| s.starts(&h));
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
        out.truncate(14);
        out
    }

    /// The hub, root or folder list of a stage, in its own wrapper.
    fn list_view(&self, wrap: NodeRef) -> View {
        let size = self.size;
        on_mount(move || nav::focus_wrapped(wrap));
        let handle = {
            let this = self.clone();
            derived(move || Some(this.clone()))
        };
        let count = {
            let this = self.clone();
            derived(move || this.list_len())
        };
        let selected = self.sel;
        view! {
            box {
                ref: wrap,
                style: grow(),
                on_size_change: move |ev| size.set((ev.width, ev.height)),
                List {
                    count: count.get(),
                    render: move |i: usize| {
                        let label = handle.get().expect("the start handle is set").row_label(i);
                        view! { text(label.clone()) }
                    },
                    selected: selected,
                    on_activate: move |at: usize| {
                        handle.get().expect("the start handle is set").activate(at)
                    },
                    style: grow(),
                },
            }
        }
    }

    /// The form: model, agent and the Start button, stacked.
    fn form_view(&self) -> View {
        let wrap = self.wrap_form;
        on_mount(move || {
            if let Some(doc) = wrap.document()
                && let Some(node) = wrap.node()
            {
                nav::focus_in(&doc, node);
            }
        });
        let handle = {
            let this = self.clone();
            derived(move || Some(this.clone()))
        };
        let models = {
            let this = self.clone();
            derived(move || this.model_labels())
        };
        let agents = {
            let this = self.clone();
            derived(move || this.agent_labels())
        };
        let model_sel = self.model_sel;
        let agent_sel = self.agent_sel;
        view! {
            box {
                ref: wrap,
                style: form_style(),
                Label { text: "Model".to_string(), tone: LabelTone::Muted },
                SegmentedControl { options: models.get(), selected: model_sel },
                Label { text: "Agent".to_string(), tone: LabelTone::Muted },
                Combobox { options: agents.get(), selected: agent_sel },
                Button {
                    label: "Start".to_string(),
                    on_press: move |_| handle.get().expect("the start handle is set").start_from_form(),
                },
            }
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let title = {
            let this = this.clone();
            derived(move || this.title())
        };
        let heads = {
            let this = this.clone();
            derived(move || this.head_lines())
        };
        let tail = {
            let this = this.clone();
            derived(move || this.tail_lines())
        };
        let tail_idx = derived(move || (0..tail.with(Vec::len)).collect::<Vec<_>>());
        let stage = this.stage;
        let naming = this.naming;
        let name = this.name;
        let handle = derived(move || Some(this.clone()));
        view! {
            box {
                style: grow(),
                box {
                    style: fixed(),
                    text(title.get()) { style: bold() },
                },
                each _, head in heads.get() key = format!("{}{}", head.1 as u8, head.0) {
                    text(head.0.clone()) { style: head.1.style() }
                },
                box {
                    style: area(),
                    match stage.get() {
                        Stage::Hub => { handle.get().expect("the start handle is set").list_view(handle.get().expect("the start handle is set").wrap_hub) },
                        Stage::Root => { handle.get().expect("the start handle is set").list_view(handle.get().expect("the start handle is set").wrap_root) },
                        Stage::Browse => { handle.get().expect("the start handle is set").list_view(handle.get().expect("the start handle is set").wrap_browse) },
                        Stage::Form => { handle.get().expect("the start handle is set").form_view() },
                    },
                },
                box {
                    style: tail_style(),
                    each _, i in tail_idx.get() key = i {
                        box {
                            style: one_line(),
                            { dyn_spans(move || tail.with(|l| l.get(i).cloned().unwrap_or_default())) },
                        }
                    },
                },
                Modal {
                    open: naming,
                    title: "New folder".to_string(),
                    style: dialog_style(),
                    box {
                        on_key_press: move |ev| {
                            if ev.code == KeyCode::Enter {
                                handle.get().expect("the start handle is set").make_folder();
                                ev.prevent_default();
                                ev.stop_propagation();
                            }
                        },
                        TextInput { value: name, placeholder: "Folder name".to_string(), style: input_style() },
                    },
                },
                StatusBar {
                    left: fragment([
                        view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                        view! { KeyHint { key: "Enter".to_string(), label: "in/start".to_string() } },
                        view! { KeyHint { key: "h".to_string(), label: "up".to_string() } },
                        view! { KeyHint { key: "N".to_string(), label: "new folder".to_string() } },
                        view! { KeyHint { key: "s".to_string(), label: "start here".to_string() } },
                        view! { KeyHint { key: "Ctrl-s".to_string(), label: "start (form)".to_string() } },
                        view! { KeyHint { key: "Esc".to_string(), label: "back".to_string() } },
                    ]),
                },
            }
        }
    }
}

/// How a line above the controls is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Head {
    Bold,
    Dim,
    Bad,
}

impl Head {
    fn style(self) -> Style {
        match self {
            Head::Bold => bold(),
            Head::Dim => muted(),
            Head::Bad => {
                let mut style = Style::new();
                style.color(Color::var("--destructive"));
                style
            }
        }
    }
}

/// The form's controls keep their own width instead of stretching across the screen.
fn form_style() -> Style {
    let mut style = grow();
    style.align_items(tuidom::style::AlignItems::FlexStart);
    style
}

fn dialog_style() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(46));
    style
}

fn input_style() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(40));
    style
}

fn tail_style() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style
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
}
