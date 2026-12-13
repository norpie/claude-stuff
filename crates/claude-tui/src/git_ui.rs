//! The git view of a session's folder: its log with a lane graph, a commit's files, the
//! uncommitted changes, and one file's diff. Esc steps back one level at a time.

use std::sync::{Arc, Mutex};

use claude_hub::protocol::{
    GitCommit, GitCommitInfo, GitDiffRef, GitDiffSource, GitFile, GitHead, GitLogPage, GitRefLabel,
    GitStatusInfo, ServerMsg,
};
use claude_transcript::git::{DiffKind, DiffLine, Graph, GraphRow, parse_diff};
use claude_transcript::starts::Want;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, FlexDirection, Length, Style, TextWrap};
use tuidom_components::{
    CodeView, CodeViewProps, Column, Fact, FactLine, FactLineProps, KeyHint, KeyHintProps, Label,
    LabelProps, LabelTone, StatusBar, StatusBarProps, Table, TableProps, Tabs, TabsProps,
};
use tuidom_ui::{
    NodeRef, Signal, View, derived, dyn_spans, effect, fragment, node_ref, on_mount, state,
    untracked, view,
};
use unicode_width::UnicodeWidthChar;

use crate::hubs::{self, Links, SharedSessions};
use crate::inbox_ui::age_text;
use crate::nav;
use crate::requests::Reply;
use crate::ui::{bold, centered, group, grow, main_column, no_padding};

/// How many commits a page of the log holds.
pub const PAGE: u32 = 200;

/// The next page is asked for when the table's view comes this close to the log's end.
const REACH: usize = 30;

const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;

fn glyph(bits: u8) -> char {
    match bits {
        0 => ' ',
        b if b == UP | DOWN || b == UP || b == DOWN => '│',
        b if b == LEFT | RIGHT || b == LEFT || b == RIGHT => '─',
        b if b == DOWN | RIGHT => '╭',
        b if b == DOWN | LEFT => '╮',
        b if b == UP | RIGHT => '╰',
        b if b == UP | LEFT => '╯',
        b if b == UP | DOWN | RIGHT => '├',
        b if b == UP | DOWN | LEFT => '┤',
        b if b == LEFT | RIGHT | DOWN => '┬',
        b if b == LEFT | RIGHT | UP => '┴',
        _ => '┼',
    }
}

/// A row's lanes as text: `●` for the commit, `│` for a lane that passes, corners and `─` where
/// lanes join or part. Each lane takes two cells. The commit's line into the lane just left of it
/// is a `╱` between them, as `git log --graph` draws it: drawn as a corner it would merge with
/// that lane's `│` into `├─●`, which reads as a lane parting there.
pub fn lane_text(row: &GraphRow) -> String {
    lane_cells(row).into_iter().map(|(c, _)| c).collect()
}

/// The theme colours the lanes cycle through, by a lane's colour number.
const LANE_COLORS: [&str; 5] = [
    "--chart-1",
    "--chart-2",
    "--chart-3",
    "--chart-4",
    "--chart-5",
];

fn lane_color(color: u16) -> Color {
    Color::var(LANE_COLORS[usize::from(color) % LANE_COLORS.len()])
}

/// A row's lanes as spans, each lane in its own colour.
pub fn lane_spans(row: &GraphRow) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut last = None;
    for (c, color) in lane_cells(row) {
        if color == last
            && let Some(span) = spans.last_mut()
        {
            span.text.push(c);
        } else {
            let style = match color {
                Some(color) => SpanStyle::default().color(lane_color(color)),
                None => SpanStyle::default(),
            };
            spans.push(Span::new(c.to_string(), style));
        }
        last = color;
    }
    spans
}

/// The characters of `lane_text` with the colour number of the lane each belongs to.
fn lane_cells(row: &GraphRow) -> Vec<(char, Option<u16>)> {
    let width = usize::from(row.width).max(usize::from(row.col) + 1);
    let col = usize::from(row.col);
    let mut cells = vec![0u8; width];
    let mut joins = vec![false; width];
    let mut slants = vec![false; width];
    let mut cell_color = vec![None::<u16>; width];
    let mut gap_color = vec![None::<u16>; width];
    let mut horizontal = |cells: &mut Vec<u8>, from: usize, to: usize| {
        let (lo, hi) = (from.min(to), from.max(to));
        cells[lo] |= RIGHT;
        cells[hi] |= LEFT;
        for cell in &mut cells[lo + 1..hi] {
            *cell |= LEFT | RIGHT;
        }
        for join in &mut joins[lo..hi] {
            *join = true;
        }
    };
    let paint = |cell_color: &mut Vec<Option<u16>>,
                 gap_color: &mut Vec<Option<u16>>,
                 seg: &claude_transcript::git::Seg| {
        let (from, to) = (usize::from(seg.from), usize::from(seg.to));
        let (lo, hi) = (from.min(to), from.max(to));
        for k in lo..=hi {
            cell_color[k] = Some(seg.color);
            if k < hi {
                gap_color[k] = Some(seg.color);
            }
        }
    };
    for seg in &row.up {
        let (from, to) = (usize::from(seg.from), usize::from(seg.to));
        if from < width && to < width {
            cells[from] |= UP;
            paint(&mut cell_color, &mut gap_color, seg);
            if from != to {
                horizontal(&mut cells, from, to);
            }
        }
    }
    for seg in &row.down {
        let (from, to) = (usize::from(seg.from), usize::from(seg.to));
        if from < width && to < width {
            cells[to] |= DOWN;
            paint(&mut cell_color, &mut gap_color, seg);
            if from == col && to + 1 == col {
                slants[to] = true;
            } else if from != to {
                horizontal(&mut cells, from, to);
            }
        }
    }
    cell_color[col] = Some(row.color);
    let mut out = Vec::new();
    for k in 0..width {
        let node = if k == col { '●' } else { glyph(cells[k]) };
        out.push((node, cell_color[k]));
        if k + 1 < width {
            let (gap, color) = if slants[k] {
                ('╱', gap_color[k])
            } else if joins[k] {
                ('─', gap_color[k])
            } else {
                (' ', None)
            };
            out.push((gap, color));
        }
    }
    out
}

/// `(main, origin/main) ` before a subject; empty without refs.
pub fn ref_text(refs: &[GitRefLabel]) -> String {
    if refs.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = refs.iter().map(|r| r.name.as_str()).collect();
    format!("({}) ", names.join(", "))
}

/// The subject cell as spans: the refs in parentheses, the current branch in the accent colour,
/// then the subject. The text is `ref_text` and the subject.
pub fn subject_spans(row: &GraphRow) -> Vec<Span> {
    let mut spans = ref_spans(&row.refs);
    spans.push(Span::plain(row.subject.clone()));
    spans
}

/// The refs in parentheses with the current branch in the accent colour; empty without refs.
fn ref_spans(refs: &[GitRefLabel]) -> Vec<Span> {
    let mut spans = Vec::new();
    if !refs.is_empty() {
        spans.push(Span::plain("("));
        for (i, r) in refs.iter().enumerate() {
            if i > 0 {
                spans.push(Span::plain(", "));
            }
            let style = if r.current {
                SpanStyle::default().color(Color::var("--primary")).bold()
            } else {
                SpanStyle::default()
            };
            spans.push(Span::new(r.name.clone(), style));
        }
        spans.push(Span::plain(") "));
    }
    spans
}

/// A commit's head line: its refs, then its subject in bold.
pub fn commit_head_spans(subject: &str, refs: &[GitRefLabel]) -> Vec<Span> {
    let mut spans = ref_spans(refs);
    spans.push(Span::new(subject.to_string(), SpanStyle::default().bold()));
    spans
}

/// The line under a merge's head: its parents' short oids.
pub fn merge_text(parents: &[String]) -> String {
    let shorts: Vec<String> = parents
        .iter()
        .map(|p| p.chars().take(8).collect())
        .collect();
    format!("merge of {}", shorts.join(" "))
}

/// A diff's lines as rows `width` cells wide: a line that is longer carries on in the rows
/// under it, indented by the gutter of numbers.
pub fn wrap_diff(lines: &[DiffLine], width: usize, digits: usize) -> Vec<Vec<Span>> {
    let gutter = digits * 2 + 3;
    let room = width.saturating_sub(gutter);
    let mut out = Vec::new();
    for line in lines {
        let spans = diff_spans(line, digits);
        if room < 2 {
            out.push(spans);
            continue;
        }
        let mut parts = spans.into_iter();
        let (Some(numbers), Some(text)) = (parts.next(), parts.next()) else {
            continue;
        };
        let mut chunks = split_width(&text.text, room).into_iter();
        let first = chunks.next().unwrap_or_default();
        out.push(vec![numbers, Span::new(first, text.style.clone())]);
        for chunk in chunks {
            out.push(vec![
                Span::plain(" ".repeat(gutter)),
                Span::new(chunk, text.style.clone()),
            ]);
        }
    }
    out
}

/// `text` cut into pieces of at most `room` cells.
fn split_width(text: &str, room: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut cells = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if cells + w > room && cells > 0 {
            pieces.push(std::mem::take(&mut piece));
            cells = 0;
        }
        piece.push(c);
        cells += w;
    }
    pieces.push(piece);
    pieces
}

/// A refusal or failure in words.
pub fn reason_text(reason: &str) -> String {
    match reason {
        "no_repo" => "The session's folder isn't in a git repository",
        "no_git" => "git isn't installed on that machine",
        "no_folder" => "The session has no folder",
        "unknown_session" => "The hub doesn't know that session",
        "unknown_agent" => "The hub doesn't know that agent",
        "unknown_commit" | "not_found" => "That isn't in the repository",
        "timeout" => "git took too long",
        "too_large" => "That is too large to show",
        "git_failed" => "git failed",
        "bad_request" => "The hub didn't understand the request",
        "no_answer" => "The hub didn't answer (it may be too old for the git view)",
        "disconnected" => "The hub isn't connected",
        other => other,
    }
    .to_string()
}

/// `+3 −1`, `binary` or nothing.
pub fn counts_text(file: &GitFile) -> String {
    if file.binary {
        return "binary".to_string();
    }
    match (file.additions, file.deletions) {
        (Some(a), Some(d)) => format!("+{a} −{d}"),
        (Some(a), None) => format!("+{a}"),
        (None, Some(d)) => format!("−{d}"),
        (None, None) => String::new(),
    }
}

fn path_text(file: &GitFile) -> String {
    match &file.old_path {
        Some(old) => format!("{old} → {}", file.path),
        None => file.path.clone(),
    }
}

fn time_text(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map(|t| {
            t.to_zoned(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn span_style(color: &str) -> SpanStyle {
    SpanStyle::default().color(Color::var(color))
}

/// A diff line's spans: the old and new numbers muted, then the text toned by its kind.
pub fn diff_spans(line: &DiffLine, digits: usize) -> Vec<Span> {
    let number = |n: Option<u32>| match n {
        Some(n) => format!("{n:>digits$}"),
        None => " ".repeat(digits),
    };
    let numbers = format!("{} {}  ", number(line.old), number(line.new));
    let (sign, color) = match line.kind {
        DiffKind::Add => ("+", Some("--success")),
        DiffKind::Del => ("-", Some("--destructive")),
        DiffKind::Hunk => ("", Some("--muted-foreground")),
        DiffKind::Note => ("", Some("--muted-foreground")),
        DiffKind::Ctx => (" ", None),
    };
    let text = format!("{sign}{}", line.text);
    vec![
        Span::new(numbers, span_style("--muted-foreground")),
        match color {
            Some(c) => Span::new(text, span_style(c)),
            None => Span::plain(text),
        },
    ]
}

/// One file of the Changes tab with the section it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeRow {
    pub section: &'static str,
    pub source: GitDiffSource,
    pub file: GitFile,
}

pub fn change_rows(status: &GitStatusInfo) -> Vec<ChangeRow> {
    let mut rows = Vec::new();
    for (section, source, files) in [
        ("staged", GitDiffSource::Staged, &status.staged),
        ("unstaged", GitDiffSource::Unstaged, &status.unstaged),
        ("untracked", GitDiffSource::Untracked, &status.untracked),
    ] {
        for file in files {
            rows.push(ChangeRow {
                section,
                source,
                file: file.clone(),
            });
        }
    }
    rows
}

/// The branch, upstream and distance from it, as facts.
pub fn status_facts(status: &GitStatusInfo) -> Vec<Fact> {
    let mut facts = vec![Fact::new(
        status
            .branch
            .clone()
            .unwrap_or_else(|| "detached".to_string()),
    )];
    if let Some(up) = &status.upstream {
        facts.push(Fact::new(up.clone()).tone(LabelTone::Muted));
    }
    match (status.ahead, status.behind) {
        (Some(a), Some(b)) if a > 0 || b > 0 => {
            facts.push(Fact::new(format!("{a} ahead, {b} behind")));
        }
        _ => {}
    }
    facts
}

#[derive(Debug, Clone, PartialEq)]
struct Target {
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum Level {
    #[default]
    Top,
    Commit(String),
    Diff(GitDiffRef),
}

impl Level {
    fn kind(&self) -> usize {
        match self {
            Level::Top => 0,
            Level::Commit(_) => 1,
            Level::Diff(_) => 2,
        }
    }
}

#[derive(Default)]
struct LogState {
    graph: Graph,
    rows: Vec<GraphRow>,
    tips: Vec<String>,
    head: Option<GitHead>,
    more: bool,
    /// The skip of the page asked and not yet read.
    awaiting: Option<u32>,
    reason: Option<String>,
}

/// What a request has come to, for a view.
enum Loaded<T> {
    Waiting,
    Failed(String),
    Ready(T),
}

#[derive(Clone)]
pub struct GitScreen {
    sessions: SharedSessions,
    links: Links,
    page: u32,
    pub open: Signal<bool>,
    tab: Signal<usize>,
    level: Signal<Level>,
    target: Signal<Option<Target>>,
    log: Arc<Mutex<LogState>>,
    /// Counts the changes of the log's state.
    rev: Signal<u64>,
    log_sel: Signal<usize>,
    changes_sel: Signal<usize>,
    files_sel: Signal<usize>,
    wrap: NodeRef,
    /// Diffs wrap their long lines (on by default); kept for the run.
    diff_wrap: Signal<bool>,
    diff_width: Signal<u16>,
    /// Why the screen shows no git view, when it can't.
    blocked: Signal<Option<String>>,
}

impl GitScreen {
    pub fn new(sessions: SharedSessions, links: Links, page: u32) -> GitScreen {
        GitScreen {
            sessions,
            links,
            page: page.max(1),
            open: state(false),
            tab: state(0),
            level: state(Level::Top),
            target: state(None),
            log: Arc::new(Mutex::new(LogState::default())),
            rev: state(0),
            log_sel: state(0),
            changes_sel: state(0),
            files_sel: state(0),
            wrap: node_ref(),
            diff_wrap: state(true),
            diff_width: state(0),
            blocked: state(None),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Opens the git view of a session's folder, or of the shown agent's.
    pub fn show(&self, hub_id: &str, session_id: &str, agent_id: Option<String>) {
        self.target.set(Some(Target {
            hub_id: hub_id.to_string(),
            session_id: session_id.to_string(),
            agent_id,
        }));
        self.tab.set(0);
        self.level.set(Level::Top);
        self.log_sel.set(0);
        self.changes_sel.set(0);
        self.files_sel.set(0);
        let has_git = self
            .sessions
            .read(|s| s.features(hub_id).iter().any(|f| f == "git"));
        if !has_git {
            let machine = self
                .sessions
                .read(|s| s.head(hub_id, session_id).map(|h| h.machine))
                .unwrap_or_else(|| "the machine".to_string());
            self.blocked.set(Some(format!(
                "{machine}'s hub has no git view (it is too old)"
            )));
            self.open.set(true);
            return;
        }
        self.blocked.set(None);
        self.reload_log();
        if let Some(t) = self.target() {
            self.ask(&t, self.status_want(&t), None);
        }
        self.open.set(true);
    }

    fn target(&self) -> Option<Target> {
        untracked(|| self.target.get())
    }

    fn ask(&self, t: &Target, want: Want, fresh: Option<u64>) {
        let msg = self
            .sessions
            .change(|s| (false, s.ask(&t.hub_id, want, hubs::now_ms(), fresh)));
        if let Some(msg) = msg {
            self.links.send(&t.hub_id, msg);
        }
    }

    fn ensure(&self, t: &Target, want: &Want) {
        if self.sessions.read(|s| s.request(&t.hub_id, want).is_none()) {
            self.ask(t, want.clone(), None);
        }
    }

    fn reply(&self, t: &Target, want: &Want) -> Option<Reply> {
        self.sessions.read(|s| s.request(&t.hub_id, want).cloned())
    }

    fn log_want(&self, t: &Target, skip: u32, tips: &[String]) -> Want {
        Want::GitLog {
            session_id: t.session_id.clone(),
            agent_id: t.agent_id.clone(),
            skip,
            tips: tips.to_vec(),
            limit: Some(self.page),
        }
    }

    fn commit_want(&self, t: &Target, oid: &str) -> Want {
        Want::GitCommit {
            session_id: t.session_id.clone(),
            agent_id: t.agent_id.clone(),
            oid: oid.to_string(),
        }
    }

    fn status_want(&self, t: &Target) -> Want {
        Want::GitStatus {
            session_id: t.session_id.clone(),
            agent_id: t.agent_id.clone(),
        }
    }

    fn bump(&self) {
        self.rev.update(|n| *n += 1);
    }

    /// Starts the log over from its first page.
    fn reload_log(&self) {
        let Some(t) = self.target() else {
            return;
        };
        *self.log.lock().unwrap_or_else(|e| e.into_inner()) = LogState {
            awaiting: Some(0),
            ..LogState::default()
        };
        self.bump();
        self.ask(&t, self.log_want(&t, 0, &[]), None);
    }

    fn reload(&self) {
        let Some(t) = self.target() else {
            return;
        };
        if untracked(|| self.blocked.get()).is_some() {
            return;
        }
        match untracked(|| self.level.get()) {
            Level::Top if untracked(|| self.tab.get()) == 0 => self.reload_log(),
            Level::Top => self.ask(&t, self.status_want(&t), None),
            Level::Commit(oid) => self.ask(&t, self.commit_want(&t, &oid), None),
            Level::Diff(d) => self.ask(&t, Want::GitDiff(d), None),
        }
    }

    /// Reads the log's replies into its state and asks for the first page; asks for what the level
    /// shows. Runs when the store changes.
    fn drive(&self) {
        if !self.open.get() {
            return;
        }
        self.sessions.revision().get();
        if self.blocked.get().is_some() {
            return;
        }
        let Some(t) = self.target() else {
            return;
        };
        match self.level.get() {
            Level::Top if self.tab.get() == 0 => self.drive_log(&t),
            Level::Top => {
                self.ensure(&t, &self.status_want(&t));
            }
            Level::Commit(oid) => {
                self.ensure(&t, &self.commit_want(&t, &oid));
            }
            Level::Diff(d) => {
                self.ensure(&t, &Want::GitDiff(d));
            }
        }
    }

    fn drive_log(&self, t: &Target) {
        let mut next = None;
        let changed = {
            let mut st = self.log.lock().unwrap_or_else(|e| e.into_inner());
            let mut changed = false;
            if let Some(skip) = st.awaiting {
                let want = self.log_want(t, skip, &st.tips);
                match self.reply(t, &want) {
                    Some(Reply::Answered(msg)) => {
                        if let ServerMsg::GitLog(page) = *msg {
                            consume(&mut st, page);
                        }
                        st.awaiting = None;
                        changed = true;
                    }
                    Some(Reply::Failed(reason)) => {
                        st.reason = Some(reason);
                        st.awaiting = None;
                        changed = true;
                    }
                    _ => {}
                }
            }
            if st.awaiting.is_none() && st.more && st.reason.is_none() && st.rows.is_empty() {
                let skip = st.rows.len() as u32;
                st.awaiting = Some(skip);
                next = Some(self.log_want(t, skip, &st.tips));
            }
            changed
        };
        if changed {
            self.bump();
        }
        if let Some(want) = next {
            self.ask(t, want, None);
        }
    }

    /// The table's view is near the end of the rows read: asks the next page, unless one is out.
    fn ask_more(&self) {
        let Some(t) = untracked(|| self.target()) else {
            return;
        };
        let want = {
            let mut st = self.log.lock().unwrap_or_else(|e| e.into_inner());
            if st.awaiting.is_some() || !st.more || st.reason.is_some() || st.rows.is_empty() {
                return;
            }
            let skip = st.rows.len() as u32;
            st.awaiting = Some(skip);
            self.log_want(&t, skip, &st.tips)
        };
        self.ask(&t, want, None);
    }

    fn leave(&self) {
        self.open.set(false);
    }

    fn back_one(&self) {
        match untracked(|| self.level.get()) {
            Level::Diff(d) => match (d.source, d.oid) {
                (GitDiffSource::Commit, Some(oid)) => self.level.set(Level::Commit(oid)),
                _ => self.level.set(Level::Top),
            },
            Level::Commit(_) => self.level.set(Level::Top),
            Level::Top => self.leave(),
        }
    }

    pub fn key(&self, key: &KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                palette.set(true);
            }
            return;
        }
        let level = untracked(|| self.level.get());
        let top = level == Level::Top;
        match key.code {
            KeyCode::Esc | KeyCode::Backspace => self.back_one(),
            KeyCode::Char('q') => self.leave(),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Char('r') => self.reload(),
            KeyCode::Char('h' | '1') if top => self.tab.set(0),
            KeyCode::Char('l' | '2') if top => self.tab.set(1),
            KeyCode::Char('w') if matches!(level, Level::Diff(_)) => {
                self.diff_wrap.set(!self.diff_wrap.get());
            }
            KeyCode::Char(c @ '1'..='9') => {
                if let Level::Commit(oid) = &level {
                    self.open_parent(oid, usize::from(c as u8 - b'1'));
                }
            }
            _ => {}
        }
    }

    fn log_len(&self) -> usize {
        self.rev.get();
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rows
            .len()
    }

    fn log_row(&self, at: usize) -> Option<GraphRow> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rows
            .get(at)
            .cloned()
    }

    /// What the log says instead of a table: a refusal, or that it is loading or empty.
    fn log_message(&self) -> Option<String> {
        self.rev.get();
        self.sessions.revision().get();
        let st = self.log.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = &st.reason {
            return Some(reason_text(r));
        }
        if st.rows.is_empty() {
            return Some(if st.awaiting.is_some() {
                "Loading the log…".to_string()
            } else {
                "No commits yet".to_string()
            });
        }
        None
    }

    fn commit_loaded(&self, oid: &str) -> Loaded<GitCommitInfo> {
        self.sessions.revision().get();
        let Some(t) = self.target() else {
            return Loaded::Waiting;
        };
        match self.reply(&t, &self.commit_want(&t, oid)) {
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::GitCommit(info) => match &info.reason {
                    Some(r) => Loaded::Failed(reason_text(r)),
                    None => Loaded::Ready(info),
                },
                _ => Loaded::Waiting,
            },
            Some(Reply::Failed(r)) => Loaded::Failed(reason_text(&r)),
            _ => Loaded::Waiting,
        }
    }

    fn status_loaded(&self) -> Loaded<GitStatusInfo> {
        self.sessions.revision().get();
        let Some(t) = self.target() else {
            return Loaded::Waiting;
        };
        match self.reply(&t, &self.status_want(&t)) {
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::GitStatus(info) => match &info.reason {
                    Some(r) => Loaded::Failed(reason_text(r)),
                    None => Loaded::Ready(info),
                },
                _ => Loaded::Waiting,
            },
            Some(Reply::Failed(r)) => Loaded::Failed(reason_text(&r)),
            _ => Loaded::Waiting,
        }
    }

    fn diff_loaded(&self, diff: &GitDiffRef) -> Loaded<Vec<DiffLine>> {
        self.sessions.revision().get();
        let Some(t) = self.target() else {
            return Loaded::Waiting;
        };
        match self.reply(&t, &Want::GitDiff(diff.clone())) {
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::GitDiff(d) => {
                    if let Some(r) = &d.reason {
                        return Loaded::Failed(reason_text(r));
                    }
                    if d.binary {
                        return Loaded::Failed("A binary file".to_string());
                    }
                    let mut lines = parse_diff(&d.text);
                    if lines.is_empty() {
                        return Loaded::Failed("No changes to show".to_string());
                    }
                    if d.cut {
                        lines.push(DiffLine {
                            kind: DiffKind::Note,
                            text: if d.lines > 0 {
                                format!("… cut here; the diff has {} lines", d.lines)
                            } else {
                                "… cut here".to_string()
                            },
                            old: None,
                            new: None,
                        });
                    }
                    Loaded::Ready(lines)
                }
                _ => Loaded::Waiting,
            },
            Some(Reply::Failed(r)) => Loaded::Failed(reason_text(&r)),
            _ => Loaded::Waiting,
        }
    }

    fn open_commit(&self, at: usize) {
        if let Some(row) = self.log_row(at) {
            self.enter_commit(row.oid);
        }
    }

    fn enter_commit(&self, oid: String) {
        if let Some(t) = self.target() {
            self.ask(&t, self.commit_want(&t, &oid), None);
        }
        self.files_sel.set(0);
        self.level.set(Level::Commit(oid));
    }

    /// Opens parent `n` (from 0) of a merge.
    fn open_parent(&self, oid: &str, n: usize) {
        if let Loaded::Ready(info) = self.commit_loaded(oid)
            && let Some(commit) = &info.commit
            && commit.parents.len() > 1
            && let Some(parent) = commit.parents.get(n)
        {
            self.enter_commit(parent.clone());
        }
    }

    /// Whether the commit shown is a merge.
    fn is_merge(&self, oid: &str) -> bool {
        match self.commit_loaded(oid) {
            Loaded::Ready(info) => info.commit.is_some_and(|c| c.parents.len() > 1),
            _ => false,
        }
    }

    /// The refs the log shows for a commit.
    fn log_refs(&self, oid: &str) -> Vec<GitRefLabel> {
        let st = self.log.lock().unwrap_or_else(|e| e.into_inner());
        st.rows
            .iter()
            .find(|r| r.oid == oid)
            .map(|r| r.refs.clone())
            .unwrap_or_default()
    }

    fn open_commit_file(&self, oid: &str, file: &GitFile) {
        let Some(t) = self.target() else {
            return;
        };
        let diff = GitDiffRef {
            session_id: t.session_id.clone(),
            agent_id: t.agent_id.clone(),
            source: GitDiffSource::Commit,
            oid: Some(oid.to_string()),
            path: file.path.clone(),
            old_path: file.old_path.clone(),
        };
        self.ask(&t, Want::GitDiff(diff.clone()), None);
        self.level.set(Level::Diff(diff));
    }

    fn open_change(&self, row: &ChangeRow) {
        let Some(t) = self.target() else {
            return;
        };
        let diff = GitDiffRef {
            session_id: t.session_id.clone(),
            agent_id: t.agent_id.clone(),
            source: row.source,
            oid: None,
            path: row.file.path.clone(),
            old_path: row.file.old_path.clone(),
        };
        self.ask(&t, Want::GitDiff(diff.clone()), None);
        self.level.set(Level::Diff(diff));
    }

    fn message_view(text: String) -> View {
        view! {
            box {
                style: centered(),
                Label { text: text.clone(), tone: LabelTone::Muted },
            }
        }
    }

    fn log_view(&self) -> View {
        let this = self.clone();
        let message = {
            let this = this.clone();
            derived(move || this.log_message())
        };
        let handle = state(Some(this.clone()));
        view! {
            match message.get() {
                Some(text) => { Self::message_view(text.clone()) },
                None => { handle.get().expect("the git handle is set").log_table() },
            }
        }
    }

    fn log_table(&self) -> View {
        let this = self.clone();
        let count = {
            let this = this.clone();
            derived(move || this.log_len())
        };
        let handle = state(Some(this.clone()));
        let selected = self.log_sel;
        let wrap = self.wrap;
        on_mount(move || nav::focus_wrapped(wrap));
        view! {
            box {
                ref: wrap,
                style: area(),
                Table {
                    columns: log_columns(),
                    count: count.get(),
                    cell: move |(row, column): (usize, usize)| {
                        let this = handle.get().expect("the git handle is set");
                        this.log_row(row)
                            .map(|r| log_cell(&r, column, hubs::now_ms()))
                            .unwrap_or_default()
                    },
                    cell_spans: move |(row, column): (usize, usize)| {
                        let this = handle.get().expect("the git handle is set");
                        this.log_row(row)
                            .map(|r| log_cell_spans(&r, column))
                            .unwrap_or_default()
                    },
                    on_reach_end: move |()| handle.get().expect("the git handle is set").ask_more(),
                    end_within: REACH,
                    selected: selected,
                    on_activate: move |at: usize| {
                        handle.get().expect("the git handle is set").open_commit(at)
                    },
                    style: grow(),
                },
            }
        }
    }

    fn changes_view(&self) -> View {
        let this = self.clone();
        let loaded = {
            let this = this.clone();
            derived(move || match this.status_loaded() {
                Loaded::Ready(status) => Some(Ok((status_facts(&status), change_rows(&status)))),
                Loaded::Failed(text) => Some(Err(text)),
                Loaded::Waiting => Some(Err("Loading the changes…".to_string())),
            })
        };
        let handle = state(Some(this.clone()));
        view! {
            match loaded.get() {
                None => { Self::message_view(String::new()) },
                Some(Err(text)) => { Self::message_view(text.clone()) },
                Some(Ok((facts, rows))) => {
                    handle
                        .get()
                        .expect("the git handle is set")
                        .changes_ready(facts.clone(), rows.clone())
                },
            }
        }
    }

    fn changes_ready(&self, facts: Vec<Fact>, rows: Vec<ChangeRow>) -> View {
        let handle = {
            let this = self.clone();
            state(Some(this.clone()))
        };
        let selected = self.changes_sel;
        let wrap = self.wrap;
        on_mount(move || nav::focus_wrapped(wrap));
        let empty = rows.is_empty();
        let shown = state(rows.clone());
        let activate = state(rows);
        view! {
            box {
                style: area(),
                FactLine { facts: facts.clone() },
                if empty {
                    box {
                        style: area(),
                        { Self::message_view("Nothing changed".to_string()) },
                    }
                } else {
                    box {
                        ref: wrap,
                        style: area(),
                        Table {
                            columns: change_columns(),
                            count: shown.get().len(),
                            cell: move |(row, column): (usize, usize)| {
                                shown
                                    .get()
                                    .get(row)
                                    .map(|r| change_cell(r, column))
                                    .unwrap_or_default()
                            },
                            selected: selected,
                            on_activate: move |at: usize| {
                                if let Some(row) = activate.get().get(at) {
                                    handle
                                        .get()
                                        .expect("the git handle is set")
                                        .open_change(row);
                                }
                            },
                            style: grow(),
                        },
                    }
                },
            }
        }
    }

    fn commit_view(&self, oid: String) -> View {
        let this = self.clone();
        let loaded = {
            let this = this.clone();
            derived(move || match this.commit_loaded(&oid) {
                Loaded::Ready(info) => Some(Ok(info)),
                Loaded::Failed(text) => Some(Err(text)),
                Loaded::Waiting => Some(Err("Loading the commit…".to_string())),
            })
        };
        let handle = state(Some(this.clone()));
        view! {
            match loaded.get() {
                None => { Self::message_view(String::new()) },
                Some(Err(text)) => { Self::message_view(text.clone()) },
                Some(Ok(info)) => {
                    handle
                        .get()
                        .expect("the git handle is set")
                        .commit_ready(info.clone())
                },
            }
        }
    }

    fn commit_ready(&self, info: GitCommitInfo) -> View {
        let handle = {
            let this = self.clone();
            state(Some(this.clone()))
        };
        let selected = self.files_sel;
        let wrap = self.wrap;
        on_mount(move || nav::focus_wrapped(wrap));
        let subject = info
            .commit
            .as_ref()
            .map(|c| c.subject.clone())
            .unwrap_or_default();
        let refs = info
            .commit
            .as_ref()
            .map(|c| c.refs.clone())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| self.log_refs(&info.oid));
        let head = state(commit_head_spans(&subject, &refs));
        let merge = info
            .commit
            .as_ref()
            .filter(|c| c.parents.len() > 1)
            .map(|c| merge_text(&c.parents))
            .unwrap_or_default();
        let merge = state(merge);
        let note = if info.files_cut {
            "more files"
        } else if info.files.is_empty() {
            "no files"
        } else {
            ""
        };
        let facts = commit_facts(&info);
        let body = message_body(&info.message);
        let has_body = !body.is_empty();
        let body = state(body);
        let files = state(info.files.clone());
        let activate = state(info.files);
        let oid = state(info.oid);
        view! {
            box {
                style: area(),
                box {
                    style: group(),
                    box {
                        style: head_row(),
                        { dyn_spans(move || head.get()) },
                    },
                    FactLine { facts: facts.clone() },
                    if !merge.get().is_empty() {
                        Label { text: merge.get(), tone: LabelTone::Muted }
                    },
                },
                if has_body {
                    box {
                        style: group(),
                        text(body.get()) { style: wrapping() },
                    }
                },
                box {
                    ref: wrap,
                    style: area(),
                    Table {
                        columns: file_columns(),
                        count: files.get().len(),
                        cell: move |(row, column): (usize, usize)| {
                            files
                                .get()
                                .get(row)
                                .map(|f| file_cell(f, column))
                                .unwrap_or_default()
                        },
                        selected: selected,
                        on_activate: move |at: usize| {
                            if let Some(file) = activate.get().get(at) {
                                handle
                                    .get()
                                    .expect("the git handle is set")
                                    .open_commit_file(&oid.get(), file);
                            }
                        },
                        style: grow(),
                    },
                },
                if !note.is_empty() {
                    Label { text: note.to_string(), tone: LabelTone::Muted }
                },
            }
        }
    }

    fn diff_view(&self, diff: GitDiffRef) -> View {
        let this = self.clone();
        let (wrap_on, width) = (self.diff_wrap, self.diff_width);
        let title = diff_title(&diff);
        let loaded = derived(move || match this.diff_loaded(&diff) {
            Loaded::Ready(lines) => Some(Ok(lines)),
            Loaded::Failed(text) => Some(Err(text)),
            Loaded::Waiting => Some(Err("Loading the diff…".to_string())),
        });
        view! {
            box {
                style: area(),
                box {
                    style: group(),
                    text(title.clone()) { style: bold() },
                },
                match loaded.get() {
                    None => { Self::message_view(String::new()) },
                    Some(Err(text)) => { Self::message_view(text.clone()) },
                    Some(Ok(lines)) => { diff_code(lines.clone(), wrap_on, width) },
                },
            }
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        {
            let this = this.clone();
            effect(move || this.drive());
        }
        let level = self.level;
        let facts = {
            let this = this.clone();
            derived(move || this.head_facts())
        };
        let blocked = self.blocked;
        let hints_kind = {
            let this = this.clone();
            derived(move || {
                if blocked.get().is_some() {
                    return 4;
                }
                match level.get() {
                    Level::Top => 0,
                    Level::Commit(oid) if this.is_merge(&oid) => 3,
                    Level::Commit(_) => 1,
                    Level::Diff(_) => 2,
                }
            })
        };
        let host = state(Some(this.clone()));
        view! {
            box {
                style: main_column(),
                box {
                    style: group(),
                    text("Git") { style: bold() },
                    FactLine { facts: facts.get() },
                },
                match blocked.get() {
                    Some(text) => { Self::message_view(text.clone()) },
                    None => { host.get().expect("the git handle is set").body() },
                },
                StatusBar { right: hints(hints_kind.get()), style: no_padding() },
            }
        }
    }

    /// The level the screen is on, under the title.
    fn body(&self) -> View {
        let this = self.clone();
        let level = self.level;
        let tab = self.tab;
        let kind = derived(move || level.get().kind());
        let host = state(Some(this.clone()));
        view! {
            match kind.get() {
                    0 => {
                        view! {
                            Tabs {
                                tabs: vec!["Log".to_string(), "Changes".to_string()],
                                selected: tab,
                                style: grow(),
                                match tab.get() {
                                    0 => { host.get().expect("the git handle is set").log_view() },
                                    _ => { host.get().expect("the git handle is set").changes_view() },
                                },
                            }
                        }
                    },
                    1 => {
                        match level.get() {
                            Level::Commit(oid) => { host.get().expect("the git handle is set").commit_view(oid) },
                            _ => { fragment(Vec::new()) },
                        }
                    },
                    _ => {
                        match level.get() {
                            Level::Diff(d) => { host.get().expect("the git handle is set").diff_view(d) },
                            _ => { fragment(Vec::new()) },
                        }
                    },
            }
        }
    }

    /// The facts under the title: the folder and what HEAD is.
    fn head_facts(&self) -> Vec<Fact> {
        self.rev.get();
        let st = self.log.lock().unwrap_or_else(|e| e.into_inner());
        let mut facts = Vec::new();
        if let Some(head) = &st.head {
            facts.push(Fact::new(
                head.branch
                    .clone()
                    .unwrap_or_else(|| "detached".to_string()),
            ));
        }
        if let Some(t) = untracked(|| self.target.get())
            && let Some(Reply::Answered(msg)) = self.reply(&t, &self.log_want(&t, 0, &[]))
            && let ServerMsg::GitLog(p) = *msg
            && let Some(folder) = p.folder
        {
            facts.push(Fact::new(folder).tone(LabelTone::Muted));
        }
        facts
    }
}

/// Reads a page into the log's state.
fn consume(st: &mut LogState, page: GitLogPage) {
    if let Some(reason) = page.reason {
        st.reason = Some(reason);
        return;
    }
    if page.skip == 0 {
        st.graph = Graph::default();
        st.rows.clear();
        st.tips = page.tips.clone();
        st.head = page.head.clone();
    } else if page.skip as usize != st.rows.len() {
        return;
    }
    let rows = st.graph.add(&page.commits);
    st.rows.extend(rows);
    st.more = page.more;
}

pub fn log_columns() -> Vec<Column> {
    vec![
        Column::new("Graph", 6),
        Column::new("Commit", 9),
        Column::new("Subject", 34).grow(),
        Column::new("Author", 10),
        Column::new("Age", 5),
    ]
}

/// The log cells that draw in several colours; the others are `log_cell`'s text.
pub fn log_cell_spans(row: &GraphRow, column: usize) -> Vec<Span> {
    match column {
        0 => lane_spans(row),
        2 => subject_spans(row),
        _ => Vec::new(),
    }
}

pub fn log_cell(row: &GraphRow, column: usize, now_ms: u64) -> String {
    match column {
        0 => lane_text(row),
        1 => row.short.clone(),
        2 => format!("{}{}", ref_text(&row.refs), row.subject),
        3 => row.author.clone(),
        _ => age_text(row.time_ms, now_ms),
    }
}

fn change_columns() -> Vec<Column> {
    vec![
        Column::new("Section", 10),
        Column::new("Status", 7),
        Column::new("Path", 40).grow(),
        Column::new("Changes", 10),
    ]
}

fn change_cell(row: &ChangeRow, column: usize) -> String {
    match column {
        0 => row.section.to_string(),
        1 => row.file.status.clone(),
        2 => path_text(&row.file),
        _ => counts_text(&row.file),
    }
}

fn file_columns() -> Vec<Column> {
    vec![
        Column::new("Status", 7),
        Column::new("Path", 50).grow(),
        Column::new("Changes", 12),
    ]
}

fn file_cell(file: &GitFile, column: usize) -> String {
    match column {
        0 => file.status.clone(),
        1 => path_text(file),
        _ => counts_text(file),
    }
}

/// Author, time and short oid; the committer when it is another person.
fn commit_facts(info: &GitCommitInfo) -> Vec<Fact> {
    let mut facts = Vec::new();
    if let Some(c) = &info.commit {
        facts.push(Fact::new(c.author.clone()));
        facts.push(Fact::new(time_text(c.time_ms)));
        facts.push(Fact::new(short(c)).tone(LabelTone::Muted));
    } else {
        facts.push(Fact::new(info.oid.chars().take(8).collect::<String>()));
    }
    if let (Some(committer), Some(c)) = (&info.committer, &info.commit)
        && *committer != c.author
    {
        facts.push(Fact::new(format!("committed by {committer}")));
    }
    facts
}

fn short(c: &GitCommit) -> String {
    c.oid.chars().take(8).collect()
}

/// The message under its first line (the subject is shown on its own).
fn message_body(message: &str) -> String {
    message
        .trim()
        .split_once('\n')
        .map(|(_, rest)| rest.trim().to_string())
        .unwrap_or_default()
}

fn diff_title(diff: &GitDiffRef) -> String {
    let what = match diff.source {
        GitDiffSource::Commit => format!(
            "in {}",
            diff.oid
                .as_deref()
                .unwrap_or("")
                .chars()
                .take(8)
                .collect::<String>()
        ),
        GitDiffSource::Staged => "staged".to_string(),
        GitDiffSource::Unstaged => "unstaged".to_string(),
        GitDiffSource::Untracked => "untracked".to_string(),
    };
    format!("{}  {what}", diff.path)
}

fn diff_code(lines: Vec<DiffLine>, wrap: Signal<bool>, width: Signal<u16>) -> View {
    let digits = lines
        .iter()
        .flat_map(|l| [l.old, l.new])
        .flatten()
        .max()
        .unwrap_or(0)
        .to_string()
        .len();
    let lines = state(lines);
    let rows = derived(move || {
        let lines = lines.get();
        let cells = usize::from(width.get());
        if wrap.get() && cells > 0 {
            wrap_diff(&lines, cells, digits)
        } else {
            lines.iter().map(|l| diff_spans(l, digits)).collect()
        }
    });
    view! {
        box {
            style: area(),
            on_size_change: move |ev| width.set(ev.width),
            CodeView {
                count: rows.with(Vec::len),
                numbers: false,
                line: move |i: usize| rows.with(|r| r.get(i).cloned().unwrap_or_default()),
                style: grow(),
            },
        }
    }
}

fn hints(kind: usize) -> View {
    match kind {
        0 => fragment([
            view! { KeyHint { key: "enter".to_string(), label: "open".to_string() } },
            view! { KeyHint { key: "h l".to_string(), label: "tab".to_string() } },
            view! { KeyHint { key: "r".to_string(), label: "reload".to_string() } },
            view! { KeyHint { key: "esc".to_string(), label: "session".to_string() } },
            view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
        ]),
        4 => fragment([
            view! { KeyHint { key: "esc".to_string(), label: "session".to_string() } },
            view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
        ]),
        3 => fragment([
            view! { KeyHint { key: "enter".to_string(), label: "diff".to_string() } },
            view! { KeyHint { key: "1 2".to_string(), label: "parent".to_string() } },
            view! { KeyHint { key: "r".to_string(), label: "reload".to_string() } },
            view! { KeyHint { key: "esc".to_string(), label: "back".to_string() } },
            view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
        ]),
        1 => fragment([
            view! { KeyHint { key: "enter".to_string(), label: "diff".to_string() } },
            view! { KeyHint { key: "r".to_string(), label: "reload".to_string() } },
            view! { KeyHint { key: "esc".to_string(), label: "back".to_string() } },
            view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
        ]),
        _ => fragment([
            view! { KeyHint { key: "w".to_string(), label: "wrap".to_string() } },
            view! { KeyHint { key: "r".to_string(), label: "reload".to_string() } },
            view! { KeyHint { key: "esc".to_string(), label: "back".to_string() } },
            view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
        ]),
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

fn head_row() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style
}

fn wrapping() -> Style {
    let mut style = Style::new();
    style.text_wrap(TextWrap::Wrap);
    style
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::GitRefKind;
    use claude_transcript::git::Graph;

    use super::*;

    fn commit(oid: &str, parents: &[&str]) -> GitCommit {
        GitCommit {
            oid: format!("{oid:0<12}"),
            parents: parents.iter().map(|p| format!("{p:0<12}")).collect(),
            author: "a".into(),
            email: String::new(),
            time_ms: 0,
            subject: oid.into(),
            refs: Vec::new(),
        }
    }

    fn lanes(cs: &[GitCommit]) -> Vec<String> {
        Graph::default().add(cs).iter().map(lane_text).collect()
    }

    #[test]
    fn a_straight_line_is_a_column_of_nodes() {
        let r = lanes(&[commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])]);
        assert_eq!(r, ["●", "●", "●"]);
    }

    #[test]
    fn a_branch_joins_the_main_line_at_its_fork() {
        let r = lanes(&[commit("x", &["a"]), commit("y", &["a"]), commit("a", &[])]);
        assert_eq!(r, ["●", "│╱●", "●"]);
    }

    #[test]
    fn a_merge_opens_a_lane_and_the_branch_closes_it() {
        let r = lanes(&[
            commit("m", &["b", "f"]),
            commit("b", &["a"]),
            commit("f", &["a"]),
            commit("a", &[]),
        ]);
        assert_eq!(r, ["●─╮", "● │", "│╱●", "●"]);
    }

    #[test]
    fn a_lane_that_shifts_left_bends() {
        let r = lanes(&[
            commit("p", &["pp"]),
            commit("q", &["qq"]),
            commit("pp", &[]),
            commit("t", &["tt"]),
            commit("qq", &[]),
        ]);
        // q waits in lane 1 beside p; once pp ends, its lane bends left into column 0.
        assert_eq!(r[2], "●─╯");
        assert_eq!(r[4], "●─╯");
    }

    #[test]
    fn refs_show_in_brackets_before_the_subject() {
        let label = |name: &str| GitRefLabel {
            name: name.into(),
            kind: GitRefKind::Branch,
            current: false,
        };
        assert_eq!(ref_text(&[]), "");
        assert_eq!(
            ref_text(&[label("main"), label("origin/main")]),
            "(main, origin/main) "
        );
    }

    #[test]
    fn file_counts_read_as_plus_and_minus_or_binary() {
        let file = |a, d, binary| GitFile {
            path: "p".into(),
            old_path: None,
            status: "M".into(),
            additions: a,
            deletions: d,
            binary,
        };
        assert_eq!(counts_text(&file(Some(3), Some(1), false)), "+3 −1");
        assert_eq!(counts_text(&file(None, None, true)), "binary");
        assert_eq!(counts_text(&file(None, None, false)), "");
    }

    #[test]
    fn diff_lines_carry_their_numbers_and_tones() {
        let lines = parse_diff("@@ -1,2 +1,2 @@\n ctx\n-old\n+new\n");
        let spans: Vec<Vec<Span>> = lines.iter().map(|l| diff_spans(l, 2)).collect();
        assert_eq!(spans[1][0].text, " 1  1  ");
        assert_eq!(spans[1][1].text, " ctx");
        assert_eq!(spans[2][0].text, " 2     ");
        assert_eq!(spans[2][1].text, "-old");
        assert_eq!(spans[3][0].text, "    2  ");
        assert_eq!(spans[3][1].text, "+new");
        assert_ne!(spans[2][1].style, spans[3][1].style);
        assert_ne!(spans[1][1].style, spans[3][1].style);
    }

    #[test]
    fn the_changes_list_has_a_section_per_kind() {
        let file = |p: &str| GitFile {
            path: p.into(),
            old_path: None,
            status: "M".into(),
            additions: None,
            deletions: None,
            binary: false,
        };
        let status = GitStatusInfo {
            session_id: "s".into(),
            agent_id: None,
            folder: None,
            branch: Some("main".into()),
            oid: None,
            upstream: Some("origin/main".into()),
            ahead: Some(2),
            behind: Some(0),
            staged: vec![file("a")],
            unstaged: vec![file("b")],
            untracked: vec![file("c")],
            files_cut: false,
            reason: None,
        };
        let rows = change_rows(&status);
        let sections: Vec<&str> = rows.iter().map(|r| r.section).collect();
        assert_eq!(sections, ["staged", "unstaged", "untracked"]);
        assert_eq!(rows[1].source, GitDiffSource::Unstaged);
        let facts: Vec<String> = status_facts(&status).into_iter().map(|f| f.text).collect();
        assert_eq!(facts, ["main", "origin/main", "2 ahead, 0 behind"]);
    }

    #[test]
    fn a_long_diff_line_wraps_under_the_gutter() {
        let line = |text: &str| DiffLine {
            kind: DiffKind::Add,
            text: text.to_string(),
            old: None,
            new: Some(1),
        };
        // digits 1: the numbers take 5 cells, so 5 are left of 10.
        let rows = wrap_diff(&[line("abcdefghij"), line("ab")], 10, 1);
        let text = |r: &Vec<Span>| r.iter().map(|s| s.text.as_str()).collect::<String>();
        let texts: Vec<String> = rows.iter().map(text).collect();
        assert_eq!(texts, ["  1  +abcd", "     efghi", "     j", "  1  +ab"]);
        // Too narrow to wrap: one row each.
        assert_eq!(wrap_diff(&[line("abcdefghij")], 5, 1).len(), 1);
        // Wide characters stay whole.
        let rows = wrap_diff(&[line("日本語日本")], 11, 1);
        assert!(rows.len() > 1);
        assert!(rows.iter().all(|r| r[1].text.chars().all(|c| c != '\0')));
    }

    #[test]
    fn a_commit_head_has_its_refs_and_a_merge_its_parents() {
        let refs = vec![GitRefLabel {
            name: "main".into(),
            kind: claude_hub::protocol::GitRefKind::Branch,
            current: true,
        }];
        let spans = commit_head_spans("Merge feat", &refs);
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(text, "(main) Merge feat");
        let plain: String = commit_head_spans("x", &[])
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(plain, "x");
        assert_eq!(
            merge_text(&["0123456789".to_string(), "abcdefabcdef".to_string()]),
            "merge of 01234567 abcdefab"
        );
    }

    #[test]
    fn refusals_are_in_words() {
        assert_eq!(
            reason_text("no_repo"),
            "The session's folder isn't in a git repository"
        );
        assert_eq!(reason_text("odd"), "odd");
    }
}
