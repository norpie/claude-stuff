//! The session screen, the app's home: the session list on the left, the selected
//! conversation's transcript and prompt in the middle, and the session's info and agent tree on
//! the right.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use claude_hub::protocol::{
    Action, Answers, ClientMsg, Controls, Question, QuestionOutcome, ServerMsg,
};
use claude_transcript::backends;
use claude_transcript::starts::Want;
use claude_transcript::transcript::{Older, Sent};
use jiff::tz::TimeZone;
use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::Span;
use tuidom::style::{FlexDirection, Length, Overflow, Style};
use tuidom_components::{
    BarShown, ConfirmDialog, Fact, FactLine, KeyHint, Label, LabelTone, MenuItem, SnakeSpinner,
    Spinner, StatusBar, SuggestionHints, SuggestionKeys, Suggestions, TextArea, Tree, TreeNode,
    VimMode,
};
use tuidom_ui::{
    Callback, NodeRef, Signal, View, derived, dyn_spans, effect, fragment, node_ref, on_cleanup,
    on_mount, state, untracked, view,
};

use crate::agents_ui;
use crate::answer::AnswerForm;
use crate::board::HubStatus;
use crate::footer::{Hint, first_fact_width, fit_ranked, with_priority};
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::images::{self, ImageSource, Mode, State as ImageState};
use crate::model_menu::{self, Current};
use crate::nav;
use crate::prompt_ui::{Menu, PromptBox};
use crate::question_ui::QuestionCard;
use crate::render::{RowImage, item_images, sent_text};
use crate::requests::Reply;
use crate::running_ui::{Line, heading as running_heading, running_lines, scheduled_lines, strip};
use crate::sessions::{Head, TreeRow};
use crate::side_ui::Side;
use crate::slash_menu::{items_for, query_of};
use crate::start_ui::{self, Starter};
use crate::style::{
    self, RIGHT, WIDE, bold, card_fill, faint, group, grow, item, lines, main_column, no_padding,
    one_line, row, shell, side_column, transcript, wrapping,
};
use crate::transcript_pane::{Anchor, Pane as PaneModel, Row, opens};
use crate::ui::{since, state_word};

/// The tree's id for the session's own conversation.
const MAIN: &str = "main";

/// Rows the agents' tree keeps when the running and scheduled groups are shown: its heading and
/// four rows.
const TREE_MIN: u16 = 5;

/// The room in the right column for a tree row, which its padding takes four cells from.
pub const TREE_WIDTH: usize = RIGHT as usize - 4;

/// The session on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub hub_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    /// The session list.
    #[default]
    List,
    /// The agents (the right column's tree).
    Tree,
    Transcript,
}

/// The session and agent the viewport was last fed with.
type Fed = (Target, Option<String>);

/// What the model menu was opened on, and the model its first step picked.
#[derive(Debug, Clone, PartialEq)]
struct ModelMenu {
    target: Target,
    controls: Controls,
    model: Option<String>,
}

/// A question's form is kept per hub, session and question.
type FormKey = (String, String, String);

/// The question the card shows: the shown session's oldest open one, whichever conversation
/// asked it. Compared whole, questions included, so a change under the same key shows.
#[derive(Debug, Clone, PartialEq, Default)]
struct CardQ {
    key: FormKey,
    questions: Vec<Question>,
    asker: String,
}

/// What a `y` would do, asked in the confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Confirm {
    Stop,
    Clear,
    End,
    /// Needs no open session.
    StartOrchestrator {
        hub_id: String,
        machine: String,
    },
}

/// What a key does to following the end.
enum Follow {
    Leave,
    Join,
    AtEnd,
}

/// Where the view goes after the items changed: to an offset, or to where an anchor is now.
enum Place {
    At(usize),
    Keep(Option<Anchor>),
}

/// What the session screen keeps: which session and agent are open, the focused pane and the
/// viewport over the open conversation.
#[derive(Clone)]
pub struct Session {
    sessions: SharedSessions,
    board: SharedBoard,
    links: Links,
    tz: Arc<TimeZone>,
    pub open: Signal<Option<Target>>,
    agent: Signal<Option<String>>,
    focus: Signal<Pane>,
    /// The screen's width; the right column shows from `WIDE`.
    width: Signal<u16>,
    /// Narrow screen: the agents show in the list's place.
    agents_left: Signal<bool>,
    /// The `Running` and `Scheduled` groups show every entry in full.
    pub running_full: Signal<bool>,
    /// The session list's wrapper.
    list_wrap: NodeRef,
    /// The pane to focus once the column a swap put on screen has mounted.
    pending: Arc<Mutex<Option<Pane>>>,
    /// The transcript pane's size, in cells.
    size: Signal<(u16, u16)>,
    /// The tree's wrapper and the transcript pane; each takes the keyboard on its own.
    tree_wrap: NodeRef,
    transcript_ref: NodeRef,
    /// The agents list's selected row, and whether its `N done` row is open.
    /// The agents tree: the selected node by id, the open ones, and the ones already opened once.
    agent_node: Signal<Option<String>>,
    agents_open: Signal<HashSet<String>>,
    agents_seen: Arc<Mutex<HashSet<String>>>,
    pane: Arc<Mutex<PaneModel>>,
    /// The pane's items, to draw, and the selected one.
    rows: Signal<Vec<Row>>,
    selected: Signal<Option<String>>,
    /// The pane's scroll offset, as its last scroll event said, and whether it is at the end.
    offset: Signal<usize>,
    following: Signal<bool>,
    /// Starts the new session that End + new asks for; set once the starter exists.
    starter: Arc<OnceLock<Starter>>,
    /// Items arrived at the end while the view was scrolled up.
    new_below: Signal<bool>,
    /// What the pane was last fed with, to start a fresh one on another conversation.
    fed: Arc<Mutex<Option<Fed>>>,
    /// Bumped after each change to the pane, so the footer redraws.
    paint: Signal<u64>,
    painted: Arc<AtomicU64>,
    /// The question the card shows in the prompt box's place, if any.
    card: Signal<Option<CardQ>>,
    /// The card's wrapper, and whether the keyboard is under it.
    card_wrap: NodeRef,
    card_focused: Signal<bool>,
    /// The next card to mount takes the keyboard.
    want_card: Arc<Mutex<bool>>,
    /// The card went while it had the keyboard: the box takes it once it has mounted.
    want_box: Arc<Mutex<bool>>,
    /// Why the answer wasn't sent, from this client's side.
    answer_error: Signal<String>,
    forms: Arc<Mutex<BTreeMap<FormKey, AnswerForm>>>,
    /// How the card's question ended elsewhere, shown in the footer for a few seconds.
    note: Signal<String>,
    /// The middle column's height, to cap the card.
    column_height: Signal<u16>,
    /// An item to select once the open conversation has it (from the inbox).
    pending_select: Arc<Mutex<Option<String>>>,
    pub prompt: PromptBox,
    /// The model menu's two steps and what it was opened on.
    pub models_open: Signal<bool>,
    pub efforts_open: Signal<bool>,
    model_menu: Signal<Option<ModelMenu>>,
    /// What the last key that failed (or found nothing) says in the footer, for a few seconds.
    flash: Flash,
    /// What the confirmation dialog asks; it is shown while `confirm_open`.
    confirm: Signal<Option<Confirm>>,
    confirm_open: Signal<bool>,
    /// Whether images show inline or as chips, from what the terminal supports.
    mode: Signal<Mode>,
    images: Arc<Mutex<images::Cache>>,
}

impl Session {
    pub fn new(
        sessions: SharedSessions,
        board: SharedBoard,
        links: Links,
        tz: Arc<TimeZone>,
        doc: Option<Document>,
    ) -> Session {
        let initial_mode = image_mode(doc.as_ref().and_then(|d| d.terminal()).as_ref());
        let session = Session {
            pane: Arc::new(Mutex::new(PaneModel::new((*tz).clone()))),
            rows: state(Vec::new()),
            selected: state(None),
            offset: state(0),
            following: state(true),
            starter: Arc::new(OnceLock::new()),
            new_below: state(false),
            prompt: PromptBox::new(sessions.clone(), links.clone(), doc.clone()),
            models_open: state(false),
            efforts_open: state(false),
            model_menu: state(None),
            flash: state(None),
            confirm: state(None),
            confirm_open: state(false),
            mode: state(initial_mode),
            images: Arc::new(Mutex::new(images::Cache::default())),
            sessions,
            board,
            links,
            tz,
            open: state(None),
            agent: state(None),
            focus: state(Pane::List),
            width: state(u16::MAX),
            agents_left: state(false),
            running_full: state(false),
            list_wrap: node_ref(),
            pending: Arc::new(Mutex::new(None)),
            size: state((0, 0)),
            tree_wrap: node_ref(),
            transcript_ref: node_ref(),
            agent_node: state(None),
            agents_open: state(HashSet::new()),
            agents_seen: Arc::new(Mutex::new(HashSet::new())),
            fed: Arc::new(Mutex::new(None)),
            paint: state(0),
            painted: Arc::new(AtomicU64::new(0)),
            card: state(None),
            card_wrap: node_ref(),
            card_focused: state(false),
            want_card: Arc::new(Mutex::new(false)),
            want_box: Arc::new(Mutex::new(false)),
            answer_error: state(String::new()),
            forms: Arc::new(Mutex::new(BTreeMap::new())),
            note: state(String::new()),
            column_height: state(0),
            pending_select: Arc::new(Mutex::new(None)),
        };
        let cards = session.clone();
        effect(move || {
            let next = cards.card_question();
            untracked(|| cards.set_card(next));
        });
        if let Some(doc) = doc {
            let mode = session.mode;
            let handle = doc.on_terminal_info(move |ev| mode.set(image_mode(Some(&ev.info))));
            on_cleanup(move || {
                doc.remove_listener(handle);
            });
        }
        let moded = session.clone();
        effect(move || {
            let mode = moded.mode.get();
            untracked(|| moded.apply_mode(mode));
        });
        let fed = session.clone();
        effect(move || fed.feed());
        let caught_up = session.clone();
        effect(move || {
            if caught_up.following.get() {
                caught_up.new_below.set(false);
            }
        });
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
            let node = to_agent.agent_node.get();
            if let Some(agent) = node.as_deref().and_then(agents_ui::agent_of)
                && untracked(|| to_agent.agent.get()) != agent
            {
                to_agent.agent.set(agent);
            }
        });
        let to_sel = session.clone();
        effect(move || {
            let want = agents_ui::node_id(to_sel.agent.get().as_deref());
            let cur = untracked(|| to_sel.agent_node.get());
            // The `N done` node keeps the selection it was given, whatever is opened under it.
            if cur.as_deref().is_some_and(agents_ui::is_done)
                || cur.as_deref() == Some(want.as_str())
            {
                return;
            }
            to_sel.agent_node.set(Some(want));
        });
        let opened = session.clone();
        effect(move || {
            let ids = agents_ui::opening(&opened.agent_nodes());
            let mut seen = opened.agents_seen.lock().unwrap_or_else(|e| e.into_inner());
            let new: Vec<String> = ids
                .into_iter()
                .filter(|id| seen.insert(id.clone()))
                .collect();
            if !new.is_empty() {
                opened.agents_open.update(|open| open.extend(new));
            }
        });
        let left = session.clone();
        effect(move || {
            if left.focus.get() != Pane::Tree {
                left.agents_left.set(false);
            }
        });
        let menu = session.clone();
        effect(move || {
            if let Some(t) = menu.open.get() {
                let agent = menu.agent.get();
                menu.prompt.ensure_commands(&t, agent.as_deref());
            }
        });
        let named = session.clone();
        effect(move || named.ensure_backend_name());
        session
    }

    /// The hub's roots carry the backends' names, so they are asked for when a session that
    /// isn't Claude's is open.
    fn ensure_backend_name(&self) {
        self.sessions.revision().get();
        let Some(t) = self.open.get() else {
            return;
        };
        let ask = self.sessions.change(|s| {
            let wanted = s.other_backend(&t.hub_id, &t.session_id).is_some()
                && s.request(&t.hub_id, &Want::Roots).is_none();
            let ask = wanted
                .then(|| s.ask(&t.hub_id, Want::Roots, hubs::now_ms(), None))
                .flatten();
            (false, ask)
        });
        if let Some(ask) = ask {
            self.links.send(&t.hub_id, ask);
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get().is_some()
    }

    /// The pane the keyboard was last in.
    pub fn pane(&self) -> Pane {
        untracked(|| self.focus.get())
    }

    pub fn pane_signal(&self) -> Signal<Pane> {
        self.focus
    }

    /// The session list's wrapper, which `Side` fills.
    pub fn list_wrap(&self) -> NodeRef {
        self.list_wrap
    }

    /// The right column shows beside the middle one.
    fn wide(&self) -> bool {
        self.width.get() >= WIDE
    }

    /// The hub, session and agent whose folder the git view shows.
    pub fn git_target(&self) -> Option<(String, String, Option<String>)> {
        let t = untracked(|| self.open.get())?;
        Some((t.hub_id, t.session_id, untracked(|| self.agent.get())))
    }

    /// Opens a session on `agent`'s conversation (the session's own when None).
    pub fn show(&self, hub_id: &str, session_id: &str, agent: Option<String>) {
        self.open_on(hub_id, session_id, agent, None);
    }

    /// Opens a session on the conversation a question is in, with the question selected and its
    /// card holding the keys.
    pub fn show_question(
        &self,
        hub_id: &str,
        session_id: &str,
        agent: Option<String>,
        question_id: &str,
    ) {
        self.open_on(hub_id, session_id, agent, Some(question_id.to_string()));
    }

    /// Opens a session on a question, with the keyboard on its card.
    pub fn answer_question(
        &self,
        hub_id: &str,
        session_id: &str,
        agent: Option<String>,
        question_id: &str,
    ) {
        self.show_question(hub_id, session_id, agent, question_id);
    }

    fn open_on(
        &self,
        hub_id: &str,
        session_id: &str,
        agent: Option<String>,
        select: Option<String>,
    ) {
        let asks = select.is_some();
        *self
            .pending_select
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = select;
        self.agent.set(agent);
        self.agent_node.set(None);
        self.agents_open.set(HashSet::new());
        self.agents_seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.focus.set(Pane::Transcript);
        self.agents_left.set(false);
        self.sessions.change(|s| {
            s.look(Some((hub_id, session_id)));
            (false, ())
        });
        self.links.send(
            hub_id,
            ClientMsg::Opened {
                session_id: session_id.to_string(),
            },
        );
        self.open.set(Some(Target {
            hub_id: hub_id.to_string(),
            session_id: session_id.to_string(),
        }));
        self.focus_pane(Pane::Transcript);
        if asks {
            self.want_card_keys();
        }
    }

    /// Starts or stops this device's watch on the session: its turn ends then notify the device.
    pub fn toggle_watch(&self) {
        let Some(t) = untracked(|| self.open.get()) else {
            return;
        };
        let (offered, watched) = self.sessions.read(|s| {
            (
                s.features(&t.hub_id).iter().any(|f| f == "notifications"),
                s.watched(&t.hub_id, &t.session_id),
            )
        });
        if !offered {
            self.fail("This hub is too old to watch sessions");
            return;
        }
        let sent = self.links.send(
            &t.hub_id,
            ClientMsg::Watch {
                session_id: t.session_id.clone(),
                watch: !watched,
            },
        );
        if !sent {
            self.fail("The hub isn't connected");
        }
    }

    /// Esc, Backspace and `q` from the transcript or the agents: the keyboard goes to the list
    /// and the session stays open.
    pub fn focus_list(&self) {
        self.focus_pane(Pane::List);
    }

    /// The shown session's oldest open question, whichever conversation asked it.
    fn card_question(&self) -> Option<CardQ> {
        self.sessions.revision().get();
        let target = self.open.get()?;
        self.sessions.read(|s| {
            let row = s
                .inbox()
                .into_iter()
                .find(|r| r.hub_id == target.hub_id && r.session_id == target.session_id)?;
            let open = s.open_question(&row.hub_id, &row.session_id, &row.question_id)?;
            Some(CardQ {
                key: (row.hub_id, row.session_id, row.question_id),
                questions: open.questions.clone(),
                asker: if row.agent_id.is_some() {
                    row.agent_type
                } else {
                    String::new()
                },
            })
        })
    }

    /// Shows `next` as the card, when it differs from what shows.
    fn set_card(&self, next: Option<CardQ>) {
        let before = self.card.get();
        if before == next {
            return;
        }
        let before_key = before.as_ref().map(|c| c.key.clone());
        let next_key = next.as_ref().map(|c| c.key.clone());
        if before_key != next_key {
            self.answer_error.set(String::new());
            match &next_key {
                Some(_) => {
                    if self.prompt.focused.get() || self.prompt.has_focus() {
                        *self.want_card.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    }
                    self.prompt.focused.set(false);
                }
                None => {
                    let here = untracked(|| self.open.get()).is_some_and(|t| {
                        before_key
                            .as_ref()
                            .is_some_and(|k| k.0 == t.hub_id && k.1 == t.session_id)
                    });
                    if here && self.card_focused.get() {
                        *self.want_box.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    }
                    self.card_focused.set(false);
                }
            }
            if let Some(key) = before_key {
                self.note_settled(&key);
            }
        }
        self.card.set(next);
    }

    /// When a question ended on another device, or without an answer, says how in the footer.
    fn note_settled(&self, key: &FormKey) {
        if untracked(|| self.open.get()).is_none_or(|t| t.hub_id != key.0 || t.session_id != key.1)
        {
            return;
        }
        let (sent, settled) = self.sessions.read(|s| {
            (
                s.sent(&key.0, &key.1, &key.2),
                s.settled(&key.0, &key.1, &key.2),
            )
        });
        if matches!(sent, Some(Sent::Sending | Sent::Accepted)) {
            return;
        }
        let Some(settled) = settled else {
            return;
        };
        let text = match settled.outcome {
            QuestionOutcome::AnsweredInTerminal => "Answered in terminal".to_string(),
            QuestionOutcome::Answered => match settled.by {
                Some(by) => format!("Answered from {by}"),
                None => "Answered".to_string(),
            },
            QuestionOutcome::Aborted => "Dismissed".to_string(),
            QuestionOutcome::Gone => "Withdrawn".to_string(),
        };
        self.note.set(text.clone());
        let note = self.note;
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            if untracked(|| note.get()) == text {
                note.set(String::new());
            }
        });
    }

    /// Once the box has mounted in the card's place, gives it the keyboard the card had.
    fn take_box_focus(&self) {
        let want = std::mem::take(&mut *self.want_box.lock().unwrap_or_else(|e| e.into_inner()));
        if want {
            self.prompt.focus_normal();
        }
    }

    /// Gives the card the keyboard: now when it is on screen, else when it mounts.
    fn want_card_keys(&self) {
        let here = untracked(|| self.open.get());
        let mounted = self.card_wrap.node().is_some()
            && untracked(|| self.card.get()).is_some_and(|c| {
                here.is_some_and(|t| t.hub_id == c.key.0 && t.session_id == c.key.1)
            });
        if mounted
            && let (Some(doc), Some(node)) = (self.card_wrap.document(), self.card_wrap.node())
            && nav::focus_in(&doc, node)
        {
            return;
        }
        *self.want_card.lock().unwrap_or_else(|e| e.into_inner()) = true;
    }

    fn repaint(&self) {
        let n = self.painted.fetch_add(1, Ordering::Relaxed) + 1;
        self.paint.set(n);
    }

    /// Fills the pane from the store; run again when the store, the session, the agent or the
    /// pane's size changes.
    fn feed(&self) {
        self.sessions.revision().get();
        let agent = self.agent.get();
        let (width, height) = self.size.get();
        let Some(target) = self.open.get() else {
            return;
        };
        // Not laid out yet: wrapped at no width, every char would be a line.
        if width == 0 {
            return;
        }
        let (items, older) = self.sessions.read(|s| {
            (
                s.items(&target.hub_id, &target.session_id, agent.as_deref()),
                s.older(&target.hub_id, &target.session_id, agent.as_deref()),
            )
        });
        let height = usize::from(height).max(1);
        let (offset, following) = untracked(|| (self.offset.get(), self.following.get()));
        let (rows, selected, place, fresh, leave, arrived) = {
            let mut pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            let mut fed = self.fed.lock().unwrap_or_else(|e| e.into_inner());
            let now = (target.clone(), agent.clone());
            let fresh = fed.as_ref() != Some(&now);
            if fresh {
                pane.restart();
                pane.set_image_mode(untracked(|| self.mode.get()));
                *fed = Some(now);
            }
            let (offset, following) = if fresh {
                (0, true)
            } else {
                (offset, following)
            };
            let before = (!following).then(|| pane.anchor_at(offset)).flatten();
            pane.set_width(usize::from(width));
            let last = pane.last_item_id().map(str::to_string);
            let count = pane.item_count();
            pane.set_items(items.unwrap_or_default(), following, offset);
            let arrived = !fresh
                && !following
                && pane.last_item_id() != last.as_deref()
                && pane.item_count() > count;
            pane.set_at_start(older == Older::Start);
            let mut place = Place::Keep(before);
            let mut leave = false;
            let mut pending = self
                .pending_select
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(id) = pending.as_deref()
                && let Some(to) = pane.select_id(id, height)
            {
                *pending = None;
                place = Place::At(to);
                leave = true;
            }
            if fresh && matches!(place, Place::Keep(_)) {
                place = Place::At(pane.max_offset(height));
            }
            (
                pane.rows(),
                pane.selected_id().map(str::to_string),
                place,
                fresh,
                leave,
                arrived,
            )
        };
        if fresh {
            self.offset.set(0);
            self.following.set(true);
            self.new_below.set(false);
        } else if arrived {
            self.new_below.set(true);
        }
        if leave {
            self.following.set(false);
        }
        self.rows.set(rows);
        self.selected.set(selected);
        self.keep_place(place);
        self.ask_older(&target, agent.as_deref(), false, false);
        self.repaint();
    }

    /// Lays the pane out for `mode`, keeping the place the view was at.
    fn apply_mode(&self, mode: Mode) {
        let (offset, following) = (self.offset.get(), self.following.get());
        let (rows, place) = {
            let mut pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            let anchor = (!following).then(|| pane.anchor_at(offset)).flatten();
            pane.set_image_mode(mode);
            (pane.rows(), Place::Keep(anchor))
        };
        self.rows.set(rows);
        self.keep_place(place);
        self.repaint();
    }

    /// What image slots need: the open conversation and a way to ask its hub.
    fn image_ctx(&self) -> Option<ImageCtx> {
        let target = untracked(|| self.open.get())?;
        Some(ImageCtx {
            sessions: self.sessions.clone(),
            links: self.links.clone(),
            flash: self.flash,
            hub: target.hub_id,
            session_id: target.session_id,
            agent: untracked(|| self.agent.get()),
            cache: self.images.clone(),
        })
    }

    /// `v`: opens the images of the selected item, asking for those not fetched yet.
    /// The selected item has images that `v` opens.
    pub fn selected_has_images(&self) -> bool {
        let pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
        pane.selected_item()
            .is_some_and(|item| !item_images(item).is_empty())
    }

    pub fn open_images(&self) {
        let Some(ctx) = self.image_ctx() else {
            return;
        };
        let item = {
            let pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            pane.selected_item().cloned()
        };
        let slots = item.as_ref().map(item_images).unwrap_or_default();
        if slots.is_empty() {
            self.fail("No images in this item");
            return;
        }
        let id = item.map(|i| i.id().to_string()).unwrap_or_default();
        for (source, _) in slots {
            ctx.open(&source, &id);
        }
    }

    /// Puts the view back where it was after the items changed. tuidom's scroll container keeps
    /// an offset, not a place, so rows added above the view move what is on screen; this scrolls
    /// by the same amount. It goes when tuidom keeps a place itself (tuidom's ISSUES: a scroll
    /// container doesn't keep its place when content above changes).
    fn keep_place(&self, place: Place) {
        let to = {
            let pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            match place {
                Place::At(to) => Some(to),
                Place::Keep(anchor) => anchor.and_then(|a| pane.offset_of(&a)),
            }
        };
        if let Some(to) = to
            && to != self.current_offset()
        {
            self.scroll_to(to);
        }
    }

    /// The pane's offset in the document, which is the one the user sees; the last scroll event's
    /// when there is no document.
    fn current_offset(&self) -> usize {
        match (self.transcript_ref.document(), self.transcript_ref.node()) {
            (Some(doc), Some(node)) => usize::from(doc.scroll_offset(node).y),
            _ => untracked(|| self.offset.get()),
        }
    }

    fn scroll_to(&self, offset: usize) {
        if let (Some(doc), Some(node)) =
            (self.transcript_ref.document(), self.transcript_ref.node())
            && let Err(err) = doc.scroll_to(node, 0, u16::try_from(offset).unwrap_or(u16::MAX))
        {
            tracing::warn!("cannot scroll the transcript: {err}");
        }
    }

    /// The pane scrolled, by the wheel, a key or tuidom following the end.
    fn on_scroll(&self, y: u16) {
        let offset = usize::from(y);
        let height = usize::from(untracked(|| self.size.get()).1).max(1);
        let (at_end, wants) = {
            let pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            (
                offset >= pane.max_offset(height),
                pane.wants_older(offset, height),
            )
        };
        self.offset.set(offset);
        self.following.set(at_end);
        if wants && let Some(t) = untracked(|| self.open.get()) {
            let agent = untracked(|| self.agent.get());
            self.ask_older(&t, agent.as_deref(), true, false);
        }
        self.repaint();
    }

    /// Sends the card's answers for `key`, unless the hub can't take them.
    fn send_answers(&self, key: &FormKey, answers: Answers) {
        self.answer_error.set(String::new());
        let (hub, session, question) = (key.0.as_str(), key.1.as_str(), key.2.as_str());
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
            self.answer_error
                .set("Not sent · machine offline".to_string());
        }
    }

    /// The card for `c`, with the form kept for its question.
    fn card_view(&self, c: &CardQ) -> View {
        let grab = std::mem::take(&mut *self.want_card.lock().unwrap_or_else(|e| e.into_inner()));
        let form = self
            .forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&c.key)
            .cloned()
            .unwrap_or_else(|| AnswerForm::new(&c.questions));
        let keep = {
            let this = self.clone();
            let key = c.key.clone();
            Callback::new(move |form: AnswerForm| {
                this.forms
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key.clone(), form);
            })
        };
        let send = {
            let this = self.clone();
            let key = c.key.clone();
            Callback::new(move |answers: Answers| this.send_answers(&key, answers))
        };
        let note = {
            let this = self.clone();
            let key = c.key.clone();
            derived(move || {
                let error = this.answer_error.get();
                if !error.is_empty() {
                    return (error, true);
                }
                this.sessions.revision().get();
                match this.sessions.read(|s| s.sent(&key.0, &key.1, &key.2)) {
                    Some(sent) => (sent_text(&sent), matches!(sent, Sent::Refused { .. })),
                    None => (String::new(), false),
                }
            })
        };
        let column = self.column_height;
        let asker = c.asker.clone();
        let card_wrap = self.card_wrap;
        let focused = self.card_focused;
        view! {
            box {
                ref: card_wrap,
                style: group(),
                on_focus: move |_| focused.set(true),
                on_blur: move |_| focused.set(false),
                QuestionCard {
                    form: form.clone(),
                    on_change: keep.clone(),
                    on_send: send.clone(),
                    asker: asker.clone(),
                    note: note.get().0,
                    note_error: note.get().1,
                    grab: grab,
                    max_rows: (column.get() / 2).max(8),
                },
            }
        }
    }

    /// Asks the hub for older rows when the view is near the top and there may be some. After an
    /// ask that got no answer, only the user's own move (`user`) asks again, so a dead hub isn't
    /// asked in a loop. `force` (the `r` key) asks wherever the view is, and again after any
    /// refusal.
    fn ask_older(&self, target: &Target, agent: Option<&str>, user: bool, force: bool) {
        let height = usize::from(untracked(|| self.size.get()).1).max(1);
        let following = untracked(|| self.following.get());
        let offset = self.current_offset();
        let wants = {
            let pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            // A following view is about to be at the end, wherever the document still has it.
            let offset = if following {
                pane.max_offset(height)
            } else {
                offset
            };
            pane.wants_older(offset, height)
        };
        if !wants && !force {
            return;
        }
        let ask = self.sessions.change(|s| {
            let may = match s.older(&target.hub_id, &target.session_id, agent) {
                Older::More => true,
                Older::Refused { reason } => force || (user && reason == "no_answer"),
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

    /// The agents tree.
    fn agent_nodes(&self) -> Vec<TreeNode> {
        agents_ui::nodes(&self.tree(), self.main_state(), TREE_WIDTH)
    }

    /// Enter on a node: `N done` opens or closes; an agent's conversation is shown already, so
    /// the keyboard goes to it.
    fn activate_agent(&self, id: &str) {
        if agents_ui::is_done(id) {
            self.agents_open.update(|open| {
                if !open.remove(id) {
                    open.insert(id.to_string());
                }
            });
        } else {
            self.focus_pane(Pane::Transcript);
        }
    }

    fn agent_index(rows: &[TreeRow], agent: Option<&str>) -> usize {
        rows.iter()
            .position(|r| r.agent_id.as_deref() == agent)
            .unwrap_or(0)
    }

    /// The session's name (its project when unnamed) and the facts under it.
    fn head_facts(&self) -> (String, Vec<Fact>, Vec<Fact>) {
        self.sessions.revision().get();
        let Some(t) = self.open.get() else {
            return (String::new(), Vec::new(), Vec::new());
        };
        let cleared = self
            .sessions
            .read(|s| s.cleared_to(&t.hub_id, &t.session_id))
            .is_some();
        match self.sessions.read(|s| s.head(&t.hub_id, &t.session_id)) {
            Some(h) => {
                let rows = self.tree();
                let agent_word = self.agent.get().map(|id| {
                    match rows.iter().find(|r| r.agent_id.as_deref() == Some(&id)) {
                        Some(r) => {
                            let word = agents_ui::word(r, h.state);
                            let tone = match word.as_str() {
                                "failed" | "killed" => LabelTone::Destructive,
                                "done" => LabelTone::Success,
                                _ => LabelTone::Muted,
                            };
                            (word, tone)
                        }
                        None => ("agent".to_string(), LabelTone::Muted),
                    }
                });
                let down = self.board.read(|b| {
                    b.hubs()
                        .find(|(id, _)| *id == t.hub_id)
                        .and_then(|(_, hub)| match &hub.status {
                            HubStatus::Down { since_ms, .. } => Some(*since_ms),
                            _ => None,
                        })
                });
                let down =
                    down.map(|ms| format!("unreachable since {}", since(ms, &self.tz, unix_ms())));
                let mut facts = head_facts_of(
                    &h,
                    agent_word.as_ref().map(|(w, tone)| (w.as_str(), *tone)),
                    down,
                );
                if let Some(why) = self.sessions.read(|s| s.end_why(&t.hub_id, &t.session_id)) {
                    facts.push(Fact::new(why).tone(LabelTone::Warning));
                }
                let cleared = if cleared {
                    vec![Fact::new("cleared: o opens the new session").tone(LabelTone::Warning)]
                } else {
                    Vec::new()
                };
                (h.name.clone().unwrap_or(h.project), facts, cleared)
            }
            None => (
                "Session not on this hub".to_string(),
                Vec::new(),
                Vec::new(),
            ),
        }
    }

    /// The sidebar's context and plan rows for the shown conversation, two each; none when the
    /// session has no figures at all. `–` stands where this conversation has none.
    fn figure_lines(&self) -> (Vec<(String, LabelTone)>, Vec<String>) {
        self.sessions.revision().get();
        let Some(t) = self.open.get() else {
            return (Vec::new(), Vec::new());
        };
        let agent = self.agent.get();
        if !self
            .sessions
            .read(|s| s.has_figures(&t.hub_id, &t.session_id))
        {
            return (Vec::new(), Vec::new());
        }
        let f = self
            .sessions
            .read(|s| s.figures(&t.hub_id, &t.session_id, agent.as_deref()));
        let none = || vec!["–".to_string(), String::new()];
        let context = f
            .context
            .as_ref()
            .map(crate::usage_text::context_lines)
            .unwrap_or_else(none);
        let plan = f
            .spend
            .as_ref()
            .map(|sp| crate::usage_text::plan_lines(&sp.own, &sp.total, f.has_agents))
            .unwrap_or_else(none);
        // An empty row would collapse, and the agents below would move.
        let keep = |lines: Vec<String>| -> Vec<String> {
            lines
                .into_iter()
                .map(|l| if l.is_empty() { " ".to_string() } else { l })
                .collect()
        };
        let now_ms = crate::hubs::now_ms();
        let mut run = crate::usage_text::run_line(
            f.model.as_deref(),
            f.effort.as_deref(),
            f.started_ms,
            f.ended_ms,
            f.output,
            now_ms,
        );
        let (backend, limits) = self.sessions.read(|s| {
            (
                s.other_backend(&t.hub_id, &t.session_id)
                    .map(|(_, name)| name),
                s.limits_line(&t.hub_id, &t.session_id),
            )
        });
        if let Some(name) = backend {
            run = match run.is_empty() {
                true => name,
                false => format!("{name} · {run}"),
            };
        }
        // A backend with limits of its own shows them where the plan's share goes.
        let plan = match limits.is_empty() {
            true => plan,
            false => vec![limits, String::new()],
        };
        let tone = match f.context.as_ref().map(crate::usage_text::context_level) {
            Some(crate::usage_text::Level::Critical) => LabelTone::Destructive,
            Some(crate::usage_text::Level::Warning) => LabelTone::Warning,
            _ => LabelTone::Muted,
        };
        let mut toned: Vec<(String, LabelTone)> = Vec::new();
        if !run.is_empty() {
            toned.push((run, LabelTone::Muted));
        }
        let first = toned.len();
        toned.extend(keep(context).into_iter().map(|l| (l, LabelTone::Muted)));
        if let Some(line) = toned.get_mut(first) {
            line.1 = tone;
        }
        (toned, keep(plan))
    }

    /// The lines of the `Running` and `Scheduled` groups; the same for the session's own
    /// conversation and its agents, since the tasks belong to the session.
    /// The groups' headings come with them: `▸` when something is cut or hidden, `▾` when open in
    /// full.
    fn running_groups(&self) -> (Vec<Line>, Vec<Line>, String, String) {
        self.sessions.revision().get();
        let full = self.running_full.get();
        let Some(t) = self.open.get() else {
            return (Vec::new(), Vec::new(), String::new(), String::new());
        };
        let (tasks, crons) = self.sessions.read(|s| s.running(&t.hub_id, &t.session_id));
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let group = |name: &str, cut: Vec<Line>, all: Vec<Line>| {
            let heading = running_heading(name, full, cut != all);
            (if full { all } else { cut }, heading)
        };
        let (running, running_head) = group(
            "Running",
            running_lines(&tasks, &self.tz, now_ms, false),
            running_lines(&tasks, &self.tz, now_ms, true),
        );
        let (scheduled, scheduled_head) = group(
            "Scheduled",
            scheduled_lines(&crons, &self.tz, now_ms, false),
            scheduled_lines(&crons, &self.tz, now_ms, true),
        );
        (running, scheduled, running_head, scheduled_head)
    }

    /// The open session's state as the board shows it; `Idle` when none is open.
    fn main_state(&self) -> crate::board::State {
        self.sessions.revision().get();
        let Some(t) = self.open.get() else {
            return crate::board::State::Idle;
        };
        self.sessions
            .read(|s| s.head(&t.hub_id, &t.session_id))
            .map_or(crate::board::State::Idle, |h| h.state)
    }

    /// What the older rows are doing, or why they can't come.
    fn older_text(&self) -> String {
        self.paint.get();
        let Some(t) = self.open.get() else {
            return String::new();
        };
        let agent = self.agent.get();
        older_words(
            &self
                .sessions
                .read(|s| s.older(&t.hub_id, &t.session_id, agent.as_deref())),
        )
    }

    /// `r`: asks for the older rows again, wherever the view is.
    pub fn retry_older(&self) {
        let Some(t) = untracked(|| self.open.get()) else {
            return;
        };
        let agent = untracked(|| self.agent.get());
        self.ask_older(&t, agent.as_deref(), true, true);
        self.repaint();
    }

    /// Says `text` in the footer for a few seconds, in `--destructive`.
    pub fn fail(&self, text: &str) {
        flash_on(self.flash, text, LabelTone::Destructive);
    }

    /// Says `text` in the footer for a few seconds, in `tone`.
    pub fn say(&self, text: &str, tone: LabelTone) {
        flash_on(self.flash, text, tone);
    }

    /// The footer's left: where the view is, what is queued and what the older rows are doing.
    fn place_facts(&self) -> Vec<Fact> {
        self.paint.get();
        if let Some((text, tone)) = self.flash.get() {
            return vec![Fact::new(text).tone(tone)];
        }
        let total = self
            .pane
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .total_lines();
        let place = if self.following.get() {
            "following".to_string()
        } else {
            format!("line {}/{}", self.offset.get() + 1, total)
        };
        let queued = self.open.get().map_or(0, |t| {
            self.sessions
                .read(|s| s.waiting_prompts(&t.hub_id, &t.session_id, self.agent.get().as_deref()))
        });
        // One fact with the place, since the footer keeps only the first fact whole
        // (`first_fact_width`).
        let mut facts = vec![if self.new_below.get() {
            Fact::new(format!("new below · G  {place}")).tone(LabelTone::Accent)
        } else {
            Fact::new(place)
        }];
        if queued > 0 {
            facts.push(Fact::new(format!("{queued} queued")));
        }
        let note = self.note.get();
        if !note.is_empty() {
            facts.push(Fact::new(note));
        }
        facts.push(Fact::new(self.older_text()));
        facts
    }

    /// The box's footer: the conversation, its state, and what the `/` menu lacks.
    /// The facts before the state, whether the conversation is busy (the state is then a
    /// spinner), and the facts after it.
    fn box_facts(&self, menu: &Menu) -> (Vec<Fact>, bool, Vec<Fact>) {
        self.sessions.revision().get();
        let rows = self.tree();
        let row = rows.get(Self::agent_index(&rows, self.agent.get().as_deref()));
        let mut facts = vec![
            Fact::new(match row {
                Some(r) if r.agent_id.is_some() => r.agent_type.clone(),
                _ => MAIN.to_string(),
            })
            .tone(LabelTone::Accent),
        ];
        let busy = row.is_some_and(|r| r.busy && !r.ended);
        if let Some(r) = row
            && !busy
        {
            facts.push(Fact::new(agents_ui::word(r, self.main_state())));
        }
        let mut after = Vec::new();
        let rest = if busy { &mut after } else { &mut facts };
        if !self.wide()
            && let Some(t) = self.open.get()
        {
            let (tasks, crons) = self.sessions.read(|s| s.running(&t.hub_id, &t.session_id));
            if let Some(fact) = strip(&tasks, &crons) {
                rest.push(Fact::new(fact));
            }
        }
        rest.push(Fact::new(match self.prompt.vim_mode.get() {
            VimMode::Normal => "normal",
            VimMode::Insert => "insert",
            VimMode::Visual => "visual",
            VimMode::VisualLine => "visual line",
            _ => "normal",
        }));
        if let Some(fact) = menu.fact() {
            rest.push(Fact::new(fact));
        }
        (facts, busy, after)
    }

    /// A menu row was picked: `/name ` goes in the box, or the command is sent when the box
    /// already holds exactly `/name`. `/model` and `/effort` open the model menu either way.
    fn choose_command(&self, menu: &Menu, at: usize) {
        let (Menu::Items(list), Some(t)) = (menu, untracked(|| self.open.get())) else {
            return;
        };
        let Some(command) = list.get(at) else {
            return;
        };
        let typed = untracked(|| self.prompt.text.get());
        if typed.trim_end() == format!("/{}", command.name) {
            if !self.take_picker_command() {
                self.prompt.send_text(&t, None);
            }
        } else {
            self.prompt.text.set(format!("/{} ", command.name));
            self.take_picker_command();
        }
    }

    /// Sends the box's text to the open conversation.
    fn send_from_box(&self) {
        if let Some(t) = untracked(|| self.open.get()) {
            let agent = untracked(|| self.agent.get());
            if agent.is_none() && self.take_picker_command() {
                return;
            }
            self.prompt.send_text(&t, agent.as_deref());
        }
    }

    /// Opens the model menu in place of a `/model` or `/effort` in the box, when the session can
    /// switch. True when it did.
    fn take_picker_command(&self) -> bool {
        let Some(t) = untracked(|| self.open.get()) else {
            return false;
        };
        if !model_menu::picker_command(&untracked(|| self.prompt.text.get()))
            || self
                .sessions
                .read(|s| s.switching(&t.hub_id, &t.session_id))
                .is_err()
        {
            return false;
        }
        self.prompt.text.set(String::new());
        self.open_models();
        true
    }

    /// `m`: the menu of models, then efforts.
    pub fn open_models(&self) {
        let Some(target) = untracked(|| self.open.get()) else {
            return;
        };
        if untracked(|| self.agent.get()).is_some() {
            self.fail("Switch the model from the main conversation");
            return;
        }
        match self
            .sessions
            .read(|s| s.switching(&target.hub_id, &target.session_id))
        {
            Err(why) => self.fail(why),
            Ok((controls, _)) => {
                self.model_menu.set(Some(ModelMenu {
                    target,
                    controls,
                    model: None,
                }));
                self.models_open.set(true);
            }
        }
    }

    pub fn model_menu_open(&self) -> bool {
        untracked(|| self.models_open.get() || self.efforts_open.get())
    }

    fn running_model(&self, target: &Target) -> (Current, bool) {
        self.sessions.read(|s| {
            let (hub, session) = (target.hub_id.as_str(), target.session_id.as_str());
            let current = s.switching(hub, session).map(|(_, c)| c);
            (current.unwrap_or_default(), s.main_busy(hub, session))
        })
    }

    pub fn model_rows(&self) -> Vec<MenuItem> {
        self.sessions.revision().get();
        let Some(menu) = self.model_menu.get() else {
            return Vec::new();
        };
        let (current, busy) = self.running_model(&menu.target);
        model_menu::model_rows(&menu.controls, &current, busy)
    }

    pub fn effort_rows(&self) -> Vec<MenuItem> {
        self.sessions.revision().get();
        let Some(menu) = self.model_menu.get() else {
            return Vec::new();
        };
        let (current, busy) = self.running_model(&menu.target);
        model_menu::effort_rows(&menu.controls, &current, menu.model.as_deref(), busy)
    }

    pub fn pick_model(&self, at: usize) {
        let Some(mut menu) = untracked(|| self.model_menu.get()) else {
            return;
        };
        let Some(model) = menu.controls.models.get(at).cloned() else {
            return;
        };
        if menu.controls.efforts.is_empty() {
            self.switch_model(&menu.target, Some(&model), None);
            return;
        }
        menu.model = Some(model);
        self.model_menu.set(Some(menu));
        self.efforts_open.set(true);
    }

    pub fn pick_effort(&self, at: usize) {
        let Some(menu) = untracked(|| self.model_menu.get()) else {
            return;
        };
        let (current, _) = self.running_model(&menu.target);
        let model = menu.model.as_deref();
        let Some(choice) = model_menu::effort_choices(&menu.controls, &current, model)
            .into_iter()
            .nth(at)
        else {
            return;
        };
        self.switch_model(&menu.target, model, choice.as_deref());
    }

    fn switch_model(&self, target: &Target, model: Option<&str>, effort: Option<&str>) {
        let (current, _) = self.running_model(target);
        match model_menu::change(&current, model, effort) {
            Some(action) => {
                self.prompt.act(target, None, action);
            }
            None => self.say("Nothing to change", LabelTone::Muted),
        }
    }

    /// Takes the keyboard for a pane.
    fn focus_pane(&self, pane: Pane) {
        // On a narrow screen the agents take the list's place while they have the keyboard; the
        // swap is made before the focus, so the node asked for is there.
        let shown = untracked(|| self.agents_left.get());
        let narrow = untracked(|| !self.wide());
        let mut swapped = false;
        if pane == Pane::Tree && narrow {
            if untracked(|| self.open.get()).is_none() {
                return;
            }
            if !shown {
                self.agents_left.set(true);
                swapped = true;
            }
        } else if shown {
            self.agents_left.set(false);
            swapped = true;
        }
        if swapped {
            // The column swapped in mounts after this call returns; its mount takes the focus.
            *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(pane);
        }
        self.focus_now(pane);
    }

    /// Gives the focus to the pane a column swap was made for, once the column is mounted.
    pub fn apply_pending(&self) {
        let pane = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(pane) = pane {
            self.focus_now(pane);
        }
    }

    fn focus_now(&self, pane: Pane) {
        match pane {
            Pane::List => nav::focus_wrapped(self.list_wrap),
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
    pub fn key(&self, key: &mut KeyEvent) -> bool {
        if key.code == KeyCode::Tab && self.focus.get() == Pane::Tree {
            key.prevent_default();
            self.focus_pane(Pane::List);
            return true;
        }
        if matches!(
            key.code,
            KeyCode::Tab | KeyCode::BackTab | KeyCode::PageUp | KeyCode::PageDown
        ) {
            return false;
        }
        if untracked(|| self.card_focused.get()) {
            return self.card_key(key);
        }
        key.prevent_default();
        let pane = self.focus.get();
        if self
            .list_wrap
            .document()
            .or_else(|| self.transcript_ref.document())
            .is_some_and(|d| d.focused().is_none())
        {
            self.focus_pane(pane);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl {
            match key.code {
                KeyCode::Char('d') if pane == Pane::Transcript => {
                    self.move_view(|p, o, h| p.half_down(o, h), Follow::AtEnd)
                }
                KeyCode::Char('u') if pane == Pane::Transcript => {
                    self.move_view(|p, o, h| p.half_up(o, h), Follow::Leave)
                }
                _ => return false,
            }
            return true;
        }
        let wide = untracked(|| self.wide());
        match key.code {
            KeyCode::Char('l') | KeyCode::Right if pane == Pane::List => {
                self.focus_pane(Pane::Transcript)
            }
            _ if pane == Pane::List => return false,
            KeyCode::Esc | KeyCode::Backspace => self.focus_list(),
            KeyCode::Char('h') => self.focus_pane(if pane == Pane::Tree && wide {
                Pane::Transcript
            } else {
                Pane::List
            }),
            KeyCode::Char('l') if pane == Pane::Transcript => self.focus_pane(Pane::Tree),
            KeyCode::Left if pane == Pane::Transcript => self.focus_pane(Pane::List),
            KeyCode::Right if pane == Pane::Transcript => self.focus_pane(Pane::Tree),
            code => match pane {
                Pane::Transcript => return self.transcript_key(code),
                Pane::Tree | Pane::List => return false,
            },
        }
        true
    }

    /// Keys the card left alone: Esc, Backspace and `h` go back to the list, `l` to the agents
    /// when they show beside. Everything else is for the session and global keys.
    fn card_key(&self, key: &mut KeyEvent) -> bool {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('h') => self.focus_list(),
            KeyCode::Char('l') if untracked(|| self.wide()) => self.focus_pane(Pane::Tree),
            _ => return false,
        }
        key.prevent_default();
        true
    }

    /// Keys while the prompt box has the keyboard. True when it took the key (or the input will).
    pub fn prompt_key(&self, key: &mut KeyEvent) -> bool {
        if !self.prompt.has_focus() {
            return false;
        }
        if untracked(|| self.open.get()).is_none() {
            return false;
        }
        let mut took = self.prompt.key(key);
        if !took && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            // The input would take Tab as text: leave the box for the next or previous pane.
            key.prevent_default();
            self.focus_pane(if key.code == KeyCode::Tab {
                if untracked(|| self.wide()) {
                    Pane::Tree
                } else {
                    Pane::List
                }
            } else {
                Pane::Transcript
            });
            took = true;
        }
        let typing_commands = untracked(|| self.prompt.vim_mode.get()) != VimMode::Insert
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && matches!(key.code, KeyCode::Char(_));
        let took = took || key.edits_input() || typing_commands;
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

    /// Whether the shown conversation takes typed text: an agent's only with `notes`.
    fn box_offered(&self) -> bool {
        self.sessions.revision().get();
        let agent = self.agent.get();
        match self.open.get() {
            Some(t) if agent.is_some() => self
                .sessions
                .read(|s| s.capabilities(&t.hub_id, &t.session_id).notes),
            _ => true,
        }
    }

    pub fn focus_prompt(&self) {
        if !untracked(|| self.box_offered()) && untracked(|| self.card.get()).is_none() {
            return;
        }
        if untracked(|| self.open.get()).is_none() {
            return;
        }
        if untracked(|| self.card.get()).is_some() {
            self.want_card_keys();
        } else {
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
            self.fail("Nothing running");
            return;
        }
        self.ask_confirm(Confirm::Stop);
    }

    fn ask_confirm(&self, what: Confirm) {
        if untracked(|| self.open.get()).is_none() {
            return;
        }
        self.confirm.set(Some(what));
        self.confirm_open.set(true);
    }

    /// Asks whether to start the orchestrator of a hub, or says that it can't be reached.
    pub fn ask_orchestrator(&self, hub_id: &str, machine: &str, connected: bool) {
        if !connected {
            if let Some(starter) = self.starter.get() {
                starter.offline();
            }
            return;
        }
        self.confirm.set(Some(Confirm::StartOrchestrator {
            hub_id: hub_id.to_string(),
            machine: machine.to_string(),
        }));
        self.confirm_open.set(true);
    }

    pub fn ask_clear(&self) {
        self.ask_confirm(Confirm::Clear);
    }

    pub fn ask_end(&self) {
        let Some(t) = untracked(|| self.open.get()) else {
            return;
        };
        let refusal = self.sessions.read(|s| {
            let live = s.can_send(&t.hub_id, &t.session_id, None);
            end_refusal(
                s.features(&t.hub_id),
                live != Err("Session not connected") && live != Err("Machine offline"),
                live == Err("Session ended"),
            )
        });
        match refusal {
            Some(why) => self.fail(why),
            None => {
                self.ask_confirm(Confirm::End);
                let ask = self
                    .sessions
                    .change(|s| (false, s.ask(&t.hub_id, Want::Roots, hubs::now_ms(), None)));
                if let Some(ask) = ask {
                    self.links.send(&t.hub_id, ask);
                }
            }
        }
    }

    pub fn set_starter(&self, starter: Starter) {
        let _ = self.starter.set(starter);
    }

    /// While the End dialog is open: where `+` would start the new session, once the hub has said
    /// its roots and one holds the session's folder. The hub, root, folder under it, the model
    /// to start with and the folder's name.
    fn plus_target(&self) -> Option<PlusTarget> {
        self.sessions.revision().get();
        if self.confirm.get() != Some(Confirm::End) {
            return None;
        }
        let t = self.open.get()?;
        self.sessions.read(|s| {
            let cwd = s.cwd(&t.hub_id, &t.session_id)?;
            let Some(Reply::Answered(msg)) = s.request(&t.hub_id, &Want::Roots) else {
                return None;
            };
            let ServerMsg::Roots(o) = &**msg else {
                return None;
            };
            let (root, path) = root_of(&o.roots, &cwd)?;
            let name = cwd
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_string();
            let backend = s
                .other_backend(&t.hub_id, &t.session_id)
                .map(|(id, _)| id.to_string());
            Some(PlusTarget {
                hub: t.hub_id.clone(),
                root,
                path,
                model: backends::offer(o, backend.as_deref()).default_model,
                backend,
                name,
            })
        })
    }

    /// `+` in the End dialog: ends the session and starts a new one in the same folder.
    fn end_and_start(&self) {
        let Some(plus) = untracked(|| self.plus_target()) else {
            return;
        };
        let Some(t) = untracked(|| self.open.get()) else {
            return;
        };
        if self.prompt.act(&t, None, Action::Stop)
            && let Some(starter) = self.starter.get()
        {
            starter.send_start(
                &plus.hub,
                &plus.root,
                &plus.path,
                plus.model,
                None,
                None,
                plus.backend,
            );
        }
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
            KeyCode::Char('+') if untracked(|| self.plus_target()).is_some() => {
                key.prevent_default();
                self.confirm_open.set(false);
                self.end_and_start();
                true
            }
            _ => false,
        }
    }

    fn run_confirmed(&self) {
        let Some(what) = untracked(|| self.confirm.get()) else {
            return;
        };
        if let Confirm::StartOrchestrator { hub_id, .. } = &what {
            if let Some(starter) = self.starter.get() {
                starter.send_orchestrator(hub_id);
            }
        } else if let Some(t) = untracked(|| self.open.get()) {
            let action = match what {
                Confirm::StartOrchestrator { .. } => return,
                Confirm::Clear => Action::Prompt {
                    text: "/clear".to_string(),
                    images: Vec::new(),
                },
                Confirm::Stop => Action::Abort,
                Confirm::End => Action::Stop,
            };
            self.prompt.act(&t, None, action);
        }
    }

    /// `o`: opens the session that replaced this one through `/clear`.
    pub fn open_cleared(&self) {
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

    fn transcript_key(&self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.move_view(|p, o, h| p.down(o, h), Follow::AtEnd)
            }
            KeyCode::Char('k') | KeyCode::Up => self.move_view(|p, o, h| p.up(o, h), Follow::Leave),
            KeyCode::Char('g') | KeyCode::Home => {
                self.move_view(|p, _, _| p.first(), Follow::Leave)
            }
            KeyCode::Char('G') | KeyCode::End => self.move_view(|p, _, h| p.last(h), Follow::Join),
            KeyCode::Enter if self.open_conversation() => {}
            KeyCode::Enter | KeyCode::Char(' ') => self.toggle_selected(),
            _ => return false,
        }
        true
    }

    /// Shows the conversation the selected item is from or about, when it isn't the one shown.
    fn open_conversation(&self) -> bool {
        let Some(target) = untracked(|| self.open.get()) else {
            return false;
        };
        let to = {
            let pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            pane.selected_item().and_then(opens)
        };
        match to {
            Some(agent) if agent != untracked(|| self.agent.get()) => {
                self.show(&target.hub_id, &target.session_id, agent);
                true
            }
            _ => false,
        }
    }

    /// Runs a move of the pane's selection and offset (its arguments are the offset and the
    /// pane's height) and scrolls to where it ends.
    fn move_view(&self, f: impl FnOnce(&mut PaneModel, usize, usize) -> usize, follow: Follow) {
        let height = usize::from(untracked(|| self.size.get()).1).max(1);
        let offset = self.current_offset();
        let (to, selected, at_end) = {
            let mut pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            let to = f(&mut pane, offset, height);
            (
                to,
                pane.selected_id().map(str::to_string),
                to >= pane.max_offset(height),
            )
        };
        self.following.set(match follow {
            Follow::Leave => false,
            Follow::Join => true,
            Follow::AtEnd => at_end,
        });
        self.selected.set(selected);
        if to != offset {
            self.scroll_to(to);
        }
        if let Some(t) = untracked(|| self.open.get()) {
            let agent = untracked(|| self.agent.get());
            self.ask_older(&t, agent.as_deref(), true, false);
        }
        self.repaint();
    }

    /// A click on an item: it is selected, and a run, call, message or report opens or folds.
    fn click_item(&self, id: &str) {
        let selected = {
            let mut pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            if !pane.select_item(id) {
                return;
            }
            pane.selected_id().map(str::to_string)
        };
        self.selected.set(selected);
        self.toggle_selected();
    }

    /// Opens or folds the selected run, tool call, message or report.
    fn toggle_selected(&self) {
        let rows = {
            let mut pane = self.pane.lock().unwrap_or_else(|e| e.into_inner());
            pane.toggle();
            pane.rows()
        };
        self.rows.set(rows);
        self.repaint();
    }

    /// The screen: the session list, the transcript with the prompt box and a footer, and the
    /// session's info and agents.
    pub fn view(&self, side: Side) -> View {
        let this = self.clone();
        let size = self.size;
        let head = {
            let this = this.clone();
            derived(move || this.head_facts())
        };
        let figures = {
            let this = this.clone();
            derived(move || this.figure_lines())
        };
        let running = {
            let this = this.clone();
            derived(move || this.running_groups())
        };
        let agents = {
            let this = this.clone();
            derived(move || this.agent_nodes())
        };
        let running_full = self.running_full;
        let agent_node = self.agent_node;
        let agents_open = self.agents_open;
        let agent_activate = {
            let this = this.clone();
            Callback::new(move |id: String| this.activate_agent(&id))
        };
        let agent_calls = state(Some(agent_activate));
        let clicked = state(None::<String>);
        {
            let this = this.clone();
            effect(move || {
                if let Some(id) = clicked.get() {
                    clicked.set(None);
                    untracked(|| this.click_item(&id));
                }
            });
        }
        let tree_wrap = self.tree_wrap;
        let transcript_ref = self.transcript_ref;
        let place = {
            let this = this.clone();
            derived(move || this.place_facts())
        };
        let images_of = state(Some(self.clone()));
        let box_offered = {
            let this = this.clone();
            derived(move || this.box_offered())
        };
        let rows = self.rows;
        let following = self.following;
        let selected = self.selected;
        let card = self.card;
        let column_height = self.column_height;
        let answer_host = state({
            let this = this.clone();
            Some(this.clone())
        });
        let focus = self.focus;
        let box_focused = self.prompt.focused;
        let vim_mode = self.prompt.vim_mode;
        let text = self.prompt.text;
        let box_error = self.prompt.error;
        let dismissed = self.prompt.dismissed;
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
        let query = derived(move || {
            let typed = text.get();
            if menu.with(|m| *m == Menu::Hidden) {
                String::new()
            } else {
                query_of(&typed).unwrap_or(&typed).to_string()
            }
        });
        let main_width = state(0u16);
        let menu_items = derived(move || {
            menu.with(|m| match m {
                Menu::Items(list) => items_for(list),
                _ => Vec::new(),
            })
        });
        let menu_open = derived(move || {
            menu.with(|m| matches!(m, Menu::Items(_)))
                && box_focused.get()
                && vim_mode.get() == VimMode::Insert
                && dismissed.get() != Some(text.get())
        });
        let strip = {
            let this = this.clone();
            derived(move || this.prompt.strip())
        };
        let box_facts = {
            let this = this.clone();
            derived(move || this.box_facts(&menu.get()))
        };
        effect(move || {
            text.get();
            box_error.set(String::new());
        });
        effect(move || {
            if !box_focused.get() {
                dismissed.set(None);
            }
        });
        // A box taken off the screen says nothing of losing the keyboard.
        effect(move || {
            if !box_offered.get() {
                box_focused.set(false);
            }
        });
        let card_focused = self.card_focused;
        let bar_kind = derived(move || {
            if card_focused.get() {
                5
            } else if box_focused.get() {
                if vim_mode.get() == VimMode::Normal {
                    3
                } else {
                    2
                }
            } else {
                match focus.get() {
                    Pane::Tree => 1,
                    Pane::List => 4,
                    Pane::Transcript => 0,
                }
            }
        });
        let footer_hints = derived(move || {
            let (hints, ranks) = hints(bar_kind.get());
            with_priority(hints, ranks)
        });
        let footer_min = derived(move || first_fact_width(&place.get()));
        let prompt_wrap = self.prompt.wrap;
        let confirm = self.confirm;
        let confirm_open = self.confirm_open;
        let plus = this.clone();
        let asked = derived(move || match confirm.get() {
            Some(Confirm::Stop) => (
                "Stop the turn?",
                "claude stops what it is doing; the session stays.".to_string(),
                "Stop",
            ),
            Some(Confirm::Clear) => (
                "Clear the conversation?",
                "The session ends and a new one starts.".to_string(),
                "Clear",
            ),
            Some(Confirm::End) => {
                let mut message = "claude exits in its pane.".to_string();
                if let Some(plus) = plus.plus_target() {
                    message.push_str(&format!(
                        " + ends it and starts a new session in {}.",
                        plus.name
                    ));
                }
                ("End the session?", message, "End")
            }
            Some(Confirm::StartOrchestrator { machine, .. }) => (
                "Start the orchestrator?",
                format!("A session starts on {machine}."),
                "Start",
            ),
            None => ("", String::new(), "Confirm"),
        });
        let confirmed = this.clone();
        let first = this.clone();
        on_mount(move || first.focus_pane(untracked(|| first.focus.get())));
        let width = self.width;
        let has_session = {
            let this = this.clone();
            derived(move || this.open.get().is_some())
        };
        let wide = {
            let this = this.clone();
            derived(move || this.wide())
        };
        let agents_left = self.agents_left;
        let list_shown = derived(move || wide.get() || !agents_left.get());
        let right_beside = derived(move || wide.get() && has_session.get());
        let agents_in_list = derived(move || !wide.get() && agents_left.get() && has_session.get());
        let empty = side.empty();
        let side_h = state({
            let side = side.clone();
            Some(side.clone())
        });
        let empty_hints = derived(move || {
            let (hints, ranks) = EMPTY_HINTS;
            with_priority(hints, ranks)
        });
        let flash = self.flash;
        let flash_facts = derived(move || match flash.get() {
            Some((text, tone)) => vec![Fact::new(text).tone(tone)],
            None => vec![Fact::new(" ")],
        });
        let empty_pane = move || -> View {
            view! {
                box {
                    style: session_column(),
                    { style::empty_lines(empty.get().0.iter().map(|l| l.to_string()).collect(), empty.get().1) },
                    box {
                        style: panel_wrap(),
                        StatusBar {
                            // A bar with nothing on the left never hides a hint, since it asks the
                            // left for no room; one blank cell makes the hints give way to fit.
                            left: view! { FactLine { facts: flash_facts.get() } },
                            left_min: 1,
                            right: view! {
                                each _, h in empty_hints.get() key = format!("{}{}", h.0, h.1) {
                                        KeyHint { key: h.0.to_string(), label: h.1.to_string(), priority: h.2 }
                                }
                            },
                            style: no_padding(),
                        },
                    },
                }
            }
        };
        let right = move || -> View {
            let host = answer_host.get().expect("the screen handle is set");
            on_mount(move || host.apply_pending());
            let agent_activate = agent_calls.get().expect("the callbacks are set");
            view! {
                box {
                    style: side_column(RIGHT),
                    box {
                        style: head_group(),
                        text(head.with(|h| h.0.clone())) { style: bold() },
                        FactLine { facts: head.with(|h| h.1.clone()), style: wrapping() },
                        if head.with(|h| !h.2.is_empty()) {
                            FactLine { facts: head.with(|h| h.2.clone()), style: wrapping() }
                        },
                    },
                    if figures.with(|f| !f.0.is_empty()) {
                        box {
                            style: group(),
                            text("Context") { style: bold() },
                            each i, line in figures.with(|f| f.0.clone()) key = format!("{i}:{:?}", line.1) {
                                Label { text: line.0.clone(), tone: line.1 }
                            },
                        }
                    },
                    if figures.with(|f| !f.1.is_empty()) {
                        box {
                            style: group(),
                            text("Plan") { style: bold() },
                            each i, line in figures.with(|f| f.1.clone()) key = i {
                                Label { text: line.clone(), tone: LabelTone::Muted }
                            },
                        }
                    },
                    if running.with(|r| !r.0.is_empty()) {
                        box {
                            style: running_group(),
                            on_click: move |_| running_full.update(|f| *f = !*f),
                            text(running.with(|r| r.2.clone())) { style: bold() },
                            each i, line in running.with(|r| r.0.clone()) key = format!("{i}:{}", line.text) {
                                { running_line(line.clone()) }
                            },
                        }
                    },
                    if running.with(|r| !r.1.is_empty()) {
                        box {
                            style: running_group(),
                            on_click: move |_| running_full.update(|f| *f = !*f),
                            text(running.with(|r| r.3.clone())) { style: bold() },
                            each i, line in running.with(|r| r.1.clone()) key = format!("{i}:{}", line.text) {
                                { running_line(line.clone()) }
                            },
                        }
                    },
                    box {
                        style: sidebar_tree(running.with(|r| !r.0.is_empty() || !r.1.is_empty())),
                        text("Agents") { style: bold() },
                        box {
                            ref: tree_wrap,
                            style: lines(),
                            on_focus: move |_| focus.set(Pane::Tree),
                            Tree {
                                nodes: agents.get(),
                                expanded: agents_open,
                                selected: agent_node,
                                on_activate: agent_activate,
                                style: grow(),
                            },
                        },
                    },
                }
            }
        };
        let box_mounted = move || -> View {
            let host = answer_host.get().expect("the screen handle is set");
            on_mount(move || host.take_box_focus());
            fragment(Vec::new())
        };
        let middle = move || -> View {
            view! {
                box {
                    style: session_column(),
                    on_size_change: move |ev| column_height.set(ev.height),
                    box {
                        ref: transcript_ref,
                        focusable: true,
                        style: transcript(following.get()),
                        on_focus: move |_| focus.set(Pane::Transcript),
                        on_size_change: move |ev| size.set((ev.width, ev.height)),
                        on_scroll: move |ev| answer_host.get().expect("the screen handle is set").on_scroll(ev.y),
                        each _, row in rows.get() key = format!("{}:{}", row.id, row.version) {
                            { transcript_item(row.clone(), selected, focus, clicked, images_of.get().and_then(|s| s.image_ctx())) }
                        },
                    },
                    box {
                        style: panel_wrap(),
                        on_size_change: move |ev| main_width.set(ev.width),
                        each _, c in card.get().into_iter().collect::<Vec<_>>() key = c.key.clone() {
                            { answer_host.get().expect("the screen handle is set").card_view(&c) }
                        },
                        if card.get().is_none() && box_offered.get() {
                        box {
                            ref: prompt_wrap,
                            style: group(),
                            on_focus: move |_| box_focused.set(true),
                            on_blur: move |_| box_focused.set(false),
                            TextArea {
                                value: text,
                                rows: 1,
                                max_rows: 6,
                                vim: true,
                                vim_mode: vim_mode,
                                placeholder: placeholder.get(),
                                submit_on_enter: !menu_open.get(),
                                on_submit: move |_| {
                                    answer_host.get().expect("the screen handle is set").send_from_box()
                                },
                                bar: BarShown::Always,
                                error: box_error.get(),
                                footer: view! {
                                    box {
                                        style: row(),
                                        FactLine { facts: box_facts.with(|f| f.0.clone()) },
                                        if box_facts.with(|f| f.1) {
                                            text(" · ") { style: faint() },
                                            SnakeSpinner { track_width: 6, snake_len: 4 },
                                            text(" · ") { style: faint() },
                                        },
                                        FactLine { facts: box_facts.with(|f| f.2.clone()) },
                                    }
                                },
                            },
                            each _, line in strip.get() key = line.iter().map(|s| s.text.as_str()).collect::<String>() {
                                box {
                                    style: one_line(),
                                    text(line.clone()),
                                }
                            },
                            Suggestions {
                                items: menu_items.get(),
                                query: query.get(),
                                open: menu_open.get(),
                                hints: SuggestionHints::Descriptions,
                                max_width: Some(main_width.get()),
                                keys: Some(menu_keys()),
                                anchor: prompt_wrap,
                                input: prompt_wrap,
                                on_select: move |i: usize| {
                                    answer_host
                                        .get()
                                        .expect("the screen handle is set")
                                        .choose_command(&menu.get(), i)
                                },
                                on_dismiss: move |()| dismissed.set(Some(text.get())),
                            },
                        },
                        { box_mounted() },
                        },
                        StatusBar {
                            left: view! { FactLine { facts: place.get() } },
                            left_min: footer_min.get(),
                            right: view! {
                                each _, h in footer_hints.get() key = format!("{}{}", h.0, h.1) {
                                        KeyHint { key: h.0.to_string(), label: h.1.to_string(), priority: h.2 }
                                }
                            },
                            style: no_padding(),
                        },
                    },
                }
            }
        };
        view! {
            box {
                style: shell(),
                on_size_change: move |ev| width.set(ev.width),
                if list_shown.get() {
                    { side_h.get().expect("the side handle is set").view() },
                },
                if agents_in_list.get() {
                    { right() },
                },
                match has_session.get() {
                    true => { { middle() } },
                    false => { { empty_pane() } },
                },
                if right_beside.get() {
                    { right() },
                },
                ConfirmDialog {
                    open: confirm_open,
                    title: asked.get().0.to_string(),
                    message: asked.get().1,
                    confirm_label: asked.get().2.to_string(),
                    destructive: !matches!(confirm.get(), Some(Confirm::StartOrchestrator { .. })),
                    on_result: move |ok: bool| {
                        if ok {
                            confirmed.run_confirmed();
                        }
                    },
                },
            }
        }
    }
}

/// The sidebar's facts under the title: the project unless it is the title, the branch when
/// there is one, the machine and the state, which is a warning while it waits on the user. They
/// are fitted to the sidebar: the branch gives way first, then the project, the machine and
/// `watched`; the state stays.
///
/// With an agent open, `agent_word` takes the state's place; `down` is the hub's outage, given
/// as `unreachable since <when>`.
fn head_facts_of(
    h: &Head,
    agent_word: Option<(&str, LabelTone)>,
    down: Option<String>,
) -> Vec<Fact> {
    // Each fact with its rank, lower kept longer.
    let mut ranked = Vec::new();
    if h.name.is_some() {
        ranked.push((Fact::new(h.project.clone()), 3));
    }
    if let Some(branch) = &h.branch {
        ranked.push((Fact::new(branch.clone()), 4));
    }
    ranked.push((Fact::new(h.machine.clone()), 2));
    if h.watched {
        ranked.push((Fact::new("watched"), 1));
    }
    if let Some(down) = down {
        ranked.push((Fact::new(down).tone(LabelTone::Warning), 1));
    }
    let state = match agent_word {
        Some((word, LabelTone::Muted)) => Fact::new(word),
        Some((word, tone)) => Fact::new(word).tone(tone),
        None if h.state == crate::board::State::Waiting => {
            Fact::new(state_word(h.state)).tone(LabelTone::Warning)
        }
        None => Fact::new(state_word(h.state)),
    };
    ranked.push((state, 0));
    let mut ranks: Vec<usize> = (0..ranked.len()).collect();
    ranks.sort_by_key(|&i| ranked[i].1);
    let facts: Vec<Fact> = ranked.into_iter().map(|(fact, _)| fact).collect();
    fit_ranked(&facts, &ranks, TREE_WIDTH * 2 - 4)
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// One item of the transcript: a column of one-row boxes, one per line, behind a gutter of two
/// cells that is a bar while the item is selected.
fn transcript_item(
    row: Row,
    selected: Signal<Option<String>>,
    focus: Signal<Pane>,
    clicked: Signal<Option<String>>,
    ctx: Option<ImageCtx>,
) -> View {
    if row.images.is_empty() || ctx.is_none() {
        return plain_item(row, selected, focus, clicked);
    }
    let id = row.id;
    let click_id = id.clone();
    let slots = row.images.as_slice();
    let segs = segments(row.lines.len(), slots);
    let blocks: Vec<Block> = slots
        .iter()
        .map(|slot| Block {
            slot: slot.clone(),
            item_id: id.clone(),
            indent: block_indent(&row.lines[slot.at], slot),
        })
        .collect();
    let blocks = state(blocks);
    let ctx = state(ctx);
    let spin = row.spin_at.is_some();
    let (before, after) = match row.spin_at {
        Some(at) => split_glyph(row.lines.first().map_or(&[][..], |l| l.as_slice()), at),
        None => (Vec::new(), Vec::new()),
    };
    let before = state(before);
    let after = state(after);
    let lines = state(row.lines);
    let style = derived(move || {
        item(
            selected.with(|s| s.as_deref() == Some(id.as_str())),
            focus.get() == Pane::Transcript,
        )
    });
    if spin {
        let rest: Vec<Seg> = segs
            .iter()
            .filter(|s| **s != Seg::Line(0))
            .cloned()
            .collect();
        return view! {
            box {
                style: style.get(),
                on_click: move |_| clicked.set(Some(click_id.clone())),
                box {
                    style: spinner_line(),
                    { dyn_spans(move || before.with(|b| b.clone())) },
                    Spinner {},
                    { dyn_spans(move || after.with(|a| a.clone())) },
                },
                each _, seg in rest.clone() key = seg.key() {
                    { seg_view(seg.clone(), lines, blocks, ctx) }
                },
            }
        };
    }
    view! {
        box {
            style: style.get(),
            on_click: move |_| clicked.set(Some(click_id.clone())),
            each _, seg in segs.clone() key = seg.key() {
                { seg_view(seg.clone(), lines, blocks, ctx) }
            },
        }
    }
}

/// An item with no images: a box per line.
fn plain_item(
    row: Row,
    selected: Signal<Option<String>>,
    focus: Signal<Pane>,
    clicked: Signal<Option<String>>,
) -> View {
    let id = row.id;
    let click_id = id.clone();
    let indexes: Vec<usize> = (0..row.lines.len()).collect();
    let spin = row.spin_at.is_some();
    let (before, after) = match row.spin_at {
        Some(at) => split_glyph(row.lines.first().map_or(&[][..], |l| l.as_slice()), at),
        None => (Vec::new(), Vec::new()),
    };
    let before = state(before);
    let after = state(after);
    let lines = state(row.lines);
    let style = derived(move || {
        item(
            selected.with(|s| s.as_deref() == Some(id.as_str())),
            focus.get() == Pane::Transcript,
        )
    });
    if spin {
        let rest: Vec<usize> = indexes.iter().skip(1).copied().collect();
        return view! {
            box {
                style: style.get(),
                on_click: move |_| clicked.set(Some(click_id.clone())),
                box {
                    style: spinner_line(),
                    { dyn_spans(move || before.with(|b| b.clone())) },
                    Spinner {},
                    { dyn_spans(move || after.with(|a| a.clone())) },
                },
                each _, i in rest.clone() key = i {
                    box {
                        style: one_line(),
                        { dyn_spans(move || lines.with(|l| l[i].clone())) },
                    }
                },
            }
        };
    }
    view! {
        box {
            style: style.get(),
            on_click: move |_| clicked.set(Some(click_id.clone())),
            each _, i in indexes.clone() key = i {
                box {
                    style: one_line(),
                    { dyn_spans(move || lines.with(|l| l[i].clone())) },
                }
            },
        }
    }
}

/// A piece of an item: one line of text, or the `n`th image slot.
#[derive(Clone, PartialEq)]
enum Seg {
    Line(usize),
    Image(usize),
}

impl Seg {
    fn key(&self) -> usize {
        match self {
            Seg::Line(i) => *i,
            Seg::Image(n) => 100_000 + n,
        }
    }
}

/// An item's `count` lines with each slot's rows taken as one image block.
fn segments(count: usize, slots: &[RowImage]) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < count {
        match slots.iter().position(|s| s.at == i) {
            Some(n) => {
                out.push(Seg::Image(n));
                i += slots[n].rows.max(1);
            }
            None => {
                out.push(Seg::Line(i));
                i += 1;
            }
        }
    }
    out
}

#[derive(Clone)]
struct Block {
    slot: RowImage,
    item_id: String,
    indent: usize,
}

/// The cells before an image: a prompt's card is inset by the item's indent; a call's row starts
/// with its own indent, which is all the spaces before the (empty) text.
fn block_indent(line: &[Span], slot: &RowImage) -> usize {
    match slot.source {
        ImageSource::Prompt { .. } => crate::render::INDENT,
        ImageSource::Tool { .. } => line
            .iter()
            .take_while(|s| s.text.chars().all(|c| c == ' '))
            .map(|s| s.text.chars().count())
            .sum(),
    }
}

fn seg_view(
    seg: Seg,
    lines: Signal<Arc<Vec<crate::render::Line>>>,
    blocks: Signal<Vec<Block>>,
    ctx: Signal<Option<ImageCtx>>,
) -> View {
    match seg {
        Seg::Image(n) => {
            let block = blocks.try_with(|b| b.get(n).cloned()).flatten();
            let ctx = ctx.try_with(|c| c.clone()).flatten();
            match (block, ctx) {
                (Some(block), Some(ctx)) => image_block(ctx, block),
                _ => view! { box { style: one_line() } },
            }
        }
        Seg::Line(i) => view! {
            box {
                style: one_line(),
                { dyn_spans(move || lines.with(|l| l[i].clone())) },
            }
        },
    }
}

/// `Inline` unless the terminal draws images itself, or `CLAUDE_TUI_IMAGES` says otherwise.
fn image_mode(info: Option<&tuidom::terminal::TerminalInfo>) -> Mode {
    images::mode_for(info, std::env::var("CLAUDE_TUI_IMAGES").ok().as_deref())
}

type Flash = Signal<Option<(String, LabelTone)>>;

fn flash_on(flash: Flash, text: &str, tone: LabelTone) {
    let text = text.to_string();
    flash.set(Some((text.clone(), tone)));
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        if untracked(|| flash.get()).is_some_and(|(shown, _)| shown == text) {
            flash.set(None);
        }
    });
}

/// What an image block needs to ask the hub for its image and to open it.
#[derive(Clone)]
struct ImageCtx {
    sessions: SharedSessions,
    links: Links,
    flash: Flash,
    hub: String,
    session_id: String,
    agent: Option<String>,
    cache: Arc<Mutex<images::Cache>>,
}

impl ImageCtx {
    fn want(&self, source: &ImageSource, item_id: &str) -> Want {
        images::want(source, &self.session_id, self.agent.as_deref(), item_id)
    }

    /// Whether the hub can send this kind of image.
    fn offered(&self, source: &ImageSource) -> bool {
        let feature = match source {
            ImageSource::Prompt { .. } => "image",
            ImageSource::Tool { .. } => "tool_image",
        };
        self.sessions.read(|s| {
            let taken = !matches!(source, ImageSource::Tool { .. })
                || s.capabilities(&self.hub, &self.session_id).tool_images;
            taken && s.features(&self.hub).iter().any(|f| f == feature)
        })
    }

    fn state(&self, source: &ImageSource, want: &Want) -> ImageState {
        if !self.offered(source) {
            return ImageState::Unavailable;
        }
        let reply = self.sessions.read(|s| s.request(&self.hub, want).cloned());
        let key = format!("{}\n{want:?}", self.hub);
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .state(&key, reply.as_ref())
    }

    /// Asks the hub for the image unless it was asked for and hasn't failed.
    fn fetch(&self, source: &ImageSource, want: &Want, retry: bool) {
        if !self.offered(source) {
            return;
        }
        let asked = self.sessions.read(|s| s.request(&self.hub, want).cloned());
        let due = match asked {
            None => true,
            Some(Reply::Failed(_)) => retry,
            _ => false,
        };
        if !due {
            return;
        }
        let msg = self
            .sessions
            .change(|s| (false, s.ask(&self.hub, want.clone(), hubs::now_ms(), None)));
        if let Some(msg) = msg {
            self.links.send(&self.hub, msg);
        }
    }

    /// Opens the image in the viewer, or says why it can't.
    fn open(&self, source: &ImageSource, item_id: &str) {
        let want = self.want(source, item_id);
        match self.state(source, &want) {
            ImageState::Ready(d) => {
                if let Err(e) = images::open(&d.bytes, &d.media_type) {
                    flash_on(
                        self.flash,
                        &format!("Couldn't open the image: {e}"),
                        LabelTone::Destructive,
                    );
                }
            }
            ImageState::Unavailable => flash_on(
                self.flash,
                "This hub can't send images",
                LabelTone::Destructive,
            ),
            ImageState::Failed(_) => {
                self.fetch(source, &want, true);
                flash_on(self.flash, "Image not loaded yet", LabelTone::Destructive);
            }
            ImageState::Loading => {
                self.fetch(source, &want, true);
                flash_on(self.flash, "Image not loaded yet", LabelTone::Destructive);
            }
        }
    }
}

/// One image slot: the image where the terminal draws one and it has arrived, else a chip row
/// (padded with blank rows to the slot's height). A click opens it in the viewer.
fn image_block(ctx: ImageCtx, block: Block) -> View {
    let Block {
        slot,
        item_id,
        indent,
    } = block;
    let want = ctx.want(&slot.source, &item_id);
    let card = matches!(slot.source, ImageSource::Prompt { .. });
    let inline = slot.rows > 1;
    let rows = slot.rows;
    let sessions = ctx.sessions.clone();
    let shown = {
        let (ctx, source, want) = (ctx.clone(), slot.source.clone(), want.clone());
        derived(move || {
            sessions.revision().get();
            ctx.state(&source, &want)
        })
    };
    {
        let (ctx, source, want) = (ctx.clone(), slot.source.clone(), want.clone());
        effect(move || {
            let _ = shown.get();
            untracked(|| ctx.fetch(&source, &want, false));
        });
    }
    let open = {
        let (source, item_id) = (slot.source.clone(), item_id.clone());
        move |ev: &mut tuidom::event::MouseEvent| {
            ev.stop_propagation();
            ctx.open(&source, &item_id);
        }
    };
    let label = slot.label.clone();
    let picture = derived(move || match shown.get() {
        ImageState::Ready(d) if inline => Some(d.data.clone()),
        _ => None,
    });
    let chip = derived(move || {
        let mut line = vec![Span::plain(" ".repeat(indent))];
        line.extend(images::chip_line(&label, &shown.get()));
        line
    });
    view! {
        box {
            style: image_wrap(rows, card),
            on_click: open,
            match picture.get() {
                Some(data) => { { picture_view(data.clone(), rows, indent) } },
                None => { { chip_view(chip) } },
            },
        }
    }
}

fn picture_view(data: Arc<tuidom::image::ImageData>, rows: usize, indent: usize) -> View {
    view! {
        box {
            style: image_inset(indent),
            image {
                style: image_style(rows),
                fit: tuidom::image::ImageFit::Contain,
                source: data.clone(),
            },
        }
    }
}

fn chip_view(chip: tuidom_ui::Derived<Vec<Span>>) -> View {
    view! {
        box {
            style: one_line(),
            { dyn_spans(move || chip.get()) },
        }
    }
}

fn image_wrap(rows: usize, card: bool) -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Column);
    style.height(Length::Cells(rows as u16));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
    if card {
        style.background(card_fill());
    }
    style
}

fn image_inset(indent: usize) -> Style {
    let mut style = style::indent(indent as u16);
    style.flex_grow(1.0);
    style.min_height(Length::Cells(0));
    style
}

fn image_style(rows: usize) -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(rows as u16));
    style.max_width(Length::Percent(100.0));
    style.align_self(tuidom::style::AlignItems::FlexStart);
    style
}

/// A line's spans around the one-cell glyph at `at`, which a `Spinner` takes the place of.
fn split_glyph(line: &[Span], at: usize) -> (Vec<Span>, Vec<Span>) {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut seen = 0;
    for span in line {
        let n = span.text.chars().count();
        if seen + n <= at {
            before.push(span.clone());
        } else if seen > at {
            after.push(span.clone());
        } else {
            let k = at - seen;
            let head: String = span.text.chars().take(k).collect();
            let tail: String = span.text.chars().skip(k + 1).collect();
            if !head.is_empty() {
                before.push(Span::new(head, span.style.clone()));
            }
            if !tail.is_empty() {
                after.push(Span::new(tail, span.style.clone()));
            }
        }
        seen += n;
    }
    (before, after)
}

fn spinner_line() -> Style {
    let mut style = one_line();
    style.flex_direction(FlexDirection::Row);
    style
}

/// Where End + new starts the new session.
struct PlusTarget {
    hub: String,
    root: String,
    path: String,
    model: Option<String>,
    /// The ended session's, when it isn't Claude.
    backend: Option<String>,
    name: String,
}

/// The longest of `roots` equal to or holding `cwd` (trailing slashes ignored), and the path
/// under it that the hub names folders by.
fn root_of(roots: &[String], cwd: &str) -> Option<(String, String)> {
    let trim = |p: &str| match p.trim_end_matches('/') {
        "" if p.starts_with('/') => "/".to_string(),
        t => t.to_string(),
    };
    let cwd = trim(cwd);
    roots
        .iter()
        .filter_map(|root| {
            let path = start_ui::relative(
                std::path::Path::new(&trim(root)),
                std::path::Path::new(&cwd),
            )?;
            Some((trim(root).len(), root.clone(), path))
        })
        .max_by_key(|(len, _, _)| *len)
        .map(|(_, root, path)| (root, path))
}

/// Why the session can't be ended from here, or None when it can: the hub must offer `stop`,
/// and the session be connected and not ended.
fn end_refusal(features: &[String], connected: bool, ended: bool) -> Option<&'static str> {
    if ended {
        Some("The session has ended")
    } else if !connected {
        Some("The session isn't connected")
    } else if !features.iter().any(|f| f == "stop") {
        Some("This machine's hub can't end sessions")
    } else {
        None
    }
}

/// What the footer says of the older rows: why they can't be loaded, with the key to ask again.
fn older_words(older: &Older) -> String {
    match older {
        Older::More => String::new(),
        Older::Loading { .. } => "Loading earlier messages".to_string(),
        Older::Start => "Start of the conversation".to_string(),
        Older::Refused { reason } => {
            let why = match reason.as_str() {
                "unknown_session" => "the hub can't find this session's transcript",
                "unknown_agent" => "the hub can't find this agent's transcript",
                "unknown_row" => "the hub can't find where these messages are in the transcript",
                "read_failed" => "the hub couldn't read the transcript",
                "bad_request" => "the hub couldn't read the request",
                "no_answer" => "the hub didn't answer; it may be older than this client",
                other => other,
            };
            format!("Earlier messages can't be loaded: {why} · r to try again")
        }
    }
}

/// The `/` menu's keys: the arrows and Ctrl-p and Ctrl-n move, Enter and Tab choose.
fn menu_keys() -> SuggestionKeys {
    let plain = |code| (code, KeyModifiers::empty());
    let ctrl = |c| (KeyCode::Char(c), KeyModifiers::CONTROL);
    SuggestionKeys {
        up: vec![plain(KeyCode::Up), ctrl('p')],
        down: vec![plain(KeyCode::Down), ctrl('n')],
        choose: vec![plain(KeyCode::Enter), plain(KeyCode::Tab)],
        dismiss: vec![plain(KeyCode::Esc)],
    }
}

/// The main column, held to the room the sidebar leaves it however wide its content is.
fn session_column() -> Style {
    let mut style = main_column();
    style.min_width(Length::Cells(0));
    style
}

/// The box and the footer together, as wide as the main column whatever their text is.
fn panel_wrap() -> Style {
    let mut style = group();
    style.width(Length::Percent(100.0));
    style.min_width(Length::Cells(0));
    style
}

/// The hints under the empty middle, in the order drawn, and their indexes best first.
const EMPTY_HINTS: (&[Hint], &[usize]) = (
    &[
        ("enter", "open"),
        ("n", "new session"),
        ("ctrl+p", "commands"),
        ("?", "keys"),
    ],
    &[0, 3, 1, 2],
);

/// The hints for the transcript (0), the tree (1) or the box (2, or 3 in vim's normal mode)
/// having the keyboard, in the order they are drawn, and their indexes best first.
fn hints(kind: u8) -> (&'static [Hint], &'static [usize]) {
    match kind {
        // The card shows its own keys; the footer has what leaves it.
        5 => (
            &[
                ("esc", "list"),
                ("tab", "pane"),
                ("?", "keys"),
                ("ctrl+p", "commands"),
            ],
            &[0, 2, 1, 3],
        ),
        4 => (
            &[
                ("enter", "open"),
                ("l", "transcript"),
                ("tab", "pane"),
                ("?", "keys"),
            ],
            &[0, 3, 1, 2],
        ),
        3 => (
            &[
                ("enter", "send"),
                ("alt+enter", "new line"),
                ("esc", "leave"),
            ],
            &[0, 2, 1],
        ),
        2 => (
            &[
                ("enter", "send"),
                ("alt+enter", "new line"),
                ("esc", "normal"),
            ],
            &[0, 2, 1],
        ),
        1 => (
            &[
                ("enter", "show"),
                ("i", "message"),
                ("tab", "pane"),
                ("esc", "list"),
                ("?", "keys"),
            ],
            &[0, 1, 4, 3, 2],
        ),
        _ => (
            &[
                ("i", "message"),
                ("enter", "open"),
                ("s", "stop"),
                ("tab", "pane"),
                ("esc", "list"),
                ("?", "keys"),
                ("w", "watch"),
            ],
            &[0, 1, 2, 5, 4, 3, 6],
        ),
    }
}

/// The head group: the title and the two lines its facts fit to, so what is below stays put
/// when the facts take one line or two.
fn head_group() -> Style {
    let mut style = group();
    style.min_height(Length::Cells(3));
    style
}

/// A group that gives way to the agents' tree on a short terminal, from its end.
fn running_group() -> Style {
    let mut style = Style::new();
    style.flex_shrink(1.0);
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style.overflow(Overflow::Clip);
    style
}

fn running_line(line: Line) -> View {
    if line.muted {
        view! { Label { text: line.text.clone(), tone: LabelTone::Muted } }
    } else {
        view! { text(line.text.clone()) }
    }
}

/// The agents' tree. With the running and scheduled groups above it, the tree keeps its heading
/// and a few rows, and the groups are clipped to leave them.
fn sidebar_tree(groups_above: bool) -> Style {
    let mut style = grow();
    style.flex_direction(FlexDirection::Column);
    if groups_above {
        style.min_height(Length::Cells(TREE_MIN));
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::State;

    fn head(name: Option<&str>, branch: Option<&str>, state: State) -> Head {
        Head {
            project: "alpha".into(),
            branch: branch.map(str::to_string),
            machine: "jupiter".into(),
            name: name.map(str::to_string),
            state,
            watched: false,
        }
    }

    fn texts(facts: &[Fact]) -> Vec<&str> {
        facts.iter().map(|f| f.text.as_str()).collect()
    }

    #[test]
    fn a_wide_image_stays_inside_the_pane() {
        use tuidom_ui::testing::Harness;
        let mut h = Harness::new(20, 6, || {
            let data = tuidom::image::ImageData::from_rgba(2000, 20, vec![9; 2000 * 20 * 4]);
            let data = Arc::new(data.unwrap());
            let mut pane = Style::new();
            pane.flex_direction(FlexDirection::Column);
            pane.width(Length::Percent(100.0));
            view! {
                box {
                    style: pane.clone(),
                    box {
                        style: image_wrap(6, false),
                        { picture_view(data.clone(), 6, 2) },
                    },
                }
            }
        });
        h.screen();
        let doc = h.document().clone();
        let image = doc
            .snapshot()
            .nodes
            .into_iter()
            .find(|n| matches!(n.kind, tuidom::NodeKindView::Image { .. }))
            .unwrap();
        let rect = doc.screen_rect(image.id).unwrap();
        assert_eq!((rect.x, rect.width, rect.height), (2, 18, 6));
    }

    #[test]
    fn root_of_takes_the_longest_root_holding_the_folder() {
        let roots = [
            "/srv/a/".to_string(),
            "/srv/a/b".to_string(),
            "/srv".to_string(),
        ];
        assert_eq!(
            root_of(&roots, "/srv/a/b/c/d"),
            Some(("/srv/a/b".to_string(), "c/d".to_string()))
        );
        assert_eq!(
            root_of(&roots, "/srv/a/x/"),
            Some(("/srv/a/".to_string(), "x".to_string()))
        );
        assert_eq!(
            root_of(&roots, "/srv/a"),
            Some(("/srv/a/".to_string(), String::new()))
        );
        assert_eq!(root_of(&roots, "/srvx/y"), None);
        assert_eq!(root_of(&roots, "/home/u"), None);
        assert_eq!(
            root_of(&["/".to_string()], "/x"),
            Some(("/".to_string(), "x".to_string()))
        );
    }

    #[test]
    fn a_session_is_ended_only_where_the_hub_can_and_it_is_live() {
        let stop = ["stop".to_string()];
        assert_eq!(end_refusal(&stop, true, false), None);
        assert_eq!(
            end_refusal(&[], true, false),
            Some("This machine's hub can't end sessions")
        );
        assert_eq!(
            end_refusal(&stop, false, false),
            Some("The session isn't connected")
        );
        assert_eq!(
            end_refusal(&stop, true, true),
            Some("The session has ended")
        );
        assert_eq!(end_refusal(&[], false, true), Some("The session has ended"));
    }

    #[test]
    fn older_words_say_what_is_happening_and_how_to_retry() {
        assert_eq!(older_words(&Older::More), "");
        assert_eq!(
            older_words(&Older::Loading {
                before: None,
                ask: 1
            }),
            "Loading earlier messages"
        );
        assert_eq!(older_words(&Older::Start), "Start of the conversation");
        let refused = |reason: &str| {
            older_words(&Older::Refused {
                reason: reason.into(),
            })
        };
        assert_eq!(
            refused("read_failed"),
            "Earlier messages can't be loaded: the hub couldn't read the transcript · r to try again"
        );
        assert_eq!(
            refused("no_answer"),
            "Earlier messages can't be loaded: the hub didn't answer; it may be older than this client · r to try again"
        );
        assert_eq!(
            refused("odd"),
            "Earlier messages can't be loaded: odd · r to try again"
        );
    }

    #[test]
    fn the_head_leaves_out_the_title_and_a_missing_branch() {
        let unnamed = head_facts_of(&head(None, None, State::Idle), None, None);
        assert_eq!(texts(&unnamed), ["jupiter", "idle"]);
        let named = head_facts_of(&head(Some("Fix it"), Some("main"), State::Busy), None, None);
        assert_eq!(texts(&named), ["alpha", "main", "jupiter", "busy"]);
    }

    #[test]
    fn a_watched_session_says_so_before_its_state() {
        let mut h = head(None, Some("main"), State::Idle);
        h.watched = true;
        assert_eq!(
            texts(&head_facts_of(&h, None, None)),
            ["main", "jupiter", "watched", "idle"]
        );
    }

    #[test]
    fn a_long_branch_gives_way_to_the_state() {
        let facts = head_facts_of(
            &head(None, Some("worktree-a-very-long-branch"), State::Waiting),
            None,
            None,
        );
        assert_eq!(
            texts(&facts),
            ["worktree-a-very-long-branch", "jupiter", "waiting"]
        );
        let mut h = head(
            Some("Fix it"),
            Some("worktree-a-long-branch-with-a-long-tail-to-it-yes"),
            State::Waiting,
        );
        h.watched = true;
        let facts = head_facts_of(&h, None, None);
        assert_eq!(
            texts(&facts),
            [
                "alpha",
                "worktree-a-long-b…",
                "jupiter",
                "watched",
                "waiting"
            ]
        );
        assert_eq!(facts.last().map(|f| f.tone), Some(LabelTone::Warning));
    }

    #[test]
    fn a_waiting_session_says_so_in_the_warning_tone() {
        let facts = head_facts_of(&head(None, Some("main"), State::Waiting), None, None);
        assert_eq!(facts.last().map(|f| f.tone), Some(LabelTone::Warning));
        let facts = head_facts_of(&head(None, Some("main"), State::Idle), None, None);
        assert_eq!(facts.last().map(|f| f.tone), Some(LabelTone::Muted));
    }

    #[test]
    fn an_open_agent_replaces_the_sessions_state_with_its_own_word() {
        let h = head(None, Some("main"), State::Agents);
        let word = |w, tone| head_facts_of(&h, Some((w, tone)), None);
        let facts = word("working", LabelTone::Muted);
        assert_eq!(texts(&facts), ["main", "jupiter", "working"]);
        let facts = word("killed", LabelTone::Destructive);
        assert_eq!(texts(&facts), ["main", "jupiter", "killed"]);
        assert_eq!(facts.last().map(|f| f.tone), Some(LabelTone::Destructive));
        let facts = word("done", LabelTone::Success);
        assert_eq!(facts.last().map(|f| f.tone), Some(LabelTone::Success));
    }

    #[test]
    fn a_session_whose_hub_is_down_says_since_when() {
        let h = head(None, Some("main"), State::Stale);
        let facts = head_facts_of(&h, None, Some("unreachable since 13:07".into()));
        assert_eq!(
            texts(&facts),
            ["main", "jupiter", "unreachable since 13:07", "stale"]
        );
        assert_eq!(facts[2].tone, LabelTone::Warning);
    }
}
