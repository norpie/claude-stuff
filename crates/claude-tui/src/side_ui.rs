//! The session screen's left column: the title, the counts and hubs, and every session grouped
//! by project.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use jiff::tz::TimeZone;
use tuidom::style::{Color, EdgeInsets, FlexDirection, FlexGap, Length, Overflow, Style, TextWrap};
use tuidom_components::{
    Fact, FactLine, FactLineProps, Label, LabelProps, LabelTone, List, ListProps, ProgressBar,
    ProgressBarProps, Spinner, SpinnerProps, Tone,
};
use tuidom_ui::{
    Callback, Derived, Signal, View, derived, effect, on_mount, state, untracked, view,
};

use claude_transcript::starts::{StartState, StartView};

use crate::board::{AgentRow, Board, SessionRow, State, group_rows};
use crate::hubs::{self, SharedBoard, SharedSessions};
use crate::inbox_ui::age_text;
use crate::queue_ui::{Queue, kind_tone, kind_word};
use crate::session_ui::{Pane, Session, Target};
use crate::ui::{bold, cell, grow, hub_text, hub_tone, muted, session_facts};
use crate::usage_text::{self, Level};

/// The left column's width, padding included.
pub const LEFT: u16 = 30;

/// The room inside the column's padding.
const INNER: usize = LEFT as usize - 4;

/// One row of the session list.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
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

/// A machine's short mark: one or two letters in a chart colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub colour: &'static str,
    /// The widest tag's width, so the tags line up on the right.
    pub width: usize,
}

const TAG_COLOURS: [&str; 3] = ["--chart-2", "--chart-3", "--chart-5"];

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
            let colour = TAG_COLOURS[i % TAG_COLOURS.len()];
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
    Start(String, String),
    Gone,
    Detail(String, String),
    Agent(String, String, String),
    MoreAgents(String, String),
}

impl Entry {
    pub fn key(&self) -> EntryKey {
        match self {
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

/// The list's entries: this client's starts, a heading per project with its sessions (each with
/// its detail and agents) unless the project is folded, then the ended and away sessions under
/// their own heading.
pub fn entries(
    listing: Listing,
    folded: &HashSet<String>,
    gone_folded: bool,
    tags: &BTreeMap<String, Tag>,
) -> Vec<Entry> {
    let mut out: Vec<Entry> = listing
        .starts
        .iter()
        .filter_map(|s| start_entry(s, listing.now_ms))
        .collect();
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
        State::Waiting => Mark::Dot("--warning"),
        State::Busy => Mark::Spinner,
        State::Agents | State::Tasks => Mark::AgentSpinner,
        State::Idle => Mark::Dot("--muted-foreground"),
    }
}

/// A heading's text.
pub fn heading_text(project: &str, count: usize, folded: bool) -> String {
    format!("{} {project}  {count}", if folded { '▸' } else { '▾' })
}

/// What an empty middle says and the hint under it.
pub fn empty_text(hubs: usize, sessions: usize) -> (&'static str, &'static str) {
    if hubs == 0 {
        ("No hub paired", "claude-tui pair '<payload>'")
    } else if sessions == 0 {
        ("Nothing running", "n new session")
    } else {
        ("No session open", "enter on a session opens it here")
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

/// What the queue teaser says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Teaser {
    /// `To review` with the unseen count, or `nothing waiting · N open`.
    pub head: String,
    pub quiet: bool,
    /// The first unseen items.
    pub items: Vec<TeaserItem>,
    pub more: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TeaserItem {
    pub kind: String,
    pub tone: LabelTone,
    /// ` · project · age`, with `sending…` for the age while the hub hasn't answered, and
    /// ` · updated` when the item has lines the user hasn't seen.
    pub meta: String,
    pub title: String,
    /// The item's first body line.
    pub body: Option<String>,
    pub hub_id: String,
    pub item_id: String,
}

/// How many unseen items the teaser shows.
const TEASER_ITEMS: usize = 3;

pub fn teaser_of(queue: &claude_transcript::queue::QueueView, now_ms: u64) -> Teaser {
    let unseen = queue.unseen.len();
    let open = queue.open.len();
    if unseen == 0 {
        if open == 0 {
            return Teaser::default();
        }
        return Teaser {
            head: format!("nothing waiting · {open} open"),
            quiet: true,
            ..Teaser::default()
        };
    }
    let items = queue
        .unseen
        .iter()
        .take(TEASER_ITEMS)
        .map(|it| {
            let kind = kind_word(it.item.kind).to_string();
            let age = if it.pending.is_some() {
                "sending…".to_string()
            } else {
                age_text(it.item.updated_ms, now_ms)
            };
            let updated = if it.item.new_lines.is_empty() {
                ""
            } else {
                " · updated"
            };
            let tail = format!(" · {age}{updated}");
            let room = INNER.saturating_sub(kind.chars().count());
            // The project gives way first: ` · ` and the tail stay whole.
            let project_room = room.saturating_sub(3 + tail.chars().count());
            let project = if project_room == 0 {
                String::new()
            } else {
                cell(&it.project_name, project_room).trim_end().to_string()
            };
            let meta = if project.is_empty() {
                cell(&tail, room).trim_end().to_string()
            } else {
                format!(" · {project}{tail}")
            };
            TeaserItem {
                meta,
                kind,
                tone: kind_tone(it.item.kind),
                title: cell(&it.item.title, INNER).trim_end().to_string(),
                body: it
                    .item
                    .lines
                    .first()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| cell(l.trim(), INNER).trim_end().to_string()),
                hub_id: it.hub_id.clone(),
                item_id: it.item.id.clone(),
            }
        })
        .collect();
    Teaser {
        head: unseen.to_string(),
        quiet: false,
        items,
        more: (unseen > TEASER_ITEMS).then(|| format!("+{} more", unseen - TEASER_ITEMS)),
    }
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

/// A click on the teaser: an item by its place, or the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Click {
    Item(usize),
    Queue,
}

/// The session list and what stands over it.
#[derive(Clone)]
pub struct Side {
    sessions: SharedSessions,
    queue: Queue,
    board: SharedBoard,
    session: Session,
    tz: Arc<TimeZone>,
    questions: Derived<usize>,
    folded: Signal<HashSet<String>>,
    /// The `Ended or away` section; folded until opened.
    gone_folded: Signal<bool>,
    selected: Signal<usize>,
}

impl Side {
    pub fn new(
        sessions: SharedSessions,
        queue: Queue,
        board: SharedBoard,
        session: Session,
        tz: Arc<TimeZone>,
        questions: Derived<usize>,
    ) -> Side {
        Side {
            sessions,
            queue,
            board,
            session,
            tz,
            questions,
            folded: state(HashSet::new()),
            gone_folded: state(true),
            selected: state(usize::MAX),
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
                rows: b.rows(),
                gone: b.gone(),
                starts,
                now_ms,
            };
            entries(listing, &folded, gone_folded, &tags_of(b))
        })
    }

    /// The teaser has unseen items or open ones to show.
    pub fn teaser_shown(&self) -> bool {
        self.sessions.revision().get();
        let now = hubs::now_ms();
        self.sessions.read(|s| {
            let view = s.queue_view(now);
            !view.unseen.is_empty() || !view.open.is_empty()
        })
    }

    /// The paired hubs and the sessions listed, for the empty middle.
    pub fn empty(&self) -> Derived<(&'static str, &'static str)> {
        let board = self.board.clone();
        derived(move || board.read(|b| empty_text(b.hub_count(), b.rows().len())))
    }

    fn activate(&self, entries: &[Entry], at: usize) {
        match entries.get(at) {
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
        effect(move || {
            let at = sel.get();
            let key = untracked(|| list.with(|l| l.get(at).map(Entry::key)));
            if key.is_some() && key != untracked(|| selected_key.get()) {
                selected_key.set(key);
            }
        });
        effect(move || {
            let key = untracked(|| selected_key.get());
            let found = list.with(|l| {
                key.as_ref()
                    .and_then(|k| l.iter().position(|e| e.key() == *k))
            });
            let n = count.get();
            let cur = untracked(|| sel.get());
            // The first selection is the first session, so Enter opens something.
            let first = || {
                list.with(|l| l.iter().position(|e| matches!(e, Entry::Session { .. })))
                    .unwrap_or(0)
            };
            let at = found.unwrap_or_else(|| {
                if key.is_none() {
                    first()
                } else {
                    cur.min(n.saturating_sub(1))
                }
            });
            if at != cur {
                sel.set(at);
            }
            let now = list.with(|l| l.get(at).map(Entry::key));
            if now.is_some() && now != key {
                selected_key.set(now);
            }
        });
        let open = self.session.open;
        effect(move || {
            if let Some(Target {
                hub_id, session_id, ..
            }) = open.get()
            {
                let key = EntryKey::Session(hub_id, session_id);
                let found = untracked(|| list.with(|l| l.iter().position(|e| e.key() == key)));
                if let Some(at) = found {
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
            let questions = self.questions;
            let sessions = self.sessions.clone();
            derived(move || {
                let ended = board.read(Board::ended_count);
                let live = board.read(|b| b.rows().len());
                let mut facts = session_facts(live, ended, questions.get(), 0);
                sessions.revision().get();
                let notices = sessions.read(|s| s.notices().len());
                if notices > 0 {
                    facts.push(Fact::new(notices_text(notices)).tone(LabelTone::Accent));
                }
                // The counts on one line, each thing needing the user on a line of its own.
                let rest = facts.split_off(2);
                let mut lines = vec![facts];
                lines.extend(rest.into_iter().map(|f| vec![f]));
                lines
            })
        };

        let wrap = self.session.list_wrap();
        let host = self.session.clone();
        on_mount(move || host.apply_pending());
        let focus = self.session.pane_signal();
        let on_activate = {
            let this = this.clone();
            move |at: usize| {
                let entries = untracked(|| list.get());
                this.activate(&entries, at);
            }
        };
        let on_activate = Callback::new(on_activate);
        let row_click = on_activate.clone();
        let render = Callback::new(move |i: usize| -> View {
            let entry = list.with(|l| l.get(i).cloned());
            let click = row_click.clone();
            match entry {
                None => view! { box { style: row_box() } },
                Some(Entry::Heading {
                    project,
                    count,
                    folded,
                }) => {
                    let label = cell(&heading_text(&project, count, folded), INNER - 1);
                    view! {
                        box {
                            style: hub_row(),
                            on_click: move |_| click.call(i),
                            text(label.trim_end().to_string()) { style: bold() },
                        }
                    }
                }
                Some(Entry::Start { folder, word, .. }) => {
                    let (name, word_text) = start_text(&folder, word);
                    let failed = word.failed();
                    view! {
                        box {
                            style: hub_row(),
                            text("  "),
                            if failed {
                                text("●") { style: colored("--destructive") },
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
                            style: hub_row(),
                            on_click: move |_| click.call(i),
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
                            style: hub_row(),
                            on_click: move |_| click.call(i),
                            text("    "),
                            text(text) { style: muted() },
                            text(count) { style: colored("--warning") },
                        }
                    }
                }
                Some(Entry::Agent { agent, .. }) => {
                    let label = agent_text(&agent);
                    let (busy, waiting) = (agent.busy, agent.waiting);
                    view! {
                        box {
                            style: hub_row(),
                            on_click: move |_| click.call(i),
                            text("    "),
                            if busy {
                                Spinner {},
                            },
                            if !busy && waiting {
                                text("◐") { style: colored("--primary") },
                            },
                            if !busy && !waiting {
                                text("●") { style: colored("--muted-foreground") },
                            },
                            text(format!(" {label}")) { style: muted() },
                        }
                    }
                }
                Some(Entry::MoreAgents { count, .. }) => {
                    view! {
                        box {
                            style: hub_row(),
                            on_click: move |_| click.call(i),
                            text(more_agents_text(count)) { style: muted() },
                        }
                    }
                }
                Some(Entry::Session { row, tag }) => {
                    let (name, tag_text) = session_text(&row, tag.as_ref());
                    let tag_colour = tag.as_ref().map_or("--muted-foreground", |t| t.colour);
                    let mark = mark_of(&row);
                    let current = open_marker(&open, &row);
                    let mut label_style = Style::new();
                    label_style.bold(current);
                    if row.stale {
                        label_style.color(Color::var("--muted-foreground"));
                    }
                    view! {
                        box {
                            style: hub_row(),
                            on_click: move |_| click.call(i),
                            text("  "),
                            match mark {
                                Mark::Spinner => { view! { Spinner {} } },
                                Mark::AgentSpinner => { view! {
                                    frames(SPINNER_FRAMES, SPINNER_INTERVAL) { style: colored("--muted-foreground") }
                                } },
                                Mark::Dot(var) => { view! { text("●") { style: colored(var) } } },
                                Mark::Ring => { view! { text("○") { style: colored("--muted-foreground") } } },
                            },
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
        let teaser = {
            let sessions = self.sessions.clone();
            derived(move || {
                sessions.revision().get();
                let now = hubs::now_ms();
                sessions.read(|s| teaser_of(&s.queue_view(now), now))
            })
        };
        let has_teaser = derived(move || teaser.with(|t| !t.head.is_empty()));
        let has_more = derived(move || teaser.with(|t| t.more.is_some()));
        let is_quiet = derived(move || teaser.with(|t| t.quiet));
        let head = derived(move || teaser.with(|t| t.head.clone()));
        let items = derived(move || teaser.with(|t| t.items.clone()));
        let more = derived(move || teaser.with(|t| t.more.clone().unwrap_or_default()));
        let clicked = state(None::<Click>);
        {
            let queue = self.queue.clone();
            effect(move || {
                let Some(click) = clicked.get() else { return };
                clicked.set(None);
                match click {
                    Click::Queue => queue.show(),
                    Click::Item(at) => {
                        let item = untracked(|| {
                            teaser.with(|t| {
                                t.items
                                    .get(at)
                                    .map(|i| (i.hub_id.clone(), i.item_id.clone()))
                            })
                        });
                        match item {
                            Some((hub, id)) => queue.show_item(&hub, &id),
                            None => queue.show(),
                        }
                    }
                }
            });
        }

        view! {
            box {
                style: column_style(),
                box {
                    style: group_style(),
                    text("claude-tui") { style: bold() },
                    each _, line in counts.get() key = line.iter().map(|f| f.text.clone()).collect::<Vec<_>>().join("|") {
                        FactLine { facts: line.clone(), style: wrapping() }
                    },
                    each i, hub in hub_facts.get() key = format!("{i}:{}:{:?}", hub.first, hub.under) {
                        box {
                            style: group_style(),
                            box {
                                style: hub_row(),
                                if let Some(tag) = hub.tag.clone() {
                                    text(format!("{} ", tag.text)) { style: colored(tag.colour) },
                                },
                                Label { text: hub.first.clone(), tone: hub.tone },
                            },
                            if let Some((pad, second)) = hub.under.clone() {
                                box {
                                    style: hub_row(),
                                    text(pad.clone()),
                                    text(second.clone()) { style: muted() },
                                },
                            },
                        }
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
                        style: group_style(),
                        each _, bar in bars.get() key = bar.key.clone() {
                            box {
                                style: bar_row(),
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
                if has_teaser.get() {
                    box {
                        style: group_style(),
                        if is_quiet.get() {
                            box {
                                style: hub_row(),
                                on_click: move |_| clicked.set(Some(Click::Queue)),
                                text(head.get()) { style: muted() },
                            }
                        },
                        if !is_quiet.get() {
                            box {
                                style: hub_row(),
                                on_click: move |_| clicked.set(Some(Click::Queue)),
                                text("To review") { style: bold() },
                                text(format!("  {}", head.get())) { style: muted() },
                            }
                        },
                        each at, item in items.get() key = format!("{at}|{}|{}|{}|{}", item.hub_id, item.item_id, item.meta, item.body.is_some()) {
                            box {
                                style: group_style(),
                                on_click: move |_| clicked.set(Some(Click::Item(at))),
                                box {
                                    style: hub_row(),
                                    Label { text: item.kind.clone(), tone: item.tone },
                                    text(item.meta.clone()) { style: muted() },
                                },
                                text(item.title.clone()),
                                if let Some(body) = item.body.clone() {
                                    text(body) { style: muted() },
                                },
                            },
                        },
                        if has_more.get() {
                            box {
                                style: hub_row(),
                                on_click: move |_| clicked.set(Some(Click::Queue)),
                                text(more.get()) { style: muted() },
                            }
                        },
                    },
                },
            }
        }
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
    // Indent 2, mark 1, space 1, and the row's bar column.
    let room = INNER - 1 - 4;
    if let Some(tag) = tag {
        let name = cell(&row.label(), name_room(tag.width));
        (
            format!("{name} "),
            format!("{:>width$}", tag.text, width = tag.width),
        )
    } else {
        (
            cell(&row.label(), room).trim_end().to_string(),
            String::new(),
        )
    }
}

fn level_tone(level: Level) -> Tone {
    match level {
        Level::Normal => Tone::Default,
        Level::Warning => Tone::Warning,
        Level::Critical => Tone::Destructive,
    }
}

fn bar_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.flex_shrink(0.0);
    style
}

/// The room left of the label and the percent: 5, a space, the bar, a space, 6.
fn bar_track() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(u16::try_from(INNER - 13).unwrap_or(1)));
    style.flex_shrink(0.0);
    style
}

fn colored(var: &str) -> Style {
    let mut style = Style::new();
    style.color(Color::var(var));
    style
}

/// The room for a name before a tag of `tag_width` cells and a space.
fn name_room(tag_width: usize) -> usize {
    INNER - 1 - 4 - tag_width - 1
}

fn hub_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style
}

fn row_box() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.overflow(Overflow::Clip);
    style
}

fn wrapping() -> Style {
    let mut style = Style::new();
    style.text_wrap(TextWrap::Wrap);
    style
}

fn group_style() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

/// The column: on `--card`, padded `1 2`, its groups a row apart.
fn column_style() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(LEFT));
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style.background(Color::var("--card"));
    style.padding(EdgeInsets::symmetric(2, 1));
    style.gap(FlexGap::new(1, 0));
    style
}

#[cfg(test)]
mod tests {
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
            hub_id: "h".into(),
            start_id: id.into(),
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

    fn queue_item(
        id: &str,
        pending: bool,
        lines: &[&str],
        new: bool,
    ) -> claude_transcript::queue::ItemView {
        use claude_hub::protocol::{QueueItem, QueueKind, QueueProject};
        claude_transcript::queue::ItemView {
            item: QueueItem {
                id: id.into(),
                project: QueueProject {
                    id: "p".into(),
                    name: "claude".into(),
                    path: "/w".into(),
                },
                key: "k".into(),
                kind: QueueKind::Done,
                title: format!("title {id}"),
                lines: lines.iter().map(|l| l.to_string()).collect(),
                new_lines: if new { vec![0] } else { Vec::new() },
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
            can_answer: false,
            pending: pending.then_some("seen"),
            refused: None,
        }
    }

    #[test]
    fn a_long_project_name_is_cut_before_the_age_and_updated() {
        let mut long = queue_item("1", false, &[], true);
        long.project_name = "a-very-long-project-name".into();
        let view = claude_transcript::queue::QueueView {
            unseen: vec![long],
            ..Default::default()
        };
        let meta = &teaser_of(&view, 3 * 60_000).items[0].meta;
        assert!(meta.ends_with(" · 3m · updated"), "{meta}");
        assert!(meta.contains('…'), "{meta}");
        assert!(meta.chars().count() + "done".len() <= INNER, "{meta}");
    }

    #[test]
    fn the_teaser_shows_three_items_and_counts_the_rest() {
        let view = claude_transcript::queue::QueueView {
            unseen: vec![
                queue_item("1", false, &["first line", "second"], false),
                queue_item("2", true, &[], false),
                queue_item("3", false, &[], true),
                queue_item("4", false, &[], false),
                queue_item("5", false, &[], false),
            ],
            ..Default::default()
        };
        let teaser = teaser_of(&view, 3 * 60_000);
        assert_eq!(teaser.head, "5");
        assert_eq!(teaser.items.len(), 3);
        assert_eq!(teaser.more.as_deref(), Some("+2 more"));
        assert_eq!(teaser.items[0].meta, " · claude · 3m");
        assert_eq!(teaser.items[0].body.as_deref(), Some("first line"));
        assert_eq!(teaser.items[1].meta, " · claude · sending…");
        assert_eq!(teaser.items[1].body, None);
        assert_eq!(teaser.items[2].meta, " · cla… · 3m · updated");
        assert_eq!(teaser.items[2].title, "title 3");
        let none = teaser_of(&claude_transcript::queue::QueueView::default(), 0);
        assert!(none.head.is_empty() && none.items.is_empty());
        let open = claude_transcript::queue::QueueView {
            open: vec![queue_item("1", false, &[], false)],
            ..Default::default()
        };
        let quiet = teaser_of(&open, 0);
        assert!(quiet.quiet && quiet.head == "nothing waiting · 1 open");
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
            Mark::Dot("--warning")
        );
        assert_eq!(
            mark_of(&row("h", "a", "p", State::Idle)),
            Mark::Dot("--muted-foreground")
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
        assert_eq!(empty_text(0, 0).0, "No hub paired");
        assert_eq!(empty_text(1, 0), ("Nothing running", "n new session"));
        assert_eq!(
            empty_text(1, 2),
            ("No session open", "enter on a session opens it here")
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
                ("jupiter".into(), "J".into(), "--chart-2"),
                ("mars".into(), "M".into(), "--chart-3"),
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
