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
use crate::keys::{self, Action, App};
use crate::notices_ui::NoticesScreen;
use crate::overlay::{FullView, Layers, Overlay, Tab};
use crate::projects_ui::Projects;
use crate::queue_ui::{Queue, review_text};
use crate::session_ui::Session;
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

/// The palette's entries, each with what it runs.
/// A full view that its stage hasn't built yet: one muted line.
fn placeholder(text: &'static str) -> View {
    view! {
        box {
            style: centered(),
            text(text) { style: muted() },
        }
    }
}

fn commands() -> Vec<(MenuItem, Command)> {
    use Action as A;
    let key = |item: MenuItem, action: Action| {
        let hint = keys::hint_for(action);
        let item = if hint.is_empty() {
            item
        } else {
            item.hint(hint)
        };
        (item, Command::Key(action))
    };
    vec![
        key(MenuItem::new("New session").heading("Suggested"), A::New),
        key(MenuItem::new("Review queue"), A::Drawer(Tab::Review)),
        key(
            MenuItem::new("Notifications"),
            A::Drawer(Tab::Notifications),
        ),
        key(MenuItem::new("Inbox"), A::Drawer(Tab::Questions)),
        key(MenuItem::new("Projects"), A::Open(FullView::Projects)),
        key(
            MenuItem::new("Message the session").heading("Session"),
            A::Write,
        ),
        key(MenuItem::new("Stop the turn"), A::Stop),
        key(MenuItem::new("Clear the conversation"), A::Clear),
        key(MenuItem::new("End the session"), A::End),
        key(MenuItem::new("Git log and changes"), A::Open(FullView::Git)),
        (
            MenuItem::new("Session list").hint("esc"),
            Command::SessionList,
        ),
        (
            MenuItem::new("Reconnect all").heading("App"),
            Command::ReconnectAll,
        ),
        key(MenuItem::new("Usage"), A::Open(FullView::Usage)),
        key(MenuItem::new("Hubs"), A::Open(FullView::Hubs)),
        (MenuItem::new("Running tasks in full"), Command::RunningFull),
        key(MenuItem::new("Quit"), A::Quit),
    ]
}

/// What a palette entry does.
#[derive(Clone, Copy)]
enum Command {
    Key(Action),
    SessionList,
    ReconnectAll,
    RunningFull,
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
        sessions.clone(),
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
    let layers = Layers::new(
        starter.clone(),
        inbox.clone(),
        queue.clone(),
        notices.clone(),
        git.clone(),
        usage.clone(),
        hubs_screen.clone(),
        projects.clone(),
        session.clone(),
    );
    let app = App::new(
        layers.clone(),
        sessions.clone(),
        shared.clone(),
        links.clone(),
        toasts,
        palette,
        help,
        doc.clone(),
    );
    let key_app = app.clone();
    doc.on_key_press(doc.root(), move |key| keys::on_key(&key_app, key))
        .expect("registering the key handler");

    let commands = commands();
    let entries: Vec<MenuItem> = commands.iter().map(|(item, _)| item.clone()).collect();
    let entries = state(entries);
    let actions: Vec<Command> = commands.iter().map(|(_, command)| *command).collect();
    let back = session.clone();
    let palette_running = session.running_full;
    let palette_app = app.clone();
    let run_command = Callback::new(move |i: usize| match actions.get(i) {
        Some(Command::Key(action)) => keys::run(&palette_app, *action),
        Some(Command::SessionList) => {
            palette_app.layers.home();
            back.focus_list();
        }
        Some(Command::ReconnectAll) => palette_app.links.reconnect_all(),
        Some(Command::RunningFull) => palette_running.update(|full| *full = !*full),
        None => {}
    });
    let screen_kind = derived(move || match layers.overlay() {
        Overlay::Start => 3,
        Overlay::Drawer(Tab::Questions) => 1,
        Overlay::Drawer(Tab::Review) => 5,
        Overlay::Drawer(Tab::Notifications) => 6,
        Overlay::None => match layers.view() {
            FullView::Git => 7,
            FullView::Projects => 4,
            FullView::Usage => 8,
            FullView::Hubs => 9,
            FullView::Locks => 10,
            FullView::Keys => 11,
            FullView::Home => 2,
        },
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
                10 => { placeholder("Locks and landings: lockview fills this view") },
                11 => { placeholder("Keys: the help view fills this view") },
                _ => { screen.get().expect("the screen handle is set").view(side_view.get().expect("the side handle is set")) },
            },
            CommandPalette {
                open: palette,
                commands: entries.get(),
                placeholder: "Type a command".to_string(),
                on_select: run_command.get(),
            },
            KeyHelp { open: help, groups: keys::help_groups() },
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
