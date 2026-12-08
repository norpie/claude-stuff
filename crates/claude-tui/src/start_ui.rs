//! The start screen: pick a hub and a root, browse folders, make one, choose a model and an agent
//! and start a session there; below, this client's starts and what became of them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use claude_hub::protocol::{FolderListing, ServerMsg, StartOptions};
use claude_transcript::starts::{StartState, StartView, Want};
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, FlexDirection, FlexGap, JustifyContent, Length, Overflow, Style};
use tuidom_components::{
    Button, ButtonProps, ButtonVariant, Combobox, ComboboxProps, FileEntry, FilePicker,
    FilePickerProps, FilePickerRef, FileSource, KeyHint, KeyHintProps, Label, LabelProps,
    LabelTone, List, ListProps, Modal, ModalProps, PickMode, SegmentedControl,
    SegmentedControlProps, StatusBar, StatusBarProps, TextInput, TextInputProps, file_picker_ref,
};
use tuidom_ui::{
    NodeRef, Signal, View, derived, dyn_spans, effect, fragment, node_ref, on_mount,
    provide_context, state, untracked, view,
};

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::nav;
use crate::requests::Reply;
use crate::session_ui::Session;
use crate::toasts::Toasts;
use crate::ui::{bold, grow, main_column, muted, no_padding, vim_list_keys};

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

/// `folder` under `root` as the hub names it: `/`-separated, empty for the root itself. None
/// when it is not a plain path under the root.
pub fn relative(root: &Path, folder: &Path) -> Option<String> {
    let rest = folder.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for part in rest.components() {
        match part {
            std::path::Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

/// One hub root's folders for a `FilePicker`. A folder is asked of the hub when the picker first
/// lists it, and its reply is read from the store as it arrives.
pub struct HubFolders {
    sessions: SharedSessions,
    links: Links,
    hub: String,
    root: PathBuf,
    wait: Duration,
}

impl HubFolders {
    pub fn new(sessions: SharedSessions, links: Links, hub: &str, root: &str) -> HubFolders {
        HubFolders {
            sessions,
            links,
            hub: hub.to_string(),
            root: PathBuf::from(root),
            wait: Duration::from_millis(crate::requests::TIMEOUT_MS + 1_000),
        }
    }

    async fn listing(&self, folder: &Path) -> Result<Vec<FileEntry>, String> {
        let path = relative(&self.root, folder).unwrap_or_default();
        let want = Want::Folder {
            root: self.root.to_string_lossy().into_owned(),
            path,
        };
        let msg = self
            .sessions
            .change(|s| (false, s.ask(&self.hub, want.clone(), hubs::now_ms(), None)));
        if let Some(msg) = msg {
            self.links.send(&self.hub, msg);
        }
        let deadline = Instant::now() + self.wait;
        loop {
            match self.sessions.read(|s| s.request(&self.hub, &want).cloned()) {
                Some(Reply::Answered(msg)) => return entries(folder, *msg),
                Some(Reply::Failed(reason)) => return Err(reason),
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err("no_answer".to_string());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// The folders of a reply; a git folder has its branch (or `git`) as detail.
fn entries(folder: &Path, msg: ServerMsg) -> Result<Vec<FileEntry>, String> {
    let ServerMsg::Folder(listing) = msg else {
        return Err("unexpected reply".to_string());
    };
    if let Some(reason) = listing.reason {
        return Err(reason);
    }
    Ok(listing
        .folders
        .into_iter()
        .map(|f| {
            let detail = match (&f.branch, f.git) {
                (Some(branch), _) => branch.clone(),
                (None, true) => "git".to_string(),
                (None, false) => String::new(),
            };
            FileEntry::new(f.name.clone(), folder.join(&f.name), true).detail(detail)
        })
        .collect())
}

#[async_trait]
impl FileSource for HubFolders {
    async fn list(&self, folder: &Path) -> Result<Vec<FileEntry>, String> {
        self.listing(folder).await
    }
}

/// `path` under `root` as the picker names it.
fn folder_at(root: &str, path: &str) -> PathBuf {
    if path.is_empty() {
        PathBuf::from(root)
    } else {
        Path::new(root).join(path)
    }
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
    /// The new-folder dialog is open, the name typed in it and why it was refused.
    naming: Signal<bool>,
    name: Signal<String>,
    name_error: Signal<String>,
    /// Progress only (`Making the folder…`).
    note: Signal<String>,
    /// The folder selected in the picker, which `N` makes a folder in and `s` starts in.
    selected: Signal<Option<PathBuf>>,
    /// Reads a folder of the picker again.
    folders: FilePickerRef,
    model_sel: Signal<usize>,
    agent_sel: Signal<Option<usize>>,
    /// Starts sent from here, to open once ready: hub and start id.
    watched: Arc<Mutex<Vec<(String, String)>>>,
    /// Watched starts whose failure has been shown as a toast.
    toasted: Arc<Mutex<Vec<String>>>,
    /// A folder being made, waiting for the hub's word.
    creating: Arc<Mutex<Option<Want>>>,
    counter: Arc<AtomicU64>,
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
            name_error: state(String::new()),
            note: state(String::new()),
            selected: state(None),
            folders: file_picker_ref(),
            model_sel: state(0),
            agent_sel: state(Some(0)),
            watched: Arc::new(Mutex::new(Vec::new())),
            toasted: Arc::new(Mutex::new(Vec::new())),
            creating: Arc::new(Mutex::new(None)),
            counter: Arc::new(AtomicU64::new(0)),
            wrap_hub: node_ref(),
            wrap_root: node_ref(),
            wrap_browse: node_ref(),
            wrap_form: node_ref(),
        };
        let driven = starter.clone();
        effect(move || driven.drive());
        let (typed, refused) = (starter.name, starter.name_error);
        effect(move || {
            typed.get();
            refused.set(String::new());
        });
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
        self.selected.set(None);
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

    /// Hides the screen without forgetting the starts it follows.
    pub fn hide(&self) {
        self.open.set(false);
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
            && stage == Stage::Form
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
        let asked = match &want {
            Want::Created { name, .. } => name.clone(),
            _ => String::new(),
        };
        match self.reply(hub, &want) {
            Some(Reply::Answered(msg)) => {
                *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.note.set(String::new());
                let ServerMsg::FolderCreated(c) = *msg else {
                    return;
                };
                match c.reason {
                    Some(reason) => self
                        .name_error
                        .set(format!("Couldn't make {} ({reason})", c.name)),
                    None => {
                        self.naming.set(false);
                        self.toasts.info(&format!("Made {}", c.name));
                        if let (Some(root), Want::Created { path, .. }) = (self.root.get(), &want) {
                            let parent = folder_at(&root, path);
                            self.folders.refresh(&parent);
                            // tuidom (9b5058a) drops this for the first row: the refreshed listing
                            // isn't in yet, and a refresh doesn't hold a pending selection.
                            self.selected.set(Some(parent.join(&c.name)));
                        }
                    }
                }
            }
            Some(Reply::Failed(reason)) => {
                *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.note.set(String::new());
                self.name_error
                    .set(format!("Couldn't make {asked} ({reason})"));
            }
            _ => {}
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

    /// How many rows the list of the stage in view has.
    fn list_len(&self) -> usize {
        self.sessions.revision().get();
        match self.stage.get() {
            Stage::Hub | Stage::Root => self.pick_items().len(),
            Stage::Browse | Stage::Form => 0,
        }
    }

    fn row_label(&self, i: usize) -> String {
        match self.stage.get() {
            Stage::Hub | Stage::Root => self.pick_items().get(i).map(|r| r.1.clone()),
            Stage::Browse | Stage::Form => None,
        }
        .unwrap_or_default()
    }

    /// Goes into row `at` of the hub or root list.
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
            Stage::Browse | Stage::Form => {}
        }
    }

    /// The picker's choice: the form for that folder.
    fn pick(&self, picked: &Path) {
        let Some(root) = self.root.get() else {
            return;
        };
        let Some(path) = relative(Path::new(&root), picked) else {
            return;
        };
        self.path.set(path);
        self.enter_form();
    }

    fn enter_form(&self) {
        self.stage.set(Stage::Form);
        self.model_sel.set(0);
        self.agent_sel.set(Some(0));
        self.note.set(String::new());
    }

    /// The keys the screen's components leave to it. In the form only the keys that no control
    /// takes get here, so `j` and `k` are left to move focus.
    pub fn key(&self, key: &mut KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        let stage = self.stage.get();
        if stage != Stage::Form {
            key.prevent_default();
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
        let name = self.name.get().trim().to_string();
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return;
        };
        if self
            .creating
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            return;
        }
        if name.is_empty() {
            self.name_error.set("Name the folder".to_string());
            return;
        }
        let path = self.new_folder_parent(&root);
        let want = Want::Created { root, path, name };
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

    /// The keys the picker leaves: it takes the arrows, Enter, `h` and `l`, Backspace and `.`.
    fn browse_key(&self, code: KeyCode) {
        match code {
            KeyCode::Char('N') => {
                self.name.set(String::new());
                self.name_error.set(String::new());
                self.naming.set(true);
            }
            KeyCode::Char('s') => {
                if let Some(root) = self.root.get() {
                    self.path.set(self.selected_path(&root));
                    self.enter_form();
                }
            }
            KeyCode::Char('r') => {
                if let Some(root) = self.root.get() {
                    self.folders.refresh(Path::new(&root));
                    if let Some(selected) = self.selected.get() {
                        self.folders.refresh(&selected);
                    }
                }
            }
            _ => {}
        }
    }

    /// Where `N` makes a folder: beside the selected one, in its parent under `root`; the root
    /// when the selection is top-level or there is none. As the hub names it.
    fn new_folder_parent(&self, root: &str) -> String {
        let selected = self.selected_path(root);
        match selected.rsplit_once('/') {
            Some((parent, _)) => parent.to_string(),
            None => String::new(),
        }
    }

    /// The `New folder` dialog's title, naming where the folder goes.
    fn new_folder_title(&self) -> String {
        let Some(root) = self.root.get() else {
            return "New folder".to_string();
        };
        let parent = self.new_folder_parent(&root);
        let place = if parent.is_empty() {
            Path::new(&root)
                .file_name()
                .map_or(root.clone(), |n| n.to_string_lossy().into_owned())
        } else {
            parent
        };
        format!("New folder in {place}")
    }

    /// The selected folder under `root` as the hub names it, empty for the root itself.
    fn selected_path(&self, root: &str) -> String {
        self.selected
            .get()
            .and_then(|p| relative(Path::new(root), &p))
            .unwrap_or_default()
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
                if stage == Stage::Browse {
                    return out;
                }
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

    /// The hub or root list of a stage, in its own wrapper.
    fn list_view(&self, wrap: NodeRef) -> View {
        on_mount(move || nav::focus_wrapped(wrap));
        let handle = {
            let this = self.clone();
            state(Some(this.clone()))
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

    /// The folders under the root, in a `FilePicker` with `h` and `l` closing and opening.
    fn browse_view(&self) -> View {
        let wrap = self.wrap_browse;
        on_mount(move || {
            if let Some(doc) = wrap.document()
                && let Some(node) = wrap.node()
            {
                nav::focus_in(&doc, node);
            }
        });
        let (Some(hub), Some(root)) = (untracked(|| self.hub.get()), untracked(|| self.root.get()))
        else {
            return fragment(Vec::new());
        };
        let source: Arc<dyn FileSource> = Arc::new(HubFolders::new(
            self.sessions.clone(),
            self.links.clone(),
            &hub,
            &root,
        ));
        let plain = |c| (KeyCode::Char(c), KeyModifiers::empty());
        let mut keys = vim_list_keys();
        keys.expand.push(plain('l'));
        keys.collapse.push(plain('h'));
        provide_context(keys);
        let handle = {
            let this = self.clone();
            state(Some(this.clone()))
        };
        let root = PathBuf::from(root);
        let (selected, folders) = (self.selected, self.folders);
        view! {
            box {
                ref: wrap,
                style: grow(),
                FilePicker {
                    root: root.clone(),
                    mode: PickMode::Folder,
                    source: source.clone(),
                    selected: Some(selected),
                    handle: Some(folders),
                    keep_root: true,
                    on_pick: move |picked: PathBuf| {
                        handle.get().expect("the start handle is set").pick(&picked)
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
            state(Some(this.clone()))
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
                box {
                    style: field_style(),
                    Label { text: "Model".to_string(), tone: LabelTone::Muted },
                    SegmentedControl { options: models.get(), selected: model_sel },
                },
                box {
                    style: field_style(),
                    Label { text: "Agent".to_string(), tone: LabelTone::Muted },
                    Combobox { options: agents.get(), selected: agent_sel },
                },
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
        let new_title = {
            let this = this.clone();
            derived(move || this.new_folder_title())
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
        let name_error = this.name_error;
        let note = this.note;
        let bar_kind = derived(move || match stage.get() {
            Stage::Hub => 0,
            Stage::Root => 1,
            Stage::Browse => 2,
            Stage::Form => 3,
        });
        let handle = state(Some(this.clone()));
        view! {
            box {
                style: grow(),
                box {
                    style: main_column(),
                    box {
                        style: group_style(),
                        text(title.get()) { style: bold() },
                        each _, head in heads.get() key = format!("{}{}", head.1 as u8, head.0) {
                            text(head.0.clone()) { style: head.1.style() }
                        },
                    },
                    box {
                        style: area(),
                        match stage.get() {
                            Stage::Hub => { handle.get().expect("the start handle is set").list_view(handle.get().expect("the start handle is set").wrap_hub) },
                            Stage::Root => { handle.get().expect("the start handle is set").list_view(handle.get().expect("the start handle is set").wrap_root) },
                            Stage::Browse => { handle.get().expect("the start handle is set").browse_view() },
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
                },
                Modal {
                    open: naming,
                    title: new_title.get(),
                    style: dialog_style(),
                    on_submit: move |_| handle.get().expect("the start handle is set").make_folder(),
                    TextInput {
                        value: name,
                        placeholder: "Folder name".to_string(),
                        error: name_error.get(),
                        description: note.get(),
                    },
                    box {
                        style: actions_row(),
                        box {
                            style: hints_row(),
                            KeyHint { key: "enter".to_string(), label: "make".to_string() },
                            KeyHint { key: "esc".to_string(), label: "cancel".to_string() },
                        },
                        box {
                            style: hints_row(),
                            Button {
                                label: "Cancel".to_string(),
                                variant: ButtonVariant::Secondary,
                                on_press: move |_| naming.set(false),
                            },
                            Button {
                                label: "Make".to_string(),
                                on_press: move |_| handle.get().expect("the start handle is set").make_folder(),
                            },
                        },
                    },
                },
                match bar_kind.get() {
                    0 => { start_bar(0) },
                    1 => { start_bar(1) },
                    2 => { start_bar(2) },
                    _ => { start_bar(3) },
                },
            }
        }
    }
}

/// The footer for the hub list (0), the root list (1), the folders (2) or the form (3).
fn start_bar(kind: u8) -> View {
    view! { StatusBar { right: hints(kind), style: no_padding() } }
}

fn hints(kind: u8) -> View {
    let pairs: &[(&str, &str)] = match kind {
        0 => &[("enter", "select"), ("esc", "cancel"), ("?", "keys")],
        1 => &[
            ("enter", "select"),
            ("r", "reload"),
            ("esc", "cancel"),
            ("?", "keys"),
        ],
        2 => &[
            ("enter", "pick"),
            ("N", "new folder"),
            ("esc", "back"),
            ("?", "keys"),
        ],
        _ => &[
            ("ctrl+s", "start"),
            ("tab", "next"),
            ("esc", "back"),
            ("?", "keys"),
        ],
    };
    fragment(
        pairs
            .iter()
            .map(|(key, label)| {
                view! { KeyHint { key: key.to_string(), label: label.to_string() } }
            })
            .collect::<Vec<_>>(),
    )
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

/// The form's controls keep their own width instead of stretching across the screen, a blank
/// row apart.
fn form_style() -> Style {
    let mut style = grow();
    style.gap(FlexGap::new(1, 0));
    style.align_items(tuidom::style::AlignItems::FlexStart);
    style
}

fn field_style() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style.align_items(tuidom::style::AlignItems::FlexStart);
    style
}

fn group_style() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

fn dialog_style() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(60));
    style
}

fn actions_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.justify_content(JustifyContent::SpaceBetween);
    style.margin(tuidom::style::EdgeInsets::new(1, 0, 0, 0));
    style
}

fn hints_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.gap(FlexGap::new(0, 2));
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
    use claude_hub::protocol::{FolderEntry, FolderListing};

    use super::*;

    fn listing(reason: Option<&str>) -> FolderListing {
        FolderListing {
            root: "/r".into(),
            path: String::new(),
            folders: vec![
                FolderEntry {
                    name: "proj".into(),
                    git: true,
                    branch: Some("dev".into()),
                },
                FolderEntry {
                    name: "plain".into(),
                    git: false,
                    branch: None,
                },
            ],
            git: false,
            branch: None,
            agents: Vec::new(),
            reason: reason.map(str::to_string),
        }
    }

    #[test]
    fn a_folder_is_a_plain_path_under_the_root_or_nothing() {
        let root = Path::new("/r");
        assert_eq!(relative(root, Path::new("/r")), Some(String::new()));
        assert_eq!(relative(root, Path::new("/r/a/b")), Some("a/b".to_string()));
        assert_eq!(relative(root, Path::new("/")), None);
        assert_eq!(relative(root, Path::new("/other")), None);
        assert_eq!(relative(root, Path::new("/r/a/../b")), None);
    }

    #[test]
    fn a_listing_gives_git_folders_their_branch_as_detail() {
        let found = entries(Path::new("/r"), ServerMsg::Folder(listing(None))).unwrap();
        let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["proj", "plain"]);
        assert_eq!(found[0].detail, "dev");
        assert_eq!(found[1].detail, "");
        assert_eq!(found[0].path, Path::new("/r/proj"));
        assert!(found.iter().all(|e| e.dir));
    }

    #[test]
    fn a_refused_listing_is_an_err_with_the_reason() {
        let refused = entries(
            Path::new("/r"),
            ServerMsg::Folder(listing(Some("bad_path"))),
        );
        assert_eq!(refused, Err("bad_path".to_string()));
    }
}
