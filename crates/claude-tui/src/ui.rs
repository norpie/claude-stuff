//! The screen: a title, the hubs, and one line per session and running agent.

use std::path::PathBuf;
use std::sync::Arc;

use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::style::{Color, EdgeInsets, FlexDirection, FlexGap, Length, Style};
use tuidom_components::{
    CommandPalette, CommandPaletteProps, KeyHelp, KeyHelpProps, KeyHint, KeyHintProps, List,
    ListProps, MenuItem, StatusBar, StatusBarProps, Theme, Toaster, ToasterProps, install_theme,
};
use tuidom_ui::{
    Callback, View, derived, effect, fragment, node_ref, on_cleanup, on_mount, state, untracked,
    use_document, view,
};
use unicode_width::UnicodeWidthChar;

use crate::board::{Board, HubStatus, SessionRow, State};
use crate::hubs::{self, Links};
use crate::inbox_ui::{Inbox, questions_text};
use crate::nav;
use crate::projects_ui::Projects;
use crate::session_ui::Session;
use crate::start_ui::Starter;
use crate::toasts::{Toasts, ToastsFill, ToastsFillProps};

const PROJECT_WIDTH: usize = 16;
const BRANCH_WIDTH: usize = 18;
const MACHINE_WIDTH: usize = 10;
const STATE_WIDTH: usize = 9;
const AGENT_TYPE_WIDTH: usize = 14;
const AGENT_DESCRIPTION_WIDTH: usize = 50;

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
    pub text: String,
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

/// A table column: `text` cut to leave one cell free, then a space, so a cut cell never touches
/// the next column.
fn col(text: &str, width: usize) -> String {
    format!("{} ", cell(text, width.saturating_sub(1)))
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

pub fn header_line() -> String {
    format!(
        "  {}{}{}{}{}",
        col("PROJECT", PROJECT_WIDTH),
        col("BRANCH", BRANCH_WIDTH),
        col("MACHINE", MACHINE_WIDTH),
        col("STATE", STATE_WIDTH),
        "NAME"
    )
}

pub fn session_line(row: &SessionRow) -> String {
    format!(
        "{}{}{}{}{}",
        col(&row.project, PROJECT_WIDTH),
        col(row.branch.as_deref().unwrap_or("-"), BRANCH_WIDTH),
        col(&row.machine, MACHINE_WIDTH),
        col(state_word(row.state), STATE_WIDTH),
        row.name.as_deref().unwrap_or("")
    )
}

pub fn agent_line(agent: &crate::board::AgentRow) -> String {
    format!(
        "    {}{}{}",
        col(&agent.agent_type, AGENT_TYPE_WIDTH),
        col(&agent.description, AGENT_DESCRIPTION_WIDTH),
        if agent.busy { "busy" } else { "idle" }
    )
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
            text: session_line(&row),
            tone,
        });
        for agent in &row.agents {
            out.push(Line {
                hub_id: row.hub_id.clone(),
                session_id: row.session_id.clone(),
                agent_id: Some(agent.agent_id.clone()),
                text: agent_line(agent),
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
        HubStatus::Connecting => format!("{machine}  connecting"),
        HubStatus::Connected { .. } => format!("{machine}  connected"),
        HubStatus::Down { since_ms, error } => {
            format!(
                "{machine}  unreachable since {} ({error})",
                clock(*since_ms, tz)
            )
        }
        HubStatus::Refused { reason } => {
            format!("{machine}  refused ({reason}): pair again")
        }
    }
}

pub fn title_text(sessions: usize, ended: usize) -> String {
    let noun = if sessions == 1 { "session" } else { "sessions" };
    format!("claude-tui  {sessions} {noun}  {ended} ended")
}

pub fn empty_text(hubs: usize, lines: usize) -> &'static str {
    if hubs == 0 {
        "No hub paired: run claude-tui pair '<payload from claude-hub pair>'"
    } else if lines == 0 {
        "Nothing running"
    } else {
        ""
    }
}

fn session_count(lines: &[Line]) -> usize {
    lines.iter().filter(|l| l.agent_id.is_none()).count()
}

fn tone_style(tone: Option<Tone>) -> Style {
    let mut style = Style::new();
    match tone {
        Some(Tone::Stale) => style.color(Color::var("--muted-foreground")),
        Some(Tone::Attention) => style.color(Color::var("--warning")),
        _ => {}
    }
    style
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

/// Like [`fixed`] without the side padding: the header's own lead lines it up with the rows.
fn flat() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style
}

pub(crate) fn fixed() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.padding(EdgeInsets::symmetric(1, 0));
    style
}

fn strip() -> Style {
    let mut style = fixed();
    style.gap(FlexGap::new(0, 4));
    style
}

pub(crate) fn bold() -> Style {
    let mut style = Style::new();
    style.bold(true);
    style
}

fn warning_bold() -> Style {
    let mut style = Style::new();
    style.bold(true);
    style.color(Color::var("--warning"));
    style
}

pub(crate) fn muted() -> Style {
    let mut style = Style::new();
    style.color(Color::var("--muted-foreground"));
    style
}

fn commands() -> Vec<MenuItem> {
    vec![
        MenuItem::new("Quit").hint("q"),
        MenuItem::new("Reconnect all"),
        MenuItem::new("Inbox").hint("i"),
        MenuItem::new("Back to the board").hint("Esc"),
        MenuItem::new("Stop the turn").hint("s"),
        MenuItem::new("Clear the conversation").hint("C"),
        MenuItem::new("End the session").hint("E"),
        MenuItem::new("Message the session").hint("i"),
        MenuItem::new("New session").hint("n"),
        MenuItem::new("Projects").hint("P"),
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
                ("j / Down", "next line"),
                ("k / Up", "previous line"),
                ("g / Home", "first line"),
                ("G / End", "last line"),
                ("Ctrl-d", "half a page down"),
                ("Ctrl-u", "half a page up"),
                ("Enter", "open the session or agent"),
                ("i", "the inbox of open questions"),
                ("n", "start a new session"),
                ("P", "projects and their past sessions"),
            ]),
        ),
        (
            "Inbox".to_string(),
            keys(&[
                ("j / k", "next or previous question"),
                ("g / G", "first or last"),
                ("Enter", "open the question in its transcript"),
                ("Esc  q", "back to the board"),
            ]),
        ),
        (
            "Start".to_string(),
            keys(&[
                ("j / k", "move"),
                ("Enter  l", "go into a folder or pick"),
                ("h  Backspace", "up a folder"),
                ("N", "make a folder here"),
                ("s", "the start form for this folder"),
                ("Ctrl-s", "start, from any control of the form"),
                ("(form) Tab  j k  Enter", "other list, move, start"),
                ("r", "ask again when loading failed"),
                ("Esc", "back"),
            ]),
        ),
        (
            "Session".to_string(),
            keys(&[
                ("Tab  h  l", "switch between agents and transcript"),
                ("j / k", "next or previous (agent or item)"),
                ("g / G", "first or last (G follows the end)"),
                ("Ctrl-d  Ctrl-u", "half a page down or up"),
                ("Enter  Space", "open or fold a tool call"),
                ("Enter  a", "answer an open question"),
                (
                    "(answer) Tab  j k  Space",
                    "move between options, pick, type in Other",
                ),
                ("(answer) Enter", "pick, or press Send answer"),
                ("(answer) Esc", "close the answer, keeping what was picked"),
                ("Esc  q  Backspace", "back to the board"),
                ("i  p", "write a message (a note on an agent)"),
                (
                    "(message) Enter",
                    "send; Alt-Enter or Shift-Enter for a new line",
                ),
                ("(message) Esc", "leave the box, keeping the draft"),
                ("(message) /", "command menu: Up Down, Tab, Enter"),
                ("s", "stop the running turn"),
                ("C", "clear the conversation (asks: y/n)"),
                ("E", "end the session (asks: y/n)"),
                ("o", "open the session a /clear started"),
            ]),
        ),
        (
            "App".to_string(),
            keys(&[
                (":  Ctrl-p", "command palette"),
                ("?", "this list"),
                ("q", "quit"),
            ]),
        ),
    ]
}

/// The app: loads the hubs saved in `dir`, connects to each and shows their board.
pub fn root(dir: PathBuf) -> View {
    install_theme(Theme::default());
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
        move || {
            for link in links.iter() {
                link.task.abort();
            }
        }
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
    let questions = derived(move || questions_text(question_count.get()));
    let toasts = Toasts::new();
    let session = Session::new(
        sessions.clone(),
        links_for_session.clone(),
        Arc::clone(&tz),
        use_document(),
        toasts,
    );
    let inbox = Inbox::new(sessions.clone(), session.clone());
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
        let n = count.get();
        let key = untracked(|| selected_key.get());
        let found = lines.with(|l| {
            key.as_ref()
                .and_then(|k| l.iter().position(|line| line.key() == *k))
        });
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
    // An item is keyed by its text, so a hub whose status changes is mounted again with the new line.
    let hub_texts = derived({
        let board = shared.clone();
        move || {
            board.read(|b| {
                b.hubs()
                    .map(|(id, hub)| (id.to_string(), hub_text(&hub.machine, &hub.status, &tz)))
                    .collect::<Vec<_>>()
            })
        }
    });
    let title = derived({
        let board = shared.clone();
        move || {
            let ended = board.read(Board::ended_count);
            lines.with(|l| title_text(session_count(l), ended))
        }
    });
    let empty = derived(move || empty_text(hub_ids.get(), count.get()).to_string());

    let palette = state(false);
    let help = state(false);
    let body = node_ref();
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
    let keys_doc = doc.clone();
    let page = move || {
        body.layout()
            .map_or(10, |l| usize::from(l.scrollport.height))
            .max(2)
    };
    let keyed = session.clone();
    let keys_inbox = inbox.clone();
    let keys_starter = starter.clone();
    let keys_projects = projects.clone();
    doc.on_key_press(doc.root(), move |key| {
        if palette.get() || help.get() {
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
        let n = count.get();
        if n > 0
            && let Some(to) = nav::vim_move(key.code, key.modifiers, sel.get(), n - 1, page())
        {
            sel.set(to);
            nav::scroll_wrapped(board_wrap, to);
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
            KeyCode::Char('n') => keys_starter.begin(),
            KeyCode::Char('P') => keys_projects.show(),
            // The list takes these itself while it has focus.
            KeyCode::Down if n > 0 => sel.set((sel.get() + 1).min(n - 1)),
            KeyCode::Up => sel.set(sel.get().saturating_sub(1)),
            KeyCode::Home => sel.set(0),
            KeyCode::End if n > 0 => sel.set(n - 1),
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
    let palette_inbox = inbox.clone();
    let palette_starter = starter.clone();
    let palette_projects = projects.clone();
    let run_command = Callback::new(move |i: usize| match i {
        0 => quit_doc.quit(),
        1 => {
            for link in links.iter() {
                link.reconnect();
            }
        }
        2 => {
            back.back();
            palette_inbox.show();
        }
        3 => {
            back.back();
            palette_inbox.open.set(false);
        }
        4 => back.stop_turn(),
        5 => back.ask_clear(),
        6 => back.ask_end(),
        7 => back.focus_prompt(),
        8 => {
            back.back();
            palette_inbox.open.set(false);
            palette_projects.open.set(false);
            palette_starter.begin();
        }
        _ => {
            back.back();
            palette_inbox.open.set(false);
            palette_starter.close();
            palette_projects.show();
        }
    });
    let open = session.open;
    let inbox_open = inbox.open;
    let start_open = starter.open;
    let projects_open = projects.open;
    let screen_kind = derived(move || {
        if open.get().is_some() {
            2
        } else if start_open.get() {
            3
        } else if projects_open.get() {
            4
        } else if inbox_open.get() {
            1
        } else {
            0
        }
    });
    let inbox_screen = derived(move || Some(inbox.clone()));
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
    let board_view = move || {
        on_mount(move || nav::focus_wrapped(board_wrap));
        view! {
            box {
                style: grow(),
                box {
                    style: strip(),
                    text(title.get()) { style: bold() },
                    text(questions.get()) { style: warning_bold() },
                },
                box {
                    style: strip(),
                    each _, hub in hub_texts.get() key = hub.clone() {
                        text(hub.1.clone())
                    },
                },
                box {
                    style: flat(),
                    text(header_line()) { style: muted() },
                },
                box {
                    style: grow(),
                    ref: body,
                    text(empty.get()) { style: muted() },
                    box {
                        ref: board_wrap,
                        style: grow(),
                        List {
                            count: count.get(),
                            render: move |i: usize| {
                                let line = lines.with(|l| l.get(i).cloned());
                                let on = sel.get() == i;
                                let text = line.as_ref().map(|l| l.text.clone()).unwrap_or_default();
                                let style = if on {
                                    Style::new()
                                } else {
                                    tone_style(line.map(|l| l.tone))
                                };
                                view! {
                                    text(format!("{}{text}", if sel.get() == i { "> " } else { "  " })) {
                                        style: style.clone(),
                                    }
                                }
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
                    },
                },
                StatusBar {
                    left: fragment([
                        view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                        view! { KeyHint { key: "Enter".to_string(), label: "open".to_string() } },
                        view! { KeyHint { key: "i".to_string(), label: "inbox".to_string() } },
                        view! { KeyHint { key: "n".to_string(), label: "new session".to_string() } },
                        view! { KeyHint { key: "P".to_string(), label: "projects".to_string() } },
                        view! { KeyHint { key: ":".to_string(), label: "commands".to_string() } },
                        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
                        view! { KeyHint { key: "q".to_string(), label: "quit".to_string() } },
                    ]),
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
        let line = session_line(&row);
        assert!(line.starts_with("claude          "), "{line:?}");
        assert!(line.contains("main"));
        assert!(line.contains("waiting"));
        assert!(line.ends_with("Fix the board"));
        // On screen a row has a two-cell marker in front; the header carries the same lead.
        assert_eq!(
            header_line().len(),
            2 + line.len() - "Fix the board".len() + 4
        );
        assert_eq!(
            header_line().find("BRANCH").unwrap(),
            2 + line.find("main").unwrap()
        );

        let long = SessionRow {
            project: "ky-asset-management-service".into(),
            ..row.clone()
        };
        let line = session_line(&long);
        assert!(line.starts_with("ky-asset-manag… main"), "{line:?}");

        let agent = AgentRow {
            agent_id: "a".into(),
            agent_type: "Explore".into(),
            description: "look around".into(),
            busy: true,
        };
        let line = agent_line(&agent);
        assert!(line.starts_with("    Explore"), "{line:?}");
        assert!(line.ends_with("busy"));
    }

    #[test]
    fn hub_texts() {
        let t = utc();
        assert_eq!(
            hub_text("mars", &HubStatus::Connecting, &t),
            "mars  connecting"
        );
        assert_eq!(
            hub_text(
                "mars",
                &HubStatus::Connected {
                    address: "a".into()
                },
                &t
            ),
            "mars  connected"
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
            "mars  unreachable since 13:07 (timed out)"
        );
        assert_eq!(
            hub_text(
                "mars",
                &HubStatus::Refused {
                    reason: "revoked".into()
                },
                &t
            ),
            "mars  refused (revoked): pair again"
        );
        assert_eq!(hub_text("", &HubStatus::Connecting, &t), "hub  connecting");
    }

    #[test]
    fn titles_and_empty_texts() {
        assert_eq!(title_text(1, 0), "claude-tui  1 session  0 ended");
        assert_eq!(title_text(3, 2), "claude-tui  3 sessions  2 ended");
        assert!(empty_text(0, 0).starts_with("No hub paired"));
        assert_eq!(empty_text(1, 0), "Nothing running");
        assert_eq!(empty_text(1, 2), "");
    }

    #[test]
    fn state_words() {
        assert_eq!(state_word(State::Waiting), "waiting");
        assert_eq!(state_word(State::Stale), "stale");
    }
}
