//! The bodies of the full views: git, usage, projects, hubs and locks. Their data is canned.

use std::sync::Mutex;

use tuidom::event::KeyCode;
use tuidom_components::{
    Column, LabelTone, Modal, ModalProps, ProgressBar, ProgressBarProps, Table, TableProps, Tabs,
    TabsProps, TextInput, TextInputProps, Tone,
};
use tuidom_ui::{Callback, Signal, View, component, node_ref, state, view};

use crate::data::Session;
use crate::keys::{self, Confirm, Overlay};
use crate::overlays::take_focus;
use crate::style;

fn cells(rows: Vec<Vec<String>>) -> Callback<(usize, usize), String> {
    Callback::new(move |(row, col): (usize, usize)| {
        rows.get(row)
            .and_then(|r| r.get(col))
            .cloned()
            .unwrap_or_default()
    })
}

fn tone_of(rows: Vec<LabelTone>) -> Callback<usize, LabelTone> {
    Callback::new(move |row: usize| rows.get(row).copied().unwrap_or_default())
}

const DIFF: [&str; 9] = [
    "@@ -10,6 +10,9 @@ fn root() -> View {",
    "     install_theme(Theme::default());",
    "-    let list = entries(&demo);",
    "+    let list = Arc::new(entries(&demo));",
    "+    let started = state(Started::No);",
    "+    let level = state(0u8);",
    "     let shown = state(0usize);",
    "     let cursor = state(0usize);",
    "     let width = state(0u16);",
];

fn diff_line(line: &str) -> View {
    let line = line.to_string();
    let tone = match line.chars().next() {
        Some('+') => style::success(),
        Some('-') => style::destructive(),
        Some('@') => style::muted(),
        _ => tuidom::style::Style::new(),
    };
    view! {
        box { style: style::one_line(), text(line.clone()) { style: tone.clone() } }
    }
}

/// The git view's selections, shared by its level components (which take no props).
#[derive(Clone, Copy)]
struct Gx {
    tab: Signal<usize>,
    commit: Signal<usize>,
    file: Signal<usize>,
    change: Signal<usize>,
    path: Signal<String>,
}

static GX: Mutex<Option<Gx>> = Mutex::new(None);

fn gx() -> Gx {
    GX.lock().unwrap().expect("set by GitView")
}

#[component]
pub fn GitView() -> View {
    let ui = keys::ui();
    let g = Gx {
        tab: state(0usize),
        commit: state(0usize),
        file: state(0usize),
        change: state(0usize),
        path: state(String::new()),
    };
    *GX.lock().unwrap() = Some(g);
    view! {
        box {
            style: style::grow(),
            if ui.level.get() == 0 {
                Tabs {
                    tabs: vec!["Log".to_string(), "Changes".to_string()],
                    selected: g.tab,
                    style: style::grow(),
                    if g.tab.get() == 0 {
                        LogTab {},
                    },
                    if g.tab.get() == 1 {
                        ChangesTab {},
                    },
                },
            },
            if ui.level.get() == 1 {
                CommitFiles {},
            },
            if ui.level.get() == 2 {
                DiffBody {},
            },
        }
    }
}

#[component]
fn LogTab() -> View {
    let ui = keys::ui();
    let g = gx();
    let log: Vec<Vec<String>> = ui
        .demo()
        .commits
        .iter()
        .map(|c| {
            vec![
                c.lane.to_string(),
                c.hash.to_string(),
                c.subject.to_string(),
                c.author.to_string(),
                c.age.to_string(),
            ]
        })
        .collect();
    let n = log.len();
    let open = Callback::new(move |_: usize| ui.level.set(1));
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            Table {
                columns: vec![
                    Column::new("", 4),
                    Column::new("hash", 9),
                    Column::new("subject", 30).grow(),
                    Column::new("author", 10),
                    Column::new("age", 8),
                ],
                count: n,
                cell: cells(log.clone()),
                selected: g.commit,
                on_activate: open.clone(),
                style: style::grow(),
            },
        }
    }
}

#[component]
fn ChangesTab() -> View {
    let ui = keys::ui();
    let g = gx();
    let changes: Vec<Vec<String>> = vec![
        vec![
            "M".into(),
            "crates/claude-tui/examples/redesign/shell.rs".into(),
        ],
        vec![
            "A".into(),
            "crates/claude-tui/examples/redesign/views.rs".into(),
        ],
    ];
    let n = changes.len();
    let names = changes.clone();
    let open = Callback::new(move |i: usize| {
        g.path.set(names[i][1].clone());
        ui.level.set(2);
    });
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            Table {
                columns: vec![Column::new("", 3), Column::new("path", 40).grow()],
                count: n,
                cell: cells(changes.clone()),
                selected: g.change,
                on_activate: open.clone(),
                style: style::grow(),
            },
        }
    }
}

#[component]
fn CommitFiles() -> View {
    let ui = keys::ui();
    let g = gx();
    let demo = ui.demo();
    let c = &demo.commits[g.commit.get()];
    let files: Vec<Vec<String>> = c
        .files
        .iter()
        .map(|(s, p)| vec![s.to_string(), p.to_string()])
        .collect();
    let head = format!("{}  {}", c.hash, c.subject);
    let names = files.clone();
    let count = files.len();
    let open = Callback::new(move |i: usize| {
        g.path.set(names[i][1].clone());
        ui.level.set(2);
    });
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            text(head.clone()) { style: style::heading() },
            Table {
                columns: vec![Column::new("", 3), Column::new("path", 40).grow()],
                count: count,
                cell: cells(files.clone()),
                selected: g.file,
                on_activate: open.clone(),
                style: style::grow(),
            },
        }
    }
}

#[component]
fn DiffBody() -> View {
    let g = gx();
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            focusable: true,
            style: style::grow(),
            text(format!("--- a/{}", g.path.get())) { style: style::muted() },
            text(format!("+++ b/{}", g.path.get())) { style: style::muted() },
            each i, line in DIFF.to_vec() key = i {
                { diff_line(line) },
            },
        }
    }
}

#[component]
pub fn UsageView() -> View {
    let ui = keys::ui();
    let demo = ui.demo();
    let limits = vec![
        (
            "5 hours".to_string(),
            demo.usage.five_hour,
            "resets in 1 h 48 min · at this rate 78% by then".to_string(),
        ),
        (
            "Week".to_string(),
            demo.usage.week,
            "resets Thursday 09:00 · at this rate 64% by then".to_string(),
        ),
        (
            format!("{} week", demo.usage.model_label),
            demo.usage.model_week,
            "resets Thursday 09:00 · at this rate 91% by then, runs out Wednesday".to_string(),
        ),
    ];
    let live: Vec<&Session> = demo.sessions.iter().take(5).collect();
    let total: u32 = live.iter().map(|s| s.context_k).sum::<u32>().max(1);
    let rows: Vec<Vec<String>> = live
        .iter()
        .map(|s| {
            vec![
                s.name.to_string(),
                format!("{}k", s.context_k),
                format!("{}%", s.context_k * 100 / total),
            ]
        })
        .collect();
    let count = rows.len();
    let sel = state(0usize);
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            box {
                style: style::form(),
                each i, limit in limits.clone() key = i {
                    box {
                        style: style::group(),
                        box {
                            style: style::row(),
                            text(format!("{:<12}", limit.0)) { style: style::heading() },
                            ProgressBar {
                                value: limit.1,
                                tone: if limit.1 >= 0.9 { Tone::Destructive } else { Tone::Default },
                                style: style::usage_bar(),
                            },
                            text(format!(" {:>3.0}%", limit.1 * 100.0)),
                        },
                        text(limit.2.clone()) { style: style::muted() },
                    }
                },
            },
            text("Sessions by share of this window") { style: style::heading() },
            Table {
                columns: vec![
                    Column::new("session", 24).grow(),
                    Column::new("tokens", 10),
                    Column::new("share", 8),
                ],
                count: count,
                cell: cells(rows.clone()),
                selected: sel,
                style: style::grow(),
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Px {
    sel: Signal<usize>,
    past_sel: Signal<usize>,
}

static PX: Mutex<Option<Px>> = Mutex::new(None);

fn px() -> Px {
    PX.lock().unwrap().expect("set by ProjectsView")
}

#[component]
pub fn ProjectsView() -> View {
    let ui = keys::ui();
    let p = Px {
        sel: state(0usize),
        past_sel: state(0usize),
    };
    *PX.lock().unwrap() = Some(p);
    view! {
        box {
            style: style::grow(),
            on_key_press: move |ev| {
                if ev.code == KeyCode::Char('n') {
                    ev.stop_propagation();
                    ev.prevent_default();
                    let demo = ui.demo();
                    let folder = demo.folders.iter().position(|f| f.project == p.sel.get());
                    ui.start_at.set(folder);
                    ui.overlay.set(Overlay::Start);
                }
            },
            if ui.level.get() == 0 {
                ProjectList {},
            },
            if ui.level.get() != 0 {
                PastSessions {},
            },
        }
    }
}

#[component]
fn ProjectList() -> View {
    let ui = keys::ui();
    let demo = ui.demo();
    let p = px();
    let rows: Vec<Vec<String>> = demo
        .projects
        .iter()
        .enumerate()
        .map(|(i, pr)| {
            vec![
                pr.name.to_string(),
                pr.machine.to_string(),
                demo.sessions
                    .iter()
                    .filter(|s| s.project == i)
                    .count()
                    .to_string(),
                pr.last.to_string(),
            ]
        })
        .collect();
    let count = rows.len();
    let open = Callback::new(move |_: usize| ui.level.set(1));
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            Table {
                columns: vec![
                    Column::new("project", 20).grow(),
                    Column::new("machine", 12),
                    Column::new("sessions", 9),
                    Column::new("last active", 12),
                ],
                count: count,
                cell: cells(rows.clone()),
                selected: p.sel,
                on_activate: open.clone(),
                style: style::grow(),
            },
        }
    }
}

#[component]
fn PastSessions() -> View {
    let ui = keys::ui();
    let demo = ui.demo();
    let p = px();
    let project = p.sel.get();
    let past: Vec<Vec<String>> = demo
        .past
        .iter()
        .filter(|s| s.project == project)
        .map(|s| vec![s.name.to_string(), s.ended.to_string()])
        .collect();
    let n = past.len();
    let title = demo.projects[project].name;
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            text(format!("{title}: past sessions")) { style: style::heading() },
            Table {
                columns: vec![Column::new("session", 24).grow(), Column::new("ended", 12)],
                count: n,
                cell: cells(past.clone()),
                selected: p.past_sel,
                style: style::grow(),
            },
        }
    }
}

#[component]
pub fn HubsView() -> View {
    let ui = keys::ui();
    let demo = ui.demo();
    let sel = state(0usize);
    let pair_open = state(false);
    let code = state(String::new());
    let rows: Vec<Vec<String>> = demo
        .hubs
        .iter()
        .map(|h| {
            vec![
                h.name.to_string(),
                h.status.to_string(),
                h.addresses.to_string(),
                h.device.to_string(),
            ]
        })
        .collect();
    let tones: Vec<LabelTone> = demo
        .hubs
        .iter()
        .map(|h| {
            if h.online {
                LabelTone::Default
            } else {
                LabelTone::Warning
            }
        })
        .collect();
    let count = rows.len();
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::grow(),
            on_key_press: move |ev| {
                match ev.code {
                    KeyCode::Char('p') => {
                        ev.stop_propagation();
                        ev.prevent_default();
                        code.set(String::new());
                        pair_open.set(true);
                    }
                    KeyCode::Char('x') => {
                        ev.stop_propagation();
                        ev.prevent_default();
                        ui.confirm.set(Some(Confirm::RemoveHub));
                        ui.confirm_open.set(true);
                    }
                    _ => {}
                }
            },
            Table {
                columns: vec![
                    Column::new("machine", 9),
                    Column::new("status", 24),
                    Column::new("addresses", 18).grow(),
                    Column::new("device", 10),
                ],
                count: count,
                cell: cells(rows.clone()),
                row_tone: tone_of(tones.clone()),
                selected: sel,
                style: style::grow(),
            },
            Modal {
                open: pair_open,
                title: "Pair a hub".to_string(),
                box {
                    style: style::form(),
                    TextInput {
                        value: code,
                        label: "Pairing code".to_string(),
                        placeholder: "paste the code `claude-hub pair` printed".to_string(),
                        mask: None,
                        on_submit: move |_| {
                            pair_open.set(false);
                            ui.toast("paired");
                        },
                    },
                },
            },
        }
    }
}

#[component]
pub fn LocksView() -> View {
    let sketch: Vec<String> = [
        "Locks",
        "resource    holder              since",
        "build       redesign-study      4 min",
        "note20      usage-backtest      1 h",
        "",
        "Landings",
        "branch                    state",
        "worktree-redesign-study   waiting for main",
        "worktree-lockview         landed",
    ]
    .iter()
    .map(|l| l.to_string())
    .collect();
    view! {
        box {
            style: style::grow(),
            box {
                style: style::centered(),
                text("No locks held — lockview fills this view") { style: style::muted() },
                text("") ,
                each i, line in sketch.clone() key = i {
                    text(line.clone()) { style: style::faint() },
                },
            },
        }
    }
}

/// Every key by scope, scrolling when it is taller than the screen.
#[component]
pub fn KeysView() -> View {
    let area = node_ref();
    take_focus(area);
    let groups = keys::help_groups();
    let mut frame = style::grow();
    frame.overflow_y(tuidom::style::Overflow::Scroll);
    frame.flex_direction(tuidom::style::FlexDirection::Column);
    view! {
        box {
            ref: area,
            focusable: true,
            style: frame.clone(),
            on_key_press: move |ev| {
                let page = i32::from(ui_height() / 2).max(1);
                let by = match ev.code {
                    KeyCode::Char('j') | KeyCode::Down => 1,
                    KeyCode::Char('k') | KeyCode::Up => -1,
                    KeyCode::PageDown | KeyCode::Char(' ') => page,
                    KeyCode::PageUp => -page,
                    _ => return,
                };
                ev.stop_propagation();
                ev.prevent_default();
                area.scroll_by(0, by);
            },
            box {
                style: style::columns(),
                each i, group in groups.clone() key = i {
                    { keys_column(group.clone()) },
                },
            },
        }
    }
}

fn ui_height() -> u16 {
    keys::ui().height.get()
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
