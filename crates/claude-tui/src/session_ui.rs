//! The session screen: a head line, the session's agent tree and the selected conversation's
//! transcript.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{Action, ClientMsg};
use claude_transcript::transcript::{Item, Older, QuestionState};
use jiff::tz::TimeZone;
use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::Span;
use tuidom::style::{Color, FlexGap, Length, Overflow, Style};
use tuidom_components::{
    Button, ButtonProps, Checkbox, CheckboxProps, ConfirmDialog, ConfirmDialogProps, KeyHint,
    KeyHintProps, Label, LabelProps, LabelTone, List, ListProps, Modal, ModalProps, Popover,
    PopoverPlacement, PopoverProps, RadioGroup, RadioGroupProps, Scrollable, ScrollableProps,
    StatusBar, StatusBarProps, TextArea, TextAreaProps, TextInput, TextInputProps, Tree, TreeNode,
    TreeProps,
};
use tuidom_ui::{
    NodeRef, Signal, View, derived, dyn_spans, effect, fragment, node_ref, on_mount, state,
    untracked, view,
};

use crate::answer::AnswerForm;
use crate::hubs::{self, Links, SharedSessions};
use crate::nav;
use crate::prompt_ui::{Menu, PromptBox};
use crate::render::sent_text;
use crate::sessions::TreeRow;
use crate::toasts::Toasts;
use crate::ui::{bold, cell, column, fixed, grow, muted, state_word};
use crate::viewport::Viewport;

/// The tree's id for the session's own conversation.
const MAIN: &str = "main";

/// The width of the agent tree, with its selection bar.
pub const TREE_WIDTH: usize = 40;

/// The session on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub hub_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    Tree,
    #[default]
    Transcript,
}

/// The session and agent the viewport was last fed with.
type Fed = (Target, Option<String>);

/// The answer form's question.
#[derive(Debug, Clone)]
struct Panel {
    target: Target,
    question_id: String,
}

/// A question's form is kept per hub, session and question.
type FormKey = (String, String, String);

/// What a `y` would do, asked in the confirmation dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Clear,
    End,
}

/// What the session screen keeps: which session and agent are open, the focused pane and the
/// viewport over the open conversation.
#[derive(Clone)]
pub struct Session {
    sessions: SharedSessions,
    links: Links,
    tz: Arc<TimeZone>,
    pub open: Signal<Option<Target>>,
    agent: Signal<Option<String>>,
    focus: Signal<Pane>,
    /// The transcript pane's size, in cells.
    size: Signal<(u16, u16)>,
    /// The tree's wrapper and the transcript pane; each takes the keyboard on its own.
    tree_wrap: NodeRef,
    transcript_ref: NodeRef,
    /// The tree's selected node (`main` or an agent id) and its expanded nodes (all of them).
    tree_selected: Signal<Option<String>>,
    tree_open: Signal<HashSet<String>>,
    viewport: Arc<Mutex<Viewport>>,
    /// What the viewport was last fed with, to start a fresh one on another conversation.
    fed: Arc<Mutex<Option<Fed>>>,
    /// Bumped after each change to the viewport, so the pane redraws.
    paint: Signal<u64>,
    painted: Arc<AtomicU64>,
    panel: Arc<Mutex<Option<Panel>>>,
    /// The answer modal is shown while `answer_open`, for the form `answer_key` names.
    answer_open: Signal<bool>,
    answer_key: Signal<Option<FormKey>>,
    /// Why the answer wasn't sent, from this client's side.
    answer_error: Signal<String>,
    forms: Arc<Mutex<BTreeMap<FormKey, AnswerForm>>>,
    /// An item to select once the open conversation has it (from the inbox).
    pending_select: Arc<Mutex<Option<String>>>,
    pub prompt: PromptBox,
    toasts: Toasts,
    /// What the confirmation dialog asks; it is shown while `confirm_open`.
    confirm: Signal<Option<Confirm>>,
    confirm_open: Signal<bool>,
}

impl Session {
    pub fn new(
        sessions: SharedSessions,
        links: Links,
        tz: Arc<TimeZone>,
        doc: Option<Document>,
        toasts: Toasts,
    ) -> Session {
        let session = Session {
            viewport: Arc::new(Mutex::new(Viewport::new((*tz).clone()))),
            prompt: PromptBox::new(sessions.clone(), links.clone(), doc, toasts),
            toasts,
            confirm: state(None),
            confirm_open: state(false),
            sessions,
            links,
            tz,
            open: state(None),
            agent: state(None),
            focus: state(Pane::Transcript),
            size: state((0, 0)),
            tree_wrap: node_ref(),
            transcript_ref: node_ref(),
            tree_selected: state(None),
            tree_open: state(HashSet::new()),
            fed: Arc::new(Mutex::new(None)),
            paint: state(0),
            painted: Arc::new(AtomicU64::new(0)),
            panel: Arc::new(Mutex::new(None)),
            answer_open: state(false),
            answer_key: state(None),
            answer_error: state(String::new()),
            forms: Arc::new(Mutex::new(BTreeMap::new())),
            pending_select: Arc::new(Mutex::new(None)),
        };
        let fed = session.clone();
        effect(move || fed.feed());
        let drafts = session.clone();
        effect(move || {
            let open = drafts.open.get();
            let agent = drafts.agent.get();
            drafts
                .prompt
                .switch(open.map(|t| (t.hub_id, t.session_id, agent)));
        });
        let to_agent = session.clone();
        effect(move || {
            if let Some(id) = to_agent.tree_selected.get() {
                let agent = (id != MAIN).then_some(id);
                if untracked(|| to_agent.agent.get()) != agent {
                    to_agent.agent.set(agent);
                }
            }
        });
        let to_tree = session.clone();
        effect(move || {
            let id = to_tree.agent.get().unwrap_or_else(|| MAIN.to_string());
            if untracked(|| to_tree.tree_selected.get()) != Some(id.clone()) {
                to_tree.tree_selected.set(Some(id));
            }
        });
        let opened = session.clone();
        effect(move || {
            let ids: Vec<String> = opened.tree().iter().map(node_id).collect();
            let open = opened.tree_open.get();
            if ids.iter().any(|id| !open.contains(id)) {
                opened.tree_open.update(|open| open.extend(ids));
            }
        });
        let menu = session.clone();
        effect(move || {
            if let Some(t) = menu.open.get() {
                let agent = menu.agent.get();
                menu.prompt.ensure_commands(&t, agent.as_deref());
            }
        });
        session
    }

    pub fn is_open(&self) -> bool {
        self.open.get().is_some()
    }

    /// Opens a session on `agent`'s conversation (the session's own when None).
    pub fn show(&self, hub_id: &str, session_id: &str, agent: Option<String>) {
        self.open_on(hub_id, session_id, agent, None);
    }

    /// Opens a session on the conversation a question is in, with the question selected.
    pub fn show_question(
        &self,
        hub_id: &str,
        session_id: &str,
        agent: Option<String>,
        question_id: &str,
    ) {
        self.open_on(hub_id, session_id, agent, Some(question_id.to_string()));
    }

    fn open_on(
        &self,
        hub_id: &str,
        session_id: &str,
        agent: Option<String>,
        select: Option<String>,
    ) {
        self.close_panel();
        *self
            .pending_select
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = select;
        self.agent.set(agent);
        self.focus.set(Pane::Transcript);
        self.open.set(Some(Target {
            hub_id: hub_id.to_string(),
            session_id: session_id.to_string(),
        }));
    }

    pub fn back(&self) {
        self.close_panel();
        self.confirm_open.set(false);
        self.open.set(None);
    }

    fn close_panel(&self) {
        *self.panel.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.answer_open.set(false);
        self.answer_key.set(None);
    }

    /// The answer modal is showing.
    pub fn answer_open(&self) -> bool {
        untracked(|| self.answer_open.get())
    }

    fn repaint(&self) {
        let n = self.painted.fetch_add(1, Ordering::Relaxed) + 1;
        self.paint.set(n);
    }

    /// Fills the viewport from the store; run again when the store, the session, the agent or the
    /// pane's size changes.
    fn feed(&self) {
        self.sessions.revision().get();
        let agent = self.agent.get();
        let (width, height) = self.size.get();
        let Some(target) = self.open.get() else {
            return;
        };
        let (items, older) = self.sessions.read(|s| {
            (
                s.items(&target.hub_id, &target.session_id, agent.as_deref()),
                s.older(&target.hub_id, &target.session_id, agent.as_deref()),
            )
        });
        {
            let mut vp = self.viewport.lock().unwrap_or_else(|e| e.into_inner());
            let mut fed = self.fed.lock().unwrap_or_else(|e| e.into_inner());
            let now = (target.clone(), agent.clone());
            if fed.as_ref() != Some(&now) {
                *vp = Viewport::new((*self.tz).clone());
                *fed = Some(now);
            }
            vp.set_size(usize::from(width), usize::from(height));
            vp.set_items(items.unwrap_or_default());
            vp.set_at_start(older == Older::Start);
            let mut pending = self
                .pending_select
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(id) = pending.as_deref()
                && vp.select_id(id)
            {
                *pending = None;
            }
        }
        self.sync_panel(&target);
        self.ask_older(&target, agent.as_deref(), false);
        self.repaint();
    }

    /// Closes the answer modal when its question is no longer open, and keeps the question on
    /// screen while it is.
    fn sync_panel(&self, target: &Target) {
        let question = {
            let panel = self.panel.lock().unwrap_or_else(|e| e.into_inner());
            panel
                .as_ref()
                .filter(|p| p.target == *target)
                .map(|p| p.question_id.clone())
        };
        let Some(question_id) = question else {
            return;
        };
        let open = self.sessions.read(|s| {
            s.open_question(&target.hub_id, &target.session_id, &question_id)
                .is_some()
        });
        if !open {
            self.close_panel();
            return;
        }
        let mut vp = self.viewport.lock().unwrap_or_else(|e| e.into_inner());
        if vp.selected_id() == Some(question_id.as_str()) {
            vp.reveal_selected();
        }
    }

    /// Opens the answer modal on the selected item when it is an open question.
    fn open_panel(&self) -> bool {
        let Some(target) = untracked(|| self.open.get()) else {
            return false;
        };
        let selected = self
            .viewport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .selected_item()
            .cloned();
        let Some(Item::Question {
            id,
            questions,
            state: QuestionState::Open,
            ..
        }) = selected
        else {
            return false;
        };
        self.forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((target.hub_id.clone(), target.session_id.clone(), id.clone()))
            .or_insert_with(|| AnswerForm::new(&questions));
        let key = (target.hub_id.clone(), target.session_id.clone(), id.clone());
        *self.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some(Panel {
            target,
            question_id: id,
        });
        self.answer_error.set(String::new());
        self.answer_key.set(Some(key));
        self.answer_open.set(true);
        self.repaint();
        true
    }

    fn panel_form_key(panel: &Panel) -> FormKey {
        (
            panel.target.hub_id.clone(),
            panel.target.session_id.clone(),
            panel.question_id.clone(),
        )
    }

    /// Sends the form's answers, unless the hub can't take them or the form isn't complete.
    fn send_answer(&self) {
        let Some(panel) = self.panel.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return;
        };
        self.answer_error.set(String::new());
        let form_key = Self::panel_form_key(&panel);
        let answers = self
            .forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&form_key)
            .map(AnswerForm::answers);
        let answers = match answers {
            Some(Ok(a)) => a,
            Some(Err(e)) => return self.answer_error.set(e),
            None => return,
        };
        let (hub, session, question) = (
            panel.target.hub_id.as_str(),
            panel.target.session_id.as_str(),
            panel.question_id.as_str(),
        );
        if let Err(reason) = self.sessions.read(|s| s.can_send(hub, session, None)) {
            return self.answer_error.set(reason.to_string());
        }
        self.sessions.change(|s| {
            s.answering(hub, session, question);
            (true, ())
        });
        let sent = self.links.send(
            hub,
            ClientMsg::Answer {
                session_id: session.to_string(),
                question_id: question.to_string(),
                answers,
            },
        );
        if !sent {
            self.sessions.change(|s| {
                s.answer_not_sent(hub, session, question);
                (true, ())
            });
            self.toasts.fail("Not sent", "machine offline");
        }
    }

    fn edit_form(&self, key: &FormKey, edit: impl FnOnce(&mut AnswerForm)) {
        if let Some(form) = self
            .forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(key)
        {
            edit(form);
        }
    }

    /// The modal's title: the first question's header.
    fn answer_title(&self) -> String {
        let Some(key) = self.answer_key.get() else {
            return String::new();
        };
        let forms = self.forms.lock().unwrap_or_else(|e| e.into_inner());
        forms
            .get(&key)
            .and_then(|f| f.questions().first())
            .map(|q| q.header.clone())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "Answer".to_string())
    }

    /// One question's fields, built when the modal opens from what the form holds. Each field's
    /// signal writes back to the form, which outlives the modal.
    fn question_fields(&self, key: &FormKey, form: &AnswerForm, qi: usize) -> View {
        let q = &form.questions()[qi];
        let n = q.options.len();
        let other_on = state(form.other_on(qi));
        let other_text = state(form.other_text(qi).to_string());
        {
            let this = self.clone();
            let key = key.clone();
            effect(move || {
                let text = other_text.get();
                this.edit_form(&key, |f| f.set_other_text(qi, &text));
            });
        }
        let multi = q.multi_select;
        // With one question its header is the modal's title already.
        let shown_header = if form.questions().len() == 1 {
            String::new()
        } else {
            q.header.clone()
        };
        let (header, question) = (state(shown_header), state(q.question.clone()));
        let labels: Vec<String> = q.options.iter().map(option_text).collect();
        let mut radio = labels.clone();
        radio.push("Other".to_string());
        let radio = state(radio);
        let ons: Vec<Signal<bool>> = (0..n).map(|oi| state(form.is_picked(qi, oi))).collect();
        let labels = state(
            labels
                .into_iter()
                .zip(ons.iter().copied())
                .collect::<Vec<_>>(),
        );
        for (oi, on) in ons.iter().copied().enumerate() {
            let this = self.clone();
            let key = key.clone();
            effect(move || {
                let on = on.get();
                this.edit_form(&key, |f| f.set_picked(qi, oi, on));
            });
        }
        let start = if form.other_on(qi) {
            n
        } else {
            (0..n)
                .find(|&oi| form.is_picked(qi, oi))
                .unwrap_or(usize::MAX)
        };
        let selected = state(start);
        {
            let this = self.clone();
            let key = key.clone();
            effect(move || {
                if multi {
                    let on = other_on.get();
                    this.edit_form(&key, |f| f.set_other_on(qi, on));
                    return;
                }
                let at = selected.get();
                if at < n {
                    this.edit_form(&key, |f| f.pick_one(qi, at));
                } else if at == n {
                    this.edit_form(&key, |f| f.set_other_on(qi, true));
                }
                other_on.set(at == n);
            });
        }
        view! {
            box {
                style: answer_style(),
                if !header.get().is_empty() {
                    Label { text: header.get(), style: bold() }
                },
                Label { text: question.get(), style: wrapping() },
                if multi {
                    Label { text: "Choose any".to_string(), tone: LabelTone::Muted },
                    each oi, (label, on) in labels.get() key = oi {
                        Checkbox { checked: on, label: label.clone() }
                    },
                    Checkbox { checked: other_on, label: "Other".to_string() },
                },
                if !multi {
                    RadioGroup { options: radio.get(), selected: selected },
                },
                if other_on.get() {
                    TextInput { value: other_text, placeholder: "Other answer".to_string() }
                },
            }
        }
    }

    /// The form's fields and its send button.
    fn answer_body(&self) -> View {
        let Some(key) = untracked(|| self.answer_key.get()) else {
            return view! { box {} };
        };
        let Some(form) = self
            .forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .cloned()
        else {
            return view! { box {} };
        };
        let indexes = state((0..form.questions().len()).collect::<Vec<_>>());
        let error = self.answer_error;
        let sent = {
            let this = self.clone();
            let key = key.clone();
            derived(move || {
                this.sessions.revision().get();
                this.sessions
                    .read(|s| s.sent(&key.0, &key.1, &key.2))
                    .map(|sent| sent_text(&sent))
                    .unwrap_or_default()
            })
        };
        let sender = self.clone();
        // Reached through a `Copy` handle, since the `each` body is rebuilt from an `FnMut` closure.
        let fields = derived({
            let this = self.clone();
            let key = key.clone();
            let form = form.clone();
            move || Some((this.clone(), key.clone(), form.clone()))
        });
        let wrapper = node_ref();
        on_mount(move || {
            if let (Some(doc), Some(node)) = (wrapper.document(), wrapper.node()) {
                nav::focus_in(&doc, node);
            }
        });
        view! {
            box {
                style: answer_body_style(),
                Scrollable {
                    style: answer_scroll(),
                    box {
                        ref: wrapper,
                        style: answer_style(),
                        on_focus: move |ev| {
                            let Some(doc) = wrapper.document() else {
                                return;
                            };
                            let container = wrapper
                                .node()
                                .and_then(|n| doc.get_node(n))
                                .and_then(|n| n.parent);
                            if let Some(container) = container {
                                nav::reveal(&doc, container, ev.target());
                            }
                        },
                        each _, qi in indexes.get() key = qi {
                            { {
                                let (this, key, form) = fields.get().expect("the form is set");
                                this.question_fields(&key, &form, qi)
                            } }
                        },
                    },
                },
                Button {
                    label: "Send answer".to_string(),
                    on_press: move |_| sender.send_answer(),
                },
                if !error.get().is_empty() {
                    Label { text: error.get(), style: destructive() }
                },
                if !sent.get().is_empty() {
                    Label { text: sent.get(), tone: LabelTone::Muted }
                },
            }
        }
    }

    /// Asks the hub for older rows when the view is near the top and there may be some. After an
    /// ask that got no answer, only the user's own move (`user`) asks again, so a dead hub isn't
    /// asked in a loop.
    fn ask_older(&self, target: &Target, agent: Option<&str>, user: bool) {
        let wants = self
            .viewport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .wants_older();
        if !wants {
            return;
        }
        let ask = self.sessions.change(|s| {
            let may = match s.older(&target.hub_id, &target.session_id, agent) {
                Older::More => true,
                Older::Refused { reason } => user && reason == "no_answer",
                _ => false,
            };
            let ask = if may {
                s.ask_older(&target.hub_id, &target.session_id, agent, hubs::now_ms())
            } else {
                None
            };
            (false, ask)
        });
        if let Some(ask) = ask {
            self.links.send(&target.hub_id, ask.msg());
        }
    }

    fn tree(&self) -> Vec<TreeRow> {
        self.sessions.revision().get();
        match self.open.get() {
            Some(t) => self.sessions.read(|s| s.tree(&t.hub_id, &t.session_id)),
            None => Vec::new(),
        }
    }

    fn agent_index(rows: &[TreeRow], agent: Option<&str>) -> usize {
        rows.iter()
            .position(|r| r.agent_id.as_deref() == agent)
            .unwrap_or(0)
    }

    fn head_text(&self) -> String {
        self.sessions.revision().get();
        let Some(t) = self.open.get() else {
            return String::new();
        };
        let cleared = self
            .sessions
            .read(|s| s.cleared_to(&t.hub_id, &t.session_id))
            .is_some();
        match self.sessions.read(|s| s.head(&t.hub_id, &t.session_id)) {
            Some(h) => {
                let mut line = format!(
                    "{}  {}  {}  {}  {}",
                    h.project,
                    h.branch.as_deref().unwrap_or("-"),
                    h.machine,
                    state_word(h.state),
                    h.name.as_deref().unwrap_or("")
                )
                .trim_end()
                .to_string();
                if cleared {
                    line.push_str("  cleared: o opens the new session");
                }
                line
            }
            None => "Session not on this hub".to_string(),
        }
    }

    /// `Loading older…`, `Start of the conversation`, why older rows can't come, or nothing.
    fn older_text(&self) -> String {
        self.paint.get();
        let Some(t) = self.open.get() else {
            return String::new();
        };
        let agent = self.agent.get();
        match self
            .sessions
            .read(|s| s.older(&t.hub_id, &t.session_id, agent.as_deref()))
        {
            Older::More => String::new(),
            Older::Loading { .. } => "Loading older…".to_string(),
            Older::Start => "Start of the conversation".to_string(),
            Older::Refused { reason } if reason == "no_answer" => {
                "Older history didn't come: move up to ask again".to_string()
            }
            Older::Refused { reason } => format!("Older history unavailable ({reason})"),
        }
    }

    fn transcript_title(&self) -> String {
        self.paint.get();
        let rows = self.tree();
        let at = Self::agent_index(&rows, self.agent.get().as_deref());
        let who = rows.get(at).map_or_else(String::new, tree_title);
        let vp = self.viewport.lock().unwrap_or_else(|e| e.into_inner());
        let place = if vp.following() {
            "following".to_string()
        } else {
            format!("line {}/{}", vp.top_line() + 1, vp.total_lines())
        };
        let queued = self.open.get().map_or(0, |t| {
            self.sessions
                .read(|s| s.waiting_prompts(&t.hub_id, &t.session_id, self.agent.get().as_deref()))
        });
        if queued > 0 {
            format!("Transcript  {who}  {place}  {queued} queued")
        } else {
            format!("Transcript  {who}  {place}")
        }
    }

    fn visible_lines(&self) -> Vec<Vec<Span>> {
        self.paint.get();
        self.viewport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .visible()
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    /// Takes the keyboard for a pane.
    fn focus_pane(&self, pane: Pane) {
        match pane {
            Pane::Tree => nav::focus_wrapped(self.tree_wrap),
            Pane::Transcript => {
                if let (Some(doc), Some(node)) =
                    (self.transcript_ref.document(), self.transcript_ref.node())
                {
                    let _ = doc.focus(node);
                }
            }
        }
    }

    /// Handles a key on the session screen. Tab and Shift-Tab are left to the engine, which
    /// moves focus between the tree, the transcript and the box.
    pub fn key(&self, key: &mut KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            return;
        }
        key.prevent_default();
        let pane = self.focus.get();
        if self
            .transcript_ref
            .document()
            .is_some_and(|d| d.focused().is_none())
        {
            self.focus_pane(pane);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl {
            match key.code {
                KeyCode::Char('p') => palette.set(true),
                KeyCode::Char('d') if pane == Pane::Transcript => {
                    self.on_viewport(Viewport::half_down)
                }
                KeyCode::Char('u') if pane == Pane::Transcript => {
                    self.on_viewport(Viewport::half_up)
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => self.back(),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Char('i') | KeyCode::Char('p') => {
                self.focus_prompt();
            }
            KeyCode::Char('s') => self.stop_turn(),
            KeyCode::Char('C') => self.ask_confirm(Confirm::Clear),
            KeyCode::Char('E') => self.ask_confirm(Confirm::End),
            KeyCode::Char('o') => self.open_cleared(),
            KeyCode::Char('h') => self.focus_pane(Pane::Tree),
            KeyCode::Char('l') => self.focus_pane(Pane::Transcript),
            KeyCode::Left if pane == Pane::Transcript => self.focus_pane(Pane::Tree),
            code => match pane {
                Pane::Tree => self.tree_key(key),
                Pane::Transcript => self.transcript_key(code),
            },
        }
    }

    /// Keys while the prompt box has the keyboard. True when it took the key (or the input will).
    pub fn prompt_key(&self, key: &mut KeyEvent) -> bool {
        if !self.prompt.has_focus() {
            return false;
        }
        let Some(t) = untracked(|| self.open.get()) else {
            return false;
        };
        let agent = untracked(|| self.agent.get());
        let mut took = self.prompt.key(key, &t, agent.as_deref());
        if !took && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            // The input would take Tab as text: leave the box for the next or previous pane.
            key.prevent_default();
            self.focus_pane(if key.code == KeyCode::Tab {
                Pane::Tree
            } else {
                Pane::Transcript
            });
            took = true;
        }
        let took = took || key.edits_input();
        if !self.prompt.has_focus()
            && self
                .transcript_ref
                .document()
                .is_some_and(|d| d.focused().is_none())
        {
            self.focus_pane(untracked(|| self.focus.get()));
        }
        took
    }

    pub fn focus_prompt(&self) {
        if untracked(|| self.open.get()).is_some() {
            self.prompt.focus();
        }
    }

    /// `s`: aborts the main conversation's running turn.
    pub fn stop_turn(&self) {
        let Some(t) = untracked(|| self.open.get()) else {
            return;
        };
        if !self
            .sessions
            .read(|s| s.main_busy(&t.hub_id, &t.session_id))
        {
            self.toasts.info("Nothing running");
            return;
        }
        self.prompt.act(&t, None, Action::Abort);
    }

    fn ask_confirm(&self, what: Confirm) {
        if untracked(|| self.open.get()).is_none() {
            return;
        }
        self.confirm.set(Some(what));
        self.confirm_open.set(true);
    }

    pub fn ask_clear(&self) {
        self.ask_confirm(Confirm::Clear);
    }

    pub fn ask_end(&self) {
        self.ask_confirm(Confirm::End);
    }

    /// The confirmation dialog is showing.
    pub fn dialog_open(&self) -> bool {
        untracked(|| self.confirm_open.get())
    }

    /// While the dialog is open the screen leaves every key to it except `y`, which confirms, and
    /// `n`, which cancels. True when the key was used.
    pub fn dialog_key(&self, key: &mut KeyEvent) -> bool {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        match key.code {
            KeyCode::Char('y') => {
                key.prevent_default();
                self.confirm_open.set(false);
                self.run_confirmed();
                true
            }
            KeyCode::Char('n') => {
                key.prevent_default();
                self.confirm_open.set(false);
                true
            }
            _ => false,
        }
    }

    fn run_confirmed(&self) {
        let Some(what) = untracked(|| self.confirm.get()) else {
            return;
        };
        if let Some(t) = untracked(|| self.open.get()) {
            let action = match what {
                Confirm::Clear => Action::Prompt {
                    text: "/clear".to_string(),
                    images: Vec::new(),
                },
                Confirm::End => Action::Stop,
            };
            self.prompt.act(&t, None, action);
        }
    }

    /// `o`: opens the session that replaced this one through `/clear`.
    fn open_cleared(&self) {
        let Some(t) = untracked(|| self.open.get()) else {
            return;
        };
        if let Some(next) = self
            .sessions
            .read(|s| s.cleared_to(&t.hub_id, &t.session_id))
        {
            self.show(&t.hub_id, &next, None);
        }
    }

    /// `j`/`k`/`g`/`G` in the tree; the tree takes the arrows, Page keys, Home, End and Enter.
    fn tree_key(&self, key: &KeyEvent) {
        let rows = self.tree();
        if rows.is_empty() {
            return;
        }
        let at = Self::agent_index(&rows, self.agent.get().as_deref());
        if let Some(to) = nav::vim_move(key.code, key.modifiers, at, rows.len() - 1, 10) {
            self.agent.set(rows[to].agent_id.clone());
            nav::scroll_wrapped(self.tree_wrap, to);
        }
    }

    fn transcript_key(&self, code: KeyCode) {
        match code {
            KeyCode::Char('j') | KeyCode::Down => self.on_viewport(Viewport::down),
            KeyCode::Char('k') | KeyCode::Up => self.on_viewport(Viewport::up),
            KeyCode::Char('g') | KeyCode::Home => self.on_viewport(Viewport::first),
            KeyCode::Char('G') | KeyCode::End => self.on_viewport(Viewport::last),
            KeyCode::Enter | KeyCode::Char('a') if self.open_panel() => {}
            KeyCode::Enter | KeyCode::Char(' ') => self.on_viewport(Viewport::toggle),
            _ => {}
        }
    }

    fn on_viewport(&self, f: impl FnOnce(&mut Viewport)) {
        f(&mut self.viewport.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(t) = untracked(|| self.open.get()) {
            let agent = untracked(|| self.agent.get());
            self.ask_older(&t, agent.as_deref(), true);
        }
        self.repaint();
    }

    /// The screen: the head, the two panes and the status bar.
    pub fn view(&self) -> View {
        let this = self.clone();
        let size = self.size;
        let head = {
            let this = this.clone();
            derived(move || this.head_text())
        };
        let tree_nodes = {
            let this = this.clone();
            derived(move || nodes_from(&this.tree(), &mut 0, 0))
        };
        let tree_wrap = self.tree_wrap;
        let transcript_ref = self.transcript_ref;
        let tree_selected = self.tree_selected;
        let tree_open = self.tree_open;
        let rows = derived(move || (0..usize::from(size.get().1)).collect::<Vec<_>>());
        let tree_title = {
            let this = this.clone();
            derived(move || {
                if this.focus.get() == Pane::Tree {
                    "Agents  (focused)".to_string()
                } else {
                    "Agents".to_string()
                }
            })
        };
        let title = {
            let this = this.clone();
            derived(move || this.transcript_title())
        };
        let older = {
            let this = this.clone();
            derived(move || this.older_text())
        };
        let visible = {
            let this = this.clone();
            derived(move || this.visible_lines())
        };
        let answer_title = {
            let this = this.clone();
            derived(move || this.answer_title())
        };
        let answer_open = self.answer_open;
        let answer_key = self.answer_key;
        let answer_host = derived({
            let this = this.clone();
            move || Some(this.clone())
        });
        let answer_closer = this.clone();
        let focus = self.focus;
        let box_focused = self.prompt.focused;
        let text = self.prompt.text;
        let placeholder = {
            let this = this.clone();
            derived(move || {
                this.sessions.revision().get();
                match this.open.get() {
                    Some(t) => this.prompt.placeholder(&t, this.agent.get().as_deref()),
                    None => String::new(),
                }
            })
        };
        let menu = {
            let this = this.clone();
            derived(move || {
                this.sessions.revision().get();
                match this.open.get() {
                    Some(t) => {
                        let agent = this.agent.get();
                        this.prompt.menu(&t, agent.as_deref())
                    }
                    None => Menu::Hidden,
                }
            })
        };
        let menu_lines = derived(move || menu.with(Menu::lines));
        let menu_shown = derived(move || menu.with(|m| *m != Menu::Hidden));
        let menu_items = derived(move || menu.with(|m| matches!(m, Menu::Items(_))));
        let menu_sel = self.prompt.menu_signal();
        let prompt_wrap = self.prompt.wrap;
        let menu_box = node_ref();
        effect(move || {
            let at = menu_sel.get();
            if let (Some(doc), Some(node)) = (menu_box.document(), menu_box.node())
                && let Some(frame) = doc.get_node(node).and_then(|n| n.children.first().copied())
            {
                nav::scroll_row_into_view(&doc, frame, at);
            }
        });
        let confirm = self.confirm;
        let confirm_open = self.confirm_open;
        let asked = derived(move || match confirm.get() {
            Some(Confirm::Clear) => (
                "Clear the conversation?",
                "The session ends and a new one starts.",
                "Clear",
            ),
            Some(Confirm::End) => ("End the session?", "claude exits in its pane.", "End"),
            None => ("", "", "Confirm"),
        });
        let confirmed = this.clone();
        {
            let first = this.clone();
            on_mount(move || first.focus_pane(Pane::Transcript));
        }
        view! {
            box {
                style: grow(),
                box {
                    style: fixed(),
                    text(head.get()) { style: bold() },
                },
                box {
                    style: panes(),
                    box {
                        style: tree_pane(),
                        text(tree_title.get()) {
                            style: pane_title(focus.get() == Pane::Tree),
                        },
                        box {
                            ref: tree_wrap,
                            style: lines_area(),
                            on_focus: move |_| focus.set(Pane::Tree),
                            Tree {
                                nodes: tree_nodes.get(),
                                expanded: tree_open,
                                selected: tree_selected,
                                on_activate: move |_: String| {
                                    answer_host
                                        .get()
                                        .expect("the screen handle is set")
                                        .focus_pane(Pane::Transcript)
                                },
                                style: grow(),
                            },
                        },
                    },
                    box {
                        style: grow(),
                        text(title.get()) {
                            style: pane_title(focus.get() == Pane::Transcript),
                        },
                        text(older.get()) { style: muted() },
                        box {
                            ref: transcript_ref,
                            focusable: true,
                            style: lines_area(),
                            on_focus: move |_| focus.set(Pane::Transcript),
                            on_size_change: move |ev| size.set((ev.width, ev.height)),
                            each _, i in rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || visible.with(|v| v.get(i).cloned().unwrap_or_default())) },
                                }
                            },
                        },
                        box {
                            ref: prompt_wrap,
                            style: panel_area(),
                            on_focus: move |_| box_focused.set(true),
                            on_blur: move |_| box_focused.set(false),
                            TextArea {
                                value: text,
                                rows: 3,
                                placeholder: placeholder.get(),
                            },
                        },
                        if menu_shown.get() && box_focused.get() && prompt_wrap.node().is_some() {
                            Popover {
                                placement: PopoverPlacement::Above(
                                    prompt_wrap.node().expect("the prompt box is mounted"),
                                ),
                                trap_focus: false,
                                box {
                                    ref: menu_box,
                                    style: menu_style(),
                                    if menu_items.get() {
                                        List {
                                            count: menu_lines.with(Vec::len),
                                            render: move |i: usize| {
                                                let row = menu_lines
                                                    .with(|l| l.get(i).cloned().unwrap_or_default());
                                                view! { text(row) }
                                            },
                                            selected: menu_sel,
                                            style: menu_list_style(
                                                menu_lines.with(Vec::len),
                                                menu_lines.with(|l| widest(l)),
                                            ),
                                        }
                                    },
                                    if !menu_items.get() {
                                        Label {
                                            text: menu_lines.with(|l| l.first().cloned().unwrap_or_default()),
                                            tone: LabelTone::Muted,
                                        }
                                    },
                                },
                            }
                        },
                    },
                },
                Modal {
                    open: answer_open,
                    title: answer_title.get(),
                    style: answer_panel(),
                    on_dismiss: move |_| answer_closer.close_panel(),
                    match answer_key.get() {
                        Some(_) => { answer_host.get().expect("the screen handle is set").answer_body() },
                        None => { fragment(Vec::new()) },
                    },
                },
                ConfirmDialog {
                    open: confirm_open,
                    title: asked.get().0.to_string(),
                    message: asked.get().1.to_string(),
                    confirm_label: asked.get().2.to_string(),
                    destructive: true,
                    on_result: move |ok: bool| {
                        if ok {
                            confirmed.run_confirmed();
                        }
                    },
                },
                match box_focused.get() {
                    true => { box_bar() },
                    false => { pane_bar() },
                },
            }
        }
    }
}

/// The tree's id for a row: `main` or the agent's id.
fn node_id(row: &TreeRow) -> String {
    row.agent_id.clone().unwrap_or_else(|| MAIN.to_string())
}

/// The nodes of the rows from `at` that are at `depth`, with the deeper rows under them.
fn nodes_from(rows: &[TreeRow], at: &mut usize, depth: usize) -> Vec<TreeNode> {
    let mut nodes = Vec::new();
    while let Some(row) = rows.get(*at) {
        if row.depth < depth {
            break;
        }
        *at += 1;
        nodes.push(
            TreeNode::new(node_id(row), tree_label(row, depth)).with_children(nodes_from(
                rows,
                at,
                depth + 1,
            )),
        );
    }
    nodes
}

/// The label cut to end two cells short of the pane, after the Tree's marker and indent.
fn tree_label(row: &TreeRow, depth: usize) -> String {
    let room = TREE_WIDTH.saturating_sub(2 + 2 + 2 * depth).max(1);
    cell(&tree_text(row), room).trim_end().to_string()
}

fn tree_text(row: &TreeRow) -> String {
    let state = if row.ended {
        "ended"
    } else if row.busy {
        "busy"
    } else {
        "idle"
    };
    match row.agent_id {
        None => format!("main  {state}"),
        Some(_) => format!("{}  {}  {state}", row.agent_type, row.description),
    }
}

fn tree_title(row: &TreeRow) -> String {
    match row.agent_id {
        None => "main".to_string(),
        Some(_) => format!("{}  {}", row.agent_type, row.description),
    }
}

fn panes() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.gap(FlexGap::new(2, 0));
    style.padding(tuidom::style::EdgeInsets::symmetric(1, 0));
    style
}

fn tree_pane() -> Style {
    let mut style = column();
    style.width(Length::Cells(TREE_WIDTH as u16));
    style.flex_shrink(0.0);
    style
}

fn lines_area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.min_width(Length::Cells(0));
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style.overflow(Overflow::Clip);
    style
}

fn menu_style() -> Style {
    let mut style = Style::new();
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style
}

fn widest(lines: &[String]) -> usize {
    lines.iter().map(|l| l.chars().count()).max().unwrap_or(0)
}

/// The `/` menu's list: a row per command and wide enough for the longest line.
fn menu_list_style(rows: usize, width: usize) -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(rows.clamp(1, 12) as u16));
    style.width(Length::Cells((width + 2).clamp(20, 100) as u16));
    style
}

fn answer_panel() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(70));
    style.min_height(Length::Cells(0));
    style
}

fn answer_body_style() -> Style {
    let mut style = Style::new();
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style.min_height(Length::Cells(0));
    style
}

fn answer_scroll() -> Style {
    let mut style = Style::new();
    style.min_height(Length::Cells(0));
    style
}

fn answer_style() -> Style {
    let mut style = Style::new();
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style
}

fn wrapping() -> Style {
    let mut style = Style::new();
    style.text_wrap(tuidom::style::TextWrap::Wrap);
    style
}

fn destructive() -> Style {
    let mut style = Style::new();
    style.color(Color::var("--destructive"));
    style
}

/// An option's row text: its label, then its description.
fn option_text(option: &claude_hub::protocol::QuestionOption) -> String {
    match option.description.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => format!("{}  {d}", option.label),
        None => option.label.clone(),
    }
}

fn panel_area() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style
}

fn one_line() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
    style
}

fn pane_title(focused: bool) -> Style {
    let mut style = Style::new();
    style.bold(true);
    if focused {
        style.color(Color::var("--primary"));
    } else {
        style.color(Color::var("--muted-foreground"));
    }
    style
}

fn box_bar() -> View {
    view! {
        StatusBar {
            left: fragment([
                view! { KeyHint { key: "Enter".to_string(), label: "send".to_string() } },
                view! { KeyHint { key: "Alt-Enter".to_string(), label: "new line".to_string() } },
                view! { KeyHint { key: "Esc".to_string(), label: "leave".to_string() } },
                view! { KeyHint { key: "Tab".to_string(), label: "complete".to_string() } },
            ]),
        }
    }
}

fn pane_bar() -> View {
    view! {
        StatusBar {
            left: fragment([
                view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                view! { KeyHint { key: "Enter".to_string(), label: "expand/answer".to_string() } },
                view! { KeyHint { key: "i".to_string(), label: "message".to_string() } },
                view! { KeyHint { key: "s".to_string(), label: "stop".to_string() } },
                view! { KeyHint { key: "Tab".to_string(), label: "pane".to_string() } },
                view! { KeyHint { key: "h/l".to_string(), label: "tree/transcript".to_string() } },
                view! { KeyHint { key: "Esc".to_string(), label: "board".to_string() } },
                view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
            ]),
        }
    }
}
