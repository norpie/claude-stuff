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

use crate::board::{Board, SessionRow, State, group_rows};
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
    machine_tags(hubs.chain(rows))
}

/// What identifies an entry across updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKey {
    Project(String),
    Session(String, String),
}

impl Entry {
    pub fn key(&self) -> EntryKey {
        match self {
            Entry::Heading { project, .. } => EntryKey::Project(project.clone()),
            Entry::Session { row, .. } => {
                EntryKey::Session(row.hub_id.clone(), row.session_id.clone())
            }
        }
    }
}

/// The list's entries: a heading per project, then its sessions unless the project is folded.
pub fn entries(
    rows: Vec<SessionRow>,
    folded: &HashSet<String>,
    tags: &BTreeMap<String, Tag>,
) -> Vec<Entry> {
    let mut out = Vec::new();
    for group in group_rows(rows) {
        let is_folded = folded.contains(&group.project);
        out.push(Entry::Heading {
            project: group.project.clone(),
            count: group.rows.len(),
            folded: is_folded,
        });
        if !is_folded {
            out.extend(group.rows.into_iter().map(|row| Entry::Session {
                tag: tags.get(&row.machine).cloned(),
                row: Box::new(row),
            }));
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
    /// The first unseen item: kind, then the rest of its first line, then its title.
    pub item: Option<TeaserItem>,
    pub more: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TeaserItem {
    pub kind: String,
    pub tone: LabelTone,
    pub meta: String,
    pub title: String,
    pub hub_id: String,
    pub item_id: String,
}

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
    let first = &queue.unseen[0];
    let kind = kind_word(first.item.kind).to_string();
    let meta = format!(
        " · {} · {}",
        first.project_name,
        age_text(first.item.updated_ms, now_ms)
    );
    Teaser {
        head: unseen.to_string(),
        quiet: false,
        item: Some(TeaserItem {
            meta: cell(&meta, INNER.saturating_sub(kind.chars().count()))
                .trim_end()
                .to_string(),
            kind,
            tone: kind_tone(first.item.kind),
            title: cell(&first.item.title, INNER).trim_end().to_string(),
            hub_id: first.hub_id.clone(),
            item_id: first.item.id.clone(),
        }),
        more: (unseen > 1).then(|| format!("+{} more", unseen - 1)),
    }
}

/// A click on the teaser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Click {
    Item,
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
            selected: state(usize::MAX),
        }
    }

    fn entries(&self) -> Vec<Entry> {
        let folded = self.folded.get();
        self.board.read(|b| entries(b.rows(), &folded, &tags_of(b)))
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
            Some(Entry::Session { row, .. }) => {
                self.session.show(&row.hub_id, &row.session_id, None);
            }
            None => {}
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
                            Fact::new(hub_text(&hub.machine, &hub.status, &tz))
                                .tone(hub_tone(&hub.status)),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            hubs.sort_by(|a, b| a.0.cmp(&b.0));
            let tags = board.read(tags_of);
            hubs.into_iter()
                .map(|(machine, fact)| (tags.get(&machine).cloned(), fact))
                .collect::<Vec<_>>()
        });
        let counts = {
            let board = self.board.clone();
            let questions = self.questions;
            derived(move || {
                let ended = board.read(Board::ended_count);
                let sessions = list.with(|l| {
                    l.iter()
                        .filter(|e| matches!(e, Entry::Session { .. }))
                        .count()
                });
                let hidden = board.read(|b| b.rows().len()).saturating_sub(sessions);
                let mut facts = session_facts(sessions + hidden, ended, questions.get(), 0);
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
                            style: row_box(),
                            on_click: move |_| click.call(i),
                            text(label.trim_end().to_string()) { style: bold() },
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
                            style: row_box(),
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
        let has_item = derived(move || teaser.with(|t| t.item.is_some()));
        let has_more = derived(move || teaser.with(|t| t.more.is_some()));
        let is_quiet = derived(move || teaser.with(|t| t.quiet));
        let head = derived(move || teaser.with(|t| t.head.clone()));
        let kind = derived(move || teaser.with(|t| t.item.as_ref().map(|i| i.kind.clone())));
        let kind_text = derived(move || kind.get().unwrap_or_default());
        let kind_label_tone = derived(move || {
            teaser.with(|t| t.item.as_ref().map_or(LabelTone::Default, |i| i.tone))
        });
        let meta = derived(move || {
            teaser.with(|t| t.item.as_ref().map(|i| i.meta.clone()).unwrap_or_default())
        });
        let title = derived(move || {
            teaser.with(|t| t.item.as_ref().map(|i| i.title.clone()).unwrap_or_default())
        });
        let more = derived(move || teaser.with(|t| t.more.clone().unwrap_or_default()));
        let clicked = state(None::<Click>);
        {
            let queue = self.queue.clone();
            effect(move || {
                let Some(click) = clicked.get() else { return };
                clicked.set(None);
                match click {
                    Click::Queue => queue.show(),
                    Click::Item => {
                        let item = untracked(|| {
                            teaser.with(|t| {
                                t.item
                                    .as_ref()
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
                    each i, hub in hub_facts.get() key = format!("{i}:{}", hub.1.text) {
                        box {
                            style: hub_row(),
                            if let Some(tag) = hub.0.clone() {
                                text(format!("{} ", tag.text)) { style: colored(tag.colour) },
                            },
                            FactLine { facts: vec![hub.1.clone()], style: wrapping() },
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
                                style: row_box(),
                                on_click: move |_| clicked.set(Some(Click::Queue)),
                                text(head.get()) { style: muted() },
                            }
                        },
                        if !is_quiet.get() {
                            box {
                                style: row_box(),
                                on_click: move |_| clicked.set(Some(Click::Queue)),
                                text("To review") { style: bold() },
                                text(format!("  {}", head.get())) { style: muted() },
                            }
                        },
                        if has_item.get() {
                            box {
                                style: group_style(),
                                on_click: move |_| clicked.set(Some(Click::Item)),
                                box {
                                    style: row_box(),
                                    Label { text: kind_text.get(), tone: kind_label_tone.get() },
                                    text(meta.get()) { style: muted() },
                                },
                                text(title.get()),
                            },
                        },
                        if has_more.get() {
                            box {
                                style: row_box(),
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
        let open = entries(rows.clone(), &HashSet::new(), &BTreeMap::new());
        assert_eq!(open.len(), 5);
        assert!(matches!(
            &open[0],
            Entry::Heading { project, count: 2, folded: false } if project == "alpha"
        ));
        let folded = entries(
            rows,
            &HashSet::from(["alpha".to_string()]),
            &BTreeMap::new(),
        );
        assert_eq!(folded.len(), 3);
        assert_eq!(folded[1].key(), EntryKey::Project("beta".into()));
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
