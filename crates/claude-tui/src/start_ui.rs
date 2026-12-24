//! The start screen: pick a hub and a root, browse folders, make one, choose a model and an agent
//! and start a session there; below, this client's starts and what became of them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use claude_hub::protocol::{ClientMsg, FolderListing, ServerMsg, StartOptions};
use claude_transcript::backends;
use claude_transcript::starts::{StartState, StartView, Want};
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{FlexDirection, Length, Overflow, Style};
use tuidom_components::{
    Button, Combobox, FileEntry, FilePicker, FilePickerRef, FileSource, Label, LabelTone, List,
    Modal, PickMode, SegmentedControl, TextInput, async_trait, file_picker_ref,
};
use tuidom_ui::{
    NodeRef, Signal, View, component, derived, dyn_spans, effect, fragment, node_ref, on_cleanup,
    on_mount, provide_context, state, untracked, use_context, view,
};
use unicode_width::UnicodeWidthStr;

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::nav;
use crate::requests::Reply;
use crate::session_ui::Session;
use crate::style::{
    bold, destructive, form, group, grow, hint_bar, modal, modal_width, muted, one_line,
    span_destructive, span_muted, span_success, wrapping,
};
use crate::toasts::Toasts;
use crate::ui::vim_list_keys;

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

/// The longest root equal to or a parent of the absolute `path`, trailing slashes ignored: the
/// root as listed and the path under it.
pub fn root_of(roots: &[String], path: &str) -> Option<(String, String)> {
    let folder = path.trim_end_matches('/');
    let mut best: Option<(&String, &str)> = None;
    for root in roots {
        let r = root.trim_end_matches('/');
        if (folder == r || folder.strip_prefix(r).is_some_and(|t| t.starts_with('/')))
            && best.is_none_or(|(_, b)| r.len() >= b.len())
        {
            best = Some((root, r));
        }
    }
    best.map(|(root, r)| {
        (
            root.clone(),
            folder[r.len()..].trim_start_matches('/').to_string(),
        )
    })
}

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

const LISTING_WHY: [(&str, &str); 5] = [
    (
        "unknown_root",
        "That root is no longer in the hub's config.",
    ),
    ("bad_path", "That isn't a plain folder under the root."),
    ("not_found", "That folder isn't there any more."),
    ("not_a_folder", "That's a file, not a folder."),
    ("read_failed", "The hub couldn't read that folder."),
];

const CREATE_WHY: [(&str, &str); 3] = [
    (
        "bad_name",
        "Use one plain name: no slashes, and not starting with a dot.",
    ),
    ("exists", "Something with that name is already there."),
    ("create_failed", "The hub couldn't make the folder."),
];

const START_WHY: [(&str, &str); 8] = [
    ("off", "No roots in the hub's config"),
    ("unknown_model", "The hub doesn't offer that model."),
    ("unknown_agent", "That agent isn't defined for this folder."),
    ("bad_start", "The hub turned the request down as malformed."),
    ("tmux_failed", "tmux couldn't open a window for it."),
    ("no_hello", "No word from the session yet"),
    (
        "bad_resume",
        "That session can't be resumed in this folder.",
    ),
    ("live", "That session is running already."),
];

fn find(table: &[(&str, &str)], reason: &str) -> Option<String> {
    table
        .iter()
        .find(|(k, _)| *k == reason)
        .map(|(_, v)| v.to_string())
}

/// Why a folder listing was refused, in words.
pub fn listing_why(reason: &str) -> String {
    match reason {
        "no_answer" => "The hub didn't answer".to_string(),
        "disconnected" => "The hub isn't connected".to_string(),
        _ => find(&LISTING_WHY, reason).unwrap_or_else(|| format!("Refused: {reason}")),
    }
}

/// Why a new folder was refused, in words.
pub fn create_why(reason: &str) -> String {
    find(&CREATE_WHY, reason)
        .or_else(|| find(&LISTING_WHY, reason))
        .unwrap_or_else(|| format!("Refused: {reason}"))
}

/// Why a start failed, in words.
pub fn start_why(reason: &str) -> String {
    find(&START_WHY, reason)
        .or_else(|| backends::start_why(reason).map(str::to_string))
        .or_else(|| find(&LISTING_WHY, reason))
        .unwrap_or_else(|| format!("Failed: {reason}"))
}

/// An orchestrator start turned down because one runs; its `session_id` names it.
fn runs_already(view: &StartView) -> bool {
    view.orchestrator
        && view.state == StartState::Failed
        && view.reason.as_deref() == Some("running")
}

/// `start_why`, with an orchestrator's own words.
fn failed_why(view: &StartView) -> String {
    let reason = view.reason.as_deref().unwrap_or("unknown");
    if view.orchestrator && reason == "unknown_agent" {
        "No orchestrator agent on this machine".to_string()
    } else {
        start_why(reason)
    }
}

/// A start's state as the list shows it.
pub fn state_text(view: &StartView) -> String {
    state_text_for(view, backends::other(view.backend.as_deref()))
}

/// [`state_text`] with the name of the backend, when it isn't Claude.
fn state_text_for(view: &StartView, name: Option<&str>) -> String {
    if let Some(name) = name
        && matches!(view.state, StartState::Starting | StartState::Launched)
    {
        return format!("starting {name}");
    }
    let reason = view.reason.as_deref().unwrap_or("unknown");
    match view.state {
        StartState::Sending => "asking the hub".to_string(),
        StartState::Starting => "opening a tmux window".to_string(),
        StartState::Launched if view.trusted => "trusted, waiting for Claude to start".to_string(),
        StartState::Launched => "waiting for Claude to start".to_string(),
        StartState::Ready => "opening the transcript".to_string(),
        StartState::Failed if reason == "untrusted" => {
            "Claude asks whether to trust the folder: answer in the terminal".to_string()
        }
        StartState::Failed if runs_already(view) && view.on_board => "It runs already".to_string(),
        StartState::Failed if runs_already(view) => "running · not connected yet".to_string(),
        StartState::Failed => failed_why(view),
        StartState::Lost => "The hub restarted".to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMark {
    Done,
    Now,
    Todo,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub mark: StepMark,
    pub label: String,
    pub note: Option<String>,
}

/// The steps of a start's progress, as the app lists them.
pub fn steps(view: &StartView) -> Vec<Step> {
    steps_for(view, backends::other(view.backend.as_deref()))
}

/// [`steps`] with the name of the backend, when it isn't Claude; its starts open no terminal.
fn steps_for(view: &StartView, name: Option<&str>) -> Vec<Step> {
    let step = |mark, label: &str, note: Option<String>| Step {
        mark,
        label: label.to_string(),
        note,
    };
    let after = |want: StartState| {
        let order = [
            StartState::Sending,
            StartState::Starting,
            StartState::Launched,
            StartState::Ready,
        ];
        let Some(at) = order.iter().position(|s| *s == view.state) else {
            return StepMark::Todo;
        };
        let i = order.iter().position(|s| *s == want).unwrap_or(0);
        match at.cmp(&i) {
            std::cmp::Ordering::Greater => StepMark::Done,
            std::cmp::Ordering::Equal => StepMark::Now,
            std::cmp::Ordering::Less => StepMark::Todo,
        }
    };
    let failed_state = view.state == StartState::Failed;
    let untrusted = failed_state && view.reason.as_deref() == Some("untrusted");
    let waiting = failed_state && view.reason.as_deref() == Some("no_hello");
    let failed = failed_state && !untrusted && !waiting;
    let ready = view.state == StartState::Ready;
    let mut out = vec![
        if failed && view.tmux_pane.is_none() {
            step(StepMark::Failed, "The hub turned it down", None)
        } else {
            let mark = if view.state == StartState::Sending {
                StepMark::Now
            } else {
                StepMark::Done
            };
            step(mark, "Asked the hub", None)
        },
        step(
            if view.tmux_pane.is_some() {
                StepMark::Done
            } else if failed {
                StepMark::Todo
            } else {
                after(StartState::Starting)
            },
            "Opened a tmux window",
            view.tmux_pane.clone(),
        ),
        step(
            if ready {
                StepMark::Done
            } else if view.state == StartState::Launched || untrusted || waiting {
                StepMark::Now
            } else {
                StepMark::Todo
            },
            if untrusted {
                "Claude asks whether to trust the folder"
            } else {
                "Waiting for Claude to start"
            },
            if untrusted {
                Some("answer in the terminal".to_string())
            } else if view.trusted {
                Some("trusted".to_string())
            } else {
                None
            },
        ),
        step(
            if ready { StepMark::Now } else { StepMark::Todo },
            "Opening the transcript",
            None,
        ),
    ];
    if let Some(name) = name {
        let mark = match view.state {
            StartState::Ready => StepMark::Done,
            StartState::Starting | StartState::Launched => StepMark::Now,
            _ => StepMark::Todo,
        };
        out.splice(1..3, [step(mark, &format!("Starting {name}"), None)]);
    }
    if view.state == StartState::Lost {
        out.truncate(1);
    }
    out
}

#[derive(Clone)]
pub struct Starter {
    sessions: SharedSessions,
    board: SharedBoard,
    links: Links,
    session: Session,
    toasts: Toasts,
    pub open: Signal<bool>,
    /// The screen's width, for the modal's.
    pub width: Signal<u16>,
    /// Counts the starts sent from the form, for the layers to go home on.
    pub started: Signal<u64>,
    stage: Signal<Stage>,
    hub: Signal<Option<String>>,
    root: Signal<Option<String>>,
    path: Signal<String>,
    sel: Signal<usize>,
    /// The new-folder step is showing, the name typed in it and why it was refused.
    naming: Signal<bool>,
    name: Signal<String>,
    name_error: Signal<String>,
    /// Progress only (`Making the folder…`).
    note: Signal<String>,
    /// The folder selected in the picker, which `N` makes a folder in and `s` starts in.
    selected: Signal<Option<PathBuf>>,
    /// Reads a folder of the picker again.
    folders: FilePickerRef,
    /// Which of the hub's backends the form starts on, by its place in the list.
    backend_sel: Signal<usize>,
    /// The place the model and agent choices were last made for.
    backend_was: Arc<Mutex<usize>>,
    model_sel: Signal<usize>,
    /// The same choice, for the list that stands in for a bar too wide for the form.
    model_pick: Signal<Option<usize>>,
    agent_sel: Signal<Option<usize>>,
    /// Starts sent from here, to open once ready: hub and start id.
    watched: Arc<Mutex<Vec<(String, String)>>>,
    /// Watched starts whose failure has been shown as a toast.
    toasted: Arc<Mutex<Vec<String>>>,
    /// A folder being made, waiting for the hub's word.
    creating: Arc<Mutex<Option<Want>>>,
    counter: Arc<AtomicU64>,
    /// One per stage: the arms of the screen are rebuilt as the stage changes.
    wrap_browse: NodeRef,
    wrap_form: NodeRef,
    /// A folder (absolute, on the hub's machine) waiting for the hub's roots to place it.
    pending_at: Signal<Option<String>>,
    /// Why a folder given to `begin_in` couldn't be placed.
    at_error: Signal<String>,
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
            started: state(0),
            stage: state(Stage::Hub),
            hub: state(None),
            root: state(None),
            path: state(String::new()),
            sel: state(0),
            naming: state(false),
            name: state(String::new()),
            name_error: state(String::new()),
            note: state(String::new()),
            width: state(80),
            selected: state(None),
            folders: file_picker_ref(),
            backend_sel: state(0),
            backend_was: Arc::new(Mutex::new(0)),
            model_sel: state(0),
            model_pick: state(Some(0)),
            agent_sel: state(Some(0)),
            watched: Arc::new(Mutex::new(Vec::new())),
            toasted: Arc::new(Mutex::new(Vec::new())),
            creating: Arc::new(Mutex::new(None)),
            counter: Arc::new(AtomicU64::new(0)),
            wrap_browse: node_ref(),
            wrap_form: node_ref(),
            pending_at: state(None),
            at_error: state(String::new()),
        };
        let driven = starter.clone();
        effect(move || driven.drive());
        let followed = starter.clone();
        effect(move || followed.follow());
        let switched = starter.clone();
        effect(move || switched.switch_backend());
        let (sel, pick) = (starter.model_sel, starter.model_pick);
        effect(move || pick.set(Some(sel.get())));
        effect(move || {
            if let Some(at) = pick.get() {
                sel.set(at);
            }
        });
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

    /// The new-folder step has the keys.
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
        *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.sel.set(0);
        self.naming.set(false);
        self.note.set(String::new());
        self.first_backend();
        self.model_sel.set(0);
        self.agent_sel.set(Some(0));
        self.path.set(String::new());
        self.root.set(None);
        self.selected.set(None);
        self.pending_at.set(None);
        self.at_error.set(String::new());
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
        self.reset();
        self.hub.set(Some(hub.to_string()));
        self.root.set(Some(root.to_string()));
        self.path.set(path.to_string());
        self.stage.set(stage);
        self.open.set(true);
    }

    /// Opens the screen on the form for an absolute folder of the hub's machine, once the hub's
    /// roots say which one holds it.
    pub fn begin_in(&self, hub: &str, folder: &str) {
        self.reset();
        self.hub.set(Some(hub.to_string()));
        self.stage.set(Stage::Root);
        self.pending_at.set(Some(folder.to_string()));
        self.open.set(true);
    }

    /// What the hub offers a start (its roots and models), once it has said.
    pub fn options(&self, hub: &str) -> Option<StartOptions> {
        match self.roots(hub) {
            Load::Ready(o) => Some(o),
            _ => None,
        }
    }

    /// Hides the screen without forgetting the starts it follows.
    pub fn hide(&self) {
        self.open.set(false);
    }

    /// Sends a start and watches it, to open its session once it is ready.
    #[allow(clippy::too_many_arguments)]
    pub fn send_start(
        &self,
        hub: &str,
        root: &str,
        path: &str,
        model: Option<String>,
        agent: Option<String>,
        resume: Option<String>,
        backend: Option<String>,
    ) -> bool {
        let id = self.next_id();
        let msg = self.sessions.change(|s| {
            let mut msg = s.start(hub, &id, root, path, model, agent, resume, hubs::now_ms());
            if let Some(backend) = &backend
                && let Some(named) = s.start_on(hub, &id, backend)
            {
                msg = named;
            }
            (true, msg)
        });
        self.hand_over(hub, id, msg)
    }

    /// Sends a start of the hub's orchestrator and follows it like `send_start`.
    pub fn send_orchestrator(&self, hub: &str) -> bool {
        let id = self.next_id();
        let msg = self
            .sessions
            .change(|s| (true, s.start_orchestrator(hub, &id, hubs::now_ms())));
        self.hand_over(hub, id, msg)
    }

    fn next_id(&self) -> String {
        let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        format!("tui-start-{}-{n}", hubs::now_ms())
    }

    /// The toast for a start that had no connection to go over.
    pub fn offline(&self) {
        self.toasts.fail("Not sent", "machine offline");
    }

    fn hand_over(&self, hub: &str, id: String, msg: ClientMsg) -> bool {
        if !self.links.send(hub, msg) {
            self.sessions.change(|s| {
                s.start_not_sent(hub, &id);
                (true, ())
            });
            if untracked(|| self.open.get()) {
                self.note.set("Not sent: machine offline".to_string());
            } else {
                self.offline();
            }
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

    /// Asks for what the screen shows, picks the only root and notes a made folder.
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
            && let Some(folder) = self.pending_at.get()
            && let Load::Ready(options) = self.roots(&hub)
        {
            self.pending_at.set(None);
            match root_of(&options.roots, &folder) {
                Some((root, path)) => {
                    self.root.set(Some(root));
                    self.path.set(path);
                    self.stage.set(Stage::Form);
                }
                None => {
                    let machine = self
                        .hubs()
                        .into_iter()
                        .find(|(id, _)| *id == hub)
                        .map(|(_, m)| m)
                        .unwrap_or_else(|| "the hub".to_string());
                    self.at_error
                        .set(format!("{folder} isn't under {machine}'s roots."));
                }
            }
            return;
        }
        if stage == Stage::Root
            && self.at_error.get().is_empty()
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
    }

    /// Follows the starts sent from here, with the screen open or not.
    fn follow(&self) {
        self.sessions.revision().get();
        let mut hubs: Vec<String> = self
            .watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(h, _)| h.clone())
            .collect();
        hubs.dedup();
        for hub in hubs {
            self.open_ready(&hub);
        }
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
                    Some(reason) => self.name_error.set(format!(
                        "Couldn't make {}: {}",
                        c.name,
                        create_why(&reason)
                    )),
                    None => {
                        self.naming.set(false);
                        self.toasts.info(&format!("Made {}", c.name));
                        if let (Some(root), Want::Created { path, .. }) = (self.root.get(), &want) {
                            let parent = folder_at(&root, path);
                            self.folders.refresh(&parent);
                            // After the refresh: the picker holds a selection the refreshed
                            // listing doesn't have yet.
                            self.selected.set(Some(parent.join(&c.name)));
                        }
                    }
                }
            }
            Some(Reply::Failed(reason)) => {
                *self.creating.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.note.set(String::new());
                self.name_error
                    .set(format!("Couldn't make {asked}: {}", create_why(&reason)));
            }
            _ => {}
        }
    }

    /// Opens the session of a watched start once it is ready and on the board, whichever came
    /// first, and then stops watching it.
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
                .find(|v| v.start_id == id && v.state == StartState::Failed && !runs_already(v));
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
                    let reason = v.reason.as_deref().unwrap_or("unknown");
                    let said = v
                        .output
                        .as_deref()
                        .filter(|_| reason == "launch_failed")
                        .and_then(|o| o.lines().rev().find(|l| !l.trim().is_empty()));
                    // A toast has one line for it: the list of starts keeps the words and the output.
                    let why = said.map_or_else(|| failed_why(v), str::to_string);
                    self.toasts.fail("Start failed", &why);
                }
            }
            let ready = starts.iter().find(|v| {
                v.start_id == id && (v.state == StartState::Ready || runs_already(v)) && v.on_board
            });
            if let Some(session_id) = ready.and_then(|v| v.session_id.clone()) {
                self.watched
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retain(|(_, w)| *w != id);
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
                    self.to_hubs_or_close();
                }
            }
            Stage::Root => self.to_hubs_or_close(),
            Stage::Hub => self.hide(),
        }
    }

    fn to_hubs_or_close(&self) {
        if self.hubs().len() > 1 {
            self.hub.set(None);
            self.stage.set(Stage::Hub);
            self.sel.set(0);
        } else {
            self.hide();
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
        self.first_backend();
        self.model_sel.set(0);
        self.agent_sel.set(Some(0));
        self.note.set(String::new());
    }

    /// The keys the screen's components leave to it. In the form only the keys that no control
    /// takes get here, so `j` and `k` are left to move focus.
    pub fn key(&self, key: &mut KeyEvent) -> bool {
        let stage = self.stage.get();
        if stage != Stage::Form {
            key.prevent_default();
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('s') && stage == Stage::Form {
                key.prevent_default();
                self.start_from_form();
                return true;
            }
            return false;
        }
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            key.prevent_default();
            self.back();
            return true;
        }
        match stage {
            Stage::Hub | Stage::Root => self.list_key(key.code),
            Stage::Browse => self.browse_key(key.code),
            Stage::Form => false,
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
    fn list_key(&self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('l') => self.activate(self.sel.get()),
            KeyCode::Char('r') => {
                if let Some(hub) = self.hub.get() {
                    self.ask(&hub, Want::Roots);
                }
            }
            KeyCode::Char('h') | KeyCode::Backspace => self.back(),
            _ => return false,
        }
        true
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
    fn browse_key(&self, code: KeyCode) -> bool {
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
            _ => return false,
        }
        true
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

    /// Where the new folder goes: the parent's name, or the root's.
    fn new_folder_place(&self, root: &str) -> String {
        let parent = self.new_folder_parent(root);
        if parent.is_empty() {
            Path::new(root)
                .file_name()
                .map_or(root.to_string(), |n| n.to_string_lossy().into_owned())
        } else {
            parent
        }
    }

    /// The selected folder under `root` as the hub names it, empty for the root itself.
    fn selected_path(&self, root: &str) -> String {
        self.selected
            .get()
            .and_then(|p| relative(Path::new(root), &p))
            .unwrap_or_default()
    }

    fn first_backend(&self) {
        *self.backend_was.lock().unwrap_or_else(|e| e.into_inner()) = 0;
        self.backend_sel.set(0);
    }

    /// The roots' reply for the form's hub.
    fn form_options(&self) -> Option<StartOptions> {
        self.options(&self.hub.get()?)
    }

    /// The backend at `at` of the hub's list, when it isn't Claude; None with no list.
    fn backend_at(options: &StartOptions, at: usize) -> Option<String> {
        let last = options.backends.len().checked_sub(1)?;
        let id = &options.backends[at.min(last)].id;
        backends::other(Some(id)).map(str::to_string)
    }

    /// The model choices (None is the backend's default) of the backend at `at`.
    fn models_at(options: &StartOptions, at: usize) -> Vec<Choice> {
        let offer = backends::offer(options, Self::backend_at(options, at).as_deref());
        let mut models = vec![(None, "default".to_string())];
        for m in offer.models {
            let label = if offer.default_model.as_deref() == Some(m.as_str()) {
                format!("{m}  (default)")
            } else {
                m.clone()
            };
            models.push((Some(m), label));
        }
        models
    }

    /// Whether the form's backend takes an agent.
    fn takes_agents(&self) -> bool {
        self.sessions.revision().get();
        let at = self.backend_sel.get();
        self.form_options()
            .is_none_or(|o| backends::offer(&o, Self::backend_at(&o, at).as_deref()).agents)
    }

    /// Another backend was chosen: the model stays when it has it too, and the agent when it
    /// takes agents.
    fn switch_backend(&self) {
        let now = self.backend_sel.get();
        let was = std::mem::replace(
            &mut *self.backend_was.lock().unwrap_or_else(|e| e.into_inner()),
            now,
        );
        if was == now {
            return;
        }
        untracked(|| {
            let Some(options) = self.form_options() else {
                return;
            };
            let model = Self::models_at(&options, was)
                .get(self.model_sel.get())
                .and_then(|m| m.0.clone());
            let at = Self::models_at(&options, now)
                .iter()
                .position(|m| m.0 == model)
                .unwrap_or(0);
            self.model_sel.set(at);
            if !self.takes_agents() {
                self.agent_sel.set(Some(0));
            }
        });
    }

    /// The model choices (None is the default) and the agent choices (None: no agent).
    fn choices(&self) -> (Vec<Choice>, Vec<Choice>) {
        let (Some(hub), Some(root)) = (self.hub.get(), self.root.get()) else {
            return (Vec::new(), Vec::new());
        };
        let at = self.backend_sel.get();
        let models = match self.roots(&hub) {
            Load::Ready(o) => Self::models_at(&o, at),
            _ => vec![(None, "default".to_string())],
        };
        let mut agents = vec![(None, "none".to_string())];
        if let Load::Ready(l) = self.folder(&hub, &root, &self.path.get()) {
            for a in l.agents {
                agents.push((Some(a.name.clone()), format!("{}  ({})", a.name, a.source)));
            }
        }
        (models, agents)
    }

    fn backend_labels(&self) -> Vec<String> {
        self.sessions.revision().get();
        self.form_options()
            .map(|o| o.backends.into_iter().map(|b| b.name).collect())
            .unwrap_or_default()
    }

    /// The selected agent's description: one entry, or none when it has no text.
    fn agent_description(&self) -> Vec<String> {
        self.sessions.revision().get();
        let (Some(hub), Some(root), Some(i)) =
            (self.hub.get(), self.root.get(), self.agent_sel.get())
        else {
            return Vec::new();
        };
        let Load::Ready(l) = self.folder(&hub, &root, &self.path.get()) else {
            return Vec::new();
        };
        i.checked_sub(1)
            .and_then(|i| l.agents.get(i))
            .map(|a| a.description.trim().to_string())
            .filter(|d| !d.is_empty())
            .into_iter()
            .collect()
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
            .filter(|_| self.takes_agents())
            .and_then(|i| agents.get(i))
            .and_then(|a| a.0.clone());
        let backend = self
            .form_options()
            .and_then(|o| Self::backend_at(&o, self.backend_sel.get()));
        if self.send_start(&hub, &root, &self.path.get(), model, agent, None, backend) {
            self.started.update(|n| *n += 1);
            self.hide();
        }
    }

    fn step_line(&self) -> String {
        let hub = self.hub.get();
        let machine = hub
            .as_ref()
            .and_then(|h| {
                self.hubs()
                    .into_iter()
                    .find(|(id, _)| id == h)
                    .map(|(_, m)| m)
            })
            .unwrap_or_default();
        match self.stage.get() {
            Stage::Hub => "pick a machine".to_string(),
            Stage::Root => format!("{machine} · pick a folder root"),
            Stage::Browse if self.naming.get() => {
                let place = self
                    .root
                    .get()
                    .map(|r| self.new_folder_place(&r))
                    .unwrap_or_default();
                format!("{machine} · new folder in {place}")
            }
            Stage::Browse => format!("{machine} · folders"),
            Stage::Form => format!("{machine} · start here"),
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
                    out.push(("H hubs".to_string(), Head::Dim));
                }
            }
            Stage::Root => match hub.as_deref().map(|h| self.roots(h)) {
                Some(Load::Loading) | None => out.push(("Loading…".to_string(), Head::Dim)),
                Some(Load::Failed(r)) => {
                    out.push((format!("{}  r asks again", listing_why(&r)), Head::Bad))
                }
                Some(Load::Ready(o)) if o.roots.is_empty() => out.push((
                    "Starting is off on this hub (no roots)".to_string(),
                    Head::Dim,
                )),
                Some(Load::Ready(_)) => {
                    let why = self.at_error.get();
                    if !why.is_empty() {
                        out.push((why, Head::Bad));
                    }
                }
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
                        out.push((format!("{}  r asks again", listing_why(&r)), Head::Bad));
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
        let dim = span_muted();
        let bad = span_destructive();
        let ok = span_success();
        let line = |text: String, style: SpanStyle| vec![Span::new(text, style)];
        let mut out: Vec<Vec<Span>> = Vec::new();
        if let Some(h) = self.hub.get() {
            let starts = self.sessions.read(|s| s.starts(&h));
            if !starts.is_empty() {
                out.push(line("Starts".into(), bold_span()));
            }
            let newest = starts
                .iter()
                .rev()
                .take(6)
                .position(|v| !(v.state == StartState::Ready && v.on_board));
            for (n, v) in starts.iter().rev().take(6).enumerate() {
                let place = if v.orchestrator {
                    "orchestrator".to_string()
                } else if v.path.is_empty() {
                    "(root)".to_string()
                } else {
                    v.path.clone()
                };
                let what = match (&v.resume, &v.model) {
                    (Some(_), _) => "resume".to_string(),
                    (None, Some(m)) => m.clone(),
                    (None, None) => "default".to_string(),
                };
                let asking = v.state == StartState::Failed
                    && matches!(v.reason.as_deref(), Some("no_hello" | "untrusted"));
                let style = if v.state == StartState::Failed && !asking && !runs_already(v) {
                    bad.clone()
                } else {
                    plain.clone()
                };
                let name = backends::other(v.backend.as_deref())
                    .map(|id| backends::name(self.options(&h).as_ref(), id));
                let text = state_text_for(v, name.as_deref());
                out.push(line(format!("  {place}  {what}  {text}"), style));
                if newest == Some(n) && !runs_already(v) {
                    for s in steps_for(v, name.as_deref()) {
                        let (mark, style) = match s.mark {
                            StepMark::Done => ("✓", ok.clone()),
                            StepMark::Now => ("›", plain.clone()),
                            StepMark::Todo => ("·", dim.clone()),
                            StepMark::Failed => ("✗", bad.clone()),
                        };
                        let note = s.note.map(|n| format!("  {n}")).unwrap_or_default();
                        out.push(line(format!("    {mark} {}{note}", s.label), style));
                    }
                }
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
        out.truncate(6);
        out
    }

    /// The hub or root list of a stage, in its own wrapper.
    fn list_view(&self) -> View {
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
                style: grow(),
                List {
                    autofocus: true,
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
        let naming = self.naming;
        let wrap_style = derived(move || if naming.get() { folded() } else { grow() });
        view! {
            box {
                ref: wrap,
                style: wrap_style.get(),
                FilePicker {
                    root: root.clone(),
                    mode: PickMode::Folder,
                    source: source.clone(),
                    selected: Some(selected),
                    picker_ref: Some(folders),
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
        let backend_names = {
            let this = self.clone();
            derived(move || this.backend_labels())
        };
        let with_backends = nav::steady(move || !backend_names.get().is_empty());
        let with_agents = {
            let this = self.clone();
            nav::steady(move || this.takes_agents())
        };
        let models = {
            let this = self.clone();
            derived(move || this.model_labels())
        };
        let agents = {
            let this = self.clone();
            derived(move || this.agent_labels())
        };
        let about = {
            let this = self.clone();
            derived(move || this.agent_description())
        };
        let backend_sel = self.backend_sel;
        let model_sel = self.model_sel;
        let model_pick = self.model_pick;
        let width = self.width;
        let models_fit = nav::steady(move || bar_fits(&models.get(), modal_width(width.get())));
        let agent_sel = self.agent_sel;
        view! {
            box {
                ref: wrap,
                style: form(),
                if with_backends.get() {
                    box {
                        style: field_style(),
                        Label { text: "Backend".to_string(), tone: LabelTone::Muted },
                        SegmentedControl { options: backend_names.get(), selected: backend_sel },
                    },
                },
                box {
                    style: field_style(),
                    Label { text: "Model".to_string(), tone: LabelTone::Muted },
                    if models_fit.get() {
                        SegmentedControl { options: models.get(), selected: model_sel },
                    } else {
                        Combobox { options: models.get(), selected: model_pick },
                    },
                },
                if with_agents.get() {
                    box {
                        style: field_style(),
                        Label { text: "Agent".to_string(), tone: LabelTone::Muted },
                        Combobox { options: agents.get(), selected: agent_sel },
                        each _, d in about.get() key = d.clone() {
                            Label { text: d.clone(), tone: LabelTone::Muted, style: wrapping() }
                        },
                    },
                },
                Button {
                    label: "Start".to_string(),
                    on_press: move |_| handle.get().expect("the start handle is set").start_from_form(),
                },
            }
        }
    }

    /// The new-folder step: a name field over the folders, which stay mounted (and open) beneath.
    fn name_view(&self) -> View {
        let back_to = self.wrap_browse;
        on_cleanup(move || {
            if let Some(doc) = back_to.document()
                && let Some(node) = back_to.node()
            {
                nav::focus_in(&doc, node);
            }
        });
        let (name, name_error, note) = (self.name, self.name_error, self.note);
        // The input's own message row is one clipped line, so the reason is drawn here, wrapped;
        // the input gets a blank error only to show it as invalid.
        let name_errors = derived(move || {
            let e = name_error.get();
            if e.is_empty() { Vec::new() } else { vec![e] }
        });
        view! {
            box {
                style: group(),
                TextInput {
                    autofocus: true,
                    value: name,
                    placeholder: "Folder name".to_string(),
                    error: if name_error.get().is_empty() { String::new() } else { " ".to_string() },
                    description: note.get(),
                },
                each _, e in name_errors.get() key = e.clone() {
                    Label { text: e.clone(), tone: LabelTone::Destructive, style: wrapping() }
                },
            }
        }
    }

    pub fn view(&self) -> View {
        provide_context(self.clone());
        let this = self.clone();
        let step_line = {
            let this = this.clone();
            derived(move || this.step_line())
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
        let (open, stage, naming) = (this.open, this.stage, this.naming);
        let bar_kind = derived(move || match (stage.get(), naming.get()) {
            (Stage::Hub, _) => 0,
            (Stage::Root, _) => 1,
            (Stage::Browse, false) => 2,
            (Stage::Browse, true) => 4,
            (Stage::Form, _) => 3,
        });
        let handle = state(Some(this.clone()));
        let width = self.width;
        view! {
            Modal {
                open: open,
                title: "New session".to_string(),
                dismissible: false,
                style: modal_style(modal_width(width.get())),
                on_submit: move |_| {
                    let starter = handle.get().expect("the start handle is set");
                    if starter.naming.get() {
                        starter.make_folder();
                    }
                },
                box {
                    style: body_style(),
                    on_key_press: move |ev| {
                        if ev.code == KeyCode::Esc && ev.modifiers.is_empty() {
                            ev.prevent_default();
                            ev.stop_propagation();
                            let starter = handle.get().expect("the start handle is set");
                            if starter.naming.get() {
                                starter.naming.set(false);
                            } else {
                                starter.back();
                            }
                        }
                    },
                    text(step_line.get()) { style: muted() },
                    each _, head in heads.get() key = format!("{}{}", head.1 as u8, head.0) {
                        text(head.0.clone()) { style: head.1.style() }
                    },
                    box {
                        style: list_area(),
                        if stage.get() == Stage::Hub {
                            HubStep {},
                        },
                        if stage.get() == Stage::Root {
                            RootStep {},
                        },
                        if stage.get() == Stage::Browse {
                            BrowseStep {},
                        },
                        if stage.get() == Stage::Browse && naming.get() {
                            NameStep {},
                        },
                        if stage.get() == Stage::Form {
                            FormStep {},
                        },
                    },
                    box {
                        style: group(),
                        each _, i in tail_idx.get() key = i {
                            box {
                                style: one_line(),
                                { dyn_spans(move || tail.with(|l| l.get(i).cloned().unwrap_or_default())) },
                            }
                        },
                    },
                    match bar_kind.get() {
                        0 => { { hints(0) } },
                        1 => { { hints(1) } },
                        2 => { { hints(2) } },
                        3 => { { hints(3) } },
                        _ => { { hints(4) } },
                    },
                },
            }
        }
    }
}

fn starter() -> Starter {
    use_context::<Starter>().expect("the starter is provided by its view")
}

#[component]
fn HubStep() -> View {
    let starter = starter();
    starter.list_view()
}

#[component]
fn RootStep() -> View {
    let starter = starter();
    starter.list_view()
}

#[component]
fn BrowseStep() -> View {
    starter().browse_view()
}

#[component]
fn NameStep() -> View {
    starter().name_view()
}

#[component]
fn FormStep() -> View {
    starter().form_view()
}

/// The keys under the step: the hub list (0), the root list (1), the folders (2), the form (3)
/// or the new folder's name (4).
fn hints(kind: u8) -> View {
    let pairs: &[(&str, &str)] = match kind {
        0 => &[("enter", "select"), ("esc", "back")],
        1 => &[("enter", "select"), ("r", "reload"), ("esc", "back")],
        2 => &[("enter", "pick"), ("N", "new folder"), ("esc", "back")],
        3 => &[("ctrl+s", "start"), ("tab", "next"), ("esc", "back")],
        _ => &[("enter", "make"), ("esc", "back")],
    };
    hint_bar(pairs)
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
            Head::Bad => destructive(),
        }
    }
}

/// Whether a bar with these choices, each with two cells of padding on both sides, fits in a form
/// in a modal of this width.
fn bar_fits(labels: &[String], modal: u16) -> bool {
    let bar: usize = labels.iter().map(|l| l.width() + 4).sum();
    bar + 6 <= usize::from(modal)
}

fn field_style() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style.align_items(tuidom::style::AlignItems::FlexStart);
    style
}

fn modal_style(width: u16) -> Style {
    let mut style = modal(width);
    style.max_height(Length::Cells(24));
    style
}

fn body_style() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Column);
    style.min_height(Length::Cells(0));
    style
}

/// The folders while the name is asked: kept mounted, so what is open stays open.
fn folded() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(0));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
    style
}

fn bold_span() -> SpanStyle {
    SpanStyle::default().bold()
}

fn list_area() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(12));
    style.min_height(Length::Cells(0));
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style.overflow(Overflow::Clip);
    style
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use claude_hub::protocol::{FolderEntry, FolderListing};
    use jiff::tz::TimeZone;
    use tuidom_ui::testing::Harness;
    use tuidom_ui::use_document;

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

    fn view(state: StartState, reason: Option<&str>, pane: bool, trusted: bool) -> StartView {
        StartView {
            backend: None,
            hub_id: "h".into(),
            start_id: "s".into(),
            orchestrator: false,
            root: "/r".into(),
            path: String::new(),
            model: None,
            agent: None,
            resume: None,
            state,
            session_id: None,
            tmux_pane: pane.then(|| "%3".to_string()),
            reason: reason.map(str::to_string),
            output: None,
            trusted,
            on_board: false,
            sent_ms: 0,
        }
    }

    fn marks(v: &StartView) -> Vec<StepMark> {
        steps(v).iter().map(|s| s.mark).collect()
    }

    #[test]
    fn root_of_picks_the_longest_root_holding_the_folder() {
        let roots = vec!["/a/".to_string(), "/a/b".to_string(), "/c".to_string()];
        let at = |p: &str| root_of(&roots, p);
        assert_eq!(at("/a/x/y/"), Some(("/a/".to_string(), "x/y".to_string())));
        assert_eq!(at("/a/b"), Some(("/a/b".to_string(), String::new())));
        assert_eq!(at("/a/b/z"), Some(("/a/b".to_string(), "z".to_string())));
        assert_eq!(at("/c"), Some(("/c".to_string(), String::new())));
        assert_eq!(at("/ab/x"), None);
        assert_eq!(at("/other"), None);
    }

    #[test]
    fn refusals_are_worded_and_unknown_ones_name_the_reason() {
        assert_eq!(
            listing_why("not_found"),
            "That folder isn't there any more."
        );
        assert_eq!(listing_why("no_answer"), "The hub didn't answer");
        assert_eq!(listing_why("disconnected"), "The hub isn't connected");
        assert_eq!(listing_why("weird"), "Refused: weird");
        assert_eq!(
            create_why("exists"),
            "Something with that name is already there."
        );
        assert_eq!(
            create_why("bad_path"),
            "That isn't a plain folder under the root."
        );
        assert_eq!(create_why("weird"), "Refused: weird");
        assert_eq!(
            start_why("tmux_failed"),
            "tmux couldn't open a window for it."
        );
        assert_eq!(
            start_why("read_failed"),
            "The hub couldn't read that folder."
        );
        assert_eq!(start_why("weird"), "Failed: weird");
    }

    #[test]
    fn state_text_is_in_words() {
        let t = |s, r: Option<&str>, trusted| state_text(&view(s, r, false, trusted));
        assert_eq!(t(StartState::Sending, None, false), "asking the hub");
        assert_eq!(
            t(StartState::Starting, None, false),
            "opening a tmux window"
        );
        assert_eq!(
            t(StartState::Launched, None, false),
            "waiting for Claude to start"
        );
        assert_eq!(
            t(StartState::Launched, None, true),
            "trusted, waiting for Claude to start"
        );
        assert_eq!(t(StartState::Ready, None, false), "opening the transcript");
        assert_eq!(
            t(StartState::Failed, Some("untrusted"), false),
            "Claude asks whether to trust the folder: answer in the terminal"
        );
        assert_eq!(
            t(StartState::Failed, Some("no_hello"), false),
            "No word from the session yet"
        );
        assert_eq!(
            t(StartState::Failed, Some("bad_resume"), false),
            "That session can't be resumed in this folder."
        );
        assert_eq!(t(StartState::Failed, Some("x"), false), "Failed: x");
        assert_eq!(t(StartState::Lost, None, false), "The hub restarted");
    }

    #[test]
    fn steps_follow_the_start_through_its_states() {
        use StepMark::{Done, Failed, Now, Todo};
        let m = |s, r, pane| marks(&view(s, r, pane, false));
        assert_eq!(m(StartState::Sending, None, false), [Now, Todo, Todo, Todo]);
        assert_eq!(
            m(StartState::Starting, None, false),
            [Done, Now, Todo, Todo]
        );
        assert_eq!(m(StartState::Launched, None, true), [Done, Done, Now, Todo]);
        assert_eq!(m(StartState::Ready, None, true), [Done, Done, Done, Now]);
        assert_eq!(
            m(StartState::Failed, Some("tmux_failed"), false),
            [Failed, Todo, Todo, Todo]
        );
        assert_eq!(
            m(StartState::Failed, Some("tmux_failed"), true),
            [Done, Done, Todo, Todo]
        );
        assert_eq!(
            m(StartState::Failed, Some("no_hello"), true),
            [Done, Done, Now, Todo]
        );
        assert_eq!(m(StartState::Lost, None, false), [Done]);
    }

    #[test]
    fn steps_carry_the_pane_the_trust_and_the_untrusted_prompt() {
        let s = steps(&view(StartState::Launched, None, true, true));
        assert_eq!(s[0].label, "Asked the hub");
        assert_eq!(s[1].label, "Opened a tmux window");
        assert_eq!(s[1].note.as_deref(), Some("%3"));
        assert_eq!(s[2].label, "Waiting for Claude to start");
        assert_eq!(s[2].note.as_deref(), Some("trusted"));
        assert_eq!(s[3].label, "Opening the transcript");

        let s = steps(&view(StartState::Failed, Some("untrusted"), true, false));
        assert_eq!(s[2].label, "Claude asks whether to trust the folder");
        assert_eq!(s[2].note.as_deref(), Some("answer in the terminal"));
        assert_eq!(s[2].mark, StepMark::Now);

        let s = steps(&view(StartState::Failed, Some("bad_start"), false, false));
        assert_eq!(s[0].label, "The hub turned it down");
    }

    /// Fails without `nav::steady`, though not on every opening: the write has to land while the
    /// form first computes a condition.
    #[tokio::test]
    async fn the_form_keeps_its_focus_while_a_hub_writes() {
        let made = Arc::new(Mutex::new(None));
        let out = Arc::clone(&made);
        let mut h = Harness::new(100, 30, move || {
            let sessions = SharedSessions::new(state(0u64));
            let board = SharedBoard::new(state(0u64));
            let links = Links::new(Vec::new());
            let session = Session::new(
                sessions.clone(),
                board.clone(),
                links.clone(),
                Arc::new(TimeZone::UTC),
                use_document(),
            );
            let starter = Starter::new(sessions, board, links, session, Toasts::new());
            *out.lock().unwrap() = Some(starter.clone());
            starter.view()
        });
        let starter = made.lock().unwrap().clone().unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let writer = std::thread::spawn({
            let (sessions, done) = (starter.sessions.clone(), done.clone());
            move || {
                while !done.load(Ordering::Relaxed) {
                    sessions.change(|_| (true, ()));
                }
            }
        });
        let mut kept = 0;
        for _ in 0..50 {
            starter.begin_at("h", "/r", "", Stage::Form);
            // A second read runs what was written while the form was mounting.
            h.screen();
            h.screen();
            let form = starter.wrap_form.node().expect("the form is mounted");
            let doc = h.document();
            kept += usize::from(doc.focused().is_some_and(|n| nav::within(doc, n, form)));
            starter.hide();
            h.screen();
        }
        done.store(true, Ordering::Relaxed);
        writer.join().unwrap();
        assert_eq!(kept, 50);
    }
}
