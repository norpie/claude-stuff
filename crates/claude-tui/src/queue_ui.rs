//! The review queue: the items the lead posts for the user, merged over every hub, as the drawer's
//! Review tab. One list under the headings Unseen, Open and Earlier; Enter opens an item in place,
//! where it is marked or, for a decision, answered.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{Answers, Question, QuestionOption, QueueKind, QueueMark};
use claude_transcript::queue::ItemView;
use claude_transcript::starts::Want;
use tuidom::event::{KeyCode, KeyEvent};

use tuidom_components::{
    Fact, FactLine, FactLineProps, Label, LabelProps, LabelTone, List, ListProps,
};
use tuidom_ui::{
    Callback, NodeRef, Signal, View, derived, effect, fragment, node_ref, on_mount, state,
    untracked, view,
};
use unicode_width::UnicodeWidthStr;

use crate::answer::AnswerForm;
use crate::downloads::{self, Download, Step};
use crate::drawer_ui::{fit, fit_facts};
use crate::hubs::{self, Links, SharedSessions};
use crate::images::human_size;
use crate::inbox_ui::age_text;
use crate::nav;
use crate::question_ui::{QuestionCard, QuestionCardProps};
use crate::requests::Reply;
use crate::start_ui::Starter;
use crate::style::{destructive, empty, faint, group, grow, indented, muted, row, warning};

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
    File(usize),
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowKey {
    /// The item's hub and id; none for a heading.
    pub item: Option<(String, String)>,
    pub part: Part,
}

/// The keys of the rows as last shown, and a row that went missing with the index the selection
/// was left on.
#[derive(Default)]
struct Cursor {
    shown: Vec<RowKey>,
    lost: Option<(RowKey, usize)>,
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
    if can_start_there(it) {
        keys.push("n start there");
    }
    match it.item.files.len() {
        0 => {}
        1 => keys.push("f download"),
        _ => keys.push("f  1-9 download"),
    }
    keys.join("  ")
}

/// How a file's download stands, shown at the end of its row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Saving(u8),
    /// The shown path, and why the opener failed, if it did.
    Saved(String, Option<String>),
    Failed(String),
}

impl FileState {
    fn text(&self) -> String {
        match self {
            FileState::Saving(p) => format!("saving {p}%"),
            FileState::Saved(path, None) => format!("saved {path}"),
            FileState::Saved(path, Some(e)) => format!("saved {path}, couldn't open it ({e})"),
            FileState::Failed(e) => format!("failed: {e}"),
        }
    }

    fn tone(&self) -> LabelTone {
        match self {
            FileState::Saving(_) => LabelTone::Muted,
            FileState::Saved(_, None) => LabelTone::Success,
            FileState::Saved(_, Some(_)) | FileState::Failed(_) => LabelTone::Destructive,
        }
    }
}

/// The downloads' states, by hub, item and the file's id.
pub type FileStates = HashMap<(String, String, String), FileState>;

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
    width: usize,
    now_ms: u64,
) -> Vec<PaneRow> {
    build_rows_with(lists, open, error, width, now_ms, &FileStates::new())
}

/// `build_rows` with the state of the downloads, which the file rows end with.
pub fn build_rows_with(
    lists: &[Vec<ItemView>; 3],
    open: Option<&(String, String)>,
    error: &str,
    width: usize,
    now_ms: u64,
    states: &FileStates,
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
            for (i, file) in it.item.files.iter().enumerate() {
                let mut head = format!(
                    "file {}: {} · {}",
                    i + 1,
                    file.name,
                    human_size(usize::try_from(file.size).unwrap_or(usize::MAX))
                );
                if let Some(l) = &file.label {
                    head.push_str(&format!("  ({l})"));
                }
                let state = states.get(&(id.0.clone(), id.1.clone(), file.id.clone()));
                let (tail, tone) = match state {
                    Some(s) => (format!("  {}", s.text()), s.tone()),
                    None => (String::new(), LabelTone::Default),
                };
                let left = inner.saturating_sub(UnicodeWidthStr::width(tail.as_str()));
                let text = if tail.is_empty() {
                    fit(&head, inner)
                } else if left >= 12 {
                    format!("{}{tail}", fit(&head, left))
                } else {
                    fit(&format!("{head}{tail}"), inner)
                };
                rows.push(PaneRow {
                    key: key(Part::File(i)),
                    content: Content::Text { text, tone },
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
            if !error.is_empty() && !answerable(it) {
                for piece in wrap_text(error, inner) {
                    text(&mut rows, piece, LabelTone::Destructive);
                }
            }
            let hint = item_hint(it);
            if !hint.is_empty() {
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
    error: Signal<String>,
    /// Whether the answer card holds the keys.
    card_focused: Signal<bool>,
    /// Set when the user opens a decision, so its card takes the keys as it mounts.
    want_card: Arc<Mutex<bool>>,
    /// The picks of each decision's card, kept while the item closes and reopens.
    forms: Arc<Mutex<HashMap<(String, String), AnswerForm>>>,
    /// What keeps the selection on its row when rows come and go.
    cursor: Arc<Mutex<Cursor>>,
    /// The list's width, which the wrapping of an open item's lines, and so the rows, follow.
    width: Signal<u16>,
    opened_sent: Arc<Mutex<Option<u64>>>,
    starter: Arc<Mutex<Option<Starter>>>,
    downloads: Arc<Mutex<HashMap<DownloadKey, Saving>>>,
    /// Bumped when a download's state changes, which the rows follow.
    downloads_rev: Signal<u64>,
    downloads_count: Arc<std::sync::atomic::AtomicU64>,
}

type DownloadKey = (String, String, String);

enum Saving {
    Running(Download),
    Ended(FileState),
}

impl Queue {
    pub fn new(sessions: SharedSessions, links: Links) -> Queue {
        let queue = Queue {
            sessions,
            links,
            open: state(false),
            selected: state(0),
            wrap: node_ref(),
            item: state(None),
            error: state(String::new()),
            card_focused: state(false),
            want_card: Arc::new(Mutex::new(false)),
            forms: Arc::new(Mutex::new(HashMap::new())),
            cursor: Arc::new(Mutex::new(Cursor::default())),
            width: state(56),
            opened_sent: Arc::new(Mutex::new(None)),
            starter: Arc::new(Mutex::new(None)),
            downloads: Arc::new(Mutex::new(HashMap::new())),
            downloads_rev: state(0),
            downloads_count: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        };
        let driven = queue.clone();
        effect(move || driven.drive_downloads());
        queue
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

    /// Whether the answer card holds the keys (not tracked).
    pub fn form_open(&self) -> bool {
        untracked(|| self.card_focused.get())
    }

    /// Whether the answer card holds the keys (tracked).
    pub fn answering_now(&self) -> bool {
        self.card_focused.get()
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.close_item();
        *self.cursor.lock().unwrap_or_else(|e| e.into_inner()) = Cursor::default();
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
        self.open_item(&it);
        let rows = untracked(|| self.rows_now(usize::from(self.width.get())));
        let at = rows
            .iter()
            .position(|r| r.key.item.as_ref() == Some(&id) && r.key.part == Part::Title);
        if let Some(at) = at {
            self.selected.set(at);
            self.cursor.lock().unwrap_or_else(|e| e.into_inner()).lost =
                Some((rows[at].key.clone(), at));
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
        build_rows_with(
            &self.lists(),
            self.item.get().as_ref(),
            &self.error.get(),
            width,
            hubs::now_ms(),
            &self.file_states(),
        )
    }

    /// The downloads' states (tracked).
    fn file_states(&self) -> FileStates {
        self.downloads_rev.get();
        self.downloads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(k, v)| {
                let state = match v {
                    Saving::Running(d) => FileState::Saving(d.percent()),
                    Saving::Ended(s) => s.clone(),
                };
                (k.clone(), state)
            })
            .collect()
    }

    fn bump_downloads(&self) {
        let n = self
            .downloads_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        self.downloads_rev.set(n);
    }

    /// Starts saving file `index` of the item `id`; a download of that file already running is
    /// left alone.
    fn start_download(&self, id: &(String, String), index: usize) {
        let Some(it) = untracked(|| self.find(id)) else {
            return;
        };
        let Some(file) = it.item.files.get(index) else {
            return;
        };
        let key = (id.0.clone(), id.1.clone(), file.id.clone());
        if matches!(
            self.downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&key),
            Some(Saving::Running(_))
        ) {
            return;
        }
        let ended = |reason: String| Saving::Ended(FileState::Failed(reason));
        let saving = match downloads::download_dir() {
            None => ended("no downloads folder (set CLAUDE_TUI_DOWNLOADS)".into()),
            Some(dir) => match std::fs::create_dir_all(&dir) {
                Err(e) => ended(format!("couldn't make {} ({e})", dir.display())),
                Ok(()) => {
                    let target = downloads::unique_path(&dir, &downloads::safe_name(&file.name));
                    let download = Download::new(&id.0, &id.1, index as u32, file, target);
                    self.ask(&id.0, download.want());
                    Saving::Running(download)
                }
            },
        };
        self.downloads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, saving);
        self.bump_downloads();
        // The first reply may have come before the download was in the map.
        self.drive_downloads();
    }

    fn ask(&self, hub: &str, want: Want) {
        let msg = self
            .sessions
            .change(|s| (false, s.ask(hub, want, hubs::now_ms(), None)));
        if let Some(msg) = msg {
            self.links.send(hub, msg);
        }
    }

    /// Moves each running download on by the reply to its last request.
    fn drive_downloads(&self) {
        self.sessions.revision().get();
        let mut ended: Vec<(DownloadKey, FileState)> = Vec::new();
        let mut moved = false;
        {
            let mut all = self.downloads.lock().unwrap_or_else(|e| e.into_inner());
            for (key, saving) in all.iter_mut() {
                let Saving::Running(d) = saving else {
                    continue;
                };
                let reply = self
                    .sessions
                    .read(|s| s.request(&d.hub, &d.want()).cloned());
                let step = match reply {
                    Some(Reply::Answered(msg)) => match *msg {
                        claude_hub::protocol::ServerMsg::QueueFile(c) => d.take(&c),
                        _ => continue,
                    },
                    Some(Reply::Failed(reason)) => {
                        d.abandon();
                        Step::Failed(downloads::failure(&reason))
                    }
                    _ => continue,
                };
                moved = true;
                match step {
                    // Asked before the lock goes, so another run can't read the stale reply of a
                    // want asked for before.
                    Step::Next(want) => self.ask(&d.hub, want),
                    Step::Failed(reason) => ended.push((key.clone(), FileState::Failed(reason))),
                    Step::Done(path) => {
                        let shown = downloads::tilde(&path);
                        let opened = open_url(&path.display().to_string()).err();
                        ended.push((key.clone(), FileState::Saved(shown, opened)));
                    }
                }
            }
            for (key, state) in ended {
                all.insert(key, Saving::Ended(state));
            }
        }
        if moved {
            self.bump_downloads();
        }
    }

    fn find(&self, id: &(String, String)) -> Option<ItemView> {
        self.lists()
            .into_iter()
            .flatten()
            .find(|it| it.hub_id == id.0 && it.item.id == id.1)
    }

    /// The item of the row the cursor is on.
    fn selected_item(&self) -> Option<ItemView> {
        untracked(|| {
            let rows = self.rows_now(usize::from(self.width.get()));
            let id = rows.get(self.selected.get())?.key.item.clone()?;
            self.find(&id)
        })
    }

    fn close_item(&self) {
        self.item.set(None);
        self.card_focused.set(false);
        self.error.set(String::new());
    }

    /// Opens `it` in place.
    fn open_item(&self, it: &ItemView) {
        self.item.set(Some((it.hub_id.clone(), it.item.id.clone())));
        self.error.set(String::new());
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
                    *self.want_card.lock().unwrap_or_else(|e| e.into_inner()) = answerable(&it);
                    self.open_item(&it);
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
            Part::File(i) => self.start_download(&id, i),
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

    /// Sends the card's answer for the decision `id`.
    fn send_answers(&self, id: &(String, String), answers: Answers) {
        let Some(it) = untracked(|| self.find(id)) else {
            return;
        };
        if !answerable(&it) {
            return;
        }
        let text = answers.into_values().next().unwrap_or_default();
        if text.chars().count() > 4000 {
            self.error.set(why("bad_answer"));
            return;
        }
        let msg = self
            .sessions
            .change(|s| (true, s.queue_answer(&it.hub_id, &it.item.id, &text)));
        if self.links.send(&it.hub_id, msg) {
            self.error.set(String::new());
            self.card_focused.set(false);
            self.forms
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
            nav::focus_wrapped(self.wrap);
        } else {
            self.error.set("The hub isn't connected".to_string());
        }
    }

    /// Esc on the card: closes its item.
    fn leave_card(&self) {
        self.close_item();
        nav::focus_wrapped(self.wrap);
    }

    fn is_open_item(&self, it: &ItemView) -> bool {
        untracked(|| self.item.get()) == Some((it.hub_id.clone(), it.item.id.clone()))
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

    /// The keys the list leaves to the tab (it takes the arrows, Page keys and Enter). While the
    /// card holds the keys, what it lets through is dropped here.
    pub fn key(&self, key: &KeyEvent) -> bool {
        if self.form_open() {
            return true;
        }
        if !key.modifiers.is_empty() {
            return false;
        }
        let Some(it) = self.selected_item() else {
            return false;
        };
        match key.code {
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
            KeyCode::Char(c @ ('f' | '1'..='9')) if self.is_open_item(&it) => {
                let index = if c == 'f' {
                    0
                } else {
                    c as usize - '1' as usize
                };
                if index >= it.item.files.len() {
                    return false;
                }
                self.start_download(&(it.hub_id.clone(), it.item.id.clone()), index);
                true
            }
            code => self.mark_key(&it, code),
        }
    }

    /// The review list with a decision's answer card, or the empty line.
    pub fn pane(&self) -> View {
        let this = self.clone();
        let width = self.width;
        let rows = derived({
            let this = this.clone();
            move || {
                build_rows_with(
                    &this.lists(),
                    this.item.get().as_ref(),
                    &this.error.get(),
                    usize::from(width.get()),
                    hubs::now_ms(),
                    &this.file_states(),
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
                let at = untracked(|| selected.get());
                let mut cursor = cursor.lock().unwrap_or_else(|e| e.into_inner());
                // The row under the selection before this change, unless a row that went missing
                // is still awaited at the index the selection was left on.
                let want = match cursor.lost.take() {
                    Some((key, lost_at)) if lost_at == at => Some(key),
                    _ => cursor.shown.get(at).cloned(),
                };
                let found = match &want {
                    Some(k) => rows.iter().position(|r| &r.key == k),
                    None => rows.iter().position(|r| r.key.part == Part::Title),
                };
                match found {
                    Some(to) if to != at => selected.set(to),
                    Some(_) => {}
                    // A row can be missing for a moment while a mark goes through, so its key is
                    // kept for when it comes back rather than moved to whatever row now sits at
                    // the index.
                    None => {
                        let to = at.min(rows.len().saturating_sub(1));
                        if to != at {
                            selected.set(to);
                        }
                        cursor.lost = want.map(|k| (k, to));
                    }
                }
                cursor.shown = rows.iter().map(|r| r.key.clone()).collect();
            });
        }
        let host = state(Some(this.clone()));
        let card_id = derived({
            let this = this.clone();
            move || {
                let id = this.item.get()?;
                this.find(&id).filter(answerable).map(|_| id)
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
                    style: grow(),
                    on_size_change: move |ev| width.set(ev.width),
                    List {
                        count: count.get(),
                        selected: selected,
                        render: render,
                        on_activate: activate,
                        row_height: 1,
                        style: grow(),
                    },
                }
            }
        };
        let has_rows = derived(move || count.get() > 0);
        view! {
            box {
                style: grow(),
                match has_rows.get() {
                    true => { list() },
                    false => { empty("Nothing to review", None) },
                },
                each _, id in card_id.get().into_iter().collect::<Vec<_>>() key = id.clone() {
                    { host.get().expect("the queue handle is set").card_view(&id) }
                },
            }
        }
    }

    /// The answer card for the decision `id`, with its picks kept while the item closes.
    fn card_view(&self, id: &(String, String)) -> View {
        let grab = std::mem::take(&mut *self.want_card.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(it) = untracked(|| self.find(id)) else {
            return fragment(Vec::new());
        };
        let question = Question {
            question: it.item.title.clone(),
            header: String::new(),
            options: it
                .item
                .options
                .iter()
                .map(|label| QuestionOption {
                    label: label.clone(),
                    description: None,
                    preview: None,
                })
                .collect(),
            multi_select: false,
            extra: Default::default(),
        };
        let form = self
            .forms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .unwrap_or_else(|| {
                let mut form = AnswerForm::new(std::slice::from_ref(&question));
                let default = it
                    .item
                    .default
                    .as_ref()
                    .and_then(|d| it.item.options.iter().position(|o| o == d));
                if let Some(at) = default {
                    form.pick_one(0, at);
                }
                form
            });
        let keep = {
            let this = self.clone();
            let id = id.clone();
            Callback::new(move |form: AnswerForm| {
                this.forms
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(id.clone(), form);
            })
        };
        let send = {
            let this = self.clone();
            let id = id.clone();
            Callback::new(move |answers: Answers| this.send_answers(&id, answers))
        };
        let escape = {
            let this = self.clone();
            Callback::new(move |()| this.leave_card())
        };
        let error = self.error;
        let focused = self.card_focused;
        let asker = it.project_name.clone();
        view! {
            box {
                style: group(),
                on_focus: move |_| focused.set(true),
                on_blur: move |_| focused.set(false),
                QuestionCard {
                    form: form.clone(),
                    on_change: keep.clone(),
                    on_send: send.clone(),
                    asker: asker.clone(),
                    note: error.get(),
                    note_error: true,
                    grab: grab,
                    max_rows: 14,
                    escapable: true,
                    on_escape: escape.clone(),
                },
            }
        }
    }
}

fn title_row(unseen: bool, title: String, refusal: String) -> View {
    let refusal = state(refusal);
    view! {
        box {
            style: row(),
            if unseen {
                text("● ") { style: warning() },
            },
            if !unseen {
                text("  "),
            },
            text(title.clone()),
            if !refusal.get().is_empty() {
                text(refusal.get()) { style: destructive() },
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
            view! { box { style: row(), text(name) { style: style.clone() } } }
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

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{QueueItem, QueueProject};

    use super::*;

    fn item(kind: QueueKind) -> ItemView {
        ItemView {
            item: QueueItem {
                files: vec![],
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
        assert!(build_rows(&lists(Vec::new(), Vec::new(), Vec::new()), None, "", 56, 0).is_empty());
    }

    #[test]
    fn a_title_row_marks_the_unseen_and_says_what_a_refusal_was() {
        let mut it = item(QueueKind::Decision);
        it.refused = Some("refused: unknown_item".into());
        let rows = build_rows(
            &lists(vec![it.clone()], Vec::new(), Vec::new()),
            None,
            "",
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
        let rows = build_rows(&lists(Vec::new(), vec![it], Vec::new()), None, "", 80, 0);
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
            80,
            180_000,
        );
        assert_eq!(texts(&rows), ["decision", "claude", "jupiter", "3m"]);
        it.pending = Some("seen");
        let rows = build_rows(
            &lists(vec![it.clone()], Vec::new(), Vec::new()),
            None,
            "",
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
            80,
            300_000,
        );
        assert_eq!(texts(&rows), ["decision", "claude", "done", "3m"]);
    }

    #[test]
    fn the_open_item_has_a_row_for_each_file_ending_with_its_download() {
        use claude_hub::protocol::QueueFile;
        let mut it = item(QueueKind::Done);
        it.item.files = vec![
            QueueFile {
                id: "a".into(),
                name: "pic.png".into(),
                label: Some("shot".into()),
                size: 18,
                media_type: "image/png".into(),
            },
            QueueFile {
                id: "b".into(),
                name: "big.bin".into(),
                label: None,
                size: 2_621_440,
                media_type: "application/octet-stream".into(),
            },
        ];
        let id = (it.hub_id.clone(), it.item.id.clone());
        let mut states = FileStates::new();
        states.insert(
            (id.0.clone(), id.1.clone(), "b".into()),
            FileState::Saving(40),
        );
        let rows = build_rows_with(
            &lists(vec![it.clone()], Vec::new(), Vec::new()),
            Some(&id),
            "",
            80,
            0,
            &states,
        );
        let files: Vec<(Part, String)> = rows
            .iter()
            .filter(|r| matches!(r.key.part, Part::File(_)))
            .map(|r| match &r.content {
                Content::Text { text, .. } => (r.key.part.clone(), text.clone()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            files,
            vec![
                (Part::File(0), "file 1: pic.png · 18 B  (shot)".to_string()),
                (
                    Part::File(1),
                    "file 2: big.bin · 2.5 MB  saving 40%".to_string()
                ),
            ]
        );
        assert!(item_hint(&it).contains("f  1-9 download"));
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
    fn an_error_shows_under_the_open_item_unless_its_card_is_up() {
        let has_error = |it: ItemView| {
            let id = (it.hub_id.clone(), it.item.id.clone());
            build_rows(&lists(vec![it], Vec::new(), Vec::new()), Some(&id), "boom", 56, 0)
                .iter()
                .any(|r| matches!(&r.content, Content::Text { text, tone } if text == "boom" && *tone == LabelTone::Destructive))
        };
        assert!(has_error(item(QueueKind::Done)));
        assert!(!has_error(item(QueueKind::Decision)));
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
}
