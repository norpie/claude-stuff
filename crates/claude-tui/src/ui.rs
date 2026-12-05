//! The screen: a title, the hubs, and one line per session and running agent.

use std::path::PathBuf;
use std::sync::Arc;

use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::style::{Color, EdgeInsets, FlexDirection, FlexGap, Length, Overflow, Style};
use tuidom_components::{
    CommandPalette, CommandPaletteProps, KeyHelp, KeyHelpProps, KeyHint, KeyHintProps, MenuItem,
    StatusBar, StatusBarProps, Theme, install_theme,
};
use tuidom_ui::{
    Callback, View, derived, fragment, node_ref, on_cleanup, state, use_document, view,
    virtual_list, virtual_list_ref,
};
use unicode_width::UnicodeWidthChar;

use crate::board::{Board, HubStatus, SessionRow, State};
use crate::hubs::{self, Link};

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

fn line_style(tone: Option<Tone>, selected: bool) -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
    match tone {
        Some(Tone::Stale) => style.color(Color::var("--muted-foreground")),
        Some(Tone::Attention) => style.color(Color::var("--warning")),
        _ => {}
    }
    if selected {
        style.background(Color::var("--accent"));
    }
    style
}

fn column() -> Style {
    let mut style = Style::new();
    style.width(Length::Percent(100.0));
    style.height(Length::Percent(100.0));
    style.flex_direction(FlexDirection::Column);
    style
}

fn grow() -> Style {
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

fn fixed() -> Style {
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

fn bold() -> Style {
    let mut style = Style::new();
    style.bold(true);
    style
}

fn muted() -> Style {
    let mut style = Style::new();
    style.color(Color::var("--muted-foreground"));
    style
}

fn commands() -> Vec<MenuItem> {
    vec![
        MenuItem::new("Quit").hint("q"),
        MenuItem::new("Reconnect all"),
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
    let links: Arc<Vec<Link>> = Arc::new(
        clients
            .into_iter()
            .map(|client| hubs::connect(&shared, &sessions, client))
            .collect(),
    );
    on_cleanup({
        let links = Arc::clone(&links);
        move || {
            for link in links.iter() {
                link.task.abort();
            }
        }
    });

    let tz = Arc::new(TimeZone::system());
    let lines = derived({
        let board = shared.clone();
        move || board.read(board_lines)
    });
    let count = derived(move || lines.with(Vec::len));
    let selected = state(0usize);
    // The selection is clamped where it is read, so a board that shrinks never leaves it past the end.
    let sel = derived(move || selected.get().min(count.get().saturating_sub(1)));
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
    let list = virtual_list_ref();

    let doc = use_document().expect("the root has a document");
    let keys_doc = doc.clone();
    let page = move || {
        body.layout()
            .map_or(10, |l| usize::from(l.scrollport.height))
            .max(2)
    };
    doc.on_key_press(doc.root(), move |key| {
        if palette.get() || help.get() || key.edits_input() {
            return;
        }
        let n = count.get();
        let go = |target: isize| {
            if n == 0 {
                return;
            }
            let target = target.clamp(0, n as isize - 1) as usize;
            selected.set(target);
            list.scroll_into_view(target);
        };
        let cur = sel.get() as isize;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            let half = (page() / 2) as isize;
            match key.code {
                KeyCode::Char('p') => palette.set(true),
                KeyCode::Char('d') => go(cur + half),
                KeyCode::Char('u') => go(cur - half),
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') => keys_doc.quit(),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Char('j') | KeyCode::Down => go(cur + 1),
            KeyCode::Char('k') | KeyCode::Up => go(cur - 1),
            KeyCode::Char('g') | KeyCode::Home => go(0),
            KeyCode::Char('G') | KeyCode::End => go(n as isize - 1),
            _ => {}
        }
    })
    .expect("registering the key handler");

    let quit_doc = doc.clone();
    let run_command = Callback::new(move |i: usize| match i {
        0 => quit_doc.quit(),
        _ => {
            for link in links.iter() {
                link.reconnect();
            }
        }
    });

    view! {
        box {
            style: column(),
            box {
                style: fixed(),
                text(title.get()) { style: bold() },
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
                { virtual_list(grow(), 1, 4, move || count.get(), move |i| {
                    view! {
                        box {
                            style: line_style(
                                lines.with(|l| l.get(i).map(|l| l.tone)),
                                sel.get() == i,
                            ),
                            text(format!(
                                "{}{}",
                                if sel.get() == i { "> " } else { "  " },
                                lines.with(|l| l.get(i).map(|l| l.text.clone()).unwrap_or_default()),
                            )),
                        }
                    }
                }).list_ref(list) },
            },
            StatusBar {
                left: fragment([
                    view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                    view! { KeyHint { key: ":".to_string(), label: "commands".to_string() } },
                    view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
                    view! { KeyHint { key: "q".to_string(), label: "quit".to_string() } },
                ]),
            },
            CommandPalette {
                open: palette,
                commands: commands(),
                placeholder: "Type a command".to_string(),
                on_select: run_command.clone(),
            },
            KeyHelp { open: help, groups: key_groups() },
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
