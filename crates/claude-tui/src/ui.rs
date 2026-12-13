//! The app: the session screen as the home, the other screens over it, the key handler and the command palette.

use std::path::PathBuf;
use std::sync::Arc;

use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::style::{
    AlignItems, Color, EdgeInsets, FlexDirection, FlexGap, JustifyContent, Length, Style,
};
use tuidom_components::{
    CommandPalette, CommandPaletteProps, Fact, KeyHelp, KeyHelpProps, LabelTone, ListKeys,
    MenuItem, Theme, Toaster, ToasterProps, install_theme,
};
use tuidom_ui::{
    Callback, View, derived, effect, on_cleanup, provide_context, state, use_document, view,
};
use unicode_width::UnicodeWidthChar;

use crate::board::{HubStatus, State};
use crate::git_ui::{self, GitScreen};
use crate::hubs::{self, Links};
use crate::hubs_ui::HubsScreen;
use crate::inbox_ui::{Inbox, questions_text};
use crate::notices_ui::NoticesScreen;
use crate::projects_ui::Projects;
use crate::queue_ui::{Queue, review_text};
use crate::session_ui::{Pane, Session};
use crate::side_ui::Side;
use crate::start_ui::Starter;
use crate::toasts::{Toasts, ToastsFill, ToastsFillProps};
use crate::usage_ui::UsageScreen;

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
        // tuidom breaks a line after any whitespace grapheme, even a no-break space; a joiner after the
        // space makes it one grapheme with a visible part, so the word stays whole where facts wrap.
        State::Agents => "agents \u{200d}working",
        State::Tasks => "tasks \u{200d}running",
        State::Idle => "idle",
    }
}

/// `HH:MM` of `ms` since the epoch in `tz`.
pub fn clock(ms: u64, tz: &TimeZone) -> String {
    jiff::Timestamp::from_millisecond(ms as i64)
        .map(|t| t.to_zoned(tz.clone()).strftime("%H:%M").to_string())
        .unwrap_or_else(|_| "--:--".to_string())
}

/// `HH:MM` when `ms` is today (by `now_ms`) in `tz`, else `D Mon HH:MM`.
pub fn since(ms: u64, tz: &TimeZone, now_ms: u64) -> String {
    let zoned = |ms: u64| {
        i64::try_from(ms)
            .ok()
            .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
            .map(|t| t.to_zoned(tz.clone()))
    };
    match (zoned(ms), zoned(now_ms)) {
        (Some(at), Some(now)) if at.date() == now.date() => at.strftime("%H:%M").to_string(),
        (Some(at), _) => at.strftime("%-d %b %H:%M").to_string(),
        _ => "--:--".to_string(),
    }
}

/// `error` without its `http(s)://` runs and the `:` or space before each.
fn without_urls(error: &str) -> String {
    let mut out = String::new();
    let mut rest = error;
    while let Some(at) = ["http://", "https://"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()
    {
        out.push_str(&rest[..at]);
        out.truncate(out.trim_end_matches([':', ' ']).len());
        let after = &rest[at..];
        rest = after.find(char::is_whitespace).map_or("", |n| &after[n..]);
    }
    out.push_str(rest);
    out.trim().to_string()
}

pub fn hub_text(machine: &str, status: &HubStatus, tz: &TimeZone) -> String {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    hub_text_at(machine, status, tz, now_ms)
}

fn hub_text_at(machine: &str, status: &HubStatus, tz: &TimeZone, now_ms: u64) -> String {
    let machine = if machine.is_empty() { "hub" } else { machine };
    match status {
        HubStatus::Connecting => format!("{machine} connecting"),
        HubStatus::Connected { address } => format!("{machine} connected via {address}"),
        HubStatus::Down { since_ms, error } => {
            let text = format!(
                "{machine} unreachable since {}",
                since(*since_ms, tz, now_ms)
            );
            match without_urls(error).as_str() {
                "" => text,
                error => format!("{text} · {error}"),
            }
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

/// Every screen that covers the session screen, to close them before one opens.
#[derive(Clone)]
struct Screens {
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
        MenuItem::new("Session list").hint("esc"),
        MenuItem::new("Reconnect all").heading("App"),
        MenuItem::new("Usage").hint("U"),
        MenuItem::new("Hubs").hint("H"),
        MenuItem::new("Running tasks in full"),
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
            "Session list".to_string(),
            keys(&[
                ("j  down", "next line"),
                ("k  up", "previous line"),
                ("g  home", "first line"),
                ("G  end", "last line"),
                ("ctrl+d", "half a page down"),
                ("ctrl+u", "half a page up"),
                ("enter", "open the session here, or fold a project"),
                ("l  right", "to the transcript"),
                ("i", "the inbox of open questions"),
                ("R", "the review queue (from any pane)"),
                ("N", "notifications"),
                ("n", "start a new session"),
                ("P", "projects and their past sessions"),
                ("U  H", "usage, hubs"),
            ]),
        ),
        (
            "Inbox".to_string(),
            keys(&[
                ("j  k", "next or previous question"),
                ("g  G", "first or last"),
                ("enter", "open the question in its transcript"),
                ("esc  q", "back"),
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
                ("esc  q", "back"),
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
                ("esc  q", "back"),
            ]),
        ),
        (
            "Usage".to_string(),
            keys(&[
                ("U", "plan limits, forecasts and each session's share"),
                ("j  k  pgup  pgdn", "scroll"),
                ("esc  q", "back"),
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
                ("esc  q", "back"),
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
                    "switch between the list, the transcript, the box and the agents",
                ),
                ("h  l", "one column left or right"),
                ("j  k", "next or previous (agent or item)"),
                ("g  G", "first or last (G follows the end)"),
                ("ctrl+d  ctrl+u", "half a page down or up"),
                ("enter", "open the agent a row is from"),
                ("space", "open or close a run, call or card"),
                ("v", "open the selected item's images"),
                ("enter  a", "answer an open question"),
                (
                    "(answer) tab  j  k  space",
                    "move between options, pick, type in Other",
                ),
                ("(answer) enter", "send the answer"),
                ("(answer) esc", "close the answer, keeping what was picked"),
                ("esc  q  backspace", "to the session list"),
                ("r", "load earlier messages again"),
                ("i  p", "write a message (a note on an agent)"),
                (
                    "(message) enter",
                    "send; alt+enter or shift+enter for a new line",
                ),
                (
                    "(message) esc",
                    "insert to normal mode, normal mode to leave the box",
                ),
                (
                    "(message) /",
                    "command menu: up down, enter completes, esc closes",
                ),
                ("s", "stop the running turn (asks: y/n)"),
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
        shared.clone(),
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
    let side = Side::new(
        sessions.clone(),
        queue.clone(),
        shared.clone(),
        session.clone(),
        Arc::clone(&tz),
        question_count,
    );
    let starter = Starter::new(
        sessions.clone(),
        shared.clone(),
        links_for_session.clone(),
        session.clone(),
        toasts,
    );
    queue.set_starter(starter.clone());
    session.set_starter(starter.clone());
    let projects = Projects::new(
        sessions,
        shared.clone(),
        links_for_session,
        session.clone(),
        starter.clone(),
    );
    let palette = state(false);
    let help = state(false);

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
        // The session screen is the home; the other screens cover it.
        let home = !(keys_starter.is_open()
            || keys_projects.is_open()
            || keys_inbox.is_open()
            || keys_queue.is_open()
            || keys_notices.is_open()
            || keys_usage.is_open()
            || keys_hubs.is_open());
        if home && keyed.dialog_open() {
            keyed.dialog_key(key);
            return;
        }
        if home && keyed.answer_open() {
            return;
        }
        if keys_starter.is_open() && keys_starter.modal_open() {
            return;
        }
        if keys_hubs.is_open() && keys_hubs.modal_open() {
            return;
        }
        if home && keyed.prompt_key(key) {
            return;
        }
        if key.edits_input() {
            return;
        }
        // Neither moves focus: the screens' lists and tables keep it.
        let in_form = keys_starter.is_open() && keys_starter.in_form();
        if !in_form
            && key.modifiers.is_empty()
            && matches!(key.code, KeyCode::Char('j' | 'k') | KeyCode::Esc)
        {
            key.prevent_default();
        }
        if home {
            let plain = !key.modifiers.contains(KeyModifiers::CONTROL);
            if plain {
                match key.code {
                    KeyCode::Char('R') => return keys_queue.show(),
                    KeyCode::Char('N') => return keys_notices.show(),
                    KeyCode::Char('U') => return keys_usage.show(),
                    KeyCode::Char('H') => return keys_hubs.show(),
                    KeyCode::Char('n') => return keys_starter.begin(),
                    KeyCode::Char('P') => return keys_projects.show(),
                    KeyCode::Char('L') => {
                        if let Some((hub, session, agent)) = keyed.git_target() {
                            keys_git.show(&hub, &session, agent);
                        }
                        return;
                    }
                    _ => {}
                }
            }
            if plain && keyed.pane() == Pane::List {
                match key.code {
                    KeyCode::Char('q') => return keys_doc.quit(),
                    KeyCode::Char('i') => return keys_inbox.show(),
                    _ => {}
                }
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
        }
    })
    .expect("registering the key handler");

    let quit_doc = doc.clone();
    let back = session.clone();
    let screens = Screens {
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
    let palette_running = session.running_full;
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
        10 => {
            screens.close();
            back.focus_list();
        }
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
        14 => palette_running.update(|full| *full = !*full),
        _ => quit_doc.quit(),
    });
    let inbox_open = inbox.open;
    let queue_open = queue.open;
    let notices_open = notices.open;
    let git_open = git.open;
    let usage_open = usage.open;
    let hubs_open = hubs_screen.open;
    let start_open = starter.open;
    let projects_open = projects.open;
    let screen_kind = derived(move || {
        if git_open.get() {
            7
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
            2
        }
    });
    notices.alert(toasts);
    // `QueueOpened` while the session screen shows with the teaser on it and the terminal in focus.
    let focus_tick = state(0u64);
    let _ = doc.on_window_focus(move |_| focus_tick.update(|n| *n += 1));
    {
        let (queue, side, doc) = (queue.clone(), side.clone(), doc.clone());
        effect(move || {
            focus_tick.get();
            if screen_kind.get() == 2 && side.teaser_shown() && doc.window_focused() {
                queue.queue_opened(hubs::now_ms());
            }
        });
    }
    let inbox_screen = state(Some(inbox.clone()));
    let queue_screen = state(Some(queue.clone()));
    let notices_screen = state(Some(notices.clone()));
    let git_screen = state(Some(git.clone()));
    let usage_screen = state(Some(usage.clone()));
    let hubs_view = state(Some(hubs_screen.clone()));
    let start_screen = state(Some(starter.clone()));
    let projects_screen = state(Some(projects.clone()));
    let side_view = state(Some(side.clone()));
    // The arms of the `match` below are rebuilt from `Fn` closures, so the screen is reached through a handle that is `Copy`.
    let screen = state({
        let session = session.clone();
        Some(session.clone())
    });

    let toasts_slot = toasts.slot();
    // The toaster's children are rebuilt from an `Fn` closure, so the callback is reached through a `Copy` handle.
    let run_command = state(run_command);
    view! {
        Toaster {
            box {
            style: column(),
            match screen_kind.get() {
                1 => { inbox_screen.get().expect("the inbox handle is set").view() },
                3 => { start_screen.get().expect("the start handle is set").view() },
                4 => { projects_screen.get().expect("the projects handle is set").view() },
                5 => { queue_screen.get().expect("the queue handle is set").view() },
                6 => { notices_screen.get().expect("the notifications handle is set").view() },
                7 => { git_screen.get().expect("the git handle is set").view() },
                8 => { usage_screen.get().expect("the usage handle is set").view() },
                9 => { hubs_view.get().expect("the hubs handle is set").view() },
                _ => { screen.get().expect("the screen handle is set").view(side_view.get().expect("the side handle is set")) },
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
            "mars connected via a"
        );
        let down = |error: &str| HubStatus::Down {
            since_ms: 3_600_000 * 13 + 60_000 * 7,
            error: error.into(),
        };
        let same_day = 3_600_000 * 15;
        let later = 86_400_000 * 2 + 3_600_000 * 15;
        assert_eq!(
            hub_text_at("mars", &down("timed out"), &t, same_day),
            "mars unreachable since 13:07 · timed out"
        );
        assert_eq!(
            hub_text_at("mars", &down("timed out"), &t, later),
            "mars unreachable since 1 Jan 13:07 · timed out"
        );
        let cert = "invalid peer certificate: UnknownIssuer: https://docs.rs/rustls/x#y";
        assert_eq!(
            hub_text_at("mars", &down(cert), &t, same_day),
            "mars unreachable since 13:07 · invalid peer certificate: UnknownIssuer"
        );
        assert_eq!(
            hub_text_at("mars", &down("see http://a.b/c now"), &t, same_day),
            "mars unreachable since 13:07 · see now"
        );
        assert_eq!(
            hub_text_at("mars", &down("https://a.b"), &t, same_day),
            "mars unreachable since 13:07"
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
    }

    #[test]
    fn state_words() {
        assert_eq!(state_word(State::Waiting), "waiting");
        assert_eq!(state_word(State::Stale), "stale");
        assert_eq!(state_word(State::Agents), "agents \u{200d}working");
        assert_eq!(state_word(State::Tasks), "tasks \u{200d}running");
    }
}
