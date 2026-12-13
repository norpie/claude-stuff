//! The review queue: the items the lead posts for the user, merged over every hub, as the drawer's
//! Review tab. One list under the headings Unseen, Open and Earlier; Enter opens an item in place,
//! where it is marked or, for a decision, answered.

use std::sync::{Arc, Mutex};

use claude_hub::protocol::{QueueKind, QueueMark};
use claude_transcript::queue::ItemView;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{Color, EdgeInsets, FlexDirection, FlexGap, Length, Style};
use tuidom_components::{
    Button, ButtonProps, ButtonVariant, Fact, FactLine, FactLineProps, Label, LabelProps,
    LabelTone, List, ListProps, RadioGroup, RadioGroupProps, TextInput, TextInputProps,
};
use tuidom_ui::{
    Callback, NodeRef, Signal, View, derived, effect, fragment, node_ref, on_mount, state,
    untracked, view,
};
use unicode_width::UnicodeWidthStr;

use crate::drawer_ui::{empty, faint, fit, fit_facts, indented, line};
use crate::hubs::{self, Links, SharedSessions};
use crate::inbox_ui::age_text;
use crate::nav;
use crate::start_ui::Starter;
use crate::ui::muted;

/// `QueueOpened` goes out at most this often (the app's rule).
const OPENED_EVERY_MS: u64 = 60_000;

/// The board title's count of items not yet seen; empty when there are none.
pub fn review_text(unseen: usize) -> String {
    match unseen {
        0 => String::new(),
        n => format!("{n} to review"),
    }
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

/// Whether a link's target opens from the dialog.
pub fn is_web(target: &str) -> bool {
    let t = target.to_ascii_lowercase();
    t.starts_with("http://") || t.starts_with("https://")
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

/// Which row of an item (or heading) a list row is; with the item it keys a row, so the cursor
/// can follow it when rows come and go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Heading(&'static str),
    Title,
    Facts,
    Line(usize),
    Link(usize),
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowKey {
    /// The item's hub and id; none for a heading.
    pub item: Option<(String, String)>,
    pub part: Part,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Heading(&'static str),
    Title {
        unseen: bool,
        text: String,
        refusal: String,
    },
    Facts(Vec<Fact>),
    Text {
        text: String,
        tone: LabelTone,
    },
    Link(String),
    Hint(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaneRow {
    pub key: RowKey,
    pub content: Content,
}

/// `text` broken at spaces into lines of at most `width` cells (a longer word stays whole).
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match out.last_mut() {
            Some(line)
                if UnicodeWidthStr::width(line.as_str()) + 1 + UnicodeWidthStr::width(word)
                    <= width =>
            {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// The keys an open item takes now, as a hint line; empty when it takes none.
pub fn item_hint(it: &ItemView) -> String {
    let marks = marks_of(it);
    let mut keys = Vec::new();
    if marks.contains(&QueueMark::Seen) {
        keys.push("s seen");
    }
    if marks.contains(&QueueMark::Back) {
        keys.push("b back");
    }
    if marks.contains(&QueueMark::Done) {
        keys.push("d done");
    }
    if answerable(it) {
        keys.push("a answer");
    }
    if can_start_there(it) {
        keys.push("n start there");
    }
    keys.join("  ")
}

fn facts_of(it: &ItemView, section: usize, now_ms: u64) -> Vec<Fact> {
    let age = if it.pending.is_some() {
        "sending…".to_string()
    } else if section == 2 {
        age_text(it.item.cleared_ms.unwrap_or(it.item.updated_ms), now_ms)
    } else {
        age_text(it.item.updated_ms, now_ms)
    };
    vec![
        Fact::new(kind_word(it.item.kind)).tone(kind_tone(it.item.kind)),
        Fact::new(it.project_name.clone()),
        Fact::new(if section == 2 {
            ended_text(it)
        } else {
            it.hub_machine.clone()
        }),
        Fact::new(age),
    ]
}

/// The rows of the Review list: the headings Unseen, Open and Earlier (each left out when empty),
/// each item as a title and a fact line, and under the open item its text, links, how it stands
/// and the keys it takes. `width` is the list's width in cells.
pub fn build_rows(
    lists: &[Vec<ItemView>; 3],
    open: Option<&(String, String)>,
    error: &str,
    answering: bool,
    width: usize,
    now_ms: u64,
) -> Vec<PaneRow> {
    let room = width.saturating_sub(3).max(8);
    let inner = width.saturating_sub(5).max(8);
    let mut rows = Vec::new();
    let sections = [
        ("Unseen", &lists[0]),
        ("Open", &lists[1]),
        ("Earlier", &lists[2]),
    ];
    for (section, (name, items)) in sections.into_iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        rows.push(PaneRow {
            key: RowKey {
                item: None,
                part: Part::Heading(name),
            },
            content: Content::Heading(name),
        });
        for it in items {
            let id = (it.hub_id.clone(), it.item.id.clone());
            let key = |part| RowKey {
                item: Some(id.clone()),
                part,
            };
            let title = fit(&it.item.title, room - 2);
            let refusal = match &it.refused {
                Some(r) => {
                    let left = (room - 2).saturating_sub(UnicodeWidthStr::width(title.as_str()));
                    if left >= 4 {
                        fit(&format!("  ! {}", why(r)), left)
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            };
            rows.push(PaneRow {
                key: key(Part::Title),
                content: Content::Title {
                    unseen: is_unseen(it),
                    text: title,
                    refusal,
                },
            });
            rows.push(PaneRow {
                key: key(Part::Facts),
                content: Content::Facts(fit_facts(facts_of(it, section, now_ms), room - 2)),
            });
            if open != Some(&id) {
                continue;
            }
            let mut n = 0;
            let mut text = |rows: &mut Vec<PaneRow>, text: String, tone: LabelTone| {
                rows.push(PaneRow {
                    key: key(Part::Line(n)),
                    content: Content::Text { text, tone },
                });
                n += 1;
            };
            for (i, line) in it.item.lines.iter().enumerate() {
                if it.item.new_lines.contains(&i) {
                    for (k, piece) in wrap_text(line, inner.saturating_sub(5).max(4))
                        .into_iter()
                        .enumerate()
                    {
                        let lead = if k == 0 { "new  " } else { "     " };
                        text(&mut rows, format!("{lead}{piece}"), LabelTone::Warning);
                    }
                } else {
                    for piece in wrap_text(line, inner) {
                        text(&mut rows, fit(&piece, inner), LabelTone::Default);
                    }
                }
            }
            for (i, link) in it.item.links.iter().enumerate() {
                let label = match &link.label {
                    Some(l) => format!("→ {l}  {}", link.target),
                    None => format!("→ {}", link.target),
                };
                rows.push(PaneRow {
                    key: key(Part::Link(i)),
                    content: Content::Link(fit(&label, inner)),
                });
            }
            let item = &it.item;
            let mut meta = format!("posted {}", ago(item.posted_ms, now_ms));
            if item.updates > 0 {
                meta.push_str(&format!(
                    " · {} update{}, the last {}",
                    item.updates,
                    if item.updates == 1 { "" } else { "s" },
                    ago(item.updated_ms, now_ms)
                ));
            }
            if item.machine != it.hub_machine {
                meta.push_str(&format!(" · from {}", item.machine));
            }
            for piece in wrap_text(&meta, inner) {
                text(&mut rows, piece, LabelTone::Muted);
            }
            if let Some(d) = item
                .default
                .as_ref()
                .filter(|_| item.kind == QueueKind::Decision)
            {
                text(
                    &mut rows,
                    fit(&format!("Default: {d}"), inner),
                    LabelTone::Muted,
                );
            }
            if item.cleared_ms.is_some() {
                for piece in wrap_text(&how(it), inner) {
                    text(&mut rows, piece, LabelTone::Muted);
                }
            }
            if item.kind == QueueKind::Decision && item.cleared_ms.is_none() && !it.can_answer {
                for piece in wrap_text(&no_answer_line(it), inner) {
                    text(&mut rows, piece, LabelTone::Muted);
                }
            }
            if let Some(p) = it.pending {
                let line = if p == "answer" {
                    "sending the answer…"
                } else {
                    "sending…"
                };
                text(&mut rows, line.to_string(), LabelTone::Muted);
            }
            if let Some(r) = &it.refused {
                for piece in wrap_text(&format!("Refused: {}", why(r)), inner) {
                    text(&mut rows, piece, LabelTone::Destructive);
                }
            }
            if !error.is_empty() && !answering {
                for piece in wrap_text(error, inner) {
                    text(&mut rows, piece, LabelTone::Destructive);
                }
            }
            let hint = item_hint(it);
            if !hint.is_empty() && !answering {
                rows.push(PaneRow {
                    key: key(Part::Hint),
                    content: Content::Hint(fit(&hint, inner)),
                });
            }
        }
    }
    rows
}

#[derive(Clone)]
pub struct Queue {
    sessions: SharedSessions,
    links: Links,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    wrap: NodeRef,
    /// The item that is open in place, by hub and id.
    item: Signal<Option<(String, String)>>,
    answering: Signal<bool>,
    choice: Signal<usize>,
    other: Signal<String>,
    error: Signal<String>,
    /// The row the cursor is on, to keep it there when rows come and go.
    cursor: Arc<Mutex<Option<RowKey>>>,
    opened_sent: Arc<Mutex<Option<u64>>>,
    starter: Arc<Mutex<Option<Starter>>>,
}

impl Queue {
    pub fn new(sessions: SharedSessions, links: Links) -> Queue {
        Queue {
            sessions,
            links,
            open: state(false),
            selected: state(0),
            wrap: node_ref(),
            item: state(None),
            answering: state(false),
            choice: state(usize::MAX),
            other: state(String::new()),
            error: state(String::new()),
            cursor: Arc::new(Mutex::new(None)),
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

    /// Whether the answer form is up (not tracked).
    pub fn form_open(&self) -> bool {
        untracked(|| self.answering.get())
    }

    /// Whether the answer form is up (tracked).
    pub fn answering_now(&self) -> bool {
        self.answering.get()
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.close_item();
        *self.cursor.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.open.set(true);
        self.queue_opened(hubs::now_ms());
    }

    /// Opens the queue with the item open in place and its title selected.
    pub fn show_item(&self, hub_id: &str, item_id: &str) {
        self.show();
        let id = (hub_id.to_string(), item_id.to_string());
        let Some(it) = untracked(|| self.find(&id)) else {
            return;
        };
        self.open_item(&it, false);
        let rows = untracked(|| self.rows_now(56));
        let at = rows
            .iter()
            .position(|r| r.key.item.as_ref() == Some(&id) && r.key.part == Part::Title);
        if let Some(at) = at {
            self.selected.set(at);
            *self.cursor.lock().unwrap_or_else(|e| e.into_inner()) = Some(rows[at].key.clone());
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

    fn rows_now(&self, width: usize) -> Vec<PaneRow> {
        build_rows(
            &self.lists(),
            self.item.get().as_ref(),
            &self.error.get(),
            self.answering.get(),
            width,
            hubs::now_ms(),
        )
    }

    fn find(&self, id: &(String, String)) -> Option<ItemView> {
        self.lists()
            .into_iter()
            .flatten()
            .find(|it| it.hub_id == id.0 && it.item.id == id.1)
    }

    fn current(&self) -> Option<ItemView> {
        let id = self.item.get()?;
        self.find(&id)
    }

    /// The item of the row the cursor is on.
    fn selected_item(&self) -> Option<ItemView> {
        untracked(|| {
            let rows = self.rows_now(56);
            let id = rows.get(self.selected.get())?.key.item.clone()?;
            self.find(&id)
        })
    }

    fn close_item(&self) {
        self.item.set(None);
        self.answering.set(false);
        self.error.set(String::new());
    }

    /// Opens `it` in place; `answer` starts the answer form when it takes one.
    fn open_item(&self, it: &ItemView, answer: bool) {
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
        self.answering.set(answer && answerable(it));
    }

    /// Enter on a row: a title or fact line opens or closes its item, a web link opens.
    fn activate_row(&self, row: &PaneRow) {
        let Some(id) = row.key.item.clone() else {
            return;
        };
        match row.key.part {
            Part::Title | Part::Facts => {
                if untracked(|| self.item.get()).as_ref() == Some(&id) {
                    self.close_item();
                } else if let Some(it) = untracked(|| self.find(&id)) {
                    self.open_item(&it, false);
                }
            }
            Part::Link(i) => {
                let target = untracked(|| self.find(&id))
                    .and_then(|it| it.item.links.get(i).map(|l| l.target.clone()));
                if let Some(target) = target.filter(|t| is_web(t))
                    && let Err(e) = open_url(&target)
                {
                    self.error.set(format!("Couldn't open the link ({e})"));
                }
            }
            _ => {}
        }
    }

    /// Marks the item. The error line says when the hub's connection is gone.
    fn mark(&self, it: &ItemView, mark: QueueMark) {
        let msg = self.sessions.change(|s| {
            (
                true,
                s.queue_mark(&it.hub_id, &it.item.id, mark, hubs::now_ms()),
            )
        });
        if !self.links.send(&it.hub_id, msg) {
            self.open_item_error(it, "The hub isn't connected");
        }
    }

    /// Shows `text` as the error of `it`, which opens if it isn't.
    fn open_item_error(&self, it: &ItemView, text: &str) {
        if untracked(|| self.item.get()).as_ref() != Some(&(it.hub_id.clone(), it.item.id.clone()))
        {
            self.item.set(Some((it.hub_id.clone(), it.item.id.clone())));
        }
        self.error.set(text.to_string());
    }

    fn send_answer(&self) {
        let Some(it) = untracked(|| self.current()) else {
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
            nav::focus_wrapped(self.wrap);
        } else {
            self.error.set("The hub isn't connected".to_string());
        }
    }

    /// Leaves the answer form and closes its item.
    fn leave_form(&self) {
        self.close_item();
        nav::focus_wrapped(self.wrap);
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

    /// The keys the list leaves to the tab (it takes the arrows, Page keys and Enter), and the
    /// answer form's.
    pub fn key(&self, key: &KeyEvent) -> bool {
        if self.form_open() {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
                self.send_answer();
            } else if key.modifiers.is_empty() && key.code == KeyCode::Esc {
                self.leave_form();
            }
            return true;
        }
        if !key.modifiers.is_empty() {
            return false;
        }
        let Some(it) = self.selected_item() else {
            return false;
        };
        match key.code {
            KeyCode::Char('a') if answerable(&it) => {
                self.open_item(&it, true);
                true
            }
            KeyCode::Char('n') if can_start_there(&it) => {
                let starter = self
                    .starter
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                match starter {
                    Some(starter) => {
                        self.close_item();
                        self.open.set(false);
                        starter.begin_in(&it.hub_id, &it.item.project.path);
                        true
                    }
                    None => false,
                }
            }
            code => self.mark_key(&it, code),
        }
    }

    /// The review list with its answer form, or the empty line.
    pub fn pane(&self) -> View {
        let this = self.clone();
        let width = state(56u16);
        let rows = derived({
            let this = this.clone();
            move || {
                build_rows(
                    &this.lists(),
                    this.item.get().as_ref(),
                    &this.error.get(),
                    this.answering.get(),
                    usize::from(width.get()),
                    hubs::now_ms(),
                )
            }
        });
        let count = derived(move || rows.get().len());
        let selected = self.selected;
        let wrap = self.wrap;
        {
            let cursor = Arc::clone(&self.cursor);
            effect(move || {
                let rows = rows.get();
                let mut cursor = cursor.lock().unwrap_or_else(|e| e.into_inner());
                let found = match cursor.as_ref() {
                    Some(k) => rows.iter().position(|r| &r.key == k),
                    None => rows.iter().position(|r| r.key.part == Part::Title),
                };
                match found {
                    Some(at) => {
                        if untracked(|| selected.get()) != at {
                            selected.set(at);
                        }
                        *cursor = Some(rows[at].key.clone());
                    }
                    None if !rows.is_empty() => {
                        let at = untracked(|| selected.get()).min(rows.len() - 1);
                        *cursor = Some(rows[at].key.clone());
                    }
                    None => {}
                }
            });
        }
        {
            let cursor = Arc::clone(&self.cursor);
            effect(move || {
                let at = selected.get();
                if let Some(row) = untracked(|| rows.get()).get(at) {
                    *cursor.lock().unwrap_or_else(|e| e.into_inner()) = Some(row.key.clone());
                }
            });
        }
        let host = state(Some(this.clone()));
        let form_options = derived({
            let this = this.clone();
            move || {
                if this.answering.get() {
                    this.current().map(|it| it.item.options)
                } else {
                    None
                }
            }
        });
        let list = move || {
            on_mount(move || nav::focus_wrapped(wrap));
            let render = Callback::new(move |at: usize| -> View {
                match rows.get().get(at) {
                    Some(row) => row_view(&row.content),
                    None => view! { box {} },
                }
            });
            let activate = Callback::new(move |at: usize| {
                let row = untracked(|| rows.get()).get(at).cloned();
                if let Some(row) = row {
                    host.get()
                        .expect("the queue handle is set")
                        .activate_row(&row);
                }
            });
            view! {
                box {
                    ref: wrap,
                    style: area(),
                    on_size_change: move |ev| width.set(ev.width),
                    List {
                        count: count.get(),
                        selected: selected,
                        render: render,
                        on_activate: activate,
                        row_height: 1,
                        style: area(),
                    },
                }
            }
        };
        let has_rows = derived(move || count.get() > 0);
        view! {
            box {
                style: area(),
                match has_rows.get() {
                    true => { list() },
                    false => { empty("Nothing to review", "R") },
                },
                match form_options.get() {
                    Some(options) => { host.get().expect("the queue handle is set").answer_form(options.clone()) },
                    None => { fragment(Vec::new()) },
                },
            }
        }
    }

    /// The options as a group of radio rows, `Other` last, with a text field under it.
    fn answer_form(&self, options: Vec<String>) -> View {
        let choice = self.choice;
        let other = self.other;
        let error = self.error;
        let with_options = !options.is_empty();
        let n = options.len();
        let mut rows = options;
        rows.push("Other".to_string());
        let show_text = derived(move || !with_options || choice.get() == n);
        let radio = state(rows);
        let wrapper = node_ref();
        on_mount(move || {
            if let (Some(doc), Some(node)) = (wrapper.document(), wrapper.node()) {
                nav::focus_in(&doc, node);
            }
        });
        let host = state(Some(self.clone()));
        view! {
            box {
                ref: wrapper,
                style: form_style(),
                on_key_press: move |ev| {
                    let this = host.get().expect("the queue handle is set");
                    if ev.code == KeyCode::Esc {
                        ev.prevent_default();
                        ev.stop_propagation();
                        this.leave_form();
                    } else if ev.code == KeyCode::Char('s')
                        && ev.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        ev.prevent_default();
                        ev.stop_propagation();
                        this.send_answer();
                    }
                },
                if with_options {
                    RadioGroup { options: radio.get(), selected: choice },
                },
                if show_text.get() {
                    TextInput {
                        value: other,
                        placeholder: "Your answer".to_string(),
                        on_submit: move |()| host.get().expect("the queue handle is set").send_answer(),
                    }
                },
                if !error.get().is_empty() {
                    Label { text: error.get(), tone: LabelTone::Destructive }
                },
                box {
                    style: hints_row(),
                    Button {
                        label: "Cancel".to_string(),
                        variant: ButtonVariant::Secondary,
                        on_press: move |_| host.get().expect("the queue handle is set").leave_form(),
                    },
                    Button {
                        label: "Send".to_string(),
                        on_press: move |_| host.get().expect("the queue handle is set").send_answer(),
                    },
                },
            }
        }
    }
}

fn colored(variable: &str) -> Style {
    let mut style = Style::new();
    style.color(Color::var(variable));
    style
}

fn title_row(unseen: bool, title: String, refusal: String) -> View {
    let refusal = state(refusal);
    view! {
        box {
            style: line(),
            if unseen {
                text("● ") { style: colored("--warning") },
            },
            if !unseen {
                text("  "),
            },
            text(title.clone()),
            if !refusal.get().is_empty() {
                text(refusal.get()) { style: colored("--destructive") },
            },
        }
    }
}

/// One row of the list.
fn row_view(content: &Content) -> View {
    match content.clone() {
        Content::Heading(name) => {
            let mut style = muted();
            style.bold(true);
            view! { box { style: line(), text(name) { style: style.clone() } } }
        }
        Content::Title {
            unseen,
            text: title,
            refusal,
        } => title_row(unseen, title, refusal),
        Content::Facts(facts) => view! {
            box { style: indented(), FactLine { facts: facts.clone() } }
        },
        Content::Text { text: body, tone } => view! {
            box { style: indented(), Label { text: body.clone(), tone: tone } }
        },
        Content::Link(body) => view! {
            box { style: indented(), text(body.clone()) }
        },
        Content::Hint(body) => view! {
            box { style: indented(), text(body.clone()) { style: faint() } }
        },
    }
}

fn area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style
}

fn form_style() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Column);
    style.flex_shrink(0.0);
    style.padding(EdgeInsets::new(1, 0, 0, 2));
    style
}

fn hints_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.gap(FlexGap::new(0, 2));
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

    fn keys(rows: &[PaneRow]) -> Vec<Part> {
        rows.iter().map(|r| r.key.part.clone()).collect()
    }

    fn lists(
        unseen: Vec<ItemView>,
        open: Vec<ItemView>,
        history: Vec<ItemView>,
    ) -> [Vec<ItemView>; 3] {
        [unseen, open, history]
    }

    #[test]
    fn the_list_has_a_heading_for_each_group_that_holds_items() {
        let rows = build_rows(
            &lists(
                vec![item(QueueKind::Done)],
                Vec::new(),
                vec![item(QueueKind::Done)],
            ),
            None,
            "",
            false,
            56,
            0,
        );
        assert_eq!(
            keys(&rows),
            [
                Part::Heading("Unseen"),
                Part::Title,
                Part::Facts,
                Part::Heading("Earlier"),
                Part::Title,
                Part::Facts
            ]
        );
        assert!(
            build_rows(
                &lists(Vec::new(), Vec::new(), Vec::new()),
                None,
                "",
                false,
                56,
                0
            )
            .is_empty()
        );
    }

    #[test]
    fn a_title_row_marks_the_unseen_and_says_what_a_refusal_was() {
        let mut it = item(QueueKind::Decision);
        it.refused = Some("refused: unknown_item".into());
        let rows = build_rows(
            &lists(vec![it.clone()], Vec::new(), Vec::new()),
            None,
            "",
            false,
            80,
            0,
        );
        assert_eq!(
            rows[1].content,
            Content::Title {
                unseen: true,
                text: "Ship it?".into(),
                refusal: "  ! the hub no longer has that item".into()
            }
        );
        it.item.seen_ms = Some(1);
        let rows = build_rows(
            &lists(Vec::new(), vec![it], Vec::new()),
            None,
            "",
            false,
            80,
            0,
        );
        assert!(matches!(
            rows[1].content,
            Content::Title { unseen: false, .. }
        ));
    }

    #[test]
    fn a_fact_line_has_the_kind_project_machine_and_age_or_how_it_ended() {
        let texts = |rows: &[PaneRow]| match &rows[2].content {
            Content::Facts(f) => f.iter().map(|f| f.text.clone()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        let mut it = item(QueueKind::Decision);
        let rows = build_rows(
            &lists(vec![it.clone()], Vec::new(), Vec::new()),
            None,
            "",
            false,
            80,
            180_000,
        );
        assert_eq!(texts(&rows), ["decision", "claude", "jupiter", "3m"]);
        it.pending = Some("seen");
        let rows = build_rows(
            &lists(vec![it.clone()], Vec::new(), Vec::new()),
            None,
            "",
            false,
            80,
            180_000,
        );
        assert_eq!(texts(&rows)[3], "sending…");
        it.pending = None;
        it.item.cleared_ms = Some(120_000);
        it.item.done_ms = Some(1);
        let rows = build_rows(
            &lists(Vec::new(), Vec::new(), vec![it]),
            None,
            "",
            false,
            80,
            300_000,
        );
        assert_eq!(texts(&rows), ["decision", "claude", "done", "3m"]);
    }

    #[test]
    fn the_open_item_adds_its_text_links_how_it_stands_and_its_keys() {
        use claude_hub::protocol::QueueLink;
        let mut it = item(QueueKind::Decision);
        it.item.lines = vec![
            "first line of the text that is long".into(),
            "second".into(),
        ];
        it.item.new_lines = vec![1];
        it.item.default = Some("yes".into());
        it.item.links = vec![QueueLink {
            label: Some("PR".into()),
            target: "https://example.org/1".into(),
        }];
        let id = (it.hub_id.clone(), it.item.id.clone());
        let rows = build_rows(
            &lists(vec![it], Vec::new(), Vec::new()),
            Some(&id),
            "",
            false,
            24,
            0,
        );
        let texts: Vec<String> = rows
            .iter()
            .filter_map(|r| match &r.content {
                Content::Text { text, .. } | Content::Link(text) | Content::Hint(text) => {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts[0], "first line of the");
        assert_eq!(texts[1], "text that is long");
        assert_eq!(texts[2], "new  second");
        assert_eq!(texts[3], "→ PR  https://exam…");
        assert!(
            texts.iter().any(|t| t.starts_with("posted now")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Default: yes"), "{texts:?}");
        assert!(texts.last().unwrap().starts_with("s seen"), "{texts:?}");
        assert!(keys(&rows).contains(&Part::Link(0)));
    }

    #[test]
    fn an_error_shows_under_the_open_item_unless_the_form_is_up() {
        let it = item(QueueKind::Done);
        let id = (it.hub_id.clone(), it.item.id.clone());
        let has_error = |answering| {
            build_rows(&lists(vec![it.clone()], Vec::new(), Vec::new()), Some(&id), "boom", answering, 56, 0)
                .iter()
                .any(|r| matches!(&r.content, Content::Text { text, tone } if text == "boom" && *tone == LabelTone::Destructive))
        };
        assert!(has_error(false));
        assert!(!has_error(true));
    }

    #[test]
    fn text_wraps_at_spaces() {
        assert_eq!(wrap_text("aaa bbb ccc", 7), ["aaa bbb", "ccc"]);
        assert_eq!(wrap_text("", 7), [""]);
        assert_eq!(wrap_text("abcdefghij k", 4), ["abcdefghij", "k"]);
    }

    #[test]
    fn history_items_say_how_they_ended() {
        let mut it = item(QueueKind::Action);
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
    }

    #[test]
    fn only_web_links_open_and_an_unanswerable_decision_can_start_a_session_there() {
        assert!(is_web("HTTP://x.y"));
        assert!(!is_web("/tmp/notes.md"));
        let mut it = item(QueueKind::Decision);
        assert!(!can_start_there(&it));
        it.can_answer = false;
        assert!(can_start_there(&it));
        assert!(item_hint(&it).ends_with("n start there"));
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
