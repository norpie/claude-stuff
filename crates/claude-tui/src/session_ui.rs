//! The session screen: a head line, the session's agent tree and the selected conversation's
//! transcript.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{Action, ClientMsg};
use claude_transcript::transcript::{Item, Older, QuestionState};
use jiff::tz::TimeZone;
use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, FlexGap, Length, Overflow, Style};
use tuidom_components::{
    ConfirmDialog, ConfirmDialogProps, KeyHint, KeyHintProps, StatusBar, StatusBarProps, TextArea,
    TextAreaProps,
};
use tuidom_ui::{Signal, View, derived, dyn_spans, effect, fragment, state, untracked, view};

use crate::answer::{AnswerForm, Row};
use crate::hubs::{self, Links, SharedSessions};
use crate::prompt_ui::{Menu, PromptBox};
use crate::render::sent_text;
use crate::sessions::TreeRow;
use crate::toasts::Toasts;
use crate::ui::{bold, cell, column, fixed, grow, muted, state_word};
use crate::viewport::Viewport;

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

/// The most lines the answer panel takes.
const PANEL_MAX: usize = 10;

/// The answer panel: which question it answers and where the user is in it.
#[derive(Debug, Clone)]
struct Panel {
    target: Target,
    question_id: String,
    /// The cursor is on an `Other` whose text is being typed.
    editing: bool,
    /// Why the answer wasn't sent, from this client's side.
    error: String,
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
    /// The transcript pane's and the tree pane's size, in cells.
    size: Signal<(u16, u16)>,
    tree_size: Signal<(u16, u16)>,
    viewport: Arc<Mutex<Viewport>>,
    /// What the viewport was last fed with, to start a fresh one on another conversation.
    fed: Arc<Mutex<Option<Fed>>>,
    /// Bumped after each change to the viewport, so the pane redraws.
    paint: Signal<u64>,
    painted: Arc<AtomicU64>,
    panel: Arc<Mutex<Option<Panel>>>,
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
            tree_size: state((0, 0)),
            fed: Arc::new(Mutex::new(None)),
            paint: state(0),
            painted: Arc::new(AtomicU64::new(0)),
            panel: Arc::new(Mutex::new(None)),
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

    /// Closes the panel when its question is no longer open, and keeps the question on screen
    /// while it is.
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

    /// Opens the answer panel on the selected item when it is an open question.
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
        *self.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some(Panel {
            target,
            question_id: id,
            editing: false,
            error: String::new(),
        });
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

    /// Handles a key while the panel is open. True when it was taken.
    fn panel_key(&self, key: &KeyEvent) -> bool {
        let Some(mut panel) = self.panel.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return false;
        };
        let form_key = Self::panel_form_key(&panel);
        let mut send = false;
        {
            let mut forms = self.forms.lock().unwrap_or_else(|e| e.into_inner());
            let Some(form) = forms.get_mut(&form_key) else {
                return false;
            };
            if panel.editing {
                let Some(q) = form.on_other() else {
                    panel.editing = false;
                    return true;
                };
                match key.code {
                    KeyCode::Esc | KeyCode::Enter => panel.editing = false,
                    KeyCode::Backspace => {
                        form.other_text_mut(q).pop();
                    }
                    KeyCode::Char(c) => form.other_text_mut(q).push(c),
                    _ => {}
                }
            } else {
                match key.code {
                    KeyCode::Esc => {
                        drop(forms);
                        self.close_panel();
                        self.repaint();
                        return true;
                    }
                    KeyCode::Char('?') | KeyCode::Char(':') => return false,
                    KeyCode::Char('j') | KeyCode::Down => form.down(),
                    KeyCode::Char('k') | KeyCode::Up => form.up(),
                    KeyCode::Char(' ') | KeyCode::Enter => match form.cursor() {
                        Row::Send => send = true,
                        Row::Other { .. } => {
                            if form.on_other().is_some() && key.code == KeyCode::Enter {
                                panel.editing = true;
                            } else {
                                form.toggle();
                                panel.editing = form.on_other().is_some();
                            }
                        }
                        Row::Option { .. } => form.toggle(),
                    },
                    KeyCode::Char(c) if form.on_other().is_some() => {
                        if let Some(q) = form.on_other() {
                            form.other_text_mut(q).push(c);
                            panel.editing = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        panel.error.clear();
        *self.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some(panel.clone());
        if send {
            self.send_answer(&panel);
        }
        self.repaint();
        true
    }

    /// Sends the form's answers, unless the hub can't take them or the form isn't complete.
    fn send_answer(&self, panel: &Panel) {
        let form_key = Self::panel_form_key(panel);
        let answers = self
            .forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&form_key)
            .map(AnswerForm::answers);
        let fail = |text: String| {
            if let Some(p) = self
                .panel
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
            {
                p.error = text;
            }
        };
        let answers = match answers {
            Some(Ok(a)) => a,
            Some(Err(e)) => return fail(e),
            None => return,
        };
        let (hub, session, question) = (
            panel.target.hub_id.as_str(),
            panel.target.session_id.as_str(),
            panel.question_id.as_str(),
        );
        if let Err(reason) = self.sessions.read(|s| s.can_send(hub, session, None)) {
            return fail(reason.to_string());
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
            fail("Not sent · machine offline".to_string());
        }
    }

    /// The panel's lines at `width` cells, none when it is closed.
    fn panel_lines(&self) -> Vec<Vec<Span>> {
        self.paint.get();
        self.sessions.revision().get();
        let width = usize::from(self.size.get().0).max(8);
        let Some(panel) = self.panel.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return Vec::new();
        };
        let forms = self.forms.lock().unwrap_or_else(|e| e.into_inner());
        let Some(form) = forms.get(&Self::panel_form_key(&panel)) else {
            return Vec::new();
        };
        let sent = self.sessions.read(|s| {
            s.sent(
                &panel.target.hub_id,
                &panel.target.session_id,
                &panel.question_id,
            )
        });
        let plain = SpanStyle::default();
        let muted_style = plain.clone().color(Color::var("--muted-foreground"));
        let at = |text: String, style: SpanStyle| vec![Span::new(cell(&text, width), style)];
        let cursor = form.cursor();
        let mut lines: Vec<Vec<Span>> = Vec::new();
        let mut cursor_line = 0;
        let mut row_line = |lines: &mut Vec<Vec<Span>>, row: Row, text: String| {
            let on = row == cursor;
            if on {
                cursor_line = lines.len();
            }
            let style = if on {
                plain.clone().background(Color::var("--accent"))
            } else {
                plain.clone()
            };
            let marker = if on { "> " } else { "  " };
            lines.push(at(format!("{marker}{text}"), style));
        };
        for (qi, q) in form.questions().iter().enumerate() {
            if !q.header.is_empty() {
                lines.push(at(q.header.clone(), plain.clone().bold()));
            }
            lines.push(at(q.question.clone(), plain.clone()));
            if q.multi_select {
                lines.push(at("Choose any".to_string(), muted_style.clone()));
            }
            for (oi, o) in q.options.iter().enumerate() {
                let mark = match (q.multi_select, form.is_picked(qi, oi)) {
                    (false, false) => "( )",
                    (false, true) => "(•)",
                    (true, false) => "[ ]",
                    (true, true) => "[x]",
                };
                let mut text = format!("{mark} {}", o.label);
                if let Some(d) = o.description.as_deref().filter(|d| !d.is_empty()) {
                    text.push_str(&format!("  {d}"));
                }
                row_line(
                    &mut lines,
                    Row::Option {
                        question: qi,
                        option: oi,
                    },
                    text,
                );
            }
            let mark = match (q.multi_select, form.other_on(qi)) {
                (false, false) => "( )",
                (false, true) => "(•)",
                (true, false) => "[ ]",
                (true, true) => "[x]",
            };
            let mut text = format!("{mark} Other");
            if form.other_on(qi) {
                text.push_str(&format!(": {}", form.other_text(qi)));
                if panel.editing && cursor == (Row::Other { question: qi }) {
                    text.push('▏');
                }
            }
            row_line(&mut lines, Row::Other { question: qi }, text);
        }
        row_line(&mut lines, Row::Send, "Send answer".to_string());
        if !panel.error.is_empty() {
            lines.push(at(
                panel.error.clone(),
                plain.clone().color(Color::var("--destructive")),
            ));
        }
        if let Some(sent) = sent {
            lines.push(at(sent_text(&sent), muted_style));
        }
        if lines.len() > PANEL_MAX {
            let first = cursor_line
                .saturating_sub(PANEL_MAX / 2)
                .min(lines.len() - PANEL_MAX);
            lines = lines.into_iter().skip(first).take(PANEL_MAX).collect();
        }
        lines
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

    /// The tree's lines at `height` rows, the selection kept in view.
    fn tree_lines(&self, height: usize) -> Vec<Vec<Span>> {
        let rows = self.tree();
        let selected = Self::agent_index(&rows, self.agent.get().as_deref());
        let focused = self.focus.get() == Pane::Tree;
        let first = (selected + 1).saturating_sub(height.max(1));
        rows.iter()
            .enumerate()
            .skip(first)
            .take(height)
            .map(|(i, row)| {
                let mut style = SpanStyle::default();
                if row.ended {
                    style = style.color(Color::var("--muted-foreground"));
                }
                if i == selected {
                    style =
                        style.background(Color::var(if focused { "--accent" } else { "--muted" }));
                }
                let marker = if i == selected { "> " } else { "  " };
                vec![Span::new(
                    // Two cells short of the pane, so a long line never touches the transcript beside it.
                    cell(&format!("{marker}{}", tree_text(row)), TREE_WIDTH - 2),
                    style,
                )]
            })
            .collect()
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

    /// Handles a key on the session screen.
    pub fn key(&self, key: &mut KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        // The screen takes every key itself; the default focus movement would walk into the box.
        key.prevent_default();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl {
            match key.code {
                KeyCode::Char('p') => palette.set(true),
                KeyCode::Char('d') if self.focus.get() == Pane::Transcript => {
                    self.on_viewport(Viewport::half_down)
                }
                KeyCode::Char('u') if self.focus.get() == Pane::Transcript => {
                    self.on_viewport(Viewport::half_up)
                }
                _ => {}
            }
            return;
        }
        if self
            .panel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
            && self.panel_key(key)
        {
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => self.back(),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Tab => self.focus.set(match self.focus.get() {
                Pane::Tree => Pane::Transcript,
                Pane::Transcript => Pane::Tree,
            }),
            KeyCode::Char('i') | KeyCode::Char('p') => {
                self.focus_prompt();
            }
            KeyCode::Char('s') => self.stop_turn(),
            KeyCode::Char('C') => self.ask_confirm(Confirm::Clear),
            KeyCode::Char('E') => self.ask_confirm(Confirm::End),
            KeyCode::Char('o') => self.open_cleared(),
            KeyCode::Char('h') | KeyCode::Left => self.focus.set(Pane::Tree),
            KeyCode::Char('l') | KeyCode::Right => self.focus.set(Pane::Transcript),
            code => match self.focus.get() {
                Pane::Tree => self.tree_key(code),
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
        self.prompt.key(key, &t, agent.as_deref()) || key.edits_input()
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

    fn tree_key(&self, code: KeyCode) {
        let rows = self.tree();
        if rows.is_empty() {
            return;
        }
        let at = Self::agent_index(&rows, self.agent.get().as_deref());
        let target = match code {
            KeyCode::Char('j') | KeyCode::Down => (at + 1).min(rows.len() - 1),
            KeyCode::Char('k') | KeyCode::Up => at.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => rows.len() - 1,
            KeyCode::Enter => {
                self.focus.set(Pane::Transcript);
                return;
            }
            _ => return,
        };
        self.agent.set(rows[target].agent_id.clone());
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
        let tree_size = self.tree_size;
        let head = {
            let this = this.clone();
            derived(move || this.head_text())
        };
        let tree_rows = {
            let this = this.clone();
            derived(move || (0..usize::from(this.tree_size.get().1)).collect::<Vec<_>>())
        };
        let tree_lines = {
            let this = this.clone();
            derived(move || this.tree_lines(usize::from(this.tree_size.get().1)))
        };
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
        let panel_lines = {
            let this = this.clone();
            derived(move || this.panel_lines())
        };
        let panel_rows = derived(move || (0..panel_lines.with(Vec::len)).collect::<Vec<_>>());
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
        let menu_lines = {
            let this = this.clone();
            derived(move || {
                this.sessions.revision().get();
                match this.open.get() {
                    Some(t) => {
                        let agent = this.agent.get();
                        let menu = this.prompt.menu(&t, agent.as_deref());
                        let picked = this.prompt.selected(&menu);
                        menu.lines()
                            .into_iter()
                            .enumerate()
                            .map(|(i, l)| {
                                let on = matches!(menu, Menu::Items(_)) && i == picked;
                                vec![Span::new(
                                    if on {
                                        format!("> {l}")
                                    } else {
                                        format!("  {l}")
                                    },
                                    if on {
                                        SpanStyle::default().background(Color::var("--accent"))
                                    } else {
                                        SpanStyle::default().color(Color::var("--muted-foreground"))
                                    },
                                )]
                            })
                            .collect()
                    }
                    None => Vec::new(),
                }
            })
        };
        let menu_rows = derived(move || (0..menu_lines.with(Vec::len)).collect::<Vec<_>>());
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
                            style: lines_area(),
                            on_size_change: move |ev| tree_size.set((ev.width, ev.height)),
                            each _, i in tree_rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || {
                                        tree_lines.with(|l| l.get(i).cloned().unwrap_or_default())
                                    }) },
                                }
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
                            style: lines_area(),
                            on_size_change: move |ev| size.set((ev.width, ev.height)),
                            each _, i in rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || visible.with(|v| v.get(i).cloned().unwrap_or_default())) },
                                }
                            },
                        },
                        box {
                            style: panel_area(),
                            each _, i in panel_rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || panel_lines.with(|l| l.get(i).cloned().unwrap_or_default())) },
                                }
                            },
                        },
                        box {
                            style: panel_area(),
                            each _, i in menu_rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || menu_lines.with(|l| l.get(i).cloned().unwrap_or_default())) },
                                }
                            },
                        },
                        TextArea {
                            value: text,
                            rows: 3,
                            placeholder: placeholder.get(),
                        },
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

fn tree_text(row: &TreeRow) -> String {
    let state = if row.ended {
        "ended"
    } else if row.busy {
        "busy"
    } else {
        "idle"
    };
    let indent = "  ".repeat(row.depth.saturating_sub(1));
    match row.agent_id {
        None => format!("main  {state}"),
        Some(_) => format!("{indent}{}  {}  {state}", row.agent_type, row.description),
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
                view! { KeyHint { key: "Esc".to_string(), label: "board".to_string() } },
                view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
            ]),
        }
    }
}
