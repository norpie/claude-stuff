//! The review queue: the items the lead posts for the user, merged over every hub, in three tabs
//! (unseen, open actions, history). Enter opens an item in a dialog, where it is marked or, for a
//! decision, answered.

use std::sync::{Arc, Mutex};

use claude_hub::protocol::{QueueKind, QueueMark};
use claude_transcript::queue::ItemView;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{FlexDirection, FlexGap, Length, Style, TextWrap};
use tuidom_components::{
    Button, ButtonProps, ButtonVariant, Column, Fact, FactLine, FactLineProps, KeyHint,
    KeyHintProps, Label, LabelProps, LabelTone, Modal, ModalProps, RadioGroup, RadioGroupProps,
    StatusBar, StatusBarProps, Table, TableProps, Tabs, TabsProps, TextInput, TextInputProps,
};
use tuidom_ui::{
    NodeRef, Signal, View, derived, effect, fragment, node_ref, on_mount, state, untracked, view,
};

use crate::hubs::{self, Links, SharedSessions};
use crate::inbox_ui::age_text;
use crate::nav;
use crate::start_ui::Starter;
use crate::ui::{bold, centered, group, grow, main_column, no_padding};

/// `QueueOpened` goes out at most this often (the app's rule).
const OPENED_EVERY_MS: u64 = 60_000;

/// The board title's count of items not yet seen; empty when there are none.
pub fn review_text(unseen: usize) -> String {
    match unseen {
        0 => String::new(),
        n => format!("{n} to review"),
    }
}

/// The tab names with their counts.
pub fn tab_names(unseen: usize, open: usize, history: usize) -> Vec<String> {
    vec![
        format!("Unseen {unseen}"),
        format!("Open {open}"),
        format!("History {history}"),
    ]
}

pub fn kind_word(kind: QueueKind) -> &'static str {
    match kind {
        QueueKind::Done => "done",
        QueueKind::Problem => "problem",
        QueueKind::Action => "action",
        QueueKind::Decision => "decision",
        QueueKind::Other => "item",
    }
}

pub fn kind_tone(kind: QueueKind) -> LabelTone {
    match kind {
        QueueKind::Problem => LabelTone::Destructive,
        QueueKind::Decision => LabelTone::Warning,
        QueueKind::Done => LabelTone::Success,
        QueueKind::Action | QueueKind::Other => LabelTone::Default,
    }
}

/// A hub's refusal in words: the app's table of reasons.
pub fn why(reason: &str) -> String {
    let code = reason.trim_start_matches("refused: ");
    match code {
        "no_session" => "no session of that project is running on its machine",
        "not_decision" => "only a decision takes an answer",
        "not_action" => "only an action can be marked done",
        "bad_answer" => "the answer must be 1 to 4000 characters",
        "unknown_item" => "the hub no longer has that item",
        "unsupported" => "that hub is too old for this",
        other => other,
    }
    .to_string()
}

/// The columns of a tab (0 unseen, 1 open, 2 history). History has how the item ended where the
/// others have the machine.
pub fn columns(tab: usize) -> Vec<Column> {
    let history = tab == 2;
    vec![
        Column::new("Kind", 9),
        Column::new("Project", 14),
        Column::new("Title", if history { 38 } else { 48 }),
        if history {
            Column::new("Ended", 20)
        } else {
            Column::new("Machine", 10)
        },
        Column::new("Age", 7),
    ]
}

/// How a cleared item ended, short: `answered "x"`, `done by y`, `done` or `seen`.
pub fn ended_text(it: &ItemView) -> String {
    if let Some(a) = &it.item.answer {
        return format!("answered \"{}\"", a.text.replace('\n', " "));
    }
    match (&it.item.done_ms, &it.item.done_by) {
        (Some(_), Some(by)) => format!("done by {by}"),
        (Some(_), None) => "done".to_string(),
        _ => "seen".to_string(),
    }
}

/// The text of one cell: kind, project, title, machine (history: how it ended) and age (history:
/// since it was cleared). A refusal follows the title; a mark or answer in flight replaces the
/// age.
pub fn cell_text(it: &ItemView, column: usize, now_ms: u64, tab: usize) -> String {
    match column {
        0 => kind_word(it.item.kind).to_string(),
        1 => it.project_name.clone(),
        2 => match &it.refused {
            Some(r) => format!("{}  ! {}", it.item.title, why(r)),
            None => it.item.title.clone(),
        },
        3 if tab == 2 => ended_text(it),
        3 => it.hub_machine.clone(),
        _ => {
            if it.pending.is_some() {
                "sending…".to_string()
            } else if tab == 2 {
                age_text(it.item.cleared_ms.unwrap_or(it.item.updated_ms), now_ms)
            } else {
                age_text(it.item.updated_ms, now_ms)
            }
        }
    }
}

/// Whether a link's target opens from the dialog.
pub fn is_web(target: &str) -> bool {
    let t = target.to_ascii_lowercase();
    t.starts_with("http://") || t.starts_with("https://")
}

/// The link lines of the dialog: the first nine are numbered, to open with that key.
pub fn link_lines(item: &claude_hub::protocol::QueueItem) -> Vec<String> {
    item.links
        .iter()
        .enumerate()
        .map(|(i, link)| {
            let text = match &link.label {
                Some(l) => format!("{l}  {}", link.target),
                None => link.target.clone(),
            };
            if i < 9 {
                format!("{} {text}", i + 1)
            } else {
                text
            }
        })
        .collect()
}

/// Opens `url` with `CLAUDE_TUI_OPENER` if set, else `xdg-open`, without waiting for it.
pub fn open_url(url: &str) -> Result<(), String> {
    let opener = std::env::var("CLAUDE_TUI_OPENER").unwrap_or_else(|_| "xdg-open".to_string());
    let mut child = std::process::Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// A decision nobody can answer from here, so a session can be started in its project.
pub fn can_start_there(it: &ItemView) -> bool {
    it.item.kind == QueueKind::Decision
        && it.item.cleared_ms.is_none()
        && !it.can_answer
        && it.item.answer.is_none()
}

/// An item that is waiting for the user's first look.
pub fn is_unseen(it: &ItemView) -> bool {
    it.item.seen_ms.is_none() && it.item.cleared_ms.is_none()
}

/// An action seen and not done.
pub fn is_open_action(it: &ItemView) -> bool {
    it.item.kind == QueueKind::Action && it.item.seen_ms.is_some() && it.item.cleared_ms.is_none()
}

/// The marks the item takes now, as the page offers them.
pub fn marks_of(it: &ItemView) -> Vec<QueueMark> {
    let mut marks = Vec::new();
    if is_unseen(it) {
        marks.push(QueueMark::Seen);
        marks.push(QueueMark::Back);
    }
    if is_open_action(it) {
        marks.push(QueueMark::Done);
    }
    marks
}

/// Whether a decision takes an answer now.
pub fn answerable(it: &ItemView) -> bool {
    it.item.kind == QueueKind::Decision
        && it.item.cleared_ms.is_none()
        && it.can_answer
        && it.pending != Some("answer")
}

/// The answer the form holds: the option picked, or the text typed under `Other` (which is the
/// last row when there are options, and the only field when there are none).
pub fn answer_text(options: &[String], choice: usize, other: &str) -> Result<String, String> {
    let other = other.trim();
    let text = if options.is_empty() || choice == options.len() {
        other.to_string()
    } else {
        options.get(choice).cloned().unwrap_or_default()
    };
    if text.is_empty() {
        return Err(if options.is_empty() {
            "Write an answer".to_string()
        } else {
            "Pick an option or write an answer".to_string()
        });
    }
    if text.chars().count() > 4000 {
        return Err(why("bad_answer"));
    }
    Ok(text)
}

/// `now` or `3m ago`.
fn ago(at_ms: u64, now_ms: u64) -> String {
    match age_text(at_ms, now_ms) {
        t if t == "now" => t,
        t => format!("{t} ago"),
    }
}

/// How a cleared item ended.
fn how(it: &ItemView) -> String {
    if let Some(a) = &it.item.answer {
        return format!("Answered \"{}\" from {}", a.text, a.by);
    }
    match (&it.item.done_ms, &it.item.done_by) {
        (Some(_), Some(by)) => format!("Done by {by}"),
        (Some(_), None) => "Done".to_string(),
        _ => "Seen".to_string(),
    }
}

/// Why a decision can't be answered here.
fn no_answer_line(it: &ItemView) -> String {
    format!(
        "No session of {} is running on {}",
        it.project_name, it.hub_machine
    )
}

#[derive(Clone)]
pub struct Queue {
    sessions: SharedSessions,
    links: Links,
    pub open: Signal<bool>,
    tab: Signal<usize>,
    selected: Signal<usize>,
    wrap: NodeRef,
    /// The item the dialog shows, by hub and id.
    item: Signal<Option<(String, String)>>,
    modal: Signal<bool>,
    answering: Signal<bool>,
    choice: Signal<usize>,
    other: Signal<String>,
    error: Signal<String>,
    opened_sent: Arc<Mutex<Option<u64>>>,
    starter: Arc<Mutex<Option<Starter>>>,
}

impl Queue {
    pub fn new(sessions: SharedSessions, links: Links) -> Queue {
        Queue {
            sessions,
            links,
            open: state(false),
            tab: state(0),
            selected: state(0),
            wrap: node_ref(),
            item: state(None),
            modal: state(false),
            answering: state(false),
            choice: state(usize::MAX),
            other: state(String::new()),
            error: state(String::new()),
            opened_sent: Arc::new(Mutex::new(None)),
            starter: Arc::new(Mutex::new(None)),
        }
    }

    /// The new-session screen that `n` opens on a project.
    pub fn set_starter(&self, starter: Starter) {
        *self.starter.lock().unwrap_or_else(|e| e.into_inner()) = Some(starter);
    }

    /// Unseen and open items together (tracked).
    pub fn review_count(&self) -> usize {
        let [unseen, open, _] = self.lists();
        unseen.len() + open.len()
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Whether the item dialog is up.
    pub fn modal_open(&self) -> bool {
        untracked(|| self.modal.get())
    }

    pub fn show(&self) {
        self.tab.set(0);
        self.selected.set(0);
        self.modal.set(false);
        self.open.set(true);
        self.queue_opened(hubs::now_ms());
    }

    /// Opens the queue on the item's dialog, on whichever tab holds it.
    pub fn show_item(&self, hub_id: &str, item_id: &str) {
        self.show();
        let found = self
            .lists()
            .into_iter()
            .enumerate()
            .find_map(|(tab, list)| {
                list.iter()
                    .position(|it| it.hub_id == hub_id && it.item.id == item_id)
                    .map(|at| (tab, at))
            });
        if let Some((tab, at)) = found {
            self.tab.set(tab);
            self.selected.set(at);
            self.open_item(at, false);
        }
    }

    /// Tells the hubs with a queue the user looks at it, at most once a minute.
    pub(crate) fn queue_opened(&self, now_ms: u64) {
        {
            let mut sent = self.opened_sent.lock().unwrap_or_else(|e| e.into_inner());
            if sent.is_some_and(|at| now_ms.saturating_sub(at) < OPENED_EVERY_MS) {
                return;
            }
            *sent = Some(now_ms);
        }
        for hub_id in self.links.hub_ids() {
            let has_queue = self
                .sessions
                .read(|s| s.features(&hub_id).iter().any(|f| f == "queue"));
            if has_queue {
                self.links
                    .send(&hub_id, claude_hub::protocol::ClientMsg::QueueOpened);
            }
        }
    }

    /// The three lists at the current time, tracking the store.
    fn lists(&self) -> [Vec<ItemView>; 3] {
        self.sessions.revision().get();
        let view = self.sessions.read(|s| s.queue_view(hubs::now_ms()));
        [view.unseen, view.open, view.history]
    }

    fn rows(&self) -> Vec<ItemView> {
        let [unseen, open, history] = self.lists();
        match self.tab.get() {
            0 => unseen,
            1 => open,
            _ => history,
        }
    }

    fn current(&self) -> Option<ItemView> {
        let (hub, id) = self.item.get()?;
        self.lists()
            .into_iter()
            .flatten()
            .find(|it| it.hub_id == hub && it.item.id == id)
    }

    fn row_at(&self, at: usize) -> Option<ItemView> {
        untracked(|| self.rows().get(at).cloned())
    }

    /// Opens the dialog on row `at`; `answer` starts the answer form when the item takes one.
    fn open_item(&self, at: usize, answer: bool) {
        let Some(it) = self.row_at(at) else {
            return;
        };
        self.item.set(Some((it.hub_id.clone(), it.item.id.clone())));
        self.error.set(String::new());
        self.other.set(String::new());
        self.choice.set(
            it.item
                .default
                .as_ref()
                .and_then(|d| it.item.options.iter().position(|o| o == d))
                .unwrap_or(if it.item.options.is_empty() {
                    0
                } else {
                    usize::MAX
                }),
        );
        self.answering.set(answer && answerable(&it));
        self.modal.set(true);
    }

    /// Marks the item. False when the hub's connection is gone.
    fn mark(&self, it: &ItemView, mark: QueueMark) {
        let msg = self.sessions.change(|s| {
            (
                true,
                s.queue_mark(&it.hub_id, &it.item.id, mark, hubs::now_ms()),
            )
        });
        if !self.links.send(&it.hub_id, msg) {
            self.error.set("The hub isn't connected".to_string());
        }
    }

    fn send_answer(&self) {
        let Some(it) = self.current() else {
            return;
        };
        if !answerable(&it) || !untracked(|| self.answering.get()) {
            return;
        }
        let text = match answer_text(
            &it.item.options,
            untracked(|| self.choice.get()),
            &untracked(|| self.other.get()),
        ) {
            Ok(text) => text,
            Err(e) => {
                self.error.set(e);
                return;
            }
        };
        let msg = self
            .sessions
            .change(|s| (true, s.queue_answer(&it.hub_id, &it.item.id, &text)));
        if self.links.send(&it.hub_id, msg) {
            self.error.set(String::new());
            self.answering.set(false);
        } else {
            self.error.set("The hub isn't connected".to_string());
        }
    }

    /// A mark key on `it`; true when the item takes it.
    fn mark_key(&self, it: &ItemView, code: KeyCode) -> bool {
        let mark = match code {
            KeyCode::Char('s') => QueueMark::Seen,
            KeyCode::Char('b') => QueueMark::Back,
            KeyCode::Char('d') => QueueMark::Done,
            _ => return false,
        };
        if !marks_of(it).contains(&mark) {
            return false;
        }
        self.mark(it, mark);
        true
    }

    /// Handles the keys the table leaves to the screen, and the dialog's.
    pub fn key(&self, key: &KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                // The options take Enter themselves; the text field sends on it.
                KeyCode::Char('s') if self.modal_open() => {
                    self.send_answer();
                    return true;
                }
                _ => return false,
            }
        }
        if self.modal_open() {
            if untracked(|| self.answering.get()) {
                return true;
            }
            let Some(it) = self.current_untracked() else {
                return true;
            };
            match key.code {
                KeyCode::Char('a') if answerable(&it) => self.answering.set(true),
                KeyCode::Char('n') if can_start_there(&it) => {
                    let starter = self
                        .starter
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if let Some(starter) = starter {
                        self.modal.set(false);
                        self.open.set(false);
                        starter.begin_in(&it.hub_id, &it.item.project.path);
                    }
                }
                KeyCode::Char(c @ '1'..='9') => {
                    let link = it.item.links.get(usize::from(c as u8 - b'1'));
                    if let Some(link) = link.filter(|l| is_web(&l.target))
                        && let Err(e) = open_url(&link.target)
                    {
                        self.error.set(format!("Couldn't open the link ({e})"));
                    }
                }
                code => {
                    if self.mark_key(&it, code) {
                        self.modal.set(false);
                    }
                }
            }
            return true;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.open.set(false),
            KeyCode::Char('h') => self.switch_tab(self.tab.get().saturating_sub(1)),
            KeyCode::Char('l') => self.switch_tab((self.tab.get() + 1).min(2)),
            KeyCode::Char(c @ '1'..='3') => self.switch_tab(usize::from(c as u8 - b'1')),
            KeyCode::Char('a') => self.open_item(self.selected.get(), true),
            code => {
                return self
                    .row_at(self.selected.get())
                    .is_some_and(|it| self.mark_key(&it, code));
            }
        }
        true
    }

    fn current_untracked(&self) -> Option<ItemView> {
        untracked(|| self.current())
    }

    fn switch_tab(&self, to: usize) {
        if self.tab.get() != to {
            self.tab.set(to);
            self.selected.set(0);
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let tab = self.tab;
        let selected = self.selected;
        let wrap = self.wrap;
        let counts = {
            let this = this.clone();
            derived(move || {
                let [a, b, c] = this.lists();
                (a.len(), b.len(), c.len())
            })
        };
        let names = derived(move || {
            let (a, b, c) = counts.get();
            tab_names(a, b, c)
        });
        let facts = derived(move || {
            let (a, b, _) = counts.get();
            let mut facts = vec![
                Fact::new(match a {
                    0 => "nothing to review".to_string(),
                    n => review_text(n),
                })
                .tone(if a == 0 {
                    LabelTone::Muted
                } else {
                    LabelTone::Warning
                }),
            ];
            if b > 0 {
                facts.push(Fact::new(format!("{b} open")));
            }
            facts
        });
        let count = {
            let this = this.clone();
            derived(move || this.rows().len())
        };
        let handle = state({
            let this = this.clone();
            Some(this.clone())
        });
        {
            // A tab change moves the keyboard back to the table.
            effect(move || {
                tab.get();
                untracked(|| nav::focus_wrapped(wrap));
            });
        }
        let table = move |at_tab: usize| {
            on_mount(move || nav::focus_wrapped(wrap));
            view! {
                box {
                    ref: wrap,
                    style: area(),
                    Table {
                        columns: columns(at_tab),
                        count: count.get(),
                        cell: move |(row, column): (usize, usize)| {
                            let this = handle.get().expect("the queue handle is set");
                            this.rows()
                                .get(row)
                                .map(|r| cell_text(r, column, hubs::now_ms(), at_tab))
                                .unwrap_or_default()
                        },
                        row_tone: move |row: usize| {
                            handle
                                .get()
                                .expect("the queue handle is set")
                                .rows()
                                .get(row)
                                .map_or(LabelTone::Default, |r| kind_tone(r.item.kind))
                        },
                        selected: selected,
                        on_activate: move |at: usize| {
                            handle.get().expect("the queue handle is set").open_item(at, false)
                        },
                        style: grow(),
                    },
                }
            }
        };
        let empty = move || {
            let text = match tab.get() {
                0 => "Nothing to review",
                1 => "No open actions",
                _ => "Nothing cleared in the last 48 hours",
            };
            view! {
                box {
                    style: centered(),
                    Label { text: text.to_string(), tone: LabelTone::Muted },
                    Label { text: "esc back to the board".to_string(), tone: LabelTone::Muted },
                }
            }
        };
        let modal = self.modal;
        let title = derived({
            let this = this.clone();
            move || {
                this.current()
                    .map(|it| it.item.title)
                    .unwrap_or_else(|| "Item".to_string())
            }
        });
        let dismiss_host = this.clone();
        let submit_host = this.clone();
        let body_host = state({
            let this = this.clone();
            Some(this.clone())
        });
        // The history table has other columns, so each arm builds its own.
        let shown = derived(move || match (count.get() > 0, tab.get()) {
            (false, _) => 0,
            (true, 2) => 2,
            (true, _) => 1,
        });
        view! {
            box {
                style: main_column(),
                box {
                    style: group(),
                    text("Review queue") { style: bold() },
                    FactLine { facts: facts.get() },
                },
                Tabs {
                    tabs: names.get(),
                    selected: tab,
                    style: grow(),
                    match shown.get() {
                        1 => { table(0) },
                        2 => { table(2) },
                        _ => { empty() },
                    },
                },
                StatusBar { right: hints(), style: no_padding() },
                Modal {
                    open: modal,
                    title: title.get(),
                    style: dialog_panel(),
                    on_dismiss: move |()| dismiss_host.answering.set(false),
                    on_submit: move |()| submit_host.send_answer(),
                    match this.item.get().is_some() {
                        true => { body_host.get().expect("the queue handle is set").dialog_body() },
                        false => { fragment(Vec::new()) },
                    },
                },
            }
        }
    }

    /// What the dialog holds for the item.
    fn dialog_body(&self) -> View {
        let this = self.clone();
        let it = derived({
            let this = self.clone();
            move || this.current()
        });
        let answering = self.answering;
        let error = self.error;
        let choice = self.choice;
        let other = self.other;
        let form_host = state(Some(this.clone()));
        view! {
            box {
                style: column_style(),
                match it.get() {
                    Some(it) => { item_text(&it) },
                    None => {
                        view! {
                            Label {
                                text: "That item isn't in the queue any more".to_string(),
                                tone: LabelTone::Muted,
                            }
                        }
                    },
                },
                if answering.get() {
                    match it.get() {
                        Some(it) => { form_host.get().expect("the queue handle is set").answer_form(&it, choice, other) },
                        None => { fragment(Vec::new()) },
                    },
                },
                if !error.get().is_empty() {
                    Label { text: error.get(), tone: LabelTone::Destructive }
                },
                box {
                    style: actions_row(),
                    box {
                        style: hints_row(),
                        each _, h in dialog_hints(it.get().as_ref(), answering.get()) key = h.0.to_string() {
                            KeyHint { key: h.0.to_string(), label: h.1.to_string() }
                        },
                    },
                    if answering.get() {
                        box {
                            style: hints_row(),
                            Button {
                                label: "Cancel".to_string(),
                                variant: ButtonVariant::Secondary,
                                on_press: move |_| answering.set(false),
                            },
                            Button {
                                label: "Send".to_string(),
                                on_press: move |_| form_host.get().expect("the queue handle is set").send_answer(),
                            },
                        }
                    },
                },
            }
        }
    }

    /// The options as a group of radio rows, `Other` last, with a text field under it.
    fn answer_form(&self, it: &ItemView, choice: Signal<usize>, other: Signal<String>) -> View {
        let options = it.item.options.clone();
        let mut rows = options.clone();
        rows.push("Other".to_string());
        let with_options = !options.is_empty();
        let n = options.len();
        let show_text = derived(move || !with_options || choice.get() == n);
        let radio = state(rows);
        let wrapper = node_ref();
        on_mount(move || {
            if let (Some(doc), Some(node)) = (wrapper.document(), wrapper.node()) {
                nav::focus_in(&doc, node);
            }
        });
        view! {
            box {
                ref: wrapper,
                style: column_style(),
                if with_options {
                    RadioGroup { options: radio.get(), selected: choice },
                },
                if show_text.get() {
                    TextInput { value: other, placeholder: "Your answer".to_string() }
                },
            }
        }
    }
}

/// The hints a dialog shows: the marks and answer the item takes, and how to leave.
fn dialog_hints(it: Option<&ItemView>, answering: bool) -> Vec<(&'static str, &'static str)> {
    let mut hints = Vec::new();
    if answering {
        hints.push(("ctrl+s", "send"));
        hints.push(("tab", "next"));
    } else if let Some(it) = it {
        let marks = marks_of(it);
        if marks.contains(&QueueMark::Seen) {
            hints.push(("s", "seen"));
        }
        if marks.contains(&QueueMark::Back) {
            hints.push(("b", "back"));
        }
        if marks.contains(&QueueMark::Done) {
            hints.push(("d", "done"));
        }
        if answerable(it) {
            hints.push(("a", "answer"));
        }
        if can_start_there(it) {
            hints.push(("n", "start there"));
        }
        if it.item.links.iter().take(9).any(|l| is_web(&l.target)) {
            hints.push(("1-9", "link"));
        }
    }
    hints.push(("esc", "close"));
    hints
}

/// One line of the item's text in the dialog.
#[derive(Clone, PartialEq)]
struct TextLine {
    text: String,
    tone: LabelTone,
    wrap: bool,
}

fn text_line(text: String, tone: LabelTone, wrap: bool) -> TextLine {
    TextLine { text, tone, wrap }
}

/// The lines under the dialog's head: lines (new ones marked), links, when it was posted, how it
/// ended, and what is in flight or refused.
fn item_lines(it: &ItemView, now: u64) -> Vec<TextLine> {
    let item = &it.item;
    let mut out = Vec::new();
    for (i, line) in item.lines.iter().enumerate() {
        if item.new_lines.contains(&i) {
            out.push(text_line(format!("new  {line}"), LabelTone::Warning, true));
        } else {
            out.push(text_line(line.clone(), LabelTone::Default, true));
        }
    }
    for text in link_lines(item) {
        out.push(text_line(text, LabelTone::Muted, false));
    }
    let mut meta = format!("posted {}", ago(item.posted_ms, now));
    if item.updates > 0 {
        meta.push_str(&format!(
            " · {} update{}, the last {}",
            item.updates,
            if item.updates == 1 { "" } else { "s" },
            ago(item.updated_ms, now)
        ));
    }
    if item.machine != it.hub_machine {
        meta.push_str(&format!(" · from {}", item.machine));
    }
    out.push(text_line(meta, LabelTone::Muted, false));
    if let Some(d) = item
        .default
        .as_ref()
        .filter(|_| item.kind == QueueKind::Decision)
    {
        out.push(text_line(format!("Default: {d}"), LabelTone::Muted, false));
    }
    if item.cleared_ms.is_some() {
        out.push(text_line(how(it), LabelTone::Muted, true));
    }
    if item.kind == QueueKind::Decision && item.cleared_ms.is_none() && !it.can_answer {
        out.push(text_line(no_answer_line(it), LabelTone::Muted, true));
    }
    if let Some(p) = it.pending {
        let text = if p == "answer" {
            "sending the answer…"
        } else {
            "sending…"
        };
        out.push(text_line(text.to_string(), LabelTone::Muted, false));
    }
    if let Some(r) = &it.refused {
        out.push(text_line(
            format!("Refused: {}", why(r)),
            LabelTone::Destructive,
            true,
        ));
    }
    out
}

/// The item's text in the dialog: its kind, project and machine, then its lines.
fn item_text(it: &ItemView) -> View {
    let lines = state(item_lines(it, hubs::now_ms()));
    let (kind, tone) = (kind_word(it.item.kind).to_string(), kind_tone(it.item.kind));
    let (project, machine) = (it.project_name.clone(), it.hub_machine.clone());
    view! {
        box {
            style: column_style(),
            box {
                style: hints_row(),
                Label { text: kind.clone(), tone: tone, style: bold() },
                Label { text: project.clone() },
                Label { text: machine.clone(), tone: LabelTone::Muted },
            },
            each i, l in lines.get() key = i {
                Label {
                    text: l.text.clone(),
                    tone: l.tone,
                    style: if l.wrap { wrapping() } else { Style::new() },
                }
            },
        }
    }
}

fn hints() -> View {
    fragment([
        view! { KeyHint { key: "enter".to_string(), label: "open".to_string() } },
        view! { KeyHint { key: "s".to_string(), label: "seen".to_string() } },
        view! { KeyHint { key: "b".to_string(), label: "back".to_string() } },
        view! { KeyHint { key: "d".to_string(), label: "done".to_string() } },
        view! { KeyHint { key: "esc".to_string(), label: "board".to_string() } },
        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
    ])
}

fn area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style
}

fn column_style() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Column);
    style
}

fn dialog_panel() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(76));
    style.min_height(Length::Cells(0));
    style
}

fn hints_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.gap(FlexGap::new(0, 2));
    style
}

fn actions_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.justify_content(tuidom::style::JustifyContent::SpaceBetween);
    style
}

fn wrapping() -> Style {
    let mut style = Style::new();
    style.text_wrap(TextWrap::Wrap);
    style
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{QueueItem, QueueProject};

    use super::*;

    fn item(kind: QueueKind) -> ItemView {
        ItemView {
            item: QueueItem {
                id: "q1".into(),
                project: QueueProject {
                    id: "p".into(),
                    name: "claude".into(),
                    path: "/w".into(),
                },
                key: "k".into(),
                kind,
                title: "Ship it?".into(),
                lines: Vec::new(),
                new_lines: Vec::new(),
                links: Vec::new(),
                default: None,
                options: Vec::new(),
                session_id: "s".into(),
                machine: "jupiter".into(),
                posted_ms: 0,
                updated_ms: 0,
                updates: 0,
                order_ms: 0,
                seen_ms: None,
                done_ms: None,
                done_by: None,
                answer: None,
                cleared_ms: None,
            },
            hub_id: "h".into(),
            hub_machine: "jupiter".into(),
            project_name: "claude".into(),
            can_answer: true,
            pending: None,
            refused: None,
        }
    }

    #[test]
    fn the_board_counts_items_to_review() {
        assert_eq!(review_text(0), "");
        assert_eq!(review_text(3), "3 to review");
        assert_eq!(tab_names(3, 0, 12), ["Unseen 3", "Open 0", "History 12"]);
    }

    #[test]
    fn kinds_have_a_word_and_a_tone() {
        assert_eq!(kind_word(QueueKind::Decision), "decision");
        assert_eq!(kind_tone(QueueKind::Problem), LabelTone::Destructive);
        assert_eq!(kind_tone(QueueKind::Decision), LabelTone::Warning);
        assert_eq!(kind_tone(QueueKind::Action), LabelTone::Default);
        assert_eq!(kind_tone(QueueKind::Done), LabelTone::Success);
    }

    #[test]
    fn refusals_read_in_words() {
        assert_eq!(
            why("refused: no_session"),
            "no session of that project is running on its machine"
        );
        assert_eq!(why("unknown_item"), "the hub no longer has that item");
        assert_eq!(why("odd"), "odd");
    }

    #[test]
    fn cells_follow_the_item_and_what_is_in_flight() {
        let mut it = item(QueueKind::Decision);
        let cells: Vec<String> = (0..5).map(|c| cell_text(&it, c, 180_000, 0)).collect();
        assert_eq!(cells, ["decision", "claude", "Ship it?", "jupiter", "3m"]);
        it.pending = Some("seen");
        assert_eq!(cell_text(&it, 4, 180_000, 0), "sending…");
        it.pending = None;
        it.refused = Some("refused: unknown_item".into());
        assert_eq!(
            cell_text(&it, 2, 0, 0),
            "Ship it?  ! the hub no longer has that item"
        );
    }

    #[test]
    fn history_rows_say_how_the_item_ended_and_when() {
        let mut it = item(QueueKind::Action);
        it.item.updated_ms = 0;
        it.item.cleared_ms = Some(120_000);
        assert_eq!(ended_text(&it), "seen");
        it.item.done_ms = Some(1);
        assert_eq!(ended_text(&it), "done");
        it.item.done_by = Some("alice".into());
        assert_eq!(ended_text(&it), "done by alice");
        it.item.answer = Some(claude_hub::protocol::QueueAnswer {
            text: "yes".into(),
            by: "phone".into(),
            at_ms: 1,
            session_id: None,
        });
        assert_eq!(ended_text(&it), "answered \"yes\"");
        let titles: Vec<String> = (0..3).map(|t| columns(t)[3].title.to_string()).collect();
        assert_eq!(titles, ["Machine", "Machine", "Ended"]);
        assert_eq!(cell_text(&it, 3, 0, 2), "answered \"yes\"");
        assert_eq!(cell_text(&it, 3, 0, 1), "jupiter");
        assert_eq!(cell_text(&it, 4, 300_000, 2), "3m");
        assert_eq!(cell_text(&it, 4, 300_000, 1), "5m");
    }

    #[test]
    fn links_are_numbered_and_only_web_ones_open() {
        use claude_hub::protocol::QueueLink;
        let mut it = item(QueueKind::Done);
        it.item.links = vec![
            QueueLink {
                label: Some("PR".into()),
                target: "https://example.org/1".into(),
            },
            QueueLink {
                label: None,
                target: "/tmp/notes.md".into(),
            },
        ];
        assert_eq!(
            link_lines(&it.item),
            ["1 PR  https://example.org/1", "2 /tmp/notes.md"]
        );
        assert!(is_web("HTTP://x.y"));
        assert!(!is_web("/tmp/notes.md"));
        assert!(dialog_hints(Some(&it), false).contains(&("1-9", "link")));
        it.item.links.remove(0);
        assert!(!dialog_hints(Some(&it), false).contains(&("1-9", "link")));
    }

    #[test]
    fn an_unanswerable_open_decision_can_start_a_session_there() {
        let mut it = item(QueueKind::Decision);
        assert!(!can_start_there(&it));
        it.can_answer = false;
        assert!(can_start_there(&it));
        assert!(dialog_hints(Some(&it), false).contains(&("n", "start there")));
        it.item.cleared_ms = Some(1);
        assert!(!can_start_there(&it));
    }

    #[test]
    fn the_marks_an_item_takes_follow_its_state() {
        let mut it = item(QueueKind::Action);
        assert_eq!(marks_of(&it), [QueueMark::Seen, QueueMark::Back]);
        it.item.seen_ms = Some(5);
        assert_eq!(marks_of(&it), [QueueMark::Done]);
        it.item.cleared_ms = Some(6);
        assert!(marks_of(&it).is_empty());
        let mut done = item(QueueKind::Done);
        done.item.seen_ms = Some(5);
        assert!(marks_of(&done).is_empty());
    }

    #[test]
    fn a_decision_takes_an_answer_while_its_project_is_live() {
        let mut it = item(QueueKind::Decision);
        assert!(answerable(&it));
        it.can_answer = false;
        assert!(!answerable(&it));
        it.can_answer = true;
        it.pending = Some("answer");
        assert!(!answerable(&it));
        assert!(!answerable(&item(QueueKind::Problem)));
    }

    #[test]
    fn the_answer_is_the_option_picked_or_the_other_text() {
        let options = vec!["yes".to_string(), "no".to_string()];
        assert_eq!(answer_text(&options, 1, "ignored"), Ok("no".to_string()));
        assert_eq!(
            answer_text(&options, 2, "  maybe "),
            Ok("maybe".to_string())
        );
        assert!(answer_text(&options, usize::MAX, "x").is_err());
        assert!(answer_text(&options, 2, " ").is_err());
        assert_eq!(answer_text(&[], 0, " free "), Ok("free".to_string()));
        assert_eq!(answer_text(&[], 0, ""), Err("Write an answer".to_string()));
        assert!(answer_text(&[], 0, &"x".repeat(4001)).is_err());
    }
}
