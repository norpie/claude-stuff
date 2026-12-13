//! The home layout of the design's Layout section: the left column, the middle and, from 114
//! cells, the right column.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use claude_transcript::transcript::{Item, QuestionState};
use claude_tui::transcript_pane::{Pane, Row};
use jiff::tz::TimeZone;
use tuidom::spans::Span;
use tuidom::style::{Length, Style};
use tuidom_components::{
    BarShown, CommandPalette, CommandPaletteProps, ConfirmDialog, ConfirmDialogProps, Drawer,
    DrawerProps, Edge, Fact, FactLine, FactLineProps, KeyHint, KeyHintProps, Label, LabelProps,
    LabelTone, List, ListProps, Modal, ModalProps, ProgressBar, ProgressBarProps, Spinner,
    SpinnerProps, StatusBar, StatusBarProps, TextArea, TextAreaProps, Theme, Toaster, ToasterProps,
    Tone, Tree, TreeMark, TreeNode, TreeProps, install_theme, use_toaster,
};
use tuidom_ui::{
    Callback, View, component, derived, effect, fragment, node_ref, state, untracked, use_document,
    view,
};

use crate::data::{Demo, FRESH, Session, Standing, Status};
use crate::keys::{self, Action, Confirm, Overlay, Screen, Settled, Started, Tab, Ui};
use crate::overlays::{DrawerBody, DrawerBodyProps, StartBody, StartBodyProps};
use crate::palette;
use crate::question::{Qn, QuestionCard, QuestionCardProps, qns};
use crate::style::{self, LEFT, RIGHT, WIDE};
use crate::views::{
    GitView, GitViewProps, HubsView, HubsViewProps, LocksView, LocksViewProps, ProjectsView,
    ProjectsViewProps, UsageView, UsageViewProps,
};

const CONTEXT_WINDOW_K: u32 = 200;

/// A line of the session list: a project's heading, or one of its sessions.
#[derive(Clone, Copy)]
enum Entry {
    Heading(usize),
    Session(usize),
    /// A start in progress, by the folder it opens.
    Starting(usize),
}

fn entries(demo: &Demo, started: Started) -> Vec<Entry> {
    let mut out = Vec::new();
    for (p, _) in demo.projects.iter().enumerate() {
        out.push(Entry::Heading(p));
        for (s, session) in demo.sessions.iter().enumerate() {
            if session.project == p && s != FRESH {
                out.push(Entry::Session(s));
            }
        }
        match started {
            Started::Starting { project, folder } if project == p => {
                out.push(Entry::Starting(folder));
            }
            Started::Ready { project } if project == p => out.push(Entry::Session(FRESH)),
            _ => {}
        }
    }
    out
}

static DEMO: OnceLock<Arc<Demo>> = OnceLock::new();

pub fn root(demo: Demo) -> View {
    install_theme(Theme::default());
    DEMO.get_or_init(|| Arc::new(demo));
    view! { Toaster { Home {} } }
}

#[component]
fn Home() -> View {
    let demo = Arc::clone(DEMO.get().expect("set by root"));
    let shown = state(0usize);
    let cursor = state(0usize);
    let width = state(0u16);
    let start_open = state(false);
    let drawer_open = state(false);
    let ui = Ui {
        demo: state(Some(Arc::clone(&demo))),
        shown,
        view: state(Screen::Home),
        overlay: state(Overlay::None),
        palette: state(false),
        confirm: state(None),
        confirm_open: state(false),
        watched: state(vec![false; demo.sessions.len()]),
        width,
        toaster: use_toaster(),
        root: node_ref(),
        prompt: node_ref(),
        review: state(demo.review.iter().map(|r| r.standing).collect()),
        review_open: state(None),
        started: state(Started::No),
        start_at: state(None),
        level: state(0),
        review_cur: state(None),
        settled: state(Vec::new()),
        card: state(false),
        want_card: state(false),
        note: state(String::new()),
    };
    keys::set_ui(ui);

    {
        let demo = Arc::clone(&demo);
        effect(move || {
            let at = shown.get();
            let list = entries(&demo, ui.started.get());
            if let Some(i) = list
                .iter()
                .position(|e| matches!(e, Entry::Session(s) if *s == at))
            {
                cursor.set(i);
            }
        });
    }
    effect(move || {
        let overlay = ui.overlay.get();
        start_open.set(overlay == Overlay::Start);
        drawer_open.set(matches!(overlay, Overlay::Drawer(_)));
    });

    let doc = use_document().expect("the app has a document");
    let top = doc.root();
    doc.on_key_press(top, move |key| keys::on_key(&ui, key))
        .expect("registering the key handler");

    let commands = derived(move || {
        ui.palette.get();
        palette::entries(&ui)
    });
    let home_style = derived(move || {
        let mut style = style::screen();
        if ui.view.get() != Screen::Home {
            style.width(Length::Cells(0));
            style.height(Length::Cells(0));
            style.overflow(tuidom::style::Overflow::Clip);
        }
        style
    });
    let wide = derived(move || width.get() >= WIDE);
    view! {
        box {
            ref: ui.root,
            style: style::screen(),
            on_size_change: move |ev| width.set(ev.width),
            box {
                style: home_style.get(),
                { left_column(&ui, cursor) },
                { middle_column(&ui) },
                if wide.get() {
                    { right_column(&ui) },
                },
            },
            if ui.view.get() != Screen::Home {
                { full_view(&ui) },
            },
            Modal {
                open: start_open,
                title: "New session".to_string(),
                dismissible: false,
                style: modal_width(width.get()),
                on_dismiss: move |_| ui.overlay.set(Overlay::None),
                StartBody {},
            },
            Drawer {
                open: drawer_open,
                edge: Edge::Right,
                size: drawer_size(width.get()),
                title: "Inbox".to_string(),
                on_dismiss: move |_| ui.overlay.set(Overlay::None),
                DrawerBody {},
            },
            CommandPalette {
                open: ui.palette,
                commands: commands.get().iter().map(|e| e.item.clone()).collect::<Vec<_>>(),
                placeholder: "Type a command".to_string(),
                on_select: move |i: usize| {
                    if let Some(entry) = commands.get().get(i) {
                        keys::run(&ui, entry.action);
                    }
                },
            },
            ConfirmDialog {
                open: ui.confirm_open,
                title: ui.confirm.get().map(Confirm::title).unwrap_or("").to_string(),
                message: "y to confirm, n to cancel".to_string(),
                destructive: true,
                on_result: move |yes: bool| keys::answered(&ui, yes),
            },
        }
    }
}

fn modal_width(width: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(76.min(width.saturating_sub(4)).max(20)));
    style.max_height(Length::Cells(24));
    style
}

fn drawer_size(width: u16) -> u16 {
    60.min(width.saturating_sub(20)).max(20)
}

/// A full view's frame: its header, its body and its footer.
fn full_view(ui: &Ui) -> View {
    let ui = *ui;
    let screen = ui.view.get();
    let demo = ui.demo();
    let session = &demo.sessions[ui.shown.get()];
    let facts: Vec<Fact> = match screen {
        Screen::Git => vec![session_label(session, &demo), Fact::new(session.branch)],
        Screen::Usage => vec![
            Fact::new(format!("5h {:.0}%", demo.usage.five_hour * 100.0)),
            Fact::new(format!("week {:.0}%", demo.usage.week * 100.0)),
        ],
        Screen::Projects => vec![Fact::new(format!("{} projects", demo.projects.len()))],
        Screen::Hubs => vec![Fact::new(format!("{} hubs", demo.hubs.len()))],
        Screen::Locks => vec![Fact::new("none held")],
        Screen::Keys => vec![Fact::new("every key, by scope")],
        Screen::Home => Vec::new(),
    };
    let own: &[(&str, &str)] = match screen {
        Screen::Git => &[("enter", "open"), ("r", "reload")],
        Screen::Usage => &[("[ ]", "window")],
        Screen::Projects => &[("enter", "open"), ("n", "new session here")],
        Screen::Hubs => &[("x", "remove"), ("p", "pair")],
        Screen::Keys | Screen::Locks | Screen::Home => &[],
    };
    let mut hints: Vec<(String, String)> = own
        .iter()
        .map(|(k, l)| (k.to_string(), l.to_string()))
        .collect();
    if screen != Screen::Keys {
        hints.push(("?".to_string(), "keys".to_string()));
    }
    hints.push(("ctrl+p".to_string(), "commands".to_string()));
    view! {
        box {
            style: style::main_column(),
            box {
                style: style::group(),
                box {
                    style: style::row(),
                    text(screen.name()) { style: style::heading() },
                    text("  ·  ") { style: style::faint() },
                    FactLine { facts: facts.clone() },
                },
            },
            if screen == Screen::Keys {
                { keys_body(keys::help_groups()) },
            },
            if screen == Screen::Git {
                GitView {},
            },
            if screen == Screen::Usage {
                UsageView {},
            },
            if screen == Screen::Projects {
                ProjectsView {},
            },
            if screen == Screen::Hubs {
                HubsView {},
            },
            if screen == Screen::Locks {
                LocksView {},
            },
            StatusBar {
                left: view! { KeyHint { key: "esc".to_string(), label: "back".to_string() } },
                right: hint_views(&hints),
                style: style::footer(),
            },
        }
    }
}

fn hint_views(hints: &[(String, String)]) -> View {
    fragment(hints.iter().enumerate().map(|(i, h)| {
        let (key, label) = (h.0.clone(), h.1.clone());
        view! { KeyHint { key: key.clone(), label: label.clone(), priority: i as i32 } }
    }))
}

fn keys_body(groups: Vec<(String, Vec<(String, String)>)>) -> View {
    view! {
        box {
            style: style::columns(),
            each i, group in groups.clone() key = i {
                { keys_column(group.clone()) },
            },
        }
    }
}

fn keys_column((title, lines): (String, Vec<(String, String)>)) -> View {
    let width = lines
        .iter()
        .map(|(k, _)| unicode_width::UnicodeWidthStr::width(k.as_str()))
        .max()
        .unwrap_or(0);
    let width = u16::try_from(width).unwrap_or(u16::MAX);
    view! {
        box {
            style: style::group(),
            text(title.clone()) { style: style::heading() },
            each i, line in lines.clone() key = i {
                box {
                    style: style::row(),
                    box {
                        style: style::key_cell(width),
                        text(line.0.clone()) { style: style::heading() },
                    },
                    text(format!("  {}", line.1)) { style: style::muted() },
                },
            },
        }
    }
}

fn shared<T: Send + Sync + 'static>(held: tuidom_ui::Signal<Option<Arc<T>>>) -> Arc<T> {
    held.get().expect("set at the start")
}

fn session_label(session: &Session, demo: &Demo) -> Fact {
    Fact::new(demo.projects[session.project].name)
        .part(" › ", LabelTone::Faint)
        .part(session.name, LabelTone::Default)
}

fn status_tone(status: Status) -> LabelTone {
    match status {
        Status::Running => LabelTone::Accent,
        Status::Waiting => LabelTone::Warning,
        Status::Idle => LabelTone::Success,
        Status::Ended => LabelTone::Muted,
    }
}

fn left_column(ui: &Ui, cursor: tuidom_ui::Signal<usize>) -> View {
    let ui = *ui;
    let shown = ui.shown;
    let demo = &ui.demo();
    let list = &Arc::new(entries(demo, ui.started.get()));
    let offline = demo.hubs.iter().filter(|h| !h.online).count();
    let mut hub_facts = vec![Fact::new(format!("{} hubs", demo.hubs.len()))];
    if offline > 0 {
        hub_facts.push(Fact::new(format!("{offline} offline")).tone(LabelTone::Warning));
    }

    let questions: usize = (0..demo.sessions.len()).map(|i| ui.open_in(i)).sum();
    let to_review = demo
        .review
        .iter()
        .filter(|r| r.standing != Standing::History)
        .count();
    let notices = demo.notices.len();
    let mut needs: Vec<(String, &'static str, Action)> = Vec::new();
    if questions > 0 {
        needs.push((
            plural(questions, "question", "questions"),
            "a",
            Action::NextQuestion,
        ));
    }
    if to_review > 0 {
        needs.push((
            format!("{to_review} to review"),
            "R",
            Action::Drawer(Tab::Review),
        ));
    }
    if notices > 0 {
        needs.push((
            plural(notices, "notification", "notifications"),
            "N",
            Action::Drawer(Tab::Notifications),
        ));
    }

    let bars = vec![
        ("5h".to_string(), demo.usage.five_hour),
        ("Week".to_string(), demo.usage.week),
        (demo.usage.model_label.to_string(), demo.usage.model_week),
    ];
    let inner = LEFT - 4;
    let locks = if demo.locks.held == 0 && demo.locks.waiting == 0 {
        "none held".to_string()
    } else {
        format!("{} held · {} waiting", demo.locks.held, demo.locks.waiting)
    };

    let needs = state(needs);
    let render = session_rows(demo, list, shown, ui);
    let rows = list.len();
    let on_activate = {
        let list = Arc::clone(list);
        Callback::new(move |i: usize| {
            if let Some(Entry::Session(s)) = list.get(i) {
                shown.set(*s);
            }
        })
    };
    view! {
        box {
            style: style::side_column(LEFT),
            box {
                style: style::group(),
                text("claude") { style: style::heading() },
                FactLine { facts: hub_facts.clone() },
            },
            if !needs.get().is_empty() {
                box {
                    style: style::group(),
                    text("Needs you") { style: style::heading() },
                    each i, need in needs.get() key = i {
                        box {
                            style: style::spread(),
                            on_click: move |_| keys::run(&ui, need.2),
                            text(need.0.clone()),
                            text(need.1) { style: style::muted() },
                        }
                    },
                }
            },
            box {
                style: style::grow(),
                List {
                    count: rows,
                    selected: cursor,
                    render: render,
                    on_activate: on_activate,
                    style: style::grow(),
                },
            },
            box {
                style: style::group(),
                each i, bar in bars.clone() key = i {
                    box {
                        style: style::row(),
                        text(format!("{:<5} ", bar.0)),
                        ProgressBar {
                            value: bar.1,
                            tone: usage_tone(bar.1),
                            style: style::bar_track(inner),
                        },
                        text(format!(" {:>5.0}%", bar.1 * 100.0)),
                    }
                },
            },
            box {
                style: style::spread(),
                on_click: move |_| keys::run(&ui, Action::Open(Screen::Locks)),
                box {
                    style: style::row(),
                    text("Locks  "),
                    text(locks.clone()) { style: style::muted() },
                },
                text("K") { style: style::muted() },
            },
        }
    }
}

fn usage_tone(fraction: f64) -> Tone {
    if fraction >= 0.9 {
        Tone::Destructive
    } else if fraction >= 0.75 {
        Tone::Warning
    } else {
        Tone::Default
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn session_rows(
    demo: &Arc<Demo>,
    list: &Arc<Vec<Entry>>,
    shown: tuidom_ui::Signal<usize>,
    ui: Ui,
) -> Callback<usize, View> {
    let demo = Arc::clone(demo);
    let list = Arc::clone(list);
    Callback::new(move |i: usize| -> View {
        match list.get(i).copied() {
            None => view! { box { style: style::row() } },
            Some(Entry::Starting(folder)) => {
                let name = demo
                    .folders
                    .get(folder)
                    .map_or("new folder", |f| f.name.as_str())
                    .to_string();
                view! {
                    box {
                        style: style::row(),
                        text("  "),
                        Spinner {},
                        text(format!(" {name}")),
                        text("  starting") { style: style::muted() },
                    }
                }
            }
            Some(Entry::Heading(p)) => {
                let n = list[i + 1..]
                    .iter()
                    .take_while(|e| !matches!(e, Entry::Heading(_)))
                    .count();
                let label = format!("▾ {}  {n}", demo.projects[p].name);
                view! {
                    box {
                        style: style::row(),
                        text(label.clone()) { style: style::heading() },
                    }
                }
            }
            Some(Entry::Session(s)) => {
                let session = &demo.sessions[s];
                let name = session.name;
                let ended = session.status == Status::Ended;
                let status = derived(move || ui.status(s));
                let hub = &demo.hubs[session.hub];
                let tag = if hub.online {
                    String::new()
                } else {
                    format!("  {}", hub.name)
                };
                let current = derived(move || shown.get() == s);
                let label_style = derived(move || {
                    let mut st = if ended {
                        style::muted()
                    } else {
                        tuidom::style::Style::new()
                    };
                    st.bold(current.get());
                    st
                });
                view! {
                    box {
                        style: style::row(),
                        text("  "),
                        { mark_view(status.get()) },
                        text(format!(" {name}")) { style: label_style.get() },
                        text(tag.clone()) { style: style::warning() },
                    }
                }
            }
        }
    })
}

fn mark_view(status: Status) -> View {
    match status {
        Status::Running => view! { Spinner {} },
        Status::Waiting => view! { text("?") { style: style::warning() } },
        Status::Idle => view! { text("●") { style: style::success() } },
        Status::Ended => view! { text("○") { style: style::muted() } },
    }
}

fn middle_column(ui: &Ui) -> View {
    let ui = *ui;
    let shown = ui.shown;
    let demo = &ui.demo();
    let wide_enough = state(80usize);
    let draft = state(String::new());
    let following = state(true);
    let sessions = Arc::clone(demo);
    let rows = derived({
        let demo = Arc::clone(demo);
        move || {
            let at = shown.get();
            let session = &demo.sessions[at];
            let settled = ui.settled.get();
            let mut pane = Pane::new(TimeZone::UTC);
            pane.set_width(wide_enough.get());
            pane.set_at_start(true);
            let items = session
                .transcript
                .iter()
                .cloned()
                .map(|item| settle_item(item, at, &settled))
                .collect();
            pane.set_items(items, true, 0);
            let w = wide_enough.get() + 100_000 * settled.len();
            pane.rows()
                .into_iter()
                .map(|r| (w, answering_below(r)))
                .collect::<Vec<_>>()
        }
    });
    let box_facts = derived(move || {
        let session = &sessions.sessions[shown.get()];
        vec![
            Fact::new(session.model).tone(LabelTone::Accent),
            Fact::new(ui.status(shown.get()).word()).tone(status_tone(ui.status(shown.get()))),
            Fact::new(session.branch),
        ]
    });
    let card_demo = Arc::clone(demo);
    let card = derived(move || {
        let at = shown.get();
        let settled = ui.settled.get();
        let session = &card_demo.sessions[at];
        session.transcript.iter().find_map(|item| match item {
            Item::Question {
                id,
                questions,
                agent_id,
                state: QuestionState::Open,
                ..
            } if !settled.iter().any(|s| s.session == at && s.id == *id) => {
                let asker = agent_id
                    .as_deref()
                    .and_then(|a| session.agents.iter().find(|x| x.id == a))
                    .map(|a| a.kind.to_string())
                    .unwrap_or_default();
                Some((at, id.clone(), qns(questions), asker))
            }
            _ => None,
        })
    });
    let doc = use_document().expect("the app has a document");
    effect(move || {
        let has = card.get().is_some();
        let typing_in_box = untracked(|| {
            let (Some(focus), Some(prompt)) = (doc.focused(), ui.prompt.node()) else {
                return false;
            };
            claude_tui::nav::within(&doc, focus, prompt)
        });
        if has && typing_in_box {
            ui.focus_card(true);
        }
    });
    let place = derived({
        let demo = Arc::clone(demo);
        move || vec![session_label(&demo.sessions[shown.get()], &demo)]
    });
    let placeholder = derived({
        let demo = Arc::clone(demo);
        move || format!("Write to {}", demo.sessions[shown.get()].name)
    });
    let ended = derived({
        let demo = Arc::clone(demo);
        move || demo.sessions[shown.get()].status == Status::Ended
    });

    view! {
        box {
            style: style::main_column(),
            box {
                focusable: true,
                style: style::transcript(following.get()),
                on_size_change: move |ev| wide_enough.set(usize::from(ev.width)),
                each _, entry in rows.get() key = format!("{}:{}:{}:{}:{}", shown.get(), ui.settled.get().len(), entry.0, entry.1.id, entry.1.version) {
                    { item_view(entry.1.clone()) }
                },
            },
            box {
                ref: ui.prompt,
                style: style::panel(),
                if card.get().is_none() {
                    TextArea {
                        value: draft,
                        rows: 1,
                        max_rows: 6,
                        placeholder: placeholder.get(),
                        disabled: ended.get(),
                        submit_on_enter: true,
                        on_submit: move |_| draft.set(String::new()),
                        bar: BarShown::Always,
                        footer: view! { FactLine { facts: box_facts.get() } },
                    },
                },
                each _, c in card.get().into_iter().collect::<Vec<_>>() key = (c.0, c.1.clone()) {
                    { card_view(&ui, c.clone()) }
                },
                StatusBar {
                    left: view! {
                        box {
                            style: style::row(),
                            FactLine { facts: place.get() },
                            text(format!("  {}", ui.note.get())) { style: style::muted() },
                        }
                    },
                    right: hints(),
                    style: style::footer(),
                },
            },
        }
    }
}

fn card_view(ui: &Ui, c: (usize, String, Vec<Qn>, String)) -> View {
    let ui = *ui;
    let (session, id, questions, asker) = c;
    let on_send = Callback::new(move |answers: Vec<(String, String)>| {
        settle(&ui, session, id.clone(), answers);
    });
    view! {
        QuestionCard { questions: questions.clone(), asker: asker.clone(), on_send: on_send.clone(), main: true }
    }
}

/// Records an answer: the question stops being open and the footer says so for a few seconds.
pub fn settle(ui: &Ui, session: usize, id: String, answers: Vec<(String, String)>) {
    let ui = *ui;
    ui.settled.update(|s| {
        s.push(Settled {
            session,
            id,
            answers: answers.into_iter().collect(),
        });
    });
    ui.note.set("answered".to_string());
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        ui.note.set(String::new());
    });
}

/// The item as the transcript shows it once the card has answered its question.
fn settle_item(item: Item, session: usize, settled: &[Settled]) -> Item {
    match item {
        Item::Question {
            id,
            at_ms,
            agent_id,
            questions,
            state,
            answers,
            by,
            result,
            sent,
        } => {
            let done = settled.iter().find(|s| s.session == session && s.id == id);
            Item::Question {
                state: if done.is_some() {
                    QuestionState::Answered
                } else {
                    state
                },
                answers: done.map(|d| d.answers.clone()).or(answers),
                by: if done.is_some() {
                    Some("you".to_string())
                } else {
                    by
                },
                id,
                at_ms,
                agent_id,
                questions,
                result,
                sent,
            }
        }
        other => other,
    }
}

/// The open question's row points at the card instead of the key it takes today.
fn answering_below(mut row: Row) -> Row {
    let lines: Vec<Vec<Span>> = row
        .lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|span| {
                    if span.text.contains("Open: Enter to answer") {
                        Span::new(
                            span.text
                                .replace("Open: Enter to answer", "answering below"),
                            span.style.clone(),
                        )
                    } else {
                        span.clone()
                    }
                })
                .collect()
        })
        .collect();
    row.lines = Arc::new(lines);
    row
}

fn hints() -> View {
    fragment([
        view! { KeyHint { key: "tab".to_string(), label: "pane".to_string(), priority: 1 } },
        view! { KeyHint { key: "[ ]".to_string(), label: "session".to_string(), priority: 2 } },
        view! { KeyHint { key: "n".to_string(), label: "new".to_string(), priority: 3 } },
        view! { KeyHint { key: "?".to_string(), label: "keys".to_string(), priority: 4 } },
        view! { KeyHint { key: "ctrl+p".to_string(), label: "commands".to_string(), priority: 9 } },
    ])
}

/// One transcript item: a column of one-row boxes behind a gutter of two cells. A running
/// tool's glyph is a `Spinner`.
fn item_view(row: Row) -> View {
    let lines: Vec<Vec<Span>> = row.lines.iter().cloned().collect();
    let (before, after) = match (row.spin_at, lines.first()) {
        (Some(at), Some(first)) => split_glyph(first, at),
        _ => (Vec::new(), Vec::new()),
    };
    let spin = row.spin_at.is_some();
    let before = state(before);
    let after = state(after);
    let rest: Vec<Vec<Span>> = lines.iter().skip(usize::from(spin)).cloned().collect();
    view! {
        box {
            style: style::item(),
            if spin {
                box {
                    style: style::one_line(),
                    text(before.get()),
                    Spinner {},
                    text(after.get()),
                },
            },
            each i, line in rest.clone() key = i {
                box {
                    style: style::one_line(),
                    text(line.clone()),
                },
            },
        }
    }
}

/// A line's spans around the one-cell glyph at `at`.
fn split_glyph(line: &[Span], at: usize) -> (Vec<Span>, Vec<Span>) {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut seen = 0;
    for span in line {
        let n = span.text.chars().count();
        if seen + n <= at {
            before.push(span.clone());
        } else if seen > at {
            after.push(span.clone());
        } else {
            let k = at - seen;
            let head: String = span.text.chars().take(k).collect();
            let tail: String = span.text.chars().skip(k + 1).collect();
            if !head.is_empty() {
                before.push(Span::new(head, span.style.clone()));
            }
            if !tail.is_empty() {
                after.push(Span::new(tail, span.style.clone()));
            }
        }
        seen += n;
    }
    (before, after)
}

fn right_column(ui: &Ui) -> View {
    let ui = *ui;
    let shown = ui.shown;
    let demo = &ui.demo();
    let expanded = state(HashSet::from(["main".to_string()]));
    let selected = state(None::<String>);
    let head = derived({
        let demo = Arc::clone(demo);
        move || {
            let s = &demo.sessions[shown.get()];
            let mut facts = vec![
                Fact::new(demo.hubs[s.hub].name),
                Fact::new(ui.status(shown.get()).word()).tone(status_tone(ui.status(shown.get()))),
            ];
            if ui.watched.get().get(shown.get()).copied().unwrap_or(false) {
                facts.push(Fact::new("watched").tone(LabelTone::Accent));
            }
            (s.name, facts, s.branch)
        }
    });
    let figures = derived({
        let demo = Arc::clone(demo);
        move || {
            let s = &demo.sessions[shown.get()];
            let pct = s.context_k * 100 / CONTEXT_WINDOW_K;
            let tone = if pct >= 80 {
                LabelTone::Warning
            } else {
                LabelTone::Default
            };
            (
                format!("{}k of {CONTEXT_WINDOW_K}k tokens", s.context_k),
                format!("{pct}% of the window"),
                tone,
            )
        }
    });
    let plan = derived({
        let demo = Arc::clone(demo);
        move || {
            demo.sessions[shown.get()]
                .plan
                .iter()
                .map(|(text, done)| format!("{} {text}", if *done { "[x]" } else { "[ ]" }))
                .collect::<Vec<_>>()
        }
    });
    let nodes = derived(move || agent_nodes(&ui, shown.get()));
    view! {
        box {
            style: style::side_column(RIGHT),
            box {
                style: style::group(),
                text(head.get().0) { style: style::heading() },
                FactLine { facts: head.get().1 },
                Label { text: head.get().2.to_string(), tone: LabelTone::Muted },
            },
            box {
                style: style::group(),
                text("Context") { style: style::heading() },
                Label { text: figures.get().0, tone: figures.get().2 },
                Label { text: figures.get().1, tone: LabelTone::Muted },
            },
            box {
                style: style::group(),
                text("Plan") { style: style::heading() },
                each i, line in plan.get() key = i {
                    Label { text: line.clone(), tone: LabelTone::Muted }
                },
            },
            box {
                style: style::grow(),
                text("Agents") { style: style::heading() },
                Tree {
                    nodes: nodes.get(),
                    expanded: expanded,
                    selected: selected,
                    style: style::grow(),
                },
            },
        }
    }
}

fn agent_nodes(ui: &Ui, i: usize) -> Vec<TreeNode> {
    let demo = ui.demo();
    let session = &demo.sessions[i];
    let mut main = TreeNode::new("main", session.name);
    main.mark = match ui.status(i) {
        Status::Running => TreeMark::Spinner,
        Status::Waiting => TreeMark::text("?", LabelTone::Warning),
        Status::Idle => TreeMark::text("●", LabelTone::Success),
        Status::Ended => TreeMark::text("○", LabelTone::Muted),
    };
    for agent in &session.agents {
        let mut node = TreeNode::new(agent.id, agent.kind);
        node.detail = agent.description.to_string();
        node.mark = if agent.asking && ui.open_in(i) > 0 {
            TreeMark::text("?", LabelTone::Warning)
        } else if agent.running {
            TreeMark::Spinner
        } else {
            TreeMark::text("●", LabelTone::Muted)
        };
        main.children.push(node);
    }
    vec![main]
}
