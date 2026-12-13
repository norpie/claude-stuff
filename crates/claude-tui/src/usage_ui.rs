//! The usage screen: for each account its plan limits (a meter with the expected figure and the
//! even-pace mark, and the forecast), the forecast's pace card, the history chart of one weekly
//! window (`[` and `]` change the window, `h` and `l` move a readout over it) and the window's
//! projects; then what each hub's reading is, and the sessions by their share of the week. It
//! scrolls when it is taller than the terminal.

use claude_transcript::usage::UsageView;
use jiff::tz::TimeZone;
use tuidom::canvas::{CanvasBuffer, CanvasStyle};
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{Color, FlexDirection, FlexGap, FlexWrap, Length, ResolvedColor, Style};
use tuidom::{Document, NodeId};
use tuidom_components::{
    Column, FactLine, FactLineProps, KeyHint, KeyHintProps, Label, LabelProps, LabelTone,
    Scrollable, ScrollableProps, StatusBar, StatusBarProps, Table, TableProps, use_palette,
};
use tuidom_ui::{NodeRef, Signal, View, derived, fragment, node_ref, on_mount, state, view};

use crate::hubs::{self, SharedSessions};
use crate::nav;
use crate::sessions::SpendRow;
use crate::ui::{bold, grow, main_column, no_padding};
use crate::usage_chart::{self, Chart, Ink};
use crate::usage_text::{self, Level, LimitText};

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
    /// The pace card's rows, two `(key, value)` pairs to a line.
    Facts(Vec<Vec<(String, String)>>),
    /// A window's history: its title, legend and data.
    Chart {
        title: String,
        legend: Vec<(String, Ink)>,
        chart: Chart,
    },
    /// A project's share of the window, with its bar against the largest as 0 to 1.
    Project {
        name: String,
        pct: String,
        fraction: f64,
    },
    Heading(String),
    Muted(String),
    Gap,
}

/// The blocks for a view of the readings: each account with its limits, pace card, chart of the
/// window `offset` back from the current one, and projects, then the hubs' roles.
pub fn blocks(view: &UsageView, now_ms: i64, tz: &TimeZone, offset: usize) -> Vec<Block> {
    let mut out = Vec::new();
    for s in &view.shown {
        let a = usage_text::account(s, now_ms, tz);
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
        out.push(Block::Heading("Forecast".to_string()));
        match usage_text::pace_facts(&s.view["state"]["forecasts"]["weekly_all"], tz) {
            Some(rows) => out.push(Block::Facts(
                rows.chunks(2).map(<[(String, String)]>::to_vec).collect(),
            )),
            None => out.push(Block::Muted("No forecast.".to_string())),
        }
        out.push(Block::Gap);
        let Some(chart) = Chart::from_view(&s.view, offset) else {
            continue;
        };
        out.push(Block::Chart {
            title: usage_chart::title(&chart, tz),
            legend: usage_chart::legend(&chart),
            chart: chart.clone(),
        });
        out.push(Block::Gap);
        out.push(Block::Heading("Projects".to_string()));
        let window = s.view["history"]["windows"]
            .get(chart.windows - 1 - chart.offset)
            .unwrap_or(&serde_json::Value::Null);
        let rows = usage_text::project_rows(window);
        if rows.is_empty() {
            out.push(Block::Muted("No usage in this window.".to_string()));
        }
        let max = rows.first().map_or(1.0, |r| r.1);
        for (name, value) in rows {
            out.push(Block::Project {
                name,
                pct: usage_text::pct(value),
                fraction: value / max,
            });
        }
        out.push(Block::Gap);
    }
    if view.shown.is_empty() {
        out.push(Block::Muted("No usage to show".to_string()));
        out.push(Block::Gap);
    }
    let machines: Vec<String> = view.shown.iter().map(|s| s.machine.clone()).collect();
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

/// What identifies a block between redraws; a chart's readout and size are not part of it.
fn block_key(i: usize, block: &Block) -> String {
    match block {
        Block::Chart {
            title,
            legend,
            chart,
        } => format!("{i}:chart:{title}:{}:{legend:?}", chart.now_ms),
        other => format!("{i}:{other:?}"),
    }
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
        3 => usage_text::share_pct(row.spend.own.all),
        4 => usage_text::share_pct(row.spend.total.all),
        _ => usage_text::fable(&row.spend.total)
            .map(usage_text::share_pct)
            .unwrap_or_default(),
    }
}

#[derive(Clone)]
pub struct UsageScreen {
    sessions: SharedSessions,
    tz: TimeZone,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    /// The window shown, counted back from the current one.
    offset: Signal<usize>,
    /// The readout's column in the plot; none while it is off.
    cursor: Signal<Option<usize>>,
    /// The plot's width as the chart's canvas last reported it.
    plot: Signal<usize>,
    wrap: NodeRef,
}

impl UsageScreen {
    pub fn new(sessions: SharedSessions) -> UsageScreen {
        UsageScreen {
            sessions,
            tz: TimeZone::system(),
            open: state(false),
            selected: state(0),
            offset: state(0),
            cursor: state(None),
            plot: state(0),
            wrap: node_ref(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.offset.set(0);
        self.cursor.set(None);
        self.open.set(true);
    }

    fn blocks(&self) -> Vec<Block> {
        self.sessions.revision().get();
        let now = hubs::now_ms();
        let view = self.sessions.read(|s| s.usage_view(now));
        let now = i64::try_from(now).unwrap_or(i64::MAX);
        blocks(&view, now, &self.tz, self.offset.get())
    }

    fn spend(&self) -> Vec<SpendRow> {
        self.sessions.revision().get();
        self.sessions.read(|s| s.spend_rows())
    }

    /// The most windows any shown account has.
    fn windows(&self) -> usize {
        let view = self.sessions.read(|s| s.usage_view(hubs::now_ms()));
        view.shown
            .iter()
            .filter_map(|s| s.view["history"]["windows"].as_array().map(Vec::len))
            .max()
            .unwrap_or(1)
    }

    /// The plot column of the last point of the first account's window.
    fn last_column(&self, plot: usize) -> usize {
        let view = self.sessions.read(|s| s.usage_view(hubs::now_ms()));
        let chart = view
            .shown
            .first()
            .and_then(|s| Chart::from_view(&s.view, self.offset.get()));
        let Some(chart) = chart else {
            return plot.saturating_sub(1);
        };
        let last = chart.times.last().copied().unwrap_or(chart.start_ms);
        let span = (chart.end_ms - chart.start_ms).max(1) as f64;
        let column = ((last - chart.start_ms) as f64 / span * plot as f64) as usize;
        column.min(plot.saturating_sub(1))
    }

    fn move_cursor(&self, right: bool) {
        let plot = self.plot.get().max(1);
        let next = match self.cursor.get() {
            None => self.last_column(plot),
            Some(c) if right => (c + 1).min(plot - 1),
            Some(c) => c.min(plot - 1).saturating_sub(1),
        };
        self.cursor.set(Some(next));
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
            KeyCode::Char('[') => {
                let last = self.windows().saturating_sub(1);
                self.offset.set((self.offset.get() + 1).min(last));
            }
            KeyCode::Char(']') => self.offset.set(self.offset.get().saturating_sub(1)),
            KeyCode::Char('h') | KeyCode::Left => self.move_cursor(false),
            KeyCode::Char('l') | KeyCode::Right => self.move_cursor(true),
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
        let cursor = self.cursor;
        let plot = self.plot;
        let tz = state(Some(self.tz.clone()));
        on_mount(move || nav::focus_wrapped(wrap));
        let has_rows = derived(move || count.get() > 0);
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
                            each i, block in blocks.get() key = block_key(i, &block) {
                                { block_view(block.clone(), cursor, plot, tz.get().unwrap_or(TimeZone::UTC)) }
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

fn block_view(
    block: Block,
    cursor: Signal<Option<usize>>,
    plot: Signal<usize>,
    tz: TimeZone,
) -> View {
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
            let has_forecast = l.forecast.is_some();
            let forecast = state(l.forecast.clone().unwrap_or_default());
            let limit = state(Some(l.clone()));
            view! {
                box {
                    style: limit_box(),
                    text(l.label.clone()) { style: bold() },
                    { meter_view(limit.get()) },
                    Label { text: l.figures.clone() },
                    if has_forecast {
                        Label { text: forecast.get(), tone: LabelTone::Muted }
                    },
                }
            }
        }
        Block::Facts(lines) => {
            view! {
                box {
                    style: body(),
                    each i, pairs in lines.clone() key = format!("{i}") {
                        box {
                            style: line(),
                            each j, pair in pairs.clone() key = format!("{j}") {
                                box {
                                    style: line(),
                                    Label { text: format!("{:<14}", pair.0), tone: LabelTone::Muted },
                                    text(format!("{:<20}", pair.1)),
                                },
                            },
                        },
                    },
                }
            }
        }
        Block::Chart {
            title,
            legend,
            chart,
        } => chart_view(title, legend, chart, cursor, plot, tz),
        Block::Project {
            name,
            pct,
            fraction,
        } => {
            let name: String = name.chars().take(30).collect();
            let bar = "█".repeat(((fraction * 20.0).round() as usize).clamp(1, 20));
            view! {
                box {
                    style: line(),
                    text(format!("{name:<31}")),
                    text(format!("{pct:>8}  ")),
                    Label { text: bar.clone(), tone: LabelTone::Muted },
                }
            }
        }
        Block::Heading(text) => view! { text(text.clone()) { style: bold() } },
        Block::Muted(text) => view! { Label { text: text.clone(), tone: LabelTone::Muted } },
        Block::Gap => view! { text(" ") },
    }
}

/// What a meter cell is painted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// The limit's tone: primary, warning or destructive.
    Tone,
    Track,
    Foreground,
}

/// One cell of a limit's meter: a glyph in `fg` over `bg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeterCell {
    pub ch: char,
    pub fg: Paint,
    pub bg: Paint,
}

/// A limit's meter `width` cells wide: the fill, the projected part as `▒` up to the expected
/// figure, `│` at it, and `┃` at the even pace.
pub fn meter_cells(width: usize, l: &LimitText) -> Vec<MeterCell> {
    let at = |f: f64| ((f * width as f64).round() as usize).min(width);
    let mark = |f: f64| ((f * width as f64) as usize).min(width.saturating_sub(1));
    let filled = at(l.fraction);
    let mut cells: Vec<MeterCell> = (0..width)
        .map(|i| MeterCell {
            ch: ' ',
            fg: Paint::Tone,
            bg: if i < filled {
                Paint::Tone
            } else {
                Paint::Track
            },
        })
        .collect();
    if let Some(expected) = l.projected {
        for cell in cells.iter_mut().take(at(expected)).skip(filled) {
            cell.ch = '▒';
        }
        if width > 0 {
            cells[mark(expected)].ch = '│';
        }
    }
    if let Some(pace) = l.pace
        && width > 0
    {
        let c = &mut cells[mark(pace)];
        c.ch = '┃';
        c.fg = Paint::Foreground;
    }
    cells
}

/// The theme colour variable a chart ink is drawn in.
/// The legend's mark for a series: the glyph the chart draws it with.
fn swatch(ink: Ink) -> &'static str {
    match ink {
        Ink::Elsewhere => "▒ ",
        Ink::Measured => "• ",
        Ink::Forecast => "· ",
        _ => "■ ",
    }
}

fn ink_var(ink: Ink) -> String {
    match ink {
        Ink::Model(slot) if slot < 5 => format!("--chart-{}", slot + 1),
        Ink::Measured => "--foreground".to_string(),
        Ink::Forecast => "--warning".to_string(),
        Ink::Cursor => "--primary".to_string(),
        _ => "--muted-foreground".to_string(),
    }
}

/// Colours evaluated at a mounted canvas node.
struct Colors {
    doc: Document,
    node: NodeId,
    foreground: ResolvedColor,
}

impl Colors {
    fn at(canvas: NodeRef) -> Option<Colors> {
        let (doc, node) = (canvas.document()?, canvas.node()?);
        let foreground = doc.resolve_color(node, &Color::CurrentFg).ok().flatten()?;
        Some(Colors {
            doc,
            node,
            foreground,
        })
    }

    fn get(&self, var: &str) -> ResolvedColor {
        self.doc
            .resolve_color(self.node, &Color::var(var))
            .ok()
            .flatten()
            .unwrap_or(self.foreground)
    }
}

fn meter_view(l: Option<LimitText>) -> View {
    let Some(l) = l else {
        return view! { text("") };
    };
    let palette = use_palette();
    let size = state(0u16);
    let canvas = node_ref();
    let tone = match l.level {
        Level::Normal => "--primary",
        Level::Warning => "--warning",
        Level::Critical => "--destructive",
    };
    view! {
        canvas {
            ref: canvas,
            style: one_row(),
            on_size_change: move |ev| size.set(ev.width),
            buffer: {
                palette.get();
                let width = size.get();
                let mut buffer = CanvasBuffer::new(width, 1);
                if let Some(colors) = Colors::at(canvas) {
                    let paint = |p: Paint| match p {
                        Paint::Tone => colors.get(tone),
                        Paint::Track => colors.get("--muted"),
                        Paint::Foreground => colors.get("--foreground"),
                    };
                    for (x, c) in meter_cells(usize::from(width), &l).iter().enumerate() {
                        let style = CanvasStyle {
                            fg: Some(paint(c.fg)),
                            bg: Some(paint(c.bg)),
                            ..CanvasStyle::default()
                        };
                        buffer.set(x as u16, 0, &c.ch.to_string(), style);
                    }
                }
                buffer
            },
        }
    }
}

fn chart_view(
    title: String,
    legend: Vec<(String, Ink)>,
    chart: Chart,
    cursor: Signal<Option<usize>>,
    plot: Signal<usize>,
    tz: TimeZone,
) -> View {
    let palette = use_palette();
    let size = state((0u16, 0u16));
    let canvas = node_ref();
    let readout = {
        let (chart, tz) = (chart.clone(), tz.clone());
        derived(move || {
            let w = plot.get();
            cursor.get().map_or_else(Vec::new, |c| {
                let line = usage_chart::readout(&chart, c.min(w.saturating_sub(1)), w, &tz);
                line.split(" · ").map(str::to_string).collect::<Vec<_>>()
            })
        })
    };
    view! {
        box {
            style: body(),
            text(title.clone()) { style: bold() },
            box {
                style: wrap_row(),
                each i, entry in legend.clone() key = format!("{i}:{}", entry.0) {
                    box {
                        style: line(),
                        text(swatch(entry.1)) { style: colored(ink_var(entry.1)) },
                        text(entry.0.clone()),
                    },
                },
            },
            canvas {
                ref: canvas,
                style: chart_canvas(),
                on_size_change: move |ev| {
                    size.set((ev.width, ev.height));
                    plot.set(usage_chart::plot_width(usize::from(ev.width)));
                },
                buffer: {
                    palette.get();
                    let (width, height) = size.get();
                    let cursor = cursor.get();
                    let mut buffer = CanvasBuffer::new(width, height);
                    if let Some(colors) = Colors::at(canvas) {
                        let grid = usage_chart::paint(
                            &chart,
                            usize::from(width),
                            usize::from(height),
                            cursor,
                            &tz,
                        );
                        for (y, row) in grid.rows.iter().enumerate() {
                            for (x, cell) in row.iter().enumerate() {
                                if cell.ch == ' ' && cell.bg.is_none() {
                                    continue;
                                }
                                let style = CanvasStyle {
                                    fg: Some(colors.get(&ink_var(cell.ink))),
                                    bg: cell.bg.map(|b| colors.get(&ink_var(b))),
                                    ..CanvasStyle::default()
                                };
                                buffer.set(x as u16, y as u16, &cell.ch.to_string(), style);
                            }
                        }
                    }
                    buffer
                },
            },
            if cursor.get().is_some() {
                box {
                    style: wrap_row(),
                    each i, part in readout.get() key = format!("{i}:{part}") {
                        Label { text: part.clone(), tone: LabelTone::Muted }
                    },
                }
            },
        }
    }
}

fn hints() -> View {
    fragment([
        view! { KeyHint { key: "j k".to_string(), label: "scroll".to_string() } },
        view! { KeyHint { key: "[ ]".to_string(), label: "window".to_string() } },
        view! { KeyHint { key: "h l".to_string(), label: "readout".to_string() } },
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

/// A canvas one row high, as wide as its box.
fn one_row() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.width(Length::Percent(100.0));
    style.height(Length::Cells(1));
    style
}

/// The chart's canvas: as wide as the screen, 12 rows (10 of plot).
fn chart_canvas() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.width(Length::Percent(100.0));
    style.height(Length::Cells(12));
    style
}

fn wrap_row() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Row);
    style.flex_wrap(FlexWrap::Wrap);
    style.gap(FlexGap { row: 0, column: 2 });
    style
}

fn colored(var: String) -> Style {
    let mut style = Style::new();
    style.color(Color::var(var));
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
    use claude_transcript::usage::{Role, Shown, UsageEntry};
    use jiff::Timestamp;
    use serde_json::{Value, json};

    use super::*;

    const NOW: i64 = 1_796_000_000_000;
    const DAY: i64 = 86_400_000;

    fn iso(t: i64) -> String {
        Timestamp::from_millisecond(t).unwrap().to_string()
    }

    fn entry(role: Role) -> UsageEntry {
        UsageEntry {
            hub_id: "h".into(),
            machine: "box".into(),
            role,
            shown: Some(0),
            reason: None,
            updated_ms: Some(1),
            fetched_ms: Some(NOW),
        }
    }

    /// One account with two weekly windows of history and a projecting weekly forecast.
    fn with_history(projects: Value, forecast: Value) -> UsageView {
        let from = NOW - 10 * DAY;
        let steps = 241;
        let view = json!({
            "generated_at": iso(NOW),
            "state": {
                "status": "ok", "fetched_at": iso(NOW),
                "snapshot": {"limits": [{"kind": "weekly_all", "percent": 40.0,
                    "resets_at": iso(NOW + 4 * DAY), "severity": "normal"}]},
                "forecasts": {"weekly_all": forecast}
            },
            "history": {
                "from": iso(from), "step_seconds": 3600,
                "windows": [
                    {"start": iso(from), "end": iso(from + 7 * DAY), "projects": [], "models": []},
                    {"start": iso(from + 7 * DAY), "end": iso(from + 14 * DAY),
                     "projects": projects, "models": []}
                ],
                "models": [{"id": "claude-opus-5", "name": "Opus", "total": 5.0,
                    "values": vec![0.2; steps]}],
                "elsewhere": [], "readings": {}
            }
        });
        UsageView {
            entries: vec![entry(Role::Shown)],
            shown: vec![Shown {
                hub_id: "h".into(),
                machine: "box".into(),
                view,
            }],
        }
    }

    fn projecting() -> Value {
        json!({"state": "projected", "current": 40.0, "expected_at_reset": 80.0, "spread": 5.0,
            "resets_at": iso(NOW + 4 * DAY), "pace_per_hour": 0.4, "elsewhere": 1.0,
            "method": "profile", "profile_windows": 4})
    }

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
        let blocks = blocks(&view, 10, &TimeZone::UTC, 0);
        assert!(blocks.contains(&Block::Muted("No usage to show".into())));
        assert!(blocks.contains(&Block::Muted(
            "box: unavailable: its hub reads no usage".into()
        )));
    }

    #[test]
    fn an_account_with_history_has_the_pace_card_the_chart_and_the_projects() {
        let projects = json!([
            {"name": "alpha", "value": 8.0, "tokens": 1},
            {"name": "(unknown)", "value": 2.0, "tokens": 1},
            {"name": "tiny", "value": 0.01, "tokens": 1}
        ]);
        let blocks = blocks(
            &with_history(projects, projecting()),
            NOW,
            &TimeZone::UTC,
            0,
        );
        assert!(blocks.contains(&Block::Heading("Forecast".into())));
        let facts = blocks
            .iter()
            .find_map(|b| match b {
                Block::Facts(lines) => Some(lines),
                _ => None,
            })
            .unwrap();
        assert_eq!(facts.len(), 3);
        assert!(facts.iter().all(|l| l.len() == 2));
        assert_eq!(facts[0][0], ("Now".to_string(), "0.4%/h".to_string()));
        let (title, legend) = blocks
            .iter()
            .find_map(|b| match b {
                Block::Chart { title, legend, .. } => Some((title, legend)),
                _ => None,
            })
            .unwrap();
        assert!(title.starts_with("By model · "), "{title}");
        assert!(legend.iter().any(|(t, _)| t == "Forecast"));
        assert!(blocks.contains(&Block::Heading("Projects".into())));
        let projects: Vec<(&str, &str, f64)> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Project {
                    name,
                    pct,
                    fraction,
                } => Some((name.as_str(), pct.as_str(), *fraction)),
                _ => None,
            })
            .collect();
        assert_eq!(
            projects,
            [
                ("alpha", "8.0%", 1.0),
                ("Before projects were recorded", "2.0%", 0.25)
            ]
        );
    }

    #[test]
    fn without_a_forecast_or_projects_the_blocks_say_so() {
        let view = with_history(json!([]), json!({"state": "blocked"}));
        let blocks = blocks(&view, NOW, &TimeZone::UTC, 0);
        assert!(blocks.contains(&Block::Muted("No forecast.".into())));
        assert!(blocks.contains(&Block::Muted("No usage in this window.".into())));
        assert!(!blocks.iter().any(|b| matches!(b, Block::Facts(_))));
    }

    #[test]
    fn an_earlier_window_has_its_own_chart_and_projects() {
        let view = with_history(
            json!([{"name": "alpha", "value": 8.0, "tokens": 1}]),
            projecting(),
        );
        let earlier = blocks(&view, NOW, &TimeZone::UTC, 1);
        let title = earlier
            .iter()
            .find_map(|b| match b {
                Block::Chart { title, .. } => Some(title.clone()),
                _ => None,
            })
            .unwrap();
        assert!(title.starts_with("Earlier · "), "{title}");
        assert!(earlier.contains(&Block::Muted("No usage in this window.".into())));
        assert!(!earlier.iter().any(|b| matches!(b, Block::Project { .. })));
    }

    #[test]
    fn a_meter_has_the_fill_the_projection_and_the_marks() {
        let limit = |fraction, projected, pace| LimitText {
            label: String::new(),
            short: String::new(),
            level: Level::Normal,
            fraction,
            figures: String::new(),
            forecast: None,
            pace,
            projected,
        };
        let cells = meter_cells(20, &limit(0.4, Some(0.8), Some(0.5)));
        let text: String = cells.iter().map(|c| c.ch).collect();
        assert_eq!(text, "        ▒▒┃▒▒▒▒▒│   ");
        let bg: Vec<Paint> = cells.iter().map(|c| c.bg).collect();
        assert_eq!(bg.iter().filter(|p| **p == Paint::Tone).count(), 8);
        assert_eq!(cells[8].ch, '▒');
        assert_eq!(cells[10].ch, '┃');
        assert_eq!(cells[10].fg, Paint::Foreground);
        assert_eq!(cells[16].ch, '│');
        assert_eq!(cells[19].ch, ' ');
        let plain = meter_cells(10, &limit(0.5, None, None));
        assert!(plain.iter().all(|c| c.ch == ' '));
        assert_eq!(plain.iter().filter(|c| c.bg == Paint::Tone).count(), 5);
        assert!(meter_cells(0, &limit(0.5, Some(0.9), Some(0.5))).is_empty());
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
