//! The usage screen's history chart: one weekly window's data from the usage view
//! (`Shown.view.history`, as the app's `windowData` reads it) and its painting into a grid of
//! characters. The painter knows no terminal: each cell names an abstract [`Ink`] that the screen
//! maps to a theme colour.
//!
//! The areas are drawn in lower-eighth blocks (`▁`..`█`): a cell holds two colours (the block in
//! the foreground, the layer above it as the background), which braille cannot do, and steps the
//! height in eighths of a cell.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::usage_text::pct;

/// Cells the y axis takes to the left of the plot: `100% `.
pub const AXIS: usize = 5;

/// What a cell is drawn in; the screen picks the colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// A model's slot: opus, fable 5.2, older fable, haiku, sonnet, other.
    Model(usize),
    Elsewhere,
    Measured,
    Forecast,
    Axis,
    Muted,
    Limit,
    Cursor,
}

/// One cell: a glyph in `ink`, over `bg` where a second layer shows through the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub ink: Ink,
    pub bg: Option<Ink>,
}

const EMPTY: Cell = Cell {
    ch: ' ',
    ink: Ink::Muted,
    bg: None,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub rows: Vec<Vec<Cell>>,
}

impl Grid {
    fn new(width: usize, height: usize) -> Self {
        Grid {
            width,
            height,
            rows: vec![vec![EMPTY; width]; height],
        }
    }

    pub fn text(&self, row: usize) -> String {
        self.rows[row].iter().map(|c| c.ch).collect()
    }

    fn put(&mut self, row: usize, col: usize, ch: char, ink: Ink) {
        if let Some(c) = self.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
            *c = Cell { ch, ink, bg: None };
        }
    }

    fn put_if_empty(&mut self, row: usize, col: usize, ch: char, ink: Ink) {
        if let Some(c) = self.rows.get_mut(row).and_then(|r| r.get_mut(col))
            && c.ch == ' '
        {
            *c = Cell { ch, ink, bg: None };
        }
    }

    fn label(&mut self, row: usize, col: usize, text: &str, ink: Ink) {
        for (i, ch) in text.chars().enumerate() {
            self.put(row, col + i, ch, ink);
        }
    }
}

/// A usage series over a window's steps: the usage of each step and the running total, which
/// starts at 0 and so has one entry more.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub hourly: Vec<f64>,
    pub cum: Vec<f64>,
}

impl Series {
    fn total(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelLayer {
    pub name: String,
    pub slot: usize,
    pub series: Series,
}

/// The weekly all-models forecast, as far as the chart draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    pub current: f64,
    pub expected: f64,
    pub spread: f64,
    pub resets_ms: i64,
    pub crosses_ms: Option<i64>,
    pub upper_crosses_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub start_ms: i64,
    pub end_ms: i64,
    pub now_ms: i64,
    /// The steps' times, `start` to where the data stops; one more than `hourly` has.
    pub times: Vec<i64>,
    pub models: Vec<ModelLayer>,
    pub elsewhere: Option<Series>,
    /// The `weekly_all` readings inside the window.
    pub readings: Vec<(i64, f64)>,
    /// Only for the current window, and only when the forecast is a projection.
    pub forecast: Option<Forecast>,
    /// The window shown, 0 being the current one, after clamping.
    pub offset: usize,
    pub windows: usize,
}

fn ms(v: &Value) -> Option<i64> {
    v.as_str()?
        .parse::<Timestamp>()
        .ok()
        .map(|t| t.as_millisecond())
}

fn slot_of(id: &str) -> usize {
    if id.contains("opus") {
        0
    } else if id == "claude-fable-5-2" {
        1
    } else if id.contains("fable") {
        2
    } else if id.contains("haiku") {
        3
    } else if id.contains("sonnet") {
        4
    } else {
        5
    }
}

fn series(values: &[f64], i0: usize, i1: usize) -> Series {
    let mut hourly = Vec::new();
    let mut cum = vec![0.0];
    let mut acc = 0.0;
    for i in i0..i1 {
        let v = values.get(i).copied().unwrap_or(0.0);
        hourly.push(v);
        acc += v;
        cum.push(acc);
    }
    Series { hourly, cum }
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

fn nice_max(v: f64) -> f64 {
    if v <= 100.0 {
        100.0
    } else {
        (v / 25.0).ceil() * 25.0
    }
}

impl Chart {
    /// The window `offset` windows back from the current one (clamped to the windows there are),
    /// from a usage view; none when the view has no history.
    pub fn from_view(view: &Value, offset: usize) -> Option<Chart> {
        let h = &view["history"];
        let windows = h["windows"].as_array().filter(|w| !w.is_empty())?;
        let step = h["step_seconds"].as_i64().filter(|s| *s > 0)? * 1000;
        let from = ms(&h["from"])?;
        let now = ms(&view["generated_at"])?;
        let offset = offset.min(windows.len() - 1);
        let w = &windows[windows.len() - 1 - offset];
        let (start, end) = (ms(&w["start"])?, ms(&w["end"])?);
        let stop = end.min(now);
        let i0 = ((start - from).div_euclid(step)).max(0);
        let i1 = (stop - from + step - 1).div_euclid(step).max(i0);
        let times = (i0..=i1)
            .map(|i| (from + i * step).clamp(start, stop.max(start)))
            .collect();
        let (i0, i1) = (i0 as usize, i1 as usize);

        let mut models: Vec<ModelLayer> = h["models"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|m| {
                        let id = m["id"].as_str().unwrap_or("");
                        ModelLayer {
                            name: m["name"].as_str().unwrap_or(id).to_string(),
                            slot: slot_of(id),
                            series: series(&floats(&m["values"]), i0, i1),
                        }
                    })
                    .filter(|m| m.series.total() >= 0.05)
                    .collect()
            })
            .unwrap_or_default();
        models.sort_by_key(|m| m.slot);
        let elsewhere =
            Some(series(&floats(&h["elsewhere"]), i0, i1)).filter(|s| s.total() >= 0.05);
        let readings = h["readings"]["weekly_all"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|r| Some((ms(&r[0])?, r[1].as_f64()?)))
                    .filter(|(t, _)| *t >= start && *t <= end)
                    .collect()
            })
            .unwrap_or_default();
        let f = &view["state"]["forecasts"]["weekly_all"];
        let forecast = if offset == 0 && f["state"] == "projected" {
            Some(Forecast {
                current: f["current"].as_f64().unwrap_or(0.0),
                expected: f["expected_at_reset"].as_f64()?,
                spread: f["spread"].as_f64().unwrap_or(0.0),
                resets_ms: ms(&f["resets_at"])?,
                crosses_ms: ms(&f["crosses_at"]),
                upper_crosses_ms: ms(&f["upper_crosses_at"]),
            })
        } else {
            None
        };
        Some(Chart {
            start_ms: start,
            end_ms: end,
            now_ms: now,
            times,
            models,
            elsewhere,
            readings,
            forecast,
            offset,
            windows: windows.len(),
        })
    }

    /// Whether this is the current window.
    pub fn is_current(&self) -> bool {
        self.offset == 0
    }

    fn layers(&self) -> Vec<(Ink, &Series)> {
        let mut out: Vec<(Ink, &Series)> = self
            .models
            .iter()
            .map(|m| (Ink::Model(m.slot), &m.series))
            .collect();
        if let Some(e) = &self.elsewhere {
            out.push((Ink::Elsewhere, e));
        }
        out
    }

    /// The top of the y axis: 100%, or the next 25% above the stack or the readings.
    pub fn y_max(&self) -> f64 {
        let top: f64 = self.layers().iter().map(|(_, s)| s.total()).sum();
        let read = self.readings.iter().fold(0.0_f64, |a, (_, p)| a.max(*p));
        nice_max(top.max(read))
    }
}

fn at(ms: i64, tz: &TimeZone, fmt: &str) -> String {
    Timestamp::from_millisecond(ms)
        .map(|t| t.to_zoned(tz.clone()).strftime(fmt).to_string())
        .unwrap_or_default()
}

/// `By model · Dec 3 – Dec 10`, or `Earlier · ...` for a past window.
pub fn title(chart: &Chart, tz: &TimeZone) -> String {
    format!(
        "{} · {} – {}",
        if chart.is_current() {
            "By model"
        } else {
            "Earlier"
        },
        at(chart.start_ms, tz, "%b %-d"),
        at(chart.end_ms - 60_000, tz, "%b %-d"),
    )
}

/// The legend's entries: each model with its total, Elsewhere, Measured and Forecast.
pub fn legend(chart: &Chart) -> Vec<(String, Ink)> {
    let mut out: Vec<(String, Ink)> = chart
        .models
        .iter()
        .map(|m| {
            (
                format!("{} {}", m.name, pct(m.series.total())),
                Ink::Model(m.slot),
            )
        })
        .collect();
    if let Some(e) = &chart.elsewhere {
        out.push((format!("Elsewhere {}", pct(e.total())), Ink::Elsewhere));
    }
    if !chart.readings.is_empty() {
        out.push(("Measured".to_string(), Ink::Measured));
    }
    if chart.forecast.is_some() {
        out.push(("Forecast".to_string(), Ink::Forecast));
    }
    out
}

/// The plot's width in a canvas `width` cells wide.
pub fn plot_width(width: usize) -> usize {
    width.saturating_sub(AXIS)
}

fn column_time(chart: &Chart, column: usize, plot_w: usize) -> f64 {
    let span = (chart.end_ms - chart.start_ms) as f64;
    chart.start_ms as f64 + (column as f64 + 0.5) / plot_w.max(1) as f64 * span
}

fn column_of(chart: &Chart, t: i64, plot_w: usize) -> usize {
    let span = (chart.end_ms - chart.start_ms).max(1) as f64;
    let c = ((t - chart.start_ms) as f64 / span * plot_w as f64).floor();
    c.clamp(0.0, plot_w.saturating_sub(1) as f64) as usize
}

/// The index of the step nearest to a plot column.
fn nearest(chart: &Chart, column: usize, plot_w: usize) -> Option<usize> {
    let t = column_time(chart, column, plot_w);
    chart
        .times
        .iter()
        .enumerate()
        .min_by(|a, b| (*a.1 as f64 - t).abs().total_cmp(&(*b.1 as f64 - t).abs()))
        .map(|(i, _)| i)
}

/// The app's tooltip in one line, for a plot column: the time, each model's total and what it
/// added in that step, Claude Code here, With elsewhere and the last reading. Empty without data.
pub fn readout(chart: &Chart, column: usize, plot_w: usize, tz: &TimeZone) -> String {
    let Some(i) = nearest(chart, column, plot_w) else {
        return String::new();
    };
    let item = |name: &str, s: &Series| {
        let hour = if i > 0 {
            s.hourly.get(i - 1).copied().unwrap_or(0.0)
        } else {
            0.0
        };
        let mut t = format!("{name} {}", pct(s.cum.get(i).copied().unwrap_or(0.0)));
        if hour > 0.05 {
            t.push_str(&format!(" +{hour:.1}"));
        }
        t
    };
    let t = chart.times[i];
    let mut parts = vec![at(t, tz, "%a %H:%M")];
    if let Some(e) = &chart.elsewhere {
        parts.push(item("Elsewhere", e));
    }
    let mut total = 0.0;
    for m in chart.models.iter().rev() {
        parts.push(item(&m.name, &m.series));
        total += m.series.cum.get(i).copied().unwrap_or(0.0);
    }
    parts.push(format!("Claude Code here {}", pct(total)));
    if let Some(e) = &chart.elsewhere {
        parts.push(format!(
            "With elsewhere {}",
            pct(total + e.cum.get(i).copied().unwrap_or(0.0))
        ));
    }
    if let Some((_, p)) = chart.readings.iter().rev().find(|(rt, _)| *rt <= t) {
        parts.push(format!("Measured {}", pct(*p)));
    }
    parts.join(" · ")
}

/// A series' running total at a time, interpolated between steps; none outside the data.
fn cum_at(times: &[i64], s: &Series, t: f64) -> Option<f64> {
    let (first, last) = (*times.first()? as f64, *times.last()? as f64);
    if times.len() < 2 || t < first || t > last || s.cum.len() != times.len() {
        return None;
    }
    let j = times
        .partition_point(|x| (*x as f64) <= t)
        .clamp(1, times.len() - 1);
    let (a, b) = (times[j - 1] as f64, times[j] as f64);
    let k = if b > a { (t - a) / (b - a) } else { 1.0 };
    Some(s.cum[j - 1] + (s.cum[j] - s.cum[j - 1]) * k)
}

const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// The cell `k` rows above the plot's bottom, given each layer's top in eighths from the bottom.
fn area_cell(tops: &[(usize, Ink)], k: usize) -> Option<Cell> {
    let lo = k * 8;
    let hi = lo + 8;
    let total = tops.last()?.0;
    if total <= lo {
        return None;
    }
    let a = tops.iter().position(|(t, _)| *t > lo)?;
    if total < hi {
        let b = tops.iter().position(|(t, _)| *t >= total)?;
        return Some(Cell {
            ch: BLOCKS[total - lo],
            ink: tops[b].1,
            bg: None,
        });
    }
    let b = tops.iter().position(|(t, _)| *t >= hi)?;
    if a == b {
        let ink = tops[a].1;
        let ch = if ink == Ink::Elsewhere { '▒' } else { '█' };
        return Some(Cell { ch, ink, bg: None });
    }
    Some(Cell {
        ch: BLOCKS[tops[a].0 - lo],
        ink: tops[a].1,
        bg: Some(tops[b].1),
    })
}

/// Paints a chart `width` by `height` cells: the y axis and the plot above a row of day names and
/// the hourly strip, so a height of 12 leaves 10 plot rows. `cursor` is a plot column.
pub fn paint(
    chart: &Chart,
    width: usize,
    height: usize,
    cursor: Option<usize>,
    tz: &TimeZone,
) -> Grid {
    let mut g = Grid::new(width, height);
    let plot_w = plot_width(width);
    if plot_w == 0 || height < 3 {
        return g;
    }
    let rows = height - 2;
    let ymax = chart.y_max();
    let row_of = |v: f64| -> usize {
        let r = ((1.0 - v / ymax) * (rows - 1) as f64).round();
        r.clamp(0.0, (rows - 1) as f64) as usize
    };

    let mut v = 0.0;
    let mut last_label: Option<usize> = None;
    while v <= ymax {
        let r = row_of(v);
        if last_label != Some(r) {
            let text = if v == 0.0 {
                "0".to_string()
            } else {
                format!("{v:.0}%")
            };
            g.label(r, AXIS - 1 - text.chars().count(), &text, Ink::Axis);
            last_label = Some(r);
        }
        v += 25.0;
    }

    let unit = |v: f64| -> usize {
        (v / ymax * (rows * 8) as f64)
            .round()
            .clamp(0.0, (rows * 8) as f64) as usize
    };
    let layers = chart.layers();
    for c in 0..plot_w {
        let t = column_time(chart, c, plot_w);
        let mut acc = 0.0;
        let mut tops = Vec::new();
        for (ink, s) in &layers {
            let Some(v) = cum_at(&chart.times, s, t) else {
                tops.clear();
                break;
            };
            acc += v;
            tops.push((unit(acc), *ink));
        }
        for k in 0..rows {
            if let Some(cell) = area_cell(&tops, k) {
                g.rows[rows - 1 - k][AXIS + c] = cell;
            }
        }
    }

    if ymax > 100.0 {
        let r = row_of(100.0);
        for c in 0..plot_w {
            g.put_if_empty(r, AXIS + c, '┈', Ink::Limit);
        }
    }

    if let Some(f) = &chart.forecast {
        paint_forecast(&mut g, chart, f, plot_w, &row_of);
    }
    for (t, p) in &chart.readings {
        g.put(
            row_of(*p),
            AXIS + column_of(chart, *t, plot_w),
            '•',
            Ink::Measured,
        );
    }
    if let Some(f) = &chart.forecast {
        g.put(
            row_of(f.current),
            AXIS + column_of(chart, chart.now_ms, plot_w),
            '●',
            Ink::Forecast,
        );
    }
    if let Some(c) = cursor.filter(|c| *c < plot_w) {
        for r in 0..rows {
            g.put_if_empty(r, AXIS + c, '│', Ink::Cursor);
        }
    }

    paint_days(&mut g, chart, rows, plot_w, tz);
    paint_strip(&mut g, chart, rows + 1, plot_w);
    g
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k.clamp(0.0, 1.0)
}

fn paint_forecast(
    g: &mut Grid,
    chart: &Chart,
    f: &Forecast,
    plot_w: usize,
    row_of: &dyn Fn(f64) -> usize,
) {
    let (now, resets) = (chart.now_ms as f64, f.resets_ms as f64);
    if resets <= now {
        return;
    }
    let (x0, x1) = (
        column_of(chart, chart.now_ms, plot_w),
        column_of(chart, f.resets_ms, plot_w),
    );
    let (line_end, line_to) = match f.crosses_ms {
        Some(t) => (t as f64, 100.0),
        None => (resets, f.expected.min(100.0)),
    };
    let upper_to = f.expected + f.spread;
    let lower_to = (f.expected - f.spread).max(f.current).min(100.0);
    for c in x0..=x1 {
        let t = column_time(chart, c, plot_w).clamp(now, resets);
        let k = (t - now) / (resets - now);
        let upper = match f.upper_crosses_ms {
            Some(u) => lerp(f.current, 100.0, (t - now) / (u as f64 - now).max(1.0)),
            None => lerp(f.current, upper_to.min(100.0), k),
        };
        let lower = lerp(f.current, lower_to, k);
        for r in row_of(upper)..=row_of(lower) {
            g.put_if_empty(r, AXIS + c, '░', Ink::Forecast);
        }
        if t <= line_end {
            let v = lerp(f.current, line_to, (t - now) / (line_end - now).max(1.0));
            g.put(row_of(v), AXIS + c, '·', Ink::Forecast);
        }
    }
}

fn paint_days(g: &mut Grid, chart: &Chart, row: usize, plot_w: usize, tz: &TimeZone) {
    let Ok(start) = Timestamp::from_millisecond(chart.start_ms).map(|t| t.to_zoned(tz.clone()))
    else {
        return;
    };
    let mut day = start.date();
    let mut next_free = 0;
    for _ in 0..9 {
        let Ok(d) = day.tomorrow() else { break };
        day = d;
        let Ok(z) = day.at(0, 0, 0, 0).to_zoned(tz.clone()) else {
            break;
        };
        let t = z.timestamp().as_millisecond();
        if t >= chart.end_ms {
            break;
        }
        let c = column_of(chart, t, plot_w);
        if c < 2 || c < next_free + 1 || c + 1 >= plot_w {
            continue;
        }
        g.label(row, AXIS + c - 1, &z.strftime("%a").to_string(), Ink::Axis);
        next_free = c + 2;
    }
}

/// The last row: per column what the steps in it added, as a block as high as that is against the
/// busiest column, in the colour of the column's largest layer.
fn paint_strip(g: &mut Grid, chart: &Chart, row: usize, plot_w: usize) {
    g.label(row, AXIS - 2, "/h", Ink::Axis);
    let layers = chart.layers();
    let mut sums = vec![vec![0.0; layers.len()]; plot_w];
    for i in 0..chart.times.len().saturating_sub(1) {
        let mid = (chart.times[i] + chart.times[i + 1]) / 2;
        let c = column_of(chart, mid, plot_w);
        for (j, (_, s)) in layers.iter().enumerate() {
            sums[c][j] += s.hourly.get(i).copied().unwrap_or(0.0);
        }
    }
    let totals: Vec<f64> = sums.iter().map(|s| s.iter().sum()).collect();
    let max = totals.iter().fold(0.5_f64, |a, t| a.max(*t));
    for (c, total) in totals.iter().enumerate() {
        if *total <= 0.0 {
            continue;
        }
        let n = ((total / max * 8.0).round() as usize).clamp(1, 8);
        let big = sums[c]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(j, _)| j)
            .unwrap_or(0);
        g.put(row, AXIS + c, BLOCKS[n], layers[big].0);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;
    /// A Monday midnight, UTC.
    const FROM: i64 = 1_796_083_200_000;
    const NOW: i64 = FROM + 10 * DAY;

    fn iso(t: i64) -> String {
        Timestamp::from_millisecond(t).unwrap().to_string()
    }

    /// Two weekly windows with 241 hourly steps up to `NOW`: opus 0.5 an hour, sonnet 0.3,
    /// elsewhere 0.2 (all in the current window; the first has only opus).
    fn view() -> Value {
        let steps = 241;
        let opus: Vec<f64> = (0..steps).map(|_| 0.5).collect();
        let sonnet: Vec<f64> = (0..steps)
            .map(|i| if i >= 168 { 0.3 } else { 0.0 })
            .collect();
        let rest: Vec<f64> = (0..steps)
            .map(|i| if i >= 168 { 0.2 } else { 0.0 })
            .collect();
        json!({
            "generated_at": iso(NOW),
            "state": {"forecasts": {"weekly_all": {
                "state": "projected", "current": 40.0, "expected_at_reset": 70.0, "spread": 10.0,
                "resets_at": iso(FROM + 14 * DAY), "crosses_at": null, "upper_crosses_at": null
            }}},
            "history": {
                "from": iso(FROM), "to": iso(FROM + 14 * DAY), "step_seconds": 3600,
                "windows": [
                    {"start": iso(FROM), "end": iso(FROM + 7 * DAY), "projects": [], "models": []},
                    {"start": iso(FROM + 7 * DAY), "end": iso(FROM + 14 * DAY), "projects": [], "models": []}
                ],
                "models": [
                    {"id": "claude-sonnet-5", "name": "Sonnet", "total": 1.0, "values": sonnet},
                    {"id": "claude-opus-5-5", "name": "Opus 5.5", "total": 1.0, "values": opus},
                    {"id": "claude-haiku", "name": "Haiku", "total": 0.0, "values": vec![0.0; steps]}
                ],
                "elsewhere": rest,
                "readings": {"weekly_all": [
                    [iso(FROM + 8 * DAY), 20.0], [iso(FROM + 9 * DAY), 31.0],
                    [iso(FROM + 3 * DAY), 12.0]
                ]}
            }
        })
    }

    const WIDTHS: [usize; 2] = [76, 116];
    const HEIGHT: usize = 12;

    fn paint_at(chart: &Chart, width: usize, cursor: Option<usize>) -> Grid {
        paint(chart, width, HEIGHT, cursor, &TimeZone::UTC)
    }

    #[test]
    fn the_window_comes_from_the_history() {
        let c = Chart::from_view(&view(), 0).unwrap();
        assert_eq!((c.start_ms, c.end_ms), (FROM + 7 * DAY, FROM + 14 * DAY));
        assert_eq!(c.times.len(), 73);
        assert_eq!(*c.times.last().unwrap(), NOW);
        let names: Vec<&str> = c.models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Opus 5.5", "Sonnet"]);
        assert_eq!(c.models[0].slot, 0);
        assert_eq!(c.models[1].slot, 4);
        assert!((c.models[0].series.total() - 36.0).abs() < 1e-9);
        assert!((c.elsewhere.as_ref().unwrap().total() - 14.4).abs() < 1e-9);
        assert_eq!(c.readings.len(), 2);
        assert!(c.forecast.is_some());
        assert_eq!(c.windows, 2);
        assert_eq!(Chart::from_view(&json!({}), 0), None);
    }

    #[test]
    fn an_earlier_window_has_no_forecast_and_the_offset_is_clamped() {
        let c = Chart::from_view(&view(), 1).unwrap();
        assert!(c.forecast.is_none());
        assert_eq!(c.models.len(), 1);
        assert_eq!(c.readings, [(FROM + 3 * DAY, 12.0)]);
        assert!(title(&c, &TimeZone::UTC).starts_with("Earlier · "));
        assert!(!legend(&c).iter().any(|(t, _)| t == "Forecast"));
        let far = Chart::from_view(&view(), 9).unwrap();
        assert_eq!(far.offset, 1);
        for w in WIDTHS {
            let g = paint_at(&far, w, None);
            assert!(g.rows.iter().flatten().all(|c| c.ink != Ink::Forecast));
        }
    }

    #[test]
    fn the_words_around_the_chart() {
        let c = Chart::from_view(&view(), 0).unwrap();
        assert_eq!(
            title(&c, &TimeZone::UTC).split(" · ").next(),
            Some("By model")
        );
        assert!(
            title(&c, &TimeZone::UTC).ends_with(" – Dec 14"),
            "{}",
            title(&c, &TimeZone::UTC)
        );
        let l: Vec<String> = legend(&c).into_iter().map(|(t, _)| t).collect();
        assert_eq!(
            l,
            [
                "Opus 5.5 36.0%",
                "Sonnet 21.6%",
                "Elsewhere 14.4%",
                "Measured",
                "Forecast"
            ]
        );
        let line = readout(&c, 12, 71, &TimeZone::UTC);
        assert!(line.contains("Opus 5.5 "), "{line}");
        assert!(line.contains(" +0.5"), "{line}");
        assert!(line.contains("Claude Code here "), "{line}");
        assert!(line.contains("With elsewhere "), "{line}");
        assert!(line.contains("Measured 20.0%"), "{line}");
        assert!(readout(&c, 0, 71, &TimeZone::UTC).starts_with("Tue 01:00 · "));
    }

    #[test]
    fn the_grid_has_the_size_asked_for_and_the_axis_on_the_left() {
        let c = Chart::from_view(&view(), 0).unwrap();
        for w in WIDTHS {
            let g = paint_at(&c, w, None);
            assert_eq!((g.width, g.height), (w, HEIGHT));
            assert!(g.rows.iter().all(|r| r.len() == w));
            assert!(g.text(0).starts_with("100%"));
            assert!(g.text(9).starts_with("   0"));
            let labels: Vec<String> = (0..10)
                .map(|r| g.text(r)[..4].trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            assert_eq!(labels, ["100%", "75%", "50%", "25%", "0"]);
        }
    }

    #[test]
    fn the_layers_stack_bottom_up_with_elsewhere_on_top() {
        let c = Chart::from_view(&view(), 0).unwrap();
        for w in WIDTHS {
            let g = paint_at(&c, w, None);
            let plot = plot_width(w);
            let col = AXIS + column_of(&c, NOW, plot) - 2;
            let mut seen: Vec<Ink> = Vec::new();
            for r in (0..10).rev() {
                let cell = g.rows[r][col];
                if cell.ch == ' ' || cell.ch == '•' {
                    continue;
                }
                for ink in [Some(cell.ink), cell.bg].into_iter().flatten() {
                    if seen.last() != Some(&ink) {
                        seen.push(ink);
                    }
                }
            }
            assert_eq!(
                seen,
                [Ink::Model(0), Ink::Model(4), Ink::Elsewhere],
                "width {w}"
            );
        }
    }

    #[test]
    fn a_reading_is_a_dot_at_its_column_and_row() {
        let c = Chart::from_view(&view(), 0).unwrap();
        for w in WIDTHS {
            let g = paint_at(&c, w, None);
            let plot = plot_width(w);
            let col = AXIS + column_of(&c, FROM + 9 * DAY, plot);
            let row = ((1.0 - 31.0 / 100.0) * 9.0_f64).round() as usize;
            let cell = g.rows[row][col];
            assert_eq!((cell.ch, cell.ink), ('•', Ink::Measured), "width {w}");
        }
    }

    #[test]
    fn the_forecast_runs_from_now_to_the_reset_with_its_band() {
        let c = Chart::from_view(&view(), 0).unwrap();
        for w in WIDTHS {
            let g = paint_at(&c, w, None);
            let plot = plot_width(w);
            let now = AXIS + column_of(&c, NOW, plot);
            let now_row = ((1.0 - 40.0 / 100.0) * 9.0_f64).round() as usize;
            assert_eq!(g.rows[now_row][now].ch, '●');
            let chars = |ch: char| g.rows.iter().flatten().filter(|c| c.ch == ch).count();
            assert!(chars('·') > plot / 4, "width {w}");
            assert!(chars('░') > 0, "width {w}");
            let last = AXIS + plot - 1;
            let end_row = ((1.0 - 70.0 / 100.0) * 9.0_f64).round() as usize;
            assert_eq!(g.rows[end_row][last].ch, '·', "width {w}");
            for row in &g.rows[..10] {
                for cell in &row[AXIS..now.saturating_sub(1)] {
                    assert_ne!(cell.ink, Ink::Forecast, "left of now");
                }
            }
        }
    }

    #[test]
    fn a_forecast_that_crosses_stops_at_one_hundred() {
        let mut v = view();
        v["state"]["forecasts"]["weekly_all"]["crosses_at"] = json!(iso(FROM + 12 * DAY));
        v["state"]["forecasts"]["weekly_all"]["expected_at_reset"] = json!(140.0);
        let c = Chart::from_view(&v, 0).unwrap();
        let g = paint_at(&c, 76, None);
        let plot = plot_width(76);
        let cross = AXIS + column_of(&c, FROM + 12 * DAY, plot);
        assert_eq!(g.rows[0][cross].ch, '·');
        assert!((cross + 3..AXIS + plot).all(|col| g.rows.iter().all(|r| r[col].ch != '·')));
    }

    #[test]
    fn day_names_are_spread_without_touching() {
        let c = Chart::from_view(&view(), 0).unwrap();
        for w in [20, 40, 76, 116] {
            let g = paint_at(&c, w, None);
            let line = g.text(10);
            let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            let words: Vec<&str> = line.split_whitespace().filter(|t| *t != "/h").collect();
            assert!(!words.is_empty(), "width {w}");
            assert!(
                words.iter().all(|t| days.contains(t)),
                "width {w}: {line:?}"
            );
        }
        let g = paint_at(&c, 116, None);
        assert_eq!(g.text(10).split_whitespace().count(), 6);
    }

    #[test]
    fn the_strip_scales_to_the_busiest_column() {
        let c = Chart::from_view(&view(), 0).unwrap();
        for w in WIDTHS {
            let g = paint_at(&c, w, None);
            let row = &g.rows[11];
            assert_eq!(g.text(11).get(..5), Some("   /h"));
            let full: Vec<&Cell> = row.iter().filter(|c| c.ch == '█').collect();
            assert!(!full.is_empty(), "width {w}");
            assert!(row.iter().any(|c| ('▁'..='█').contains(&c.ch)));
            assert!(
                row[AXIS..]
                    .iter()
                    .all(|c| c.ch == ' ' || ('▁'..='█').contains(&c.ch))
            );
            let plot = plot_width(w);
            let past_now = AXIS + column_of(&c, NOW, plot) + 1;
            assert!(
                row[past_now..].iter().all(|c| c.ch == ' '),
                "no steps after now"
            );
            assert!(
                full.iter().all(|c| c.ink == Ink::Model(0)),
                "opus is the largest"
            );
        }
    }

    #[test]
    fn the_cursor_is_a_line_through_the_empty_cells() {
        let c = Chart::from_view(&view(), 0).unwrap();
        let g = paint_at(&c, 76, Some(20));
        assert_eq!(g.rows[3][AXIS + 20].ch, '│');
        assert_eq!(g.rows[3][AXIS + 20].ink, Ink::Cursor);
        assert!(
            g.rows
                .iter()
                .flatten()
                .filter(|c| c.ink == Ink::Cursor)
                .count()
                <= 10
        );
    }

    #[test]
    fn a_window_with_no_data_is_an_empty_plot() {
        let v = json!({
            "generated_at": iso(NOW),
            "state": {},
            "history": {
                "from": iso(FROM), "step_seconds": 3600,
                "windows": [{"start": iso(FROM), "end": iso(FROM + 7 * DAY), "projects": [], "models": []}],
                "models": [], "elsewhere": [], "readings": {}
            }
        });
        let c = Chart::from_view(&v, 0).unwrap();
        assert!(c.models.is_empty() && c.elsewhere.is_none());
        assert!(legend(&c).is_empty());
        for w in WIDTHS {
            let g = paint_at(&c, w, Some(3));
            assert_eq!(g.text(0).get(..4), Some("100%"));
            let blocks = g
                .rows
                .iter()
                .flatten()
                .filter(|c| "▁▂▃▄▅▆▇█▒•·●".contains(c.ch))
                .count();
            assert_eq!(blocks, 0, "width {w}");
        }
        assert_eq!(readout(&c, 3, 71, &TimeZone::UTC).split(" · ").count(), 2);
        let tiny = paint(&c, 3, 2, None, &TimeZone::UTC);
        assert_eq!((tiny.width, tiny.height), (3, 2));
    }

    #[test]
    fn the_axis_grows_past_one_hundred_with_a_limit_line() {
        let mut v = view();
        v["history"]["readings"]["weekly_all"] = json!([[iso(FROM + 9 * DAY), 130.0]]);
        let c = Chart::from_view(&v, 0).unwrap();
        assert_eq!(c.y_max(), 150.0);
        let g = paint_at(&c, 76, None);
        let labels: Vec<String> = (0..10)
            .map(|r| g.text(r)[..4].trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(labels, ["150%", "125%", "100%", "75%", "50%", "25%", "0"]);
        assert!(
            g.rows
                .iter()
                .flatten()
                .any(|c| c.ch == '┈' && c.ink == Ink::Limit)
        );
    }
}
