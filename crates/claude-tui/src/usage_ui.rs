//! The usage screen: each account's plan limits with their forecasts, what each hub's reading
//! is, and the sessions by their share of the week. It scrolls when it is taller than the
//! terminal.

use claude_transcript::usage::UsageView;
use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{FlexDirection, Length, Style};
use tuidom_components::{
    Column, FactLine, FactLineProps, KeyHint, KeyHintProps, Label, LabelProps, LabelTone,
    ProgressBar, ProgressBarProps, Scrollable, ScrollableProps, StatusBar, StatusBarProps, Table,
    TableProps, Tone,
};
use tuidom_ui::{NodeRef, Signal, View, derived, fragment, node_ref, on_mount, state, view};

use crate::hubs::{self, SharedSessions};
use crate::sessions::SpendRow;
use crate::ui::{bold, grow, main_column, no_padding};
use crate::usage_text::{self, AccountText, Level, LimitText};
use crate::{memo, nav};

/// One line of the screen above the table.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// An account: its machine and when it was read.
    Account {
        machine: String,
        read: String,
        stale: bool,
    },
    Limit(LimitText),
    Heading(String),
    Muted(String),
    Gap,
}

/// The blocks for a view of the readings: each account with its limits, then the hubs' roles.
pub fn blocks(view: &UsageView, now_ms: i64, tz: &TimeZone) -> Vec<Block> {
    let mut out = Vec::new();
    let shown: Vec<AccountText> = view
        .shown
        .iter()
        .map(|s| usage_text::account(s, now_ms, tz))
        .collect();
    for a in &shown {
        out.push(Block::Account {
            machine: a.machine.clone(),
            read: a.read.clone(),
            stale: a.stale,
        });
        if a.limits.is_empty() {
            out.push(Block::Muted("No reading yet".to_string()));
        }
        for l in &a.limits {
            out.push(Block::Limit(l.clone()));
        }
        out.push(Block::Gap);
    }
    if shown.is_empty() {
        out.push(Block::Muted("No usage to show".to_string()));
        out.push(Block::Gap);
    }
    let machines: Vec<String> = shown.iter().map(|a| a.machine.clone()).collect();
    out.push(Block::Heading("Hubs".to_string()));
    for e in &view.entries {
        out.push(Block::Muted(format!(
            "{}: {}",
            e.machine,
            usage_text::role_text(e, &machines, now_ms)
        )));
    }
    out.push(Block::Gap);
    out
}

pub fn spend_columns() -> Vec<Column> {
    vec![
        Column::new("Project", 12),
        Column::new("Name", 14),
        Column::new("Machine", 8),
        Column::new("Own", 7),
        Column::new("Total", 7),
        Column::new("Fable", 7),
    ]
}

pub fn spend_cell(row: &SpendRow, column: usize) -> String {
    match column {
        0 => row.project.clone(),
        1 => row.name.clone().unwrap_or_default(),
        2 => row.machine.clone(),
        3 => usage_text::share_text(row.spend.own.all),
        4 => usage_text::share_text(row.spend.total.all),
        _ => usage_text::fable(&row.spend.total)
            .map(usage_text::share_text)
            .unwrap_or_default(),
    }
}

#[derive(Clone)]
pub struct UsageScreen {
    sessions: SharedSessions,
    tz: TimeZone,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    wrap: NodeRef,
}

impl UsageScreen {
    pub fn new(sessions: SharedSessions) -> UsageScreen {
        UsageScreen {
            sessions,
            tz: TimeZone::system(),
            open: state(false),
            selected: state(0),
            wrap: node_ref(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.open.set(true);
    }

    fn blocks(&self) -> Vec<Block> {
        self.sessions.revision().get();
        let now = hubs::now_ms();
        let view = self.sessions.read(|s| s.usage_view(now));
        blocks(&view, i64::try_from(now).unwrap_or(i64::MAX), &self.tz)
    }

    fn spend(&self) -> Vec<SpendRow> {
        self.sessions.revision().get();
        self.sessions.read(|s| s.spend_rows())
    }

    pub fn key(&self, key: &KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('p') {
                palette.set(true);
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.open.set(false),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            _ => {}
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let blocks = {
            let this = this.clone();
            derived(move || this.blocks())
        };
        let rows = {
            let this = this.clone();
            derived(move || this.spend())
        };
        let count = derived(move || rows.with(|r| r.len()));
        let facts = derived(move || {
            let n = rows.with(|r| r.len());
            vec![
                tuidom_components::Fact::new(match n {
                    0 => "no sessions with a share yet".to_string(),
                    1 => "1 session with a share".to_string(),
                    n => format!("{n} sessions with a share"),
                })
                .tone(LabelTone::Muted),
            ]
        });
        let selected = self.selected;
        let wrap = self.wrap;
        on_mount(move || nav::focus_wrapped(wrap));
        let has_rows = memo::settled(move || count.get() > 0);
        view! {
            box {
                style: main_column(),
                box {
                    style: header(),
                    text("Usage") { style: bold() },
                    FactLine { facts: facts.get() },
                },
                box {
                    ref: wrap,
                    style: grow(),
                    Scrollable {
                        style: grow(),
                        box {
                            style: body(),
                            each i, block in blocks.get() key = format!("{i}:{block:?}") {
                                { block_view(block.clone()) }
                            },
                            if has_rows.get() {
                                box {
                                    style: body(),
                                    text("Sessions by share of the week") { style: bold() },
                                    box {
                                        style: table_box(count.get()),
                                        Table {
                                            columns: spend_columns(),
                                            count: count.get(),
                                            cell: move |(row, column): (usize, usize)| {
                                                rows.with(|r| {
                                                    r.get(row)
                                                        .map(|r| spend_cell(r, column))
                                                        .unwrap_or_default()
                                                })
                                            },
                                            selected: selected,
                                            style: grow(),
                                        },
                                    },
                                },
                            },
                        },
                    },
                },
                StatusBar { right: hints(), style: no_padding() },
            }
        }
    }
}

fn block_view(block: Block) -> View {
    match block {
        Block::Account {
            machine,
            read,
            stale,
        } => {
            let tone = if stale {
                LabelTone::Warning
            } else {
                LabelTone::Muted
            };
            view! {
                box {
                    style: line(),
                    text(machine.clone()) { style: bold() },
                    Label { text: format!("  {read}"), tone: tone },
                }
            }
        }
        Block::Limit(l) => {
            let tone = match l.level {
                Level::Normal => Tone::Default,
                Level::Warning => Tone::Warning,
                Level::Critical => Tone::Destructive,
            };
            let has_forecast = l.forecast.is_some();
            let forecast = state(l.forecast.clone().unwrap_or_default());
            view! {
                box {
                    style: limit_box(),
                    text(l.label.clone()) { style: bold() },
                    ProgressBar { value: l.fraction, tone: tone },
                    Label { text: l.figures.clone() },
                    if has_forecast {
                        Label { text: forecast.get(), tone: LabelTone::Muted }
                    },
                }
            }
        }
        Block::Heading(text) => view! { text(text.clone()) { style: bold() } },
        Block::Muted(text) => view! { Label { text: text.clone(), tone: LabelTone::Muted } },
        Block::Gap => view! { text(" ") },
    }
}

fn hints() -> View {
    fragment([
        view! { KeyHint { key: "j k".to_string(), label: "scroll".to_string() } },
        view! { KeyHint { key: "esc".to_string(), label: "board".to_string() } },
        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
    ])
}

fn header() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

fn body() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

fn line() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Row);
    style
}

fn limit_box() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

/// The table's room: its header and rows, so the scrolling area around it does the scrolling.
fn table_box(rows: usize) -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.height(Length::Cells(u16::try_from(rows + 2).unwrap_or(u16::MAX)));
    style.flex_direction(FlexDirection::Column);
    style
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{Spend, SpendInfo};
    use claude_transcript::usage::{Role, UsageEntry};

    use super::*;

    #[test]
    fn a_view_without_readings_says_why_per_hub() {
        let view = UsageView {
            entries: vec![UsageEntry {
                hub_id: "h".into(),
                machine: "box".into(),
                role: Role::Unavailable,
                shown: None,
                reason: Some("off".into()),
                updated_ms: Some(1),
                fetched_ms: None,
            }],
            shown: Vec::new(),
        };
        let blocks = blocks(&view, 10, &TimeZone::UTC);
        assert!(blocks.contains(&Block::Muted("No usage to show".into())));
        assert!(blocks.contains(&Block::Muted(
            "box: unavailable: its hub reads no usage".into()
        )));
    }

    #[test]
    fn spend_cells_use_the_apps_share_rule() {
        let spend = |all| Spend {
            all,
            scoped: Vec::new(),
        };
        let row = SpendRow {
            hub_id: "h".into(),
            session_id: "s".into(),
            machine: "box".into(),
            project: "claude".into(),
            name: Some("Fix it".into()),
            spend: SpendInfo {
                own: spend(0.4),
                total: spend(12.34),
            },
        };
        let cells: Vec<String> = (0..6).map(|c| spend_cell(&row, c)).collect();
        assert_eq!(cells, ["claude", "Fix it", "box", "0.4%", "12.3%", ""]);
    }
}
