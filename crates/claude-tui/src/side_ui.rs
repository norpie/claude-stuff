//! The session screen's left column: the title, the counts and hubs, each hub's orchestrator and
//! every other session grouped by project.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use tuidom::style::{FlexDirection, Length, Overflow, Style};
use tuidom_components::{FactLine, Label, LabelTone, List, ProgressBar, Spinner, Tone};
use tuidom_ui::{
    Callback, Derived, Signal, View, derived, effect, on_mount, state, untracked, view,
};

use claude_transcript::starts::{StartState, StartView};
use unicode_width::UnicodeWidthStr;

use crate::board::{AgentRow, Board, OrchestratorRow, SessionRow, State, group_rows};
use crate::hubs::{self, SharedBoard, SharedSessions};
use crate::inbox_ui::{age_text, questions_text};
use crate::keys::Action;
use crate::locks_ui;
use crate::overlay::{FullView, Tab};
use crate::queue_ui::review_text;
use crate::session_ui::{Pane, Session, Target};
use crate::start_ui::state_text;
use crate::style::{
    self, LEFT, accent, bold, colored, destructive, group, grow, muted, row, side_column, spread,
    warning, wrapping,
};
use crate::ui::{cell, hub_text, hub_tone, session_facts};
use crate::usage_text::{self, Level};

/// The room inside the column's padding.
const INNER: usize = LEFT as usize - 4;

/// One row of the session list.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// A hub's orchestrator, ahead of everything else.
    Orchestrator {
        hub_id: String,
        machine: String,
        /// None when no orchestrator runs.
        row: Option<Box<SessionRow>>,
        tag: Option<Tag>,
        /// The hub is connected.
        connected: bool,
        /// A start of it is on its way.
        starting: bool,
        /// A start is on its way or waits at the trust prompt, so none is offered.
        blocked: bool,
    },
    /// One line under an orchestrator that isn't running.
    OrchestratorNote {
        hub_id: String,
        line: usize,
        text: String,
        failed: bool,
    },
    /// A project: `▾ claude  3`, `▸` while folded.
    Heading {
        project: String,
        count: usize,
        folded: bool,
    },
    Session {
        row: Box<SessionRow>,
        /// The row's machine, when more than one hub is paired.
        tag: Option<Tag>,
    },
    /// A start of this client that isn't on the board yet.
    Start {
        hub_id: String,
        start_id: String,
        folder: String,
        word: StartWord,
    },
    /// `▸ Ended or away  N`.
    GoneHeading { count: usize, folded: bool },
    /// The muted line under a session: its branch, its open questions, or where it went.
    Detail {
        hub_id: String,
        session_id: String,
        text: String,
        questions: usize,
    },
    Agent {
        hub_id: String,
        session_id: String,
        agent: AgentRow,
    },
    /// `+N agents` after the first few.
    MoreAgents {
        hub_id: String,
        session_id: String,
        count: usize,
    },
}

/// What a start row says after the folder's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartWord {
    Starting,
    TrustPrompt,
    NoWord,
    Failed,
}

impl StartWord {
    pub fn text(self) -> &'static str {
        match self {
            StartWord::Starting => "starting",
            StartWord::TrustPrompt => "trust prompt",
            StartWord::NoWord => "no word yet",
            StartWord::Failed => "failed",
        }
    }

    pub fn failed(self) -> bool {
        self != StartWord::Starting
    }
}

/// How long a start stays listed, and a failed one.
const START_SHOWN_MS: u64 = 10 * 60_000;
const FAILED_SHOWN_MS: u64 = 2 * 60_000;

/// The folder a start names: the last segment of its path, else its root.
fn start_folder(view: &StartView) -> String {
    let last = view.path.trim_end_matches('/').rsplit('/').next();
    match last {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => view.root.clone(),
    }
}

fn start_entry(view: &StartView, now_ms: u64) -> Option<Entry> {
    let failed = view.state == StartState::Failed;
    let shown = if failed {
        FAILED_SHOWN_MS
    } else {
        START_SHOWN_MS
    };
    if view.on_board
        || view.state == StartState::Lost
        || now_ms.saturating_sub(view.sent_ms) >= shown
    {
        return None;
    }
    let word = if !failed {
        StartWord::Starting
    } else {
        match view.reason.as_deref() {
            Some("untrusted") => StartWord::TrustPrompt,
            Some("no_hello") => StartWord::NoWord,
            _ => StartWord::Failed,
        }
    };
    Some(Entry::Start {
        hub_id: view.hub_id.clone(),
        start_id: view.start_id.clone(),
        folder: start_folder(view),
        word,
    })
}

/// What stands under an orchestrator that isn't running.
struct Note {
    text: String,
    failed: bool,
    starting: bool,
    blocked: bool,
}

/// The note, from the hub's connection and this client's latest orchestrator start there.
fn orchestrator_note(connected: bool, start: Option<&StartView>, now_ms: u64) -> Note {
    let plain = |text: &str| Note {
        text: text.to_string(),
        failed: false,
        starting: false,
        blocked: false,
    };
    let idle = || plain("not running · enter starts it");
    if !connected {
        return plain("unreachable");
    }
    let Some(view) = start else {
        return idle();
    };
    let failed = view.state == StartState::Failed;
    let shown = if failed {
        FAILED_SHOWN_MS
    } else {
        START_SHOWN_MS
    };
    let over = view.state == StartState::Lost
        || now_ms.saturating_sub(view.sent_ms) >= shown
        || view.state == StartState::Ready && view.on_board;
    if over {
        return idle();
    }
    if failed && view.reason.as_deref() == Some("running") {
        return if view.on_board {
            idle()
        } else {
            plain("running · not connected yet")
        };
    }
    Note {
        text: state_text(view),
        failed,
        starting: !failed,
        blocked: !failed || view.reason.as_deref() == Some("untrusted"),
    }
}

/// `text` broken at spaces into lines of at most `room` cells; a longer word is cut.
fn wrapped(text: &str, room: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.width() + 1 + word.width() <= room => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(cell(word, room).trim_end().to_string()),
        }
    }
    lines
}

/// A machine's short mark: one or two letters in a chart colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub colour: &'static str,
    /// The widest tag's width, so the tags line up on the right.
    pub width: usize,
}

/// A tag per machine name: the first letter in upper case; the first two letters where machines
/// share it; the first letter and the machine's place among those where the two clash as well.
/// The colour cycles over the sorted names.
pub fn machine_tags<I, S>(machines: I) -> BTreeMap<String, Tag>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let names: Vec<String> = machines
        .into_iter()
        .map(|m| m.as_ref().to_string())
        .filter(|m| !m.is_empty())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let letters = |name: &str, n: usize| -> String {
        let mut chars = name.chars();
        let first: String = chars
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .collect();
        first + &chars.take(n - 1).collect::<String>()
    };
    let count = |texts: &[String], t: &String| texts.iter().filter(|x| *x == t).count();
    let ones: Vec<String> = names.iter().map(|n| letters(n, 1)).collect();
    let twos: Vec<String> = names.iter().map(|n| letters(n, 2)).collect();
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    let texts: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, _)| {
            if count(&ones, &ones[i]) == 1 {
                ones[i].clone()
            } else if count(&twos, &twos[i]) == 1 {
                twos[i].clone()
            } else {
                let place = places.entry(twos[i].clone()).or_insert(0);
                *place += 1;
                format!("{}{}", ones[i], place)
            }
        })
        .collect();
    let width = texts.iter().map(|t| t.chars().count()).max().unwrap_or(0);
    names
        .into_iter()
        .zip(texts)
        .enumerate()
        .map(|(i, (name, text))| {
            let colour = style::TAGS[i % style::TAGS.len()];
            (
                name,
                Tag {
                    text,
                    colour,
                    width,
                },
            )
        })
        .collect()
}

/// The tags of the paired hubs' machines and the rows' machines; none with a single hub.
fn tags_of(board: &Board) -> BTreeMap<String, Tag> {
    if board.hub_count() < 2 {
        return BTreeMap::new();
    }
    let hubs = board.hubs().map(|(_, h)| h.machine.clone());
    let rows = board.rows().into_iter().map(|r| r.machine);
    let gone = board.gone().into_iter().map(|r| r.machine);
    machine_tags(hubs.chain(rows).chain(gone))
}

/// What identifies an entry across updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKey {
    Project(String),
    Session(String, String),
    Orchestrator(String),
    OrchestratorNote(String, usize),
    Start(String, String),
    Gone,
    Detail(String, String),
    Agent(String, String, String),
    MoreAgents(String, String),
}

impl EntryKey {
    /// The session a line under one belongs to.
    fn session(&self) -> Option<EntryKey> {
        match self {
            EntryKey::Detail(hub, id)
            | EntryKey::Agent(hub, id, _)
            | EntryKey::MoreAgents(hub, id) => Some(EntryKey::Session(hub.clone(), id.clone())),
            _ => None,
        }
    }
}

impl Entry {
    /// Whether this is the row of that session.
    fn shows(&self, hub_id: &str, session_id: &str) -> bool {
        match self {
            Entry::Session { row, .. } | Entry::Orchestrator { row: Some(row), .. } => {
                row.hub_id == hub_id && row.session_id == session_id
            }
            _ => false,
        }
    }

    /// An orchestrator's row or its note.
    fn of_orchestrator(&self) -> bool {
        matches!(
            self,
            Entry::Orchestrator { .. } | Entry::OrchestratorNote { .. }
        )
    }

    pub fn key(&self) -> EntryKey {
        match self {
            Entry::Orchestrator { hub_id, .. } => EntryKey::Orchestrator(hub_id.clone()),
            Entry::OrchestratorNote { hub_id, line, .. } => {
                EntryKey::OrchestratorNote(hub_id.clone(), *line)
            }
            Entry::Heading { project, .. } => EntryKey::Project(project.clone()),
            Entry::Session { row, .. } => {
                EntryKey::Session(row.hub_id.clone(), row.session_id.clone())
            }
            Entry::Start {
                hub_id, start_id, ..
            } => EntryKey::Start(hub_id.clone(), start_id.clone()),
            Entry::GoneHeading { .. } => EntryKey::Gone,
            Entry::Detail {
                hub_id, session_id, ..
            } => EntryKey::Detail(hub_id.clone(), session_id.clone()),
            Entry::Agent {
                hub_id,
                session_id,
                agent,
            } => EntryKey::Agent(hub_id.clone(), session_id.clone(), agent.agent_id.clone()),
            Entry::MoreAgents {
                hub_id, session_id, ..
            } => EntryKey::MoreAgents(hub_id.clone(), session_id.clone()),
        }
    }
}

/// What the list is built from.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    /// `Board::orchestrators`.
    pub orchestrators: Vec<OrchestratorRow>,
    /// `Board::rows`.
    pub rows: Vec<SessionRow>,
    /// `Board::gone`.
    pub gone: Vec<SessionRow>,
    /// This client's starts on every hub.
    pub starts: Vec<StartView>,
    pub now_ms: u64,
}

/// How many of a session's agents are listed under it.
const AGENTS_SHOWN: usize = 3;

/// The lines under a live session: its detail, then its agents.
fn live_lines(row: &SessionRow, out: &mut Vec<Entry>) {
    let named = row.name.as_deref().is_some_and(|n| !n.is_empty());
    let mut parts: Vec<String> = Vec::new();
    if named && let Some(branch) = row.branch.as_deref().filter(|b| !b.is_empty()) {
        parts.push(branch.to_string());
    }
    if row.stale {
        parts.push("unreachable".to_string());
    }
    if !parts.is_empty() || row.questions > 0 {
        out.push(Entry::Detail {
            hub_id: row.hub_id.clone(),
            session_id: row.session_id.clone(),
            text: parts.join(" · "),
            questions: row.questions,
        });
    }
    for agent in row.agents.iter().take(AGENTS_SHOWN) {
        out.push(Entry::Agent {
            hub_id: row.hub_id.clone(),
            session_id: row.session_id.clone(),
            agent: agent.clone(),
        });
    }
    if row.agents.len() > AGENTS_SHOWN {
        out.push(Entry::MoreAgents {
            hub_id: row.hub_id.clone(),
            session_id: row.session_id.clone(),
            count: row.agents.len() - AGENTS_SHOWN,
        });
    }
}

/// `<project> · ended 5m ago`, or `away`.
fn gone_text(row: &SessionRow, now_ms: u64) -> String {
    let age = age_text(row.last_ms, now_ms);
    let word = if row.ended { "ended" } else { "away" };
    if age == "now" {
        format!("{} · {word} now", row.project)
    } else {
        format!("{} · {word} {age} ago", row.project)
    }
}

/// An orchestrator's row, with what runs under it or why it doesn't run.
fn orchestrator_entries(
    orchestrator: OrchestratorRow,
    starts: &[StartView],
    now_ms: u64,
    tags: &BTreeMap<String, Tag>,
    out: &mut Vec<Entry>,
) {
    let OrchestratorRow {
        hub_id,
        machine,
        connected,
        session,
    } = orchestrator;
    let note = session.is_none().then(|| {
        let latest = starts
            .iter()
            .rev()
            .find(|s| s.orchestrator && s.hub_id == hub_id);
        orchestrator_note(connected, latest, now_ms)
    });
    let mut lines = Vec::new();
    if let Some(row) = &session {
        live_lines(row, &mut lines);
    }
    if let Some(note) = &note {
        // Indent 4, and the list's bar column.
        let text = wrapped(&note.text, INNER - 1 - 4);
        lines.extend(
            text.into_iter()
                .enumerate()
                .map(|(line, text)| Entry::OrchestratorNote {
                    hub_id: hub_id.clone(),
                    line,
                    text,
                    failed: note.failed,
                }),
        );
    }
    out.push(Entry::Orchestrator {
        tag: tags.get(&machine).cloned(),
        hub_id,
        machine,
        row: session.map(Box::new),
        connected,
        starting: note.as_ref().is_some_and(|n| n.starting),
        blocked: note.is_some_and(|n| n.blocked),
    });
    out.extend(lines);
}

/// The list's entries: the orchestrators, this client's other starts, a heading per project with
/// its sessions (each with its detail and agents) unless the project is folded, then the ended and
/// away sessions under their own heading.
pub fn entries(
    listing: Listing,
    folded: &HashSet<String>,
    gone_folded: bool,
    tags: &BTreeMap<String, Tag>,
) -> Vec<Entry> {
    let mut out = Vec::new();
    for orchestrator in listing.orchestrators {
        orchestrator_entries(
            orchestrator,
            &listing.starts,
            listing.now_ms,
            tags,
            &mut out,
        );
    }
    out.extend(
        listing
            .starts
            .iter()
            .filter(|s| !s.orchestrator)
            .filter_map(|s| start_entry(s, listing.now_ms)),
    );
    for group in group_rows(listing.rows) {
        let is_folded = folded.contains(&group.project);
        out.push(Entry::Heading {
            project: group.project.clone(),
            count: group.rows.len(),
            folded: is_folded,
        });
        if !is_folded {
            for row in group.rows {
                let mut lines = Vec::new();
                live_lines(&row, &mut lines);
                out.push(Entry::Session {
                    tag: tags.get(&row.machine).cloned(),
                    row: Box::new(row),
                });
                out.extend(lines);
            }
        }
    }
    if !listing.gone.is_empty() {
        out.push(Entry::GoneHeading {
            count: listing.gone.len(),
            folded: gone_folded,
        });
        if !gone_folded {
            for row in listing.gone {
                let detail = Entry::Detail {
                    hub_id: row.hub_id.clone(),
                    session_id: row.session_id.clone(),
                    text: gone_text(&row, listing.now_ms),
                    questions: 0,
                };
                out.push(Entry::Session {
                    tag: tags.get(&row.machine).cloned(),
                    row: Box::new(row),
                });
                out.push(detail);
            }
        }
    }
    out
}

/// tuidom's `Spinner` frames and pace, which it doesn't export.
const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPINNER_INTERVAL: std::time::Duration = std::time::Duration::from_millis(80);

/// The mark in front of a session's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A turn is running: tuidom's braille spinner.
    Spinner,
    /// Only the session's agents are running: the same frames in `--muted-foreground`.
    AgentSpinner,
    /// A `●` in a theme colour.
    Dot(&'static str),
    /// A `○` for a session that may be out of date.
    Ring,
}

pub fn mark_of(row: &SessionRow) -> Mark {
    if row.stale {
        return Mark::Ring;
    }
    match row.state {
        State::Stale | State::Away | State::Ended => Mark::Ring,
        State::Waiting => Mark::Dot(style::WARNING),
        State::Busy => Mark::Spinner,
        State::Agents | State::Tasks => Mark::AgentSpinner,
        State::Idle => Mark::Dot(style::MUTED_FOREGROUND),
    }
}

/// A heading's text.
pub fn heading_text(project: &str, count: usize, folded: bool) -> String {
    format!("{} {project}  {count}", if folded { '▸' } else { '▾' })
}

/// What an empty middle says (its lines) and the key under them that fills it, if one does.
pub type EmptyText = (Vec<&'static str>, Option<(&'static str, &'static str)>);

pub fn empty_text(hubs: usize, sessions: usize) -> EmptyText {
    if hubs == 0 {
        (vec!["No hub paired", "claude-tui pair '<payload>'"], None)
    } else if sessions == 0 {
        (vec!["Nothing running"], Some(("n", "new session")))
    } else {
        (vec!["No session open"], Some(("enter", "open")))
    }
}

/// One limit's bar: the label in 5 cells, the fill, the percent.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub key: String,
    pub label: String,
    pub fraction: f64,
    pub level: Level,
    pub percent: String,
}

/// The bars of every shown account, one row per limit. A machine's name is added above its limits
/// only when more than one account is shown.
pub fn bars_of(accounts: &[usage_text::AccountText]) -> Vec<Bar> {
    let mut out = Vec::new();
    for a in accounts {
        for l in &a.limits {
            out.push(Bar {
                key: format!("{}|{}", a.machine, l.label),
                label: cell(&l.short, 5).trim_end().to_string(),
                fraction: l.fraction,
                level: l.level,
                percent: usage_text::pct(l.fraction * 100.0),
            });
        }
    }
    out
}

/// A hub's text in two lines: split at the first ` via ` (dropped) or at the space before ` since `
/// (kept, so the time stays whole in the second line). A text with neither is one line and an
/// empty second.
pub fn hub_lines(text: &str) -> (String, String) {
    let at = [(" via ", 5), (" since ", 1)]
        .iter()
        .filter_map(|(sep, skip)| text.find(sep).map(|i| (i, *skip)))
        .min_by_key(|(i, _)| *i);
    match at {
        Some((i, skip)) => (text[..i].to_string(), text[i + skip..].to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// One hub in the column: its machine's tag, and the two lines of `hub_lines` cut to the room
/// after the tag (the second under the first).
#[derive(Debug, Clone, PartialEq)]
pub struct HubLine {
    pub tag: Option<Tag>,
    pub first: String,
    /// The padding that lines the second line up under the first, and the second line.
    pub under: Option<(String, String)>,
    pub tone: LabelTone,
}

/// The two lines of `text` cut with `…` to what is left of the column after a tag of `tag_width`
/// cells and its space. The second is empty when `text` has none.
pub fn hub_cut(text: &str, tag_width: Option<usize>) -> (String, String) {
    let room = INNER.saturating_sub(tag_width.map_or(0, |w| w + 1)).max(1);
    let (first, second) = hub_lines(text);
    let cut = |s: &str| cell(s, room).trim_end().to_string();
    (
        cut(&first),
        if second.is_empty() {
            second
        } else {
            cut(&second)
        },
    )
}

/// A start row's text after its mark: the folder cut to what the word leaves, and the word.
pub fn start_text(folder: &str, word: StartWord) -> (String, String) {
    let word = format!("  {}", word.text());
    let room = (INNER - 1 - 4).saturating_sub(word.chars().count()).max(1);
    (format!(" {}", cell(folder, room).trim_end()), word)
}

/// A detail line's two spans in `room` cells: its text, and the open-question count in warning.
pub fn detail_text(text: &str, questions: usize, room: usize) -> (String, String) {
    if questions == 0 {
        return (cell(text, room).trim_end().to_string(), String::new());
    }
    let count = if questions == 1 {
        "1 question".to_string()
    } else {
        format!("{questions} questions")
    };
    let count_width = count.chars().count();
    if text.is_empty() || room <= count_width + 1 {
        return (String::new(), cell(&count, room).trim_end().to_string());
    }
    let text = cell(text, room - count_width - 1);
    (format!("{} ", text.trim_end()), count)
}

/// An agent line's text after its mark: `<type>  <description>` cut to the room.
pub fn agent_text(agent: &AgentRow) -> String {
    // Indent 4, mark 1, space 1.
    let room = INNER - 1 - 6;
    cell(
        &format!("{}  {}", agent.agent_type, agent.description),
        room,
    )
    .trim_end()
    .to_string()
}

/// `+N agents`.
pub fn more_agents_text(count: usize) -> String {
    format!(
        "    +{count} {}",
        if count == 1 { "agent" } else { "agents" }
    )
}

/// `▸ Ended or away  N`.
pub fn gone_heading_text(count: usize, folded: bool) -> String {
    format!("{} Ended or away  {count}", if folded { '▸' } else { '▾' })
}

/// `N notification(s)`.
pub fn notices_text(count: usize) -> String {
    format!(
        "{count} {}",
        if count == 1 {
            "notification"
        } else {
            "notifications"
        }
    )
}

/// What waits on the user, by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Waiting {
    pub questions: usize,
    pub unseen: usize,
    /// Actions seen and not done.
    pub open: usize,
    pub notices: usize,
}

/// One line of the Needs you block: its text and tone, the key that opens it and what a click runs.
#[derive(Debug, Clone, PartialEq)]
pub struct NeedLine {
    pub text: String,
    pub tone: LabelTone,
    pub key: &'static str,
    pub action: Action,
}

/// The Needs you lines, one per kind that has something; empty when nothing waits.
pub fn needs_you(w: Waiting) -> Vec<NeedLine> {
    let mut lines = Vec::new();
    if w.questions > 0 {
        lines.push(NeedLine {
            text: questions_text(w.questions),
            tone: LabelTone::Warning,
            key: "a",
            action: Action::NextQuestion,
        });
    }
    if w.unseen > 0 {
        lines.push(NeedLine {
            text: review_text(w.unseen),
            tone: LabelTone::Warning,
            key: "R",
            action: Action::Drawer(Tab::Review),
        });
    } else if w.open > 0 {
        lines.push(NeedLine {
            text: format!("{} open", w.open),
            tone: LabelTone::Muted,
            key: "R",
            action: Action::Drawer(Tab::Review),
        });
    }
    if w.notices > 0 {
        lines.push(NeedLine {
            text: notices_text(w.notices),
            tone: LabelTone::Default,
            key: "N",
            action: Action::Drawer(Tab::Notifications),
        });
    }
    lines
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The session list and what stands over it.
#[derive(Clone)]
pub struct Side {
    sessions: SharedSessions,
    actions: Arc<Mutex<Option<Callback<Action>>>>,
    board: SharedBoard,
    session: Session,
    tz: Arc<TimeZone>,
    questions: Derived<usize>,
    clock: Signal<u64>,
    folded: Signal<HashSet<String>>,
    /// The `Ended or away` section; folded until opened.
    gone_folded: Signal<bool>,
    selected: Signal<usize>,
    /// The selection made before any session was listed, which the first one takes over.
    provisional: Arc<Mutex<Option<EntryKey>>>,
}

impl Side {
    pub fn new(
        sessions: SharedSessions,
        board: SharedBoard,
        session: Session,
        tz: Arc<TimeZone>,
        questions: Derived<usize>,
        clock: Signal<u64>,
    ) -> Side {
        Side {
            sessions,
            actions: Arc::new(Mutex::new(None)),
            board,
            session,
            tz,
            questions,
            clock,
            folded: state(HashSet::new()),
            gone_folded: state(true),
            selected: state(usize::MAX),
            provisional: Arc::new(Mutex::new(None)),
        }
    }

    fn entries(&self) -> Vec<Entry> {
        let folded = self.folded.get();
        let gone_folded = self.gone_folded.get();
        self.sessions.revision().get();
        let now_ms = hubs::now_ms();
        self.board.read(|b| {
            let starts = b
                .hubs()
                .flat_map(|(id, _)| self.sessions.read(|s| s.starts(id)))
                .collect();
            let listing = Listing {
                orchestrators: b.orchestrators(),
                rows: b.rows(),
                gone: b.gone(),
                starts,
                now_ms,
            };
            entries(listing, &folded, gone_folded, &tags_of(b))
        })
    }

    /// What a click on a Needs you line or the Locks line runs.
    pub fn set_actions(&self, actions: Callback<Action>) {
        *self.actions.lock().unwrap_or_else(|e| e.into_inner()) = Some(actions);
    }

    /// The queue has unseen items or open ones.
    pub fn teaser_shown(&self) -> bool {
        self.sessions.revision().get();
        let now = hubs::now_ms();
        self.sessions.read(|s| {
            let view = s.queue_view(now);
            !view.unseen.is_empty() || !view.open.is_empty()
        })
    }

    /// The paired hubs and the sessions listed, for the empty middle.
    pub fn empty(&self) -> Derived<EmptyText> {
        let board = self.board.clone();
        derived(move || {
            board.read(|b| {
                let orchestrators = b.orchestrators();
                let running = orchestrators.iter().filter(|o| o.session.is_some()).count();
                empty_text(b.hub_count(), b.rows().len() + running)
            })
        })
    }

    fn provisional(&self) -> std::sync::MutexGuard<'_, Option<EntryKey>> {
        lock(&self.provisional)
    }

    fn activate(&self, entries: &[Entry], key: &EntryKey) {
        *self.provisional() = None;
        let find = |key: &EntryKey| entries.iter().find(|e| e.key() == *key);
        match find(key).or_else(|| find(&key.session()?)) {
            Some(Entry::Orchestrator { row: Some(row), .. }) => {
                self.session.show(&row.hub_id, &row.session_id, None);
            }
            Some(Entry::Orchestrator { hub_id, .. } | Entry::OrchestratorNote { hub_id, .. }) => {
                let row = entries
                    .iter()
                    .find(|e| matches!(e, Entry::Orchestrator { hub_id: h, .. } if h == hub_id));
                if let Some(Entry::Orchestrator {
                    machine,
                    connected,
                    blocked: false,
                    row: None,
                    ..
                }) = row
                {
                    self.session.ask_orchestrator(hub_id, machine, *connected);
                }
            }
            Some(Entry::Heading { project, .. }) => {
                let project = project.clone();
                self.folded.update(|set| {
                    if !set.remove(&project) {
                        set.insert(project);
                    }
                });
            }
            Some(Entry::GoneHeading { .. }) => self.gone_folded.update(|f| *f = !*f),
            Some(Entry::Session { row, .. }) => {
                self.session.show(&row.hub_id, &row.session_id, None);
            }
            Some(
                Entry::Detail {
                    hub_id, session_id, ..
                }
                | Entry::MoreAgents {
                    hub_id, session_id, ..
                },
            ) => self.session.show(hub_id, session_id, None),
            Some(Entry::Agent {
                hub_id,
                session_id,
                agent,
            }) => self
                .session
                .show(hub_id, session_id, Some(agent.agent_id.clone())),
            Some(Entry::Start { .. }) | None => {}
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let list = {
            let this = this.clone();
            derived(move || this.entries())
        };
        let count = derived(move || list.with(Vec::len));
        let sel = self.selected;
        // The list's selection is an index; the app keeps it on an entry's key, so one added above
        // it doesn't move it onto another row, and a session opened from elsewhere is selected.
        let selected_key = state(None::<EntryKey>);
        // The keys of the list the index was last placed in. A hub's thread can change `list`
        // between two reads of it, and the index would then name another row.
        let placed = Arc::new(Mutex::new(Vec::<EntryKey>::new()));
        let keys_of = |l: &Vec<Entry>| l.iter().map(Entry::key).collect::<Vec<_>>();
        let keys = Arc::clone(&placed);
        effect(move || {
            let at = sel.get();
            let key = lock(&keys).get(at).cloned();
            if key.is_some() && key != untracked(|| selected_key.get()) {
                selected_key.set(key);
            }
        });
        let side = self.clone();
        let keys = Arc::clone(&placed);
        effect(move || {
            let key = untracked(|| selected_key.get());
            let unchosen = key.is_none() || key == *side.provisional();
            let cur = untracked(|| sel.get());
            let (at, now, of_orchestrator, all) = list.with(|l| {
                let all = keys_of(l);
                let at = if unchosen {
                    // The first selection is the first session, so Enter opens something.
                    l.iter()
                        .position(|e| matches!(e, Entry::Session { .. }))
                        .unwrap_or(0)
                } else {
                    all.iter()
                        .position(|k| Some(k) == key.as_ref())
                        .unwrap_or(cur.min(l.len().saturating_sub(1)))
                };
                let of_orchestrator = l.get(at).is_some_and(Entry::of_orchestrator);
                (at, all.get(at).cloned(), of_orchestrator, all)
            });
            *lock(&keys) = all;
            *side.provisional() = now.clone().filter(|_| unchosen && of_orchestrator);
            if now.is_some() && now != key {
                selected_key.set(now);
            }
            if at != cur {
                sel.set(at);
            }
        });
        let open = self.session.open;
        let side = self.clone();
        effect(move || {
            if let Some(Target {
                hub_id, session_id, ..
            }) = open.get()
            {
                let found = untracked(|| {
                    list.with(|l| {
                        l.iter()
                            .position(|e| e.shows(&hub_id, &session_id))
                            .map(|at| (at, l[at].key(), keys_of(l)))
                    })
                });
                if let Some((at, key, all)) = found {
                    *lock(&placed) = all;
                    *side.provisional() = None;
                    selected_key.set(Some(key));
                    sel.set(at);
                }
            }
        });

        let board = self.board.clone();
        let tz = Arc::clone(&self.tz);
        let hub_facts = derived(move || {
            let mut hubs = board.read(|b| {
                b.hubs()
                    .map(|(_, hub)| {
                        (
                            hub.machine.clone(),
                            hub_text(&hub.machine, &hub.status, &tz),
                            hub_tone(&hub.status),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            hubs.sort_by(|a, b| a.0.cmp(&b.0));
            let tags = board.read(tags_of);
            hubs.into_iter()
                .map(|(machine, text, tone)| {
                    let tag = tags.get(&machine).cloned();
                    let tag_width = tag.as_ref().map(|t| t.text.chars().count());
                    let (first, second) = hub_cut(&text, tag_width);
                    let pad = " ".repeat(tag_width.map_or(0, |w| w + 1));
                    HubLine {
                        tag,
                        first,
                        under: (!second.is_empty()).then_some((pad, second)),
                        tone,
                    }
                })
                .collect::<Vec<_>>()
        });
        let counts = {
            let board = self.board.clone();
            derived(move || {
                let ended = board.read(Board::ended_count);
                let live = board.read(|b| b.rows().len());
                session_facts(live, ended, 0, 0)
            })
        };
        let waiting = {
            let sessions = self.sessions.clone();
            let questions = self.questions;
            derived(move || {
                sessions.revision().get();
                let now = hubs::now_ms();
                let (unseen, open, notices) = sessions.read(|s| {
                    let view = s.queue_view(now);
                    (view.unseen.len(), view.open.len(), s.notices().len())
                });
                needs_you(Waiting {
                    questions: questions.get(),
                    unseen,
                    open,
                    notices,
                })
            })
        };
        let has_needs = derived(move || waiting.with(|w| !w.is_empty()));
        let clicked = state(None::<Action>);
        {
            let actions = Arc::clone(&self.actions);
            effect(move || {
                let Some(action) = clicked.get() else { return };
                clicked.set(None);
                let callback = actions.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(callback) = callback {
                    callback.call(action);
                }
            });
        }

        let wrap = self.session.list_wrap();
        let host = self.session.clone();
        on_mount(move || host.apply_pending());
        let focus = self.session.pane_signal();
        // By key: `list` can have changed since the frame the user acts on, and an index would then
        // name another row.
        let open_key = {
            let this = this.clone();
            Callback::new(move |key: EntryKey| {
                let entries = untracked(|| list.get());
                this.activate(&entries, &key);
            })
        };
        let row_click = open_key.clone();
        let on_activate = Callback::new(move |_: usize| {
            if let Some(key) = untracked(|| selected_key.get()) {
                open_key.call(key);
            }
        });
        let render = Callback::new(move |i: usize| -> View {
            let entry = list.with(|l| l.get(i).cloned());
            let row_click = row_click.clone();
            let key = entry.as_ref().map(Entry::key);
            let click = Callback::new(move |()| {
                if let Some(key) = key.clone() {
                    row_click.call(key);
                }
            });
            match entry {
                None => view! { box { style: row_box() } },
                Some(Entry::Orchestrator {
                    row, tag, starting, ..
                }) => {
                    let (name, tag_text) = title_text("Orchestrator", tag.as_ref());
                    let tag_colour = tag.as_ref().map_or(style::MUTED_FOREGROUND, |t| t.colour);
                    let mark = match &row {
                        Some(row) => mark_of(row),
                        None if starting => Mark::Spinner,
                        None => Mark::Ring,
                    };
                    let mut name_style = accent();
                    name_style.bold(true);
                    view! {
                        box {
                            style: style::row(),
                            on_click: move |_| click.call(()),
                            text("◆ ") { style: accent() },
                            { mark_view(mark) },
                            text(format!(" {name}")) { style: name_style.clone() },
                            text(tag_text) { style: colored(tag_colour) },
                        }
                    }
                }
                Some(Entry::OrchestratorNote { text, failed, .. }) => {
                    let text_style = if failed { destructive() } else { muted() };
                    view! {
                        box {
                            style: row(),
                            on_click: move |_| click.call(()),
                            text("    "),
                            text(text) { style: text_style.clone() },
                        }
                    }
                }
                Some(Entry::Heading {
                    project,
                    count,
                    folded,
                }) => {
                    let label = cell(&heading_text(&project, count, folded), INNER - 1);
                    view! {
                        box {
                            style: row(),
                            on_click: move |_| click.call(()),
                            text(label.trim_end().to_string()) { style: bold() },
                        }
                    }
                }
                Some(Entry::Start { folder, word, .. }) => {
                    let (name, word_text) = start_text(&folder, word);
                    let failed = word.failed();
                    view! {
                        box {
                            style: row(),
                            text("  "),
                            if failed {
                                text("●") { style: destructive() },
                            },
                            if !failed {
                                Spinner {},
                            },
                            text(name),
                            text(word_text) { style: muted() },
                        }
                    }
                }
                Some(Entry::GoneHeading { count, folded }) => {
                    let label = cell(&gone_heading_text(count, folded), INNER - 1);
                    view! {
                        box {
                            style: row(),
                            on_click: move |_| click.call(()),
                            text(label.trim_end().to_string()) { style: bold() },
                        }
                    }
                }
                Some(Entry::Detail {
                    text, questions, ..
                }) => {
                    let (text, count) = detail_text(&text, questions, INNER - 1 - 4);
                    view! {
                        box {
                            style: row(),
                            on_click: move |_| click.call(()),
                            text("    "),
                            text(text) { style: muted() },
                            text(count) { style: warning() },
                        }
                    }
                }
                Some(Entry::Agent { agent, .. }) => {
                    let label = agent_text(&agent);
                    let (busy, waiting) = (agent.busy, agent.waiting);
                    view! {
                        box {
                            style: row(),
                            on_click: move |_| click.call(()),
                            text("    "),
                            if busy {
                                Spinner {},
                            },
                            if !busy && waiting {
                                text("◐") { style: accent() },
                            },
                            if !busy && !waiting {
                                text("●") { style: muted() },
                            },
                            text(format!(" {label}")) { style: muted() },
                        }
                    }
                }
                Some(Entry::MoreAgents { count, .. }) => {
                    view! {
                        box {
                            style: row(),
                            on_click: move |_| click.call(()),
                            text(more_agents_text(count)) { style: muted() },
                        }
                    }
                }
                Some(Entry::Session { row, tag }) => {
                    let (name, tag_text) = session_text(&row, tag.as_ref());
                    let tag_colour = tag.as_ref().map_or(style::MUTED_FOREGROUND, |t| t.colour);
                    let mark = mark_of(&row);
                    let current = open_marker(&open, &row);
                    let mut label_style = Style::new();
                    label_style.bold(current);
                    if row.stale {
                        label_style.color(style::var(style::MUTED_FOREGROUND));
                    }
                    view! {
                        box {
                            style: style::row(),
                            on_click: move |_| click.call(()),
                            text("  "),
                            { mark_view(mark) },
                            text(format!(" {name}")) { style: label_style.clone() },
                            text(tag_text) { style: colored(tag_colour) },
                        }
                    }
                }
            }
        });

        let bars = {
            let sessions = self.sessions.clone();
            let tz = Arc::clone(&self.tz);
            derived(move || {
                sessions.revision().get();
                let now = hubs::now_ms();
                let view = sessions.read(|s| s.usage_view(now));
                let now = i64::try_from(now).unwrap_or(i64::MAX);
                let accounts: Vec<_> = view
                    .shown
                    .iter()
                    .map(|s| usage_text::account(s, now, &tz))
                    .collect();
                bars_of(&accounts)
            })
        };
        let has_bars = derived(move || bars.with(|b| !b.is_empty()));
        let locks = {
            let sessions = self.sessions.clone();
            let clock = self.clock;
            derived(move || {
                sessions.revision().get();
                let now = clock.get();
                let machines = sessions.read(|s| s.locks_view());
                // "Locks" and its two spaces, the gap and the `K`.
                locks_ui::summary(&machines, now, INNER.saturating_sub(9))
            })
        };

        view! {
            box {
                style: side_column(LEFT),
                box {
                    style: group(),
                    text("claude-tui") { style: bold() },
                    FactLine { facts: counts.get(), style: wrapping() },
                    each i, hub in hub_facts.get() key = format!("{i}:{}:{:?}", hub.first, hub.under) {
                        box {
                            style: group(),
                            box {
                                style: row(),
                                if let Some(tag) = hub.tag.clone() {
                                    text(format!("{} ", tag.text)) { style: colored(tag.colour) },
                                },
                                Label { text: hub.first.clone(), tone: hub.tone },
                            },
                            if let Some((pad, second)) = hub.under.clone() {
                                box {
                                    style: row(),
                                    text(pad.clone()),
                                    text(second.clone()) { style: muted() },
                                },
                            },
                        }
                    },
                },
                if has_needs.get() {
                    box {
                        style: group(),
                        text("Needs you") { style: bold() },
                        each _, line in waiting.get() key = format!("{}|{}", line.text, line.key) {
                            box {
                                style: spread(),
                                on_click: move |_| clicked.set(Some(line.action)),
                                Label { text: line.text.clone(), tone: line.tone },
                                text(line.key) { style: muted() },
                            }
                        },
                    },
                },
                box {
                    ref: wrap,
                    style: grow(),
                    on_focus: move |_| focus.set(Pane::List),
                    List {
                        count: count.get(),
                        selected: sel,
                        render: render,
                        on_activate: on_activate,
                        style: grow(),
                    },
                },
                if has_bars.get() {
                    box {
                        style: group(),
                        each _, bar in bars.get() key = bar.key.clone() {
                            box {
                                style: row(),
                                text(format!("{:<5} ", bar.label)),
                                ProgressBar {
                                    value: bar.fraction,
                                    tone: level_tone(bar.level),
                                    style: bar_track(),
                                },
                                text(format!(" {:>6}", bar.percent)),
                            }
                        },
                    },
                },
                box {
                    style: spread(),
                    on_click: move |_| clicked.set(Some(Action::Open(FullView::Locks))),
                    box {
                        style: row(),
                        text("Locks") { style: bold() },
                        text(format!("  {}", locks.get().0)) { style: locks_ui::side_style(locks.get().1) },
                    },
                    text("K") { style: muted() },
                },
            }
        }
    }
}

fn mark_view(mark: Mark) -> View {
    match mark {
        Mark::Spinner => view! { Spinner {} },
        Mark::AgentSpinner => view! {
            frames(SPINNER_FRAMES, SPINNER_INTERVAL) { style: muted() }
        },
        Mark::Dot(var) => view! { text("●") { style: colored(var) } },
        Mark::Ring => view! { text("○") { style: muted() } },
    }
}

/// The open session is bold.
fn open_marker(open: &Signal<Option<Target>>, row: &SessionRow) -> bool {
    open.with(|o| {
        o.as_ref()
            .is_some_and(|t| t.hub_id == row.hub_id && t.session_id == row.session_id)
    })
}

/// The session's name cut to the room, padded when a tag follows, and the tag right-aligned in
/// its own cells.
fn session_text(row: &SessionRow, tag: Option<&Tag>) -> (String, String) {
    title_text(&row.label(), tag)
}

/// `session_text` for a row called `label`.
fn title_text(label: &str, tag: Option<&Tag>) -> (String, String) {
    // Indent 2, mark 1, space 1, and the row's bar column.
    let room = INNER - 1 - 4;
    if let Some(tag) = tag {
        let name = cell(label, name_room(tag.width));
        (
            format!("{name} "),
            format!("{:>width$}", tag.text, width = tag.width),
        )
    } else {
        (cell(label, room).trim_end().to_string(), String::new())
    }
}

fn level_tone(level: Level) -> Tone {
    match level {
        Level::Normal => Tone::Default,
        Level::Warning => Tone::Warning,
        Level::Critical => Tone::Destructive,
    }
}

/// The room left of the label and the percent: 5, a space, the bar, a space, 6.
fn bar_track() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(u16::try_from(INNER - 13).unwrap_or(1)));
    style.flex_shrink(0.0);
    style
}

/// The room for a name before a tag of `tag_width` cells and a space.
fn name_room(tag_width: usize) -> usize {
    INNER - 1 - 4 - tag_width - 1
}

fn row_box() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.overflow(Overflow::Clip);
    style
}

#[cfg(test)]
mod tests {
    use claude_hub::client::Update;
    use claude_hub::protocol::{HubInfo, ServerMsg, SessionInfo, SessionState};
    use tuidom::event::KeyCode;
    use tuidom_ui::testing::Harness;
    use tuidom_ui::use_document;

    use super::*;

    #[test]
    fn hub_lines_split_at_the_first_separator() {
        assert_eq!(
            hub_lines("jupiter connected via 127.0.0.1:7777"),
            (
                "jupiter connected".to_string(),
                "127.0.0.1:7777".to_string()
            )
        );
        assert_eq!(
            hub_lines("mars unreachable since 14:04 · the hub closed the connection"),
            (
                "mars unreachable".to_string(),
                "since 14:04 · the hub closed the connection".to_string()
            )
        );
        assert_eq!(
            hub_lines("mars connecting"),
            ("mars connecting".to_string(), String::new())
        );
        assert_eq!(
            hub_lines("a via b since c"),
            ("a".to_string(), "b since c".to_string())
        );
    }

    #[test]
    fn hub_cut_keeps_each_line_to_the_room_after_the_tag() {
        let long = format!("mars unreachable since 14:04 · {}", "x".repeat(80));
        let (first, second) = hub_cut(&long, None);
        assert_eq!(first, "mars unreachable");
        assert_eq!(second.chars().count(), INNER);
        assert!(second.starts_with("since 14:04 · x"), "{second}");
        assert!(second.ends_with('…'));
        let (_, second) = hub_cut("mars unreachable since 12 Dec 14:04 · gone", None);
        assert_eq!(second, "since 12 Dec 14:04 · gone");
        let (first, second) = hub_cut(&long, Some(2));
        assert_eq!(first, "mars unreachable");
        assert_eq!(second.chars().count(), INNER - 3);
        let (first, second) = hub_cut("mars connecting", Some(1));
        assert_eq!((first.as_str(), second.as_str()), ("mars connecting", ""));
    }

    fn row(hub: &str, id: &str, project: &str, state: State) -> SessionRow {
        SessionRow {
            hub_id: hub.into(),
            session_id: id.into(),
            project: project.into(),
            branch: Some("main".into()),
            machine: "jupiter".into(),
            name: None,
            state,
            stale: false,
            agents: Vec::new(),
            questions: 0,
            last_ms: 0,
            ended: false,
            away: false,
        }
    }

    #[test]
    fn a_heading_per_project_and_a_folded_one_hides_its_sessions() {
        let rows = vec![
            row("h", "a", "alpha", State::Idle),
            row("h", "b", "alpha", State::Busy),
            row("h", "c", "beta", State::Idle),
        ];
        let open = build(rows.clone(), &HashSet::new());
        assert_eq!(open.len(), 5);
        assert!(matches!(
            &open[0],
            Entry::Heading { project, count: 2, folded: false } if project == "alpha"
        ));
        let folded = build(rows, &HashSet::from(["alpha".to_string()]));
        assert_eq!(folded.len(), 3);
        assert_eq!(folded[1].key(), EntryKey::Project("beta".into()));
    }

    fn build(rows: Vec<SessionRow>, folded: &HashSet<String>) -> Vec<Entry> {
        listed(
            Listing {
                rows,
                ..Listing::default()
            },
            folded,
            true,
        )
    }

    fn listed(listing: Listing, folded: &HashSet<String>, gone_folded: bool) -> Vec<Entry> {
        entries(listing, folded, gone_folded, &BTreeMap::new())
    }

    fn start(id: &str, state: StartState, reason: Option<&str>, sent_ms: u64) -> StartView {
        StartView {
            backend: None,
            hub_id: "h".into(),
            start_id: id.into(),
            orchestrator: false,
            root: "/home/u/repos".into(),
            path: "claude/".into(),
            model: None,
            agent: None,
            resume: None,
            state,
            session_id: None,
            tmux_pane: None,
            reason: reason.map(str::to_string),
            output: None,
            trusted: false,
            on_board: false,
            sent_ms,
        }
    }

    fn agent_row(id: &str, busy: bool, waiting: bool) -> AgentRow {
        AgentRow {
            agent_id: id.into(),
            agent_type: "Explore".into(),
            description: format!("look at {id}"),
            busy,
            waiting,
        }
    }

    fn keys(list: &[Entry]) -> Vec<EntryKey> {
        list.iter().map(Entry::key).collect()
    }

    #[test]
    fn starts_come_first_with_their_word() {
        let now = 20 * 60_000;
        let mut gone_on_board = start("c", StartState::Ready, None, now - 1000);
        gone_on_board.on_board = true;
        let listing = Listing {
            rows: vec![row("h", "a", "alpha", State::Idle)],
            starts: vec![
                start("a", StartState::Starting, None, now - 1000),
                start("b", StartState::Failed, Some("untrusted"), now - 1000),
                gone_on_board,
                start("d", StartState::Failed, Some("no_hello"), now - 1000),
                start("e", StartState::Failed, Some("tmux_failed"), now - 1000),
                start("old", StartState::Starting, None, now - 10 * 60_000),
                start("oldfail", StartState::Failed, None, now - 2 * 60_000),
                start("lost", StartState::Lost, None, now - 1000),
            ],
            now_ms: now,
            ..Listing::default()
        };
        let list = listed(listing, &HashSet::new(), true);
        let words: Vec<_> = list
            .iter()
            .filter_map(|e| match e {
                Entry::Start { folder, word, .. } => Some((folder.as_str(), *word)),
                _ => None,
            })
            .collect();
        assert_eq!(
            words,
            [
                ("claude", StartWord::Starting),
                ("claude", StartWord::TrustPrompt),
                ("claude", StartWord::NoWord),
                ("claude", StartWord::Failed),
            ]
        );
        assert!(matches!(list[0], Entry::Start { .. }));
        assert!(matches!(list[4], Entry::Heading { .. }));
        let mut rooted = start("r", StartState::Starting, None, now);
        rooted.path = String::new();
        assert!(matches!(
            start_entry(&rooted, now),
            Some(Entry::Start { folder, .. }) if folder == "/home/u/repos"
        ));
    }

    fn orchestrator(hub: &str, machine: &str, session: Option<SessionRow>) -> OrchestratorRow {
        OrchestratorRow {
            hub_id: hub.into(),
            machine: machine.into(),
            connected: true,
            session,
        }
    }

    fn orchestrator_start(state: StartState, reason: Option<&str>, sent_ms: u64) -> StartView {
        StartView {
            orchestrator: true,
            ..start("o", state, reason, sent_ms)
        }
    }

    /// The note's lines joined, whether it is a failure, and the row's `starting` and `blocked`.
    fn noted(connected: bool, start: Option<StartView>) -> (String, bool, bool, bool) {
        let mut o = orchestrator("h", "jupiter", None);
        o.connected = connected;
        let list = listed(
            Listing {
                orchestrators: vec![o],
                starts: start.into_iter().collect(),
                now_ms: 20 * 60_000,
                ..Listing::default()
            },
            &HashSet::new(),
            true,
        );
        let Entry::Orchestrator {
            row: None,
            starting,
            blocked,
            ..
        } = &list[0]
        else {
            panic!("{list:?}");
        };
        let mut lines = Vec::new();
        let mut failed = false;
        for entry in &list[1..] {
            let Entry::OrchestratorNote {
                line,
                text,
                failed: f,
                ..
            } = entry
            else {
                panic!("an orchestrator start has no start row: {list:?}");
            };
            assert_eq!(*line, lines.len());
            assert!(text.width() <= INNER - 1 - 4, "{text}");
            lines.push(text.clone());
            failed = *f;
        }
        (lines.join(" "), failed, *starting, *blocked)
    }

    #[test]
    fn an_orchestrator_that_isnt_running_says_why() {
        let now = 20 * 60_000;
        let said =
            |text: &str, failed, starting, blocked| (text.to_string(), failed, starting, blocked);
        let idle = said("not running · enter starts it", false, false, false);
        let of = |state, reason| noted(true, Some(orchestrator_start(state, reason, now - 1000)));
        assert_eq!(noted(true, None), idle);
        assert_eq!(noted(false, None), said("unreachable", false, false, false));
        assert_eq!(
            of(StartState::Sending, None),
            said("asking the hub", false, true, true)
        );
        assert_eq!(
            of(StartState::Launched, None),
            said("waiting for Claude to start", false, true, true)
        );
        assert_eq!(
            of(StartState::Ready, None),
            said("opening the transcript", false, true, true)
        );
        assert_eq!(
            of(StartState::Failed, Some("untrusted")),
            said(
                "Claude asks whether to trust the folder: answer in the terminal",
                true,
                false,
                true
            )
        );
        assert_eq!(
            of(StartState::Failed, Some("unknown_agent")),
            said("No orchestrator agent on this machine", true, false, false)
        );
        assert_eq!(
            of(StartState::Failed, Some("running")),
            said("running · not connected yet", false, false, false)
        );
        assert_eq!(of(StartState::Lost, None), idle);
        for (state, reason) in [
            (StartState::Ready, None),
            (StartState::Failed, Some("running")),
        ] {
            let mut view = orchestrator_start(state, reason, now - 1000);
            view.on_board = true;
            assert_eq!(noted(true, Some(view)), idle);
        }
        let old = orchestrator_start(StartState::Starting, None, now - START_SHOWN_MS);
        assert_eq!(noted(true, Some(old)), idle);
        let old = orchestrator_start(StartState::Failed, Some("off"), now - FAILED_SHOWN_MS);
        assert_eq!(noted(true, Some(old)), idle);
    }

    #[test]
    fn orchestrators_come_first_with_their_tags_and_lines() {
        let mut busy = row("b", "o", "orch", State::Busy);
        busy.machine = "mars".into();
        busy.questions = 1;
        let listing = Listing {
            orchestrators: vec![
                orchestrator("a", "jupiter", None),
                orchestrator("b", "mars", Some(busy)),
            ],
            rows: vec![row("a", "s", "alpha", State::Idle)],
            starts: vec![start("s", StartState::Starting, None, 0)],
            ..Listing::default()
        };
        let tags = machine_tags(["jupiter", "mars"]);
        let list = entries(listing, &HashSet::new(), true, &tags);
        assert_eq!(
            keys(&list),
            [
                EntryKey::Orchestrator("a".into()),
                EntryKey::OrchestratorNote("a".into(), 0),
                EntryKey::OrchestratorNote("a".into(), 1),
                EntryKey::Orchestrator("b".into()),
                EntryKey::Detail("b".into(), "o".into()),
                EntryKey::Start("h".into(), "s".into()),
                EntryKey::Project("alpha".into()),
                EntryKey::Session("a".into(), "s".into()),
            ]
        );
        let tagged: Vec<_> = list
            .iter()
            .filter_map(|e| match e {
                Entry::Orchestrator { tag, .. } => tag.as_ref().map(|t| t.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(tagged, ["J", "M"]);
        assert!(list[3].shows("b", "o"));
        assert!(!list[0].shows("a", "s"));
    }

    #[test]
    fn start_words_and_text() {
        assert_eq!(StartWord::TrustPrompt.text(), "trust prompt");
        assert_eq!(StartWord::NoWord.text(), "no word yet");
        assert!(StartWord::Failed.failed() && !StartWord::Starting.failed());
        let (name, word) = start_text("claude", StartWord::Starting);
        assert_eq!((name.as_str(), word.as_str()), (" claude", "  starting"));
        let (name, word) = start_text("a-very-long-folder-name", StartWord::NoWord);
        assert!(
            name.chars().count() + word.chars().count() <= INNER - 1 - 2,
            "{name}{word}"
        );
        assert!(name.ends_with('…'));
    }

    #[test]
    fn detail_lines_follow_the_session_and_agents_follow_them() {
        let mut named = row("h", "a", "alpha", State::Busy);
        named.name = Some("Fix it".into());
        named.questions = 2;
        named.agents = (1..=5)
            .map(|i| agent_row(&format!("g{i}"), false, false))
            .collect();
        let mut quiet = row("h", "b", "alpha", State::Idle);
        quiet.name = Some("Other".into());
        quiet.branch = None;
        let unnamed = row("h", "c", "alpha", State::Idle);
        let list = build(vec![named, quiet, unnamed], &HashSet::new());
        let session = |s: &str| EntryKey::Session("h".into(), s.into());
        let detail = |s: &str| EntryKey::Detail("h".into(), s.into());
        let agent = |g: &str| EntryKey::Agent("h".into(), "a".into(), g.into());
        assert_eq!(
            keys(&list),
            [
                EntryKey::Project("alpha".into()),
                session("a"),
                detail("a"),
                agent("g1"),
                agent("g2"),
                agent("g3"),
                EntryKey::MoreAgents("h".into(), "a".into()),
                session("b"),
                session("c"),
            ]
        );
        assert!(matches!(
            &list[2],
            Entry::Detail { text, questions: 2, .. } if text == "main"
        ));
        assert!(matches!(&list[6], Entry::MoreAgents { count: 2, .. }));
    }

    #[test]
    fn a_stale_row_says_unreachable() {
        let mut stale = row("h", "a", "alpha", State::Stale);
        stale.stale = true;
        stale.name = Some("Fix it".into());
        let list = build(vec![stale], &HashSet::new());
        assert!(matches!(
            &list[2],
            Entry::Detail { text, questions: 0, .. } if text == "main · unreachable"
        ));
        let mut plain = row("h", "b", "alpha", State::Idle);
        plain.stale = true;
        let list = build(vec![plain], &HashSet::new());
        assert!(matches!(
            &list[2],
            Entry::Detail { text, .. } if text == "unreachable"
        ));
    }

    #[test]
    fn a_folded_project_hides_the_lines_under_its_sessions() {
        let mut r = row("h", "a", "alpha", State::Busy);
        r.questions = 1;
        r.agents = vec![agent_row("g1", true, false)];
        let list = build(vec![r], &HashSet::from(["alpha".to_string()]));
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn the_gone_section_is_folded_by_default() {
        let mut ended = row("h", "e", "alpha", State::Ended);
        ended.ended = true;
        ended.last_ms = 1_000;
        let mut away = row("h", "w", "beta", State::Away);
        away.away = true;
        away.last_ms = 5_000;
        let now = 5_000 + 5 * 60_000;
        let listing = Listing {
            rows: vec![row("h", "a", "alpha", State::Idle)],
            gone: vec![away, ended],
            now_ms: now,
            ..Listing::default()
        };
        let closed = listed(listing.clone(), &HashSet::new(), true);
        assert_eq!(closed.len(), 3);
        assert!(matches!(
            closed[2],
            Entry::GoneHeading {
                count: 2,
                folded: true
            }
        ));
        assert_eq!(closed[2].key(), EntryKey::Gone);
        let open = listed(listing, &HashSet::new(), false);
        assert_eq!(open.len(), 7);
        assert!(matches!(&open[4], Entry::Detail { text, .. } if text == "beta · away 5m ago"));
        assert!(matches!(&open[6], Entry::Detail { text, .. } if text == "alpha · ended 5m ago"));
        assert_eq!(open[3].key(), EntryKey::Session("h".into(), "w".into()));
    }

    #[test]
    fn gone_headings_and_counts_read_plainly() {
        assert_eq!(gone_heading_text(3, true), "▸ Ended or away  3");
        assert_eq!(gone_heading_text(3, false), "▾ Ended or away  3");
        assert_eq!(notices_text(1), "1 notification");
        assert_eq!(notices_text(2), "2 notifications");
        assert_eq!(more_agents_text(1), "    +1 agent");
        assert_eq!(more_agents_text(4), "    +4 agents");
    }

    #[test]
    fn detail_spans_cut_to_the_room() {
        assert_eq!(detail_text("main", 0, 21), ("main".into(), String::new()));
        assert_eq!(detail_text("", 1, 21), (String::new(), "1 question".into()));
        assert_eq!(
            detail_text("main", 3, 21),
            ("main ".into(), "3 questions".into())
        );
        let (text, count) = detail_text("a-rather-long-branch-name", 2, 21);
        assert_eq!(count, "2 questions");
        assert!(
            text.chars().count() + count.chars().count() <= 21,
            "{text}{count}"
        );
        assert!(text.contains('…'));
        let (text, count) = detail_text("x", 2, 8);
        assert_eq!((text.as_str(), count.chars().count()), ("", 8));
    }

    #[test]
    fn an_agent_line_is_type_and_description_cut() {
        let mut a = agent_row("g1", false, false);
        assert_eq!(agent_text(&a), "Explore  look at g1");
        a.description = "an exceedingly long description".into();
        let text = agent_text(&a);
        assert_eq!(text.chars().count(), INNER - 1 - 6);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn needs_you_has_a_line_for_each_kind_that_waits() {
        assert!(needs_you(Waiting::default()).is_empty());
        let all = needs_you(Waiting {
            questions: 2,
            unseen: 3,
            open: 1,
            notices: 1,
        });
        let shown: Vec<(&str, &str)> = all.iter().map(|l| (l.text.as_str(), l.key)).collect();
        assert_eq!(
            shown,
            [
                ("2 open questions", "a"),
                ("3 to review", "R"),
                ("1 notification", "N")
            ]
        );
        assert_eq!(all[0].tone, LabelTone::Warning);
        assert_eq!(all[1].action, Action::Drawer(Tab::Review));
    }

    #[test]
    fn with_only_open_actions_the_review_line_says_how_many_are_open_in_muted() {
        let lines = needs_you(Waiting {
            open: 2,
            ..Waiting::default()
        });
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "2 open");
        assert_eq!(lines[0].tone, LabelTone::Muted);
        assert_eq!(lines[0].key, "R");
    }

    #[test]
    fn marks_follow_the_state() {
        assert_eq!(mark_of(&row("h", "a", "p", State::Busy)), Mark::Spinner);
        assert_eq!(
            mark_of(&row("h", "a", "p", State::Agents)),
            Mark::AgentSpinner
        );
        assert_eq!(
            mark_of(&row("h", "a", "p", State::Tasks)),
            Mark::AgentSpinner
        );
        assert_eq!(
            mark_of(&row("h", "a", "p", State::Waiting)),
            Mark::Dot(style::WARNING)
        );
        assert_eq!(
            mark_of(&row("h", "a", "p", State::Idle)),
            Mark::Dot(style::MUTED_FOREGROUND)
        );
        assert_eq!(mark_of(&row("h", "a", "p", State::Away)), Mark::Ring);
        let mut stale = row("h", "a", "p", State::Idle);
        stale.stale = true;
        assert_eq!(mark_of(&stale), Mark::Ring);
    }

    #[test]
    fn headings_and_empty_texts() {
        assert_eq!(heading_text("claude", 3, false), "▾ claude  3");
        assert_eq!(heading_text("claude", 3, true), "▸ claude  3");
        assert_eq!(empty_text(0, 0).0[0], "No hub paired");
        assert_eq!(
            empty_text(1, 0),
            (vec!["Nothing running"], Some(("n", "new session")))
        );
        assert_eq!(
            empty_text(1, 2),
            (vec!["No session open"], Some(("enter", "open")))
        );
    }

    #[test]
    fn a_name_is_cut_to_the_room_and_the_tag_follows() {
        let mut r = row("h", "a", "p", State::Idle);
        r.name = Some("a very long session name that cannot fit".into());
        let (name, tail) = session_text(&r, None);
        assert!(name.chars().count() <= INNER - 5, "{name}");
        assert_eq!(tail, "");
        let tags = machine_tags(["jupiter", "mars"]);
        let (name, tail) = session_text(&r, tags.get("jupiter"));
        assert_eq!(tail, "J");
        assert_eq!(name.chars().count(), 20, "{name}");
        assert_eq!(name_room(1), 19);
        assert_eq!(name_room(2), 18);
    }

    fn session(id: &str, last_hello_ms: u64) -> SessionState {
        SessionState {
            info: SessionInfo {
                backend: "claude".into(),
                capabilities: Default::default(),
                limits: Vec::new(),
                role: None,
                session_id: id.into(),
                machine: "jupiter".into(),
                cwd: format!("/r/{id}"),
                repo_root: Some(format!("/r/{id}")),
                repo_remote: None,
                branch: Some("main".into()),
                tmux_pane: None,
                tmux: None,
                name: None,
                model: None,
                agent_type: None,
                first_seen_ms: 1,
                last_hello_ms,
                hellos: 1,
                connected: true,
                busy: false,
                ended: None,
                context: None,
                cleared_from: None,
                effort: None,
                controls: None,
                spend: None,
                active_ms: None,
                tasks: Vec::new(),
                crons: Vec::new(),
                project: None,
            },
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        }
    }

    fn list_sessions(board: &SharedBoard, sessions: Vec<SessionState>) {
        let snapshot = Update::Message(ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "jupiter".into(),
                hub_id: "h".into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "0".into(),
                features: Vec::new(),
            },
            seq: 1,
            sessions,
            notifications: Vec::new(),
        });
        let connected = Update::Connected {
            address: "a:1".into(),
        };
        board.change(|b| {
            b.apply("h", &connected, 0);
            b.apply("h", &snapshot, 0);
        });
    }

    /// The column in a harness of its own, which lists `sessions` as soon as its selection moves to
    /// `at`. Effects run in the order they were made, so this one, made first, writes to the board
    /// after the column has placed its selection and before it reads it back, as a hub's thread can.
    fn mount(
        at: usize,
        sessions: impl Fn() -> Vec<SessionState> + Send + Sync + 'static,
    ) -> (Harness, Side) {
        let listed = Arc::new(sessions);
        let made = Arc::new(Mutex::new(None));
        let out = Arc::clone(&made);
        let mut h = Harness::new(60, 20, move || {
            let sessions = SharedSessions::new(state(0u64));
            let board = SharedBoard::new(state(0u64));
            let tz = Arc::new(TimeZone::UTC);
            let links = hubs::Links::new(Vec::new());
            let session = Session::new(
                sessions.clone(),
                board.clone(),
                links,
                Arc::clone(&tz),
                use_document(),
            );
            let questions = derived(|| 0usize);
            let side = Side::new(sessions, board, session, tz, questions, state(0u64));
            let (board, selected) = (side.board.clone(), side.selected);
            let listed = Arc::clone(&listed);
            effect(move || {
                if selected.get() == at {
                    list_sessions(&board, listed());
                }
            });
            let view = side.view();
            *out.lock().unwrap() = Some(side);
            view
        });
        h.screen();
        let side = made.lock().unwrap().clone().unwrap();
        (h, side)
    }

    fn selected_key(side: &Side) -> Option<EntryKey> {
        untracked(|| side.entries().get(side.selected.get()).map(Entry::key))
    }

    #[tokio::test]
    async fn sessions_that_come_while_the_empty_list_is_placed_get_the_first_one_selected() {
        let (mut h, side) = mount(0, || vec![session("alpha", 1)]);
        let screen = h.screen();
        assert_eq!(
            selected_key(&side),
            Some(EntryKey::Session("h".into(), "alpha".into())),
            "{screen}"
        );
    }

    /// `shown` drawn with `alpha` selected, then `then` listed, and Enter or a click on `alpha`'s
    /// row handled before the next frame, with the change applied to the view (`flushed`) or not.
    /// The session it opened, if any.
    fn opened_when_listed_late(
        shown: Vec<SessionState>,
        then: Vec<SessionState>,
        flushed: bool,
        click: bool,
    ) -> Option<String> {
        let (mut h, side) = mount(usize::MAX - 1, Vec::new);
        list_sessions(&side.board, vec![session("alpha", 1)]);
        h.press(KeyCode::Tab);
        list_sessions(&side.board, shown);
        let (x, heading) = h.find_text("alpha").unwrap();
        assert_eq!(
            selected_key(&side),
            Some(EntryKey::Session("h".into(), "alpha".into()))
        );
        list_sessions(&side.board, then);
        // Through the runtime: the harness's own actions draw a frame first.
        if flushed {
            h.runtime().pump();
        }
        if click {
            h.runtime().simulate_click(x + 2, heading + 1);
        } else {
            h.runtime().simulate_key(KeyCode::Enter);
        }
        untracked(|| side.session.open.get()).map(|t| t.session_id)
    }

    #[tokio::test]
    async fn a_session_listed_above_before_the_next_frame_isnt_opened_in_place_of_the_shown_one() {
        let mut opened = Vec::new();
        for (flushed, click) in [(false, false), (false, true), (true, false), (true, true)] {
            let shown = vec![session("alpha", 1)];
            let then = vec![session("alpha", 1), session("beta", 2)];
            let id = opened_when_listed_late(shown, then, flushed, click);
            opened.push((flushed, click, id));
        }
        // tuidom drops a click on a row rebuilt since the frame.
        opened.retain(|(flushed, click, id)| match id {
            None => !(*flushed && *click),
            Some(id) => id != "alpha",
        });
        assert!(opened.is_empty(), "(flushed, click, opened): {opened:?}");
    }

    #[tokio::test]
    async fn a_session_gone_before_the_next_frame_opens_nothing_in_its_place() {
        let mut opened = Vec::new();
        for (flushed, click) in [(false, false), (false, true), (true, true)] {
            let shown = vec![session("alpha", 1), session("beta", 2)];
            let then = vec![session("gamma", 1), session("beta", 2)];
            let id = opened_when_listed_late(shown, then, flushed, click);
            opened.push((flushed, click, id));
        }
        opened.retain(|(.., id)| id.is_some());
        assert!(opened.is_empty(), "(flushed, click, opened): {opened:?}");
    }

    #[tokio::test]
    async fn a_session_listed_above_while_the_first_is_placed_leaves_the_selection() {
        let (mut h, side) = mount(1, || vec![session("alpha", 1), session("beta", 2)]);
        list_sessions(&side.board, vec![session("alpha", 1)]);
        let screen = h.screen();
        assert!(screen.contains("beta"), "{screen}");
        assert_eq!(
            selected_key(&side),
            Some(EntryKey::Session("h".into(), "alpha".into())),
            "{screen}"
        );
    }

    fn tags(machines: &[&str]) -> Vec<(String, String, &'static str)> {
        machine_tags(machines)
            .into_iter()
            .map(|(m, t)| (m, t.text, t.colour))
            .collect()
    }

    #[test]
    fn a_tag_is_a_letter_then_two_then_a_place() {
        assert_eq!(
            tags(&["mars", "jupiter"]),
            [
                ("jupiter".into(), "J".into(), style::CHART[1]),
                ("mars".into(), "M".into(), style::CHART[2]),
            ]
        );
        let names: Vec<_> = tags(&["mars", "mercury"])
            .into_iter()
            .map(|t| t.1)
            .collect();
        assert_eq!(names, ["Ma", "Me"]);
        let names: Vec<_> = tags(&["mars2", "mars"]).into_iter().map(|t| t.1).collect();
        assert_eq!(names, ["M1", "M2"]);
        let all = machine_tags(["a", "b", "c", "d"]);
        assert_eq!(all["a"].colour, all["d"].colour);
        assert!(all.values().all(|t| t.width == 1));
        assert_eq!(machine_tags(["mars", "mars", ""]).len(), 1);
    }
}
