//! The screen: a title, the hubs, and one line per session and running agent.

use std::path::PathBuf;
use std::sync::Arc;

use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::style::{
    AlignItems, Color, EdgeInsets, FlexDirection, FlexGap, JustifyContent, Length, Style,
};
use tuidom_components::{
    Column, CommandPalette, CommandPaletteProps, Fact, FactLine, FactLineProps, KeyHelp,
    KeyHelpProps, KeyHint, KeyHintProps, Label, LabelProps, LabelTone, ListKeys, MenuItem,
    StatusBar, StatusBarProps, Table, TableProps, Theme, Toaster, ToasterProps, install_theme,
};
use tuidom_ui::{
    Callback, View, derived, effect, fragment, node_ref, on_cleanup, on_mount, provide_context,
    state, untracked, use_document, view,
};
use unicode_width::UnicodeWidthChar;

use crate::board::{Board, HubStatus, SessionRow, State};
use crate::git_ui::{self, GitScreen};
use crate::hubs::{self, Links};
use crate::hubs_ui::HubsScreen;
use crate::inbox_ui::{Inbox, questions_text};
use crate::notices_ui::NoticesScreen;
use crate::projects_ui::Projects;
use crate::queue_ui::{Queue, review_text};
use crate::session_ui::Session;
use crate::start_ui::Starter;
use crate::toasts::{Toasts, ToastsFill, ToastsFillProps};
use crate::usage_ui::UsageScreen;
use crate::{memo, nav};

const PROJECT_WIDTH: u16 = 16;
const BRANCH_WIDTH: u16 = 16;
const MACHINE_WIDTH: u16 = 9;
const STATE_WIDTH: u16 = 8;
const NAME_WIDTH: u16 = 30;

/// How a line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// Out of date: its hub isn't connected.
    Stale,
    /// Waiting on the user.
    Attention,
}

/// One selectable line of the board: a session or one of its running agents.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub hub_id: String,
    pub session_id: String,
    pub agent_id: Option<String>,
    /// The text of each column, in the order of [`columns`].
    pub cells: Vec<String>,
    pub tone: Tone,
}

/// What identifies a board line: its hub, session and agent.
pub type LineKey = (String, String, Option<String>);

impl Line {
    pub fn key(&self) -> LineKey {
        (
            self.hub_id.clone(),
            self.session_id.clone(),
            self.agent_id.clone(),
        )
    }
}

/// `text` cut to `width` display cells (with an ellipsis when it was longer) and padded to it.
pub fn cell(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    let total: usize = text.chars().map(|c| c.width().unwrap_or(0)).sum();
    let limit = if total > width {
        width.saturating_sub(1)
    } else {
        width
    };
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > limit {
            break;
        }
        out.push(c);
        used += w;
    }
    if total > width && width > 0 {
        out.push('…');
        used += 1;
    }
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    out
}

pub fn state_word(state: State) -> &'static str {
    match state {
        State::Stale => "stale",
        State::Ended => "ended",
        State::Away => "away",
        State::Waiting => "waiting",
        State::Busy => "busy",
        State::Idle => "idle",
    }
}

/// The board's columns.
pub fn columns() -> Vec<Column> {
    vec![
        Column::new("Project", PROJECT_WIDTH),
        Column::new("Branch", BRANCH_WIDTH),
        Column::new("Machine", MACHINE_WIDTH),
        Column::new("State", STATE_WIDTH),
        Column::new("Name", NAME_WIDTH),
    ]
}

pub fn session_cells(row: &SessionRow) -> Vec<String> {
    vec![
        row.project.clone(),
        row.branch.clone().unwrap_or_else(|| "-".to_string()),
        row.machine.clone(),
        state_word(row.state).to_string(),
        row.name.clone().unwrap_or_default(),
    ]
}

pub fn agent_cells(agent: &crate::board::AgentRow) -> Vec<String> {
    vec![
        format!("  {}", agent.agent_type),
        String::new(),
        String::new(),
        if agent.busy { "busy" } else { "idle" }.to_string(),
        agent.description.clone(),
    ]
}

/// The board's lines: each session, then its running agents.
pub fn board_lines(board: &Board) -> Vec<Line> {
    let mut out = Vec::new();
    for row in board.rows() {
        let tone = if row.stale {
            Tone::Stale
        } else if row.state == State::Waiting {
            Tone::Attention
        } else {
            Tone::Normal
        };
        out.push(Line {
            hub_id: row.hub_id.clone(),
            session_id: row.session_id.clone(),
            agent_id: None,
            cells: session_cells(&row),
            tone,
        });
        for agent in &row.agents {
            out.push(Line {
                hub_id: row.hub_id.clone(),
                session_id: row.session_id.clone(),
                agent_id: Some(agent.agent_id.clone()),
                cells: agent_cells(agent),
                tone: if row.stale { Tone::Stale } else { Tone::Normal },
            });
        }
    }
    out
}

/// `HH:MM` of `ms` since the epoch in `tz`.
pub fn clock(ms: u64, tz: &TimeZone) -> String {
    jiff::Timestamp::from_millisecond(ms as i64)
        .map(|t| t.to_zoned(tz.clone()).strftime("%H:%M").to_string())
        .unwrap_or_else(|_| "--:--".to_string())
}

pub fn hub_text(machine: &str, status: &HubStatus, tz: &TimeZone) -> String {
    let machine = if machine.is_empty() { "hub" } else { machine };
    match status {
        HubStatus::Connecting => format!("{machine} connecting"),
        HubStatus::Connected { .. } => format!("{machine} connected"),
        HubStatus::Down { since_ms, error } => {
            format!(
                "{machine} unreachable since {} ({error})",
                clock(*since_ms, tz)
            )
        }
        HubStatus::Refused { reason } => {
            format!("{machine} refused ({reason}): pair again")
        }
    }
}

/// How a hub's fact is toned: trouble in `Warning` or `Destructive`, the rest muted.
pub fn hub_tone(status: &HubStatus) -> LabelTone {
    match status {
        HubStatus::Connecting | HubStatus::Connected { .. } => LabelTone::Muted,
        HubStatus::Down { .. } => LabelTone::Warning,
        HubStatus::Refused { .. } => LabelTone::Destructive,
    }
}

/// The tone of a board row.
pub fn row_tone(tone: Tone) -> LabelTone {
    match tone {
        Tone::Normal => LabelTone::Default,
        Tone::Stale => LabelTone::Muted,
        Tone::Attention => LabelTone::Warning,
    }
}

pub fn session_facts(sessions: usize, ended: usize, questions: usize, review: usize) -> Vec<Fact> {
    let noun = if sessions == 1 { "session" } else { "sessions" };
    let mut facts = vec![
        Fact::new(format!("{sessions} {noun}")),
        Fact::new(format!("{ended} ended")),
    ];
    if questions > 0 {
        facts.push(Fact::new(questions_text(questions)).tone(LabelTone::Warning));
    }
    if review > 0 {
        facts.push(Fact::new(review_text(review)).tone(LabelTone::Warning));
    }
    facts
}

/// What an empty board says and the hint under it.
pub fn empty_text(hubs: usize, lines: usize) -> (&'static str, &'static str) {
    if hubs == 0 {
        ("No hub paired", "claude-tui pair '<payload>'")
    } else if lines == 0 {
        ("Nothing running", "n new session")
    } else {
        ("", "")
    }
}

fn session_count(lines: &[Line]) -> usize {
    lines.iter().filter(|l| l.agent_id.is_none()).count()
}

pub(crate) fn column() -> Style {
    let mut style = Style::new();
    style.width(Length::Percent(100.0));
    style.height(Length::Percent(100.0));
    style.flex_direction(FlexDirection::Column);
    style
}

pub(crate) fn grow() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style
}

/// A screen's main column: two columns at the sides, one row at the top, groups a row apart.
pub(crate) fn main_column() -> Style {
    let mut style = grow();
    style.padding(EdgeInsets::new(1, 2, 0, 2));
    style.gap(FlexGap::new(1, 0));
    style
}

pub(crate) fn group() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

pub(crate) fn centered() -> Style {
    let mut style = grow();
    style.justify_content(JustifyContent::Center);
    style.align_items(AlignItems::Center);
    style
}

pub(crate) fn no_padding() -> Style {
    let mut style = Style::new();
    style.padding(EdgeInsets::all(0));
    style
}

pub(crate) fn bold() -> Style {
    let mut style = Style::new();
    style.bold(true);
    style
}

pub(crate) fn muted() -> Style {
    let mut style = Style::new();
    style.color(Color::var("--muted-foreground"));
    style
}

/// Every screen that replaces the board, to close them before one opens.
#[derive(Clone)]
struct Screens {
    session: Session,
    inbox: Inbox,
    queue: Queue,
    notices: NoticesScreen,
    git: GitScreen,
    usage: UsageScreen,
    hubs: HubsScreen,
    projects: Projects,
    starter: Starter,
}

impl Screens {
    fn close(&self) {
        self.session.back();
        self.inbox.open.set(false);
        self.queue.open.set(false);
        self.notices.open.set(false);
        self.git.open.set(false);
        self.usage.open.set(false);
        self.hubs.open.set(false);
        self.projects.open.set(false);
        self.starter.hide();
    }
}

fn commands() -> Vec<MenuItem> {
    vec![
        MenuItem::new("New session").hint("n").heading("Suggested"),
        MenuItem::new("Review queue").hint("R"),
        MenuItem::new("Notifications").hint("N"),
        MenuItem::new("Inbox").hint("i"),
        MenuItem::new("Projects").hint("P"),
        MenuItem::new("Message the session")
            .hint("i")
            .heading("Session"),
        MenuItem::new("Stop the turn").hint("s"),
        MenuItem::new("Clear the conversation").hint("C"),
        MenuItem::new("End the session").hint("E"),
        MenuItem::new("Git log and changes").hint("L"),
        MenuItem::new("Back to the board").hint("esc"),
        MenuItem::new("Reconnect all").heading("App"),
        MenuItem::new("Usage").hint("U"),
        MenuItem::new("Hubs").hint("H"),
        MenuItem::new("Quit").hint("q"),
    ]
}

fn key_groups() -> Vec<(String, Vec<(String, String)>)> {
    let keys = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, d)| (k.to_string(), d.to_string()))
            .collect()
    };
    vec![
        (
            "Board".to_string(),
            keys(&[
                ("j  down", "next line"),
                ("k  up", "previous line"),
                ("g  home", "first line"),
                ("G  end", "last line"),
                ("ctrl+d", "half a page down"),
                ("ctrl+u", "half a page up"),
                ("enter", "open the session or agent"),
                ("i", "the inbox of open questions"),
                ("R", "the review queue"),
                ("N", "notifications"),
                ("n", "start a new session"),
                ("P", "projects and their past sessions"),
            ]),
        ),
        (
            "Inbox".to_string(),
            keys(&[
                ("j  k", "next or previous question"),
                ("g  G", "first or last"),
                ("enter", "open the question in its transcript"),
                ("esc  q", "back to the board"),
            ]),
        ),
        (
            "Notifications".to_string(),
            keys(&[
                ("j  k", "next or previous (newest first)"),
                (
                    "enter",
                    "open what it is about: a question's answer, the session or the queue item",
                ),
                ("esc  q", "back to the board"),
            ]),
        ),
        (
            "Hubs".to_string(),
            keys(&[
                ("H", "the paired hubs"),
                ("j  k", "next or previous hub"),
                ("p", "pair a hub from its pairing code"),
                ("x", "remove the selected hub"),
                ("r", "reconnect the selected hub"),
                ("esc  q", "back to the board"),
            ]),
        ),
        (
            "Usage".to_string(),
            keys(&[
                ("U", "plan limits, forecasts and each session's share"),
                ("j  k  pgup  pgdn", "scroll"),
                ("esc  q", "back to the board"),
            ]),
        ),
        (
            "Git".to_string(),
            keys(&[
                ("L", "open the git view from a session"),
                ("j  k", "next or previous line"),
                ("h  l  1 2", "log or changes"),
                ("enter", "open the commit, then a file's diff"),
                ("r", "reload"),
                ("esc", "back one level, then to the session"),
            ]),
        ),
        (
            "Review queue".to_string(),
            keys(&[
                ("j  k", "next or previous item"),
                ("h  l  1 2 3", "unseen, open or history"),
                ("enter", "open the item"),
                ("s  b", "mark seen, or send to the back"),
                ("d", "mark an open action done"),
                ("a", "answer a decision"),
                ("esc  q", "back to the board"),
            ]),
        ),
        (
            "Projects".to_string(),
            keys(&[
                ("j  k", "next or previous"),
                (
                    "enter",
                    "past sessions of the project, then open or resume one",
                ),
                ("n", "start a session in the project"),
                ("r", "reload"),
                ("esc  q  h", "back"),
            ]),
        ),
        (
            "Start".to_string(),
            keys(&[
                ("j  k", "move"),
                ("enter", "pick the folder, or choose a hub or root"),
                ("l  right", "open a folder"),
                ("h  left", "close a folder"),
                (
                    "backspace",
                    "show the folders above the root (the hub refuses them)",
                ),
                (".", "show or hide hidden folders"),
                ("N", "make a folder in the root"),
                ("s", "start in the root"),
                ("r", "reload the folders"),
                ("ctrl+s", "start, from any control of the form"),
                ("(form) tab  j  k  enter", "other control, move, press"),
                ("esc", "back"),
            ]),
        ),
        (
            "Session".to_string(),
            keys(&[
                (
                    "tab",
                    "switch between the transcript, the box and the agents",
                ),
                ("j  k", "next or previous (agent or item)"),
                ("g  G", "first or last (G follows the end)"),
                ("ctrl+d  ctrl+u", "half a page down or up"),
                ("enter  space", "open or fold a tool call"),
                ("enter  a", "answer an open question"),
                (
                    "(answer) tab  j  k  space",
                    "move between options, pick, type in Other",
                ),
                ("(answer) enter", "send the answer"),
                ("(answer) esc", "close the answer, keeping what was picked"),
                ("esc  q  backspace", "back to the board"),
                ("i  p", "write a message (a note on an agent)"),
                (
                    "(message) enter",
                    "send; alt+enter or shift+enter for a new line",
                ),
                ("(message) esc", "leave the box, keeping the draft"),
                (
                    "(message) /",
                    "command menu: up down, enter completes, esc closes",
                ),
                ("s", "stop the running turn"),
                ("w", "watch or unwatch: its turn ends notify this device"),
                ("C", "clear the conversation (asks: y/n)"),
                ("E", "end the session (asks: y/n)"),
                ("o", "open the session a /clear started"),
            ]),
        ),
        (
            "App".to_string(),
            keys(&[
                (":  ctrl+p", "command palette"),
                ("?", "this list"),
                ("q", "quit"),
            ]),
        ),
    ]
}

/// The arrows, Home, End and the Page keys plus the vim keys, for every list, table and tree.
pub(crate) fn vim_list_keys() -> ListKeys {
    let plain = |c| (KeyCode::Char(c), KeyModifiers::empty());
    let ctrl = |c| (KeyCode::Char(c), KeyModifiers::CONTROL);
    let mut keys = ListKeys::default();
    keys.up.push(plain('k'));
    keys.down.push(plain('j'));
    keys.first.push(plain('g'));
    keys.last.push(plain('G'));
    keys.half_page_down.push(ctrl('d'));
    keys.half_page_up.push(ctrl('u'));
    keys
}

/// The app: loads the hubs saved in `dir`, connects to each and shows their board.
pub fn root(dir: PathBuf) -> View {
    root_paged(dir, git_ui::PAGE)
}

/// `root` with the git log's page size set, for a test that wants a second page of a small repo.
pub fn root_paged(dir: PathBuf, git_page: u32) -> View {
    install_theme(Theme::default());
    if let Some(doc) = use_document() {
        doc.set_copy_on_select(true);
    }
    let shared = hubs::SharedBoard::new(state(0u64));
    let sessions = hubs::SharedSessions::new(state(0u64));
    let (clients, _errors) = hubs::load_all(&dir, &shared);
    let links = Links::new(
        clients
            .into_iter()
            .map(|client| hubs::connect(&shared, &sessions, client))
            .collect(),
    );
    on_cleanup({
        let links = links.clone();
        move || links.abort_all()
    });

    let ticker = tokio::spawn({
        let sessions = sessions.clone();
        async move {
            let mut every = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                every.tick().await;
                sessions.change(|s| (s.expire(hubs::now_ms()), ()));
            }
        }
    });
    on_cleanup(move || ticker.abort());

    let tz = Arc::new(TimeZone::system());
    let links_for_session = links.clone();
    let question_count = derived({
        let sessions = sessions.clone();
        move || {
            sessions.revision().get();
            sessions.read(|s| s.question_count())
        }
    });
    let toasts = Toasts::new();
    let session = Session::new(
        sessions.clone(),
        links_for_session.clone(),
        Arc::clone(&tz),
        use_document(),
        toasts,
    );
    let inbox = Inbox::new(sessions.clone(), session.clone());
    let queue = Queue::new(sessions.clone(), links_for_session.clone());
    let notices = NoticesScreen::new(sessions.clone(), session.clone(), queue.clone());
    let git = GitScreen::new(sessions.clone(), links_for_session.clone(), git_page);
    let usage = UsageScreen::new(sessions.clone());
    let hubs_screen = HubsScreen::new(
        dir.clone(),
        shared.clone(),
        sessions.clone(),
        links.clone(),
        toasts,
    );
    let review_count = derived({
        let sessions = sessions.clone();
        move || {
            sessions.revision().get();
            sessions.read(|s| s.queue_view(hubs::now_ms()).unseen.len())
        }
    });
    let starter = Starter::new(
        sessions.clone(),
        shared.clone(),
        links_for_session.clone(),
        session.clone(),
        toasts,
    );
    let projects = Projects::new(
        sessions,
        shared.clone(),
        links_for_session,
        session.clone(),
        starter.clone(),
    );
    let lines = derived({
        let board = shared.clone();
        move || board.read(board_lines)
    });
    let count = derived(move || lines.with(Vec::len));
    // The list's selection is an index; the app keeps it on a line's key, so a line added above it
    // doesn't move it onto another row. The index is where the line was last seen, for when it is
    // gone.
    let sel = state(0usize);
    let selected_key = state(None::<LineKey>);
    effect(move || {
        let at = sel.get();
        let key = untracked(|| lines.with(|l| l.get(at).map(Line::key)));
        if key.is_some() && key != untracked(|| selected_key.get()) {
            selected_key.set(key);
        }
    });
    effect(move || {
        let key = untracked(|| selected_key.get());
        let found = lines.with(|l| {
            key.as_ref()
                .and_then(|k| l.iter().position(|line| line.key() == *k))
        });
        let n = count.get();
        let cur = untracked(|| sel.get());
        let at = found.unwrap_or_else(|| cur.min(n.saturating_sub(1)));
        if at != cur {
            sel.set(at);
        }
        let now = lines.with(|l| l.get(at).map(Line::key));
        if now.is_some() && now != key {
            selected_key.set(now);
        }
    });
    let hub_ids = derived({
        let board = shared.clone();
        move || board.read(|b| b.hubs().count())
    });
    let hub_facts = derived({
        let board = shared.clone();
        move || {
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
            hubs.into_iter().map(|(_, fact)| fact).collect::<Vec<_>>()
        }
    });
    let board_facts = derived({
        let board = shared.clone();
        move || {
            let ended = board.read(Board::ended_count);
            let sessions = lines.with(|l| session_count(l));
            session_facts(sessions, ended, question_count.get(), review_count.get())
        }
    });
    let has_rows = memo::settled(move || count.get() > 0);
    let empty = derived(move || empty_text(hub_ids.get(), count.get()));

    let palette = state(false);
    let help = state(false);
    let board_wrap = node_ref();

    let doc = use_document().expect("the root has a document");
    // In forms and dialogs `j` and `k` move focus like the arrows; lists take them first.
    let mut focus_keys = doc.focus_keys();
    focus_keys
        .down
        .push((KeyCode::Char('j'), KeyModifiers::empty()));
    focus_keys
        .up
        .push((KeyCode::Char('k'), KeyModifiers::empty()));
    doc.set_focus_keys(focus_keys);
    provide_context(vim_list_keys());
    let keys_doc = doc.clone();
    let keyed = session.clone();
    let keys_inbox = inbox.clone();
    let keys_queue = queue.clone();
    let keys_notices = notices.clone();
    let keys_git = git.clone();
    let keys_usage = usage.clone();
    let keys_hubs = hubs_screen.clone();
    let keys_starter = starter.clone();
    let keys_projects = projects.clone();
    doc.on_key_press(doc.root(), move |key| {
        if palette.get() || help.get() {
            return;
        }
        if keys_git.is_open() {
            if !key.edits_input() {
                keys_git.key(key, palette, help);
            }
            return;
        }
        if keyed.is_open() && keyed.dialog_open() {
            keyed.dialog_key(key);
            return;
        }
        if keyed.is_open() && keyed.answer_open() {
            return;
        }
        if !keyed.is_open() && keys_starter.is_open() && keys_starter.modal_open() {
            return;
        }
        if !keyed.is_open() && keys_hubs.is_open() && keys_hubs.modal_open() {
            return;
        }
        if keyed.is_open() && keyed.prompt_key(key) {
            return;
        }
        if key.edits_input() {
            return;
        }
        // Neither moves focus: the screens' lists and tables keep it.
        let in_form = !keyed.is_open() && keys_starter.is_open() && keys_starter.in_form();
        if !in_form
            && key.modifiers.is_empty()
            && matches!(key.code, KeyCode::Char('j' | 'k') | KeyCode::Esc)
        {
            key.prevent_default();
        }
        if keyed.is_open() {
            if key.code == KeyCode::Char('L') && !key.modifiers.contains(KeyModifiers::CONTROL) {
                if let Some((hub, session, agent)) = keyed.git_target() {
                    keys_git.show(&hub, &session, agent);
                }
                return;
            }
            keyed.key(key, palette, help);
            return;
        }
        if keys_starter.is_open() {
            keys_starter.key(key, palette, help);
            return;
        }
        if keys_projects.is_open() {
            keys_projects.key(key, palette, help);
            return;
        }
        if keys_inbox.is_open() {
            keys_inbox.key(key, palette, help);
            return;
        }
        if keys_queue.is_open() {
            keys_queue.key(key, palette, help);
            return;
        }
        if keys_notices.is_open() {
            keys_notices.key(key, palette, help);
            return;
        }
        if keys_usage.is_open() {
            keys_usage.key(key, palette, help);
            return;
        }
        if keys_hubs.is_open() {
            keys_hubs.key(key, palette, help);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                palette.set(true);
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') => keys_doc.quit(),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Char('i') => keys_inbox.show(),
            KeyCode::Char('R') => keys_queue.show(),
            KeyCode::Char('N') => keys_notices.show(),
            KeyCode::Char('U') => keys_usage.show(),
            KeyCode::Char('H') => keys_hubs.show(),
            KeyCode::Char('n') => keys_starter.begin(),
            KeyCode::Char('P') => keys_projects.show(),
            KeyCode::Enter => {
                if let Some(line) = lines.with(|l| l.get(sel.get()).cloned()) {
                    keyed.show(&line.hub_id, &line.session_id, line.agent_id);
                }
            }
            _ => {}
        }
    })
    .expect("registering the key handler");

    let quit_doc = doc.clone();
    let back = session.clone();
    let screens = Screens {
        session: session.clone(),
        inbox: inbox.clone(),
        queue: queue.clone(),
        notices: notices.clone(),
        git: git.clone(),
        usage: usage.clone(),
        hubs: hubs_screen.clone(),
        projects: projects.clone(),
        starter: starter.clone(),
    };
    let palette_inbox = inbox.clone();
    let palette_queue = queue.clone();
    let palette_notices = notices.clone();
    let palette_git = git.clone();
    let palette_usage = usage.clone();
    let palette_hubs = hubs_screen.clone();
    let palette_starter = starter.clone();
    let palette_projects = projects.clone();
    let run_command = Callback::new(move |i: usize| match i {
        0 => {
            screens.close();
            palette_starter.begin();
        }
        1 => {
            screens.close();
            palette_queue.show();
        }
        2 => {
            screens.close();
            palette_notices.show();
        }
        3 => {
            screens.close();
            palette_inbox.show();
        }
        4 => {
            screens.close();
            palette_projects.show();
        }
        5 => back.focus_prompt(),
        6 => back.stop_turn(),
        7 => back.ask_clear(),
        8 => back.ask_end(),
        9 => {
            if let Some((hub, session, agent)) = back.git_target() {
                palette_git.show(&hub, &session, agent);
            }
        }
        10 => screens.close(),
        11 => {
            links.reconnect_all();
        }
        12 => {
            screens.close();
            palette_usage.show();
        }
        13 => {
            screens.close();
            palette_hubs.show();
        }
        _ => quit_doc.quit(),
    });
    let open = session.open;
    let inbox_open = inbox.open;
    let queue_open = queue.open;
    let notices_open = notices.open;
    let git_open = git.open;
    let usage_open = usage.open;
    let hubs_open = hubs_screen.open;
    let start_open = starter.open;
    let projects_open = projects.open;
    let screen_kind = memo::settled(move || {
        if git_open.get() {
            7
        } else if open.get().is_some() {
            2
        } else if start_open.get() {
            3
        } else if projects_open.get() {
            4
        } else if inbox_open.get() {
            1
        } else if queue_open.get() {
            5
        } else if notices_open.get() {
            6
        } else if usage_open.get() {
            8
        } else if hubs_open.get() {
            9
        } else {
            0
        }
    });
    let inbox_screen = derived(move || Some(inbox.clone()));
    let queue_screen = derived(move || Some(queue.clone()));
    let notices_screen = derived(move || Some(notices.clone()));
    let git_screen = derived(move || Some(git.clone()));
    let usage_screen = derived(move || Some(usage.clone()));
    let hubs_view = derived(move || Some(hubs_screen.clone()));
    let start_screen = derived(move || Some(starter.clone()));
    let projects_screen = derived(move || Some(projects.clone()));
    // The arms of the `match` below are rebuilt from `Fn` closures, so the screen is reached through a handle that is `Copy`.
    let screen = derived({
        let session = session.clone();
        move || Some(session.clone())
    });

    let board_session = derived({
        let session = session.clone();
        move || Some(session.clone())
    });
    let table_view = move || {
        on_mount(move || nav::focus_wrapped(board_wrap));
        view! {
            box {
                ref: board_wrap,
                style: grow(),
                Table {
                    columns: columns(),
                    count: count.get(),
                    cell: move |(row, column): (usize, usize)| {
                        lines.with(|l| {
                            l.get(row)
                                .and_then(|line| line.cells.get(column).cloned())
                                .unwrap_or_default()
                        })
                    },
                    row_tone: move |row: usize| {
                        lines.with(|l| l.get(row).map_or(LabelTone::Default, |line| row_tone(line.tone)))
                    },
                    selected: sel,
                    on_activate: move |at: usize| {
                        if let Some(line) = lines.with(|l| l.get(at).cloned()) {
                            board_session
                                .get()
                                .expect("the session handle is set")
                                .show(&line.hub_id, &line.session_id, line.agent_id);
                        }
                    },
                    style: grow(),
                },
            }
        }
    };
    let empty_view = move || {
        let (headline, hint) = empty.get();
        view! {
            box {
                style: centered(),
                Label { text: headline.to_string(), tone: LabelTone::Muted },
                Label { text: hint.to_string(), tone: LabelTone::Muted },
            }
        }
    };
    let board_view = move || {
        view! {
            box {
                style: main_column(),
                box {
                    style: group(),
                    text("claude-tui") { style: bold() },
                    FactLine { facts: board_facts.get() },
                    FactLine { facts: hub_facts.get() },
                },
                match has_rows.get() {
                    true => { table_view() },
                    false => { empty_view() },
                },
                StatusBar {
                    right: fragment([
                        view! { KeyHint { key: "enter".to_string(), label: "open".to_string() } },
                        view! { KeyHint { key: "n".to_string(), label: "new session".to_string() } },
                        view! { KeyHint { key: "ctrl+p".to_string(), label: "commands".to_string() } },
                        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
                    ]),
                    style: no_padding(),
                },
            }
        }
    };

    let toasts_slot = toasts.slot();
    // The toaster's children are rebuilt from an `Fn` closure, so the callback is reached through a `Copy` handle.
    let run_command = state(run_command);
    view! {
        Toaster {
            box {
            style: column(),
            match screen_kind.get() {
                0 => { board_view() },
                1 => { inbox_screen.get().expect("the inbox handle is set").view() },
                3 => { start_screen.get().expect("the start handle is set").view() },
                4 => { projects_screen.get().expect("the projects handle is set").view() },
                5 => { queue_screen.get().expect("the queue handle is set").view() },
                6 => { notices_screen.get().expect("the notifications handle is set").view() },
                7 => { git_screen.get().expect("the git handle is set").view() },
                8 => { usage_screen.get().expect("the usage handle is set").view() },
                9 => { hubs_view.get().expect("the hubs handle is set").view() },
                _ => { screen.get().expect("the screen handle is set").view() },
            },
            CommandPalette {
                open: palette,
                commands: commands(),
                placeholder: "Type a command".to_string(),
                on_select: run_command.get(),
            },
            KeyHelp { open: help, groups: key_groups() },
            ToastsFill { into: toasts_slot },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::AgentRow;

    fn utc() -> TimeZone {
        TimeZone::UTC
    }

    #[test]
    fn cells_are_cut_and_padded_by_width() {
        assert_eq!(cell("abc", 5), "abc  ");
        assert_eq!(cell("abcdef", 4), "abc…");
        assert_eq!(cell("abcd", 4), "abcd");
        // A wide glyph counts two cells and is dropped rather than split.
        assert_eq!(cell("日本語", 5), "日本…");
        assert_eq!(cell("日本語", 6), "日本語");
        assert_eq!(cell("x", 0), "");
    }

    #[test]
    fn session_and_agent_lines() {
        let row = SessionRow {
            hub_id: "h".into(),
            session_id: "s".into(),
            project: "claude".into(),
            branch: Some("main".into()),
            machine: "jupiter".into(),
            name: Some("Fix the board".into()),
            state: State::Waiting,
            stale: false,
            agents: Vec::new(),
        };
        assert_eq!(
            session_cells(&row),
            ["claude", "main", "jupiter", "waiting", "Fix the board"]
        );
        assert_eq!(columns().len(), 5);

        let bare = SessionRow {
            branch: None,
            name: None,
            ..row
        };
        assert_eq!(session_cells(&bare)[1], "-");
        assert_eq!(session_cells(&bare)[4], "");

        let agent = AgentRow {
            agent_id: "a".into(),
            agent_type: "Explore".into(),
            description: "look around".into(),
            busy: true,
        };
        assert_eq!(
            agent_cells(&agent),
            ["  Explore", "", "", "busy", "look around"]
        );
    }

    #[test]
    fn rows_are_toned_by_their_state() {
        assert_eq!(row_tone(Tone::Attention), LabelTone::Warning);
        assert_eq!(row_tone(Tone::Stale), LabelTone::Muted);
        assert_eq!(row_tone(Tone::Normal), LabelTone::Default);
    }

    #[test]
    fn hub_texts() {
        let t = utc();
        assert_eq!(
            hub_text("mars", &HubStatus::Connecting, &t),
            "mars connecting"
        );
        assert_eq!(
            hub_text(
                "mars",
                &HubStatus::Connected {
                    address: "a".into()
                },
                &t
            ),
            "mars connected"
        );
        assert_eq!(
            hub_text(
                "mars",
                &HubStatus::Down {
                    since_ms: 3_600_000 * 13 + 60_000 * 7,
                    error: "timed out".into()
                },
                &t
            ),
            "mars unreachable since 13:07 (timed out)"
        );
        assert_eq!(
            hub_text(
                "mars",
                &HubStatus::Refused {
                    reason: "revoked".into()
                },
                &t
            ),
            "mars refused (revoked): pair again"
        );
        assert_eq!(hub_text("", &HubStatus::Connecting, &t), "hub connecting");
    }

    #[test]
    fn facts_and_empty_texts() {
        let texts = |f: Vec<Fact>| f.into_iter().map(|f| f.text).collect::<Vec<_>>();
        assert_eq!(texts(session_facts(1, 0, 0, 0)), ["1 session", "0 ended"]);
        assert_eq!(
            texts(session_facts(3, 2, 2, 0)),
            ["3 sessions", "2 ended", "2 open questions"]
        );
        assert_eq!(session_facts(3, 2, 2, 0)[2].tone, LabelTone::Warning);
        assert_eq!(
            texts(session_facts(1, 0, 0, 4)),
            ["1 session", "0 ended", "4 to review"]
        );
        assert_eq!(empty_text(0, 0).0, "No hub paired");
        assert_eq!(empty_text(1, 0), ("Nothing running", "n new session"));
        assert_eq!(empty_text(1, 2), ("", ""));
    }

    #[test]
    fn state_words() {
        assert_eq!(state_word(State::Waiting), "waiting");
        assert_eq!(state_word(State::Stale), "stale");
    }
}
