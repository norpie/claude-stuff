//! Transcript items as styled lines at a width. Pure: nothing here knows the screen, so a caller
//! can keep the lines of an item until its text or the width changes.
//!
//! Lines never exceed the width (a glyph wider than the width gets a line to itself) and nothing is
//! dropped: long words break. An item's lines have no blank line before or after; the caller puts
//! one between items.

use claude_hub::protocol::{Answers, Question};
use claude_transcript::CommandState;
use claude_transcript::transcript::{Item, QuestionState, Sent, Speaker, SpeakerKind, ToolState};
use jiff::tz::TimeZone;
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::Color;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::images::{self, IMAGE_ROWS, ImageSource, Mode};
use crate::ui::clock;

pub type Line = Vec<Span>;

const TOOL_CUT: &str = "Cut at 8,000 characters";
const SUMMARY: &str = " · summary";

fn plain() -> SpanStyle {
    SpanStyle::default()
}

fn muted() -> SpanStyle {
    plain().color(Color::var("--muted-foreground"))
}

fn tool_colour() -> SpanStyle {
    plain().color(Color::var("--chart-2"))
}

fn notice_colour() -> SpanStyle {
    plain().color(Color::var("--chart-3"))
}

fn agent_colour() -> SpanStyle {
    plain().color(Color::var("--chart-5"))
}

fn session_colour() -> SpanStyle {
    plain().color(Color::var("--chart-4"))
}

fn speaker_colour(from: &Speaker) -> SpanStyle {
    match from.kind {
        SpeakerKind::Session => session_colour(),
        _ => agent_colour(),
    }
}

fn warning() -> SpanStyle {
    plain().color(Color::var("--warning"))
}

fn destructive() -> SpanStyle {
    plain().color(Color::var("--destructive"))
}

fn code_style() -> SpanStyle {
    plain().background(Color::var("--muted"))
}

fn text_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// `text` cut to `width` columns, with `…` where it was cut.
fn cut(text: &str, width: usize) -> String {
    if text_width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// Text in styles: each char with the index of its style, and the styles in use.
#[derive(Debug, Clone, Default)]
struct Rich {
    cells: Vec<(char, usize)>,
    styles: Vec<SpanStyle>,
}

impl Rich {
    fn style_index(&mut self, style: &SpanStyle) -> usize {
        match self.styles.iter().position(|s| s == style) {
            Some(i) => i,
            None => {
                self.styles.push(style.clone());
                self.styles.len() - 1
            }
        }
    }

    fn push(&mut self, text: &str, style: &SpanStyle) {
        let i = self.style_index(style);
        self.cells.extend(text.chars().map(|c| (c, i)));
    }
}

fn spans_of(cells: &[(char, usize)], styles: &[SpanStyle]) -> Line {
    let mut out: Line = Vec::new();
    let mut last = None;
    for (c, i) in cells {
        if last == Some(*i) {
            if let Some(span) = out.last_mut() {
                span.text.push(*c);
            }
        } else {
            out.push(Span::new(c.to_string(), styles[*i].clone()));
            last = Some(*i);
        }
    }
    out
}

type Cells = Vec<(char, usize)>;

#[derive(Default)]
struct Wrapper {
    width: usize,
    lines: Vec<Cells>,
    cur: Cells,
    cur_w: usize,
    word: Cells,
    word_w: usize,
    space: Cells,
    space_w: usize,
}

impl Wrapper {
    fn end_line(&mut self) {
        self.lines.push(std::mem::take(&mut self.cur));
        self.cur_w = 0;
    }

    /// Puts the word on the line, breaking it where the line fills.
    fn place_word(&mut self) {
        for (c, i) in std::mem::take(&mut self.word) {
            let w = c.width().unwrap_or(0);
            if self.cur_w + w > self.width && !self.cur.is_empty() {
                self.end_line();
            }
            self.cur.push((c, i));
            self.cur_w += w;
        }
    }

    /// Puts the pending word, and the space before it, on this line or the next.
    fn flush_word(&mut self) {
        if self.word.is_empty() {
            return;
        }
        if !self.cur.is_empty() {
            if self.cur_w + self.space_w + self.word_w <= self.width {
                self.cur.append(&mut self.space);
                self.cur_w += self.space_w;
            } else {
                self.end_line();
            }
        }
        self.place_word();
        self.word_w = 0;
        self.space.clear();
        self.space_w = 0;
    }
}

/// Breaks `rich` into lines of at most `width` columns. Words wrap whole and break only when
/// longer than a line; with `hard` every char is kept where it is and the line breaks wherever it
/// fills, as code needs. A newline always ends a line.
fn wrap(rich: &Rich, width: usize, hard: bool) -> Vec<Line> {
    let mut w = Wrapper {
        width: width.max(1),
        ..Wrapper::default()
    };
    for &(c, i) in &rich.cells {
        match c {
            '\n' => {
                w.flush_word();
                w.end_line();
                w.space.clear();
                w.space_w = 0;
            }
            '\r' => {}
            '\t' if hard => {
                for _ in 0..4 {
                    w.word.push((' ', i));
                    w.word_w += 1;
                }
            }
            c if c.is_whitespace() && !hard => {
                w.flush_word();
                if !w.cur.is_empty() {
                    w.space.push((' ', i));
                    w.space_w += 1;
                }
            }
            c => {
                w.word.push((c, i));
                w.word_w += c.width().unwrap_or(0);
            }
        }
    }
    w.flush_word();
    if !w.cur.is_empty() || w.lines.is_empty() {
        w.end_line();
    }
    w.lines.iter().map(|l| spans_of(l, &rich.styles)).collect()
}

fn line_width(line: &Line) -> usize {
    line.iter().map(|s| text_width(&s.text)).sum()
}

fn rich_of(text: &str, style: &SpanStyle) -> Rich {
    let mut r = Rich::default();
    r.push(text, style);
    r
}

fn wrapped(text: &str, style: &SpanStyle, width: usize) -> Vec<Line> {
    wrap(&rich_of(text, style), width, false)
}

/// Lines of `text` on the code background, each padded to `width`.
fn code_lines(text: &str, width: usize, style: &SpanStyle) -> Vec<Line> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    wrap(&rich_of(text, style), width, true)
        .into_iter()
        .map(|mut line| {
            let pad = width.saturating_sub(line_width(&line));
            if pad > 0 {
                line.push(Span::new(" ".repeat(pad), style.clone()));
            }
            line
        })
        .collect()
}

/// Markdown laid out by tuidom, as lines of spans.
fn markdown_lines(text: &str, width: usize) -> Vec<Line> {
    let width = u16::try_from(width.max(1)).unwrap_or(u16::MAX);
    tuidom_components::markdown_lines(text, width)
        .into_iter()
        .map(|line| line.spans)
        .collect()
}

fn speaker_tag(from: &Speaker) -> String {
    match from.kind {
        SpeakerKind::Lead => "lead".to_string(),
        SpeakerKind::Session => from.name.clone().unwrap_or_else(|| "session".to_string()),
        SpeakerKind::Agent => {
            let kind = from.agent_type.as_deref().unwrap_or("agent");
            match from.description.as_deref() {
                Some(d) => format!("{kind} · {d}"),
                None => kind.to_string(),
            }
        }
    }
}

fn header(label: String, label_style: SpanStyle, at_ms: u64, tz: &TimeZone) -> Line {
    vec![
        Span::new(label, label_style),
        Span::new(format!("  {}", clock(at_ms, tz)), muted()),
    ]
}

fn glyph(state: ToolState) -> Span {
    match state {
        ToolState::Running => Span::new("◌ ", muted()),
        ToolState::Ok => Span::plain("✓ "),
        ToolState::Failed => Span::new("✗ ", destructive()),
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn indented(lines: Vec<Line>, by: usize) -> Vec<Line> {
    lines
        .into_iter()
        .map(|mut l| {
            l.insert(0, Span::plain(" ".repeat(by)));
            l
        })
        .collect()
}

fn command_state(state: CommandState, action: &str) -> &'static str {
    match state {
        CommandState::Sending => "Sending…",
        CommandState::Pending => "At the hub",
        CommandState::Delivered => "Delivered",
        CommandState::Queued => "Queued",
        CommandState::Done => match action {
            "prompt" => "Started",
            "abort" => "Stopped",
            "stop" => "Ended",
            "set_model" => "Switched",
            _ => "Delivered",
        },
        CommandState::Refused => "Refused",
        CommandState::Lost => "Lost",
    }
}

fn reason_text(reason: &str) -> &str {
    match reason {
        "unknown_session" => "the hub doesn't know this session",
        "bad_command" => "the hub couldn't read it",
        "unsupported" => "this session's hub mod is too old to take commands",
        "session_ended" => "the session has ended",
        "agent_gone" => "the agent has finished",
        "not_busy" => "nothing was running",
        "not_delivered" => "the session didn't pick it up in time",
        "no_result" => "the session never said what became of it",
        "dropped" => "dropped when the turn was stopped",
        "reload" => "the session's mod reloaded",
        "hub_restarted" => "the hub restarted",
        "no_terminal" => "the hub can't reach the session's terminal",
        "unknown_model" => "Claude Code's picker doesn't list that model",
        "no_effort" => "the model has no such effort level",
        "not_switched" => "Claude Code didn't switch",
        "use_picker" => "switch it with m",
        "needs_argument" => "the command needs an argument",
        "unknown_command" => "this command only works in the terminal",
        other => other,
    }
}

/// What became of an answer this client sent, as the app words it.
pub fn sent_text(sent: &Sent) -> String {
    match sent {
        Sent::Sending => "Sending…".to_string(),
        Sent::Accepted => "Sent".to_string(),
        Sent::Refused { reason } if reason == "stale" => {
            "Not sent · answered in terminal".to_string()
        }
        Sent::Refused { reason } => format!("Refused · {reason}"),
    }
}

fn question_lines(questions: &[Question], answers: Option<&Answers>, width: usize) -> Vec<Line> {
    let mut out = Vec::new();
    for q in questions {
        if !q.header.is_empty() {
            out.extend(wrapped(&q.header, &plain().bold(), width));
        }
        out.extend(wrapped(&q.question, &plain(), width));
        for o in &q.options {
            let mut text = format!("• {}", o.label);
            if let Some(d) = o.description.as_deref().filter(|d| !d.is_empty()) {
                text.push_str(" — ");
                text.push_str(d);
            }
            out.extend(wrapped(&text, &muted(), width));
        }
        if let Some(a) = answers.and_then(|a| a.get(&q.question)) {
            out.extend(wrapped(&format!("→ {a}"), &plain(), width));
        }
    }
    if let Some(answers) = answers {
        for (q, a) in answers {
            if !questions.iter().any(|known| known.question == *q) {
                out.extend(wrapped(&format!("{q} → {a}"), &muted(), width));
            }
        }
    }
    out
}

/// Cells a reply is indented to line up with a prompt's text: the prompt's fill starts at the
/// item's left edge and its text two cells in.
pub const INDENT: usize = 1;

fn card_style() -> SpanStyle {
    plain().background(Color::var("--card"))
}

/// Marks `line` as a row of the card: an empty first span carries the fill, as do the rest.
fn on_card(mut line: Line) -> Line {
    for span in &mut line {
        span.style.background = Some(Color::var("--card"));
    }
    line.insert(0, Span::new("", card_style()));
    line
}

fn is_card(line: &Line) -> bool {
    line.first()
        .is_some_and(|s| s.style.background == Some(Color::var("--card")))
}

/// A card row filled across `width`, its content two cells in.
fn card_row(line: Line, width: usize) -> Line {
    let mut out = vec![Span::new(" ".repeat(INDENT), card_style())];
    out.extend(line);
    let pad = width.saturating_sub(line_width(&out));
    if pad > 0 {
        out.push(Span::new(" ".repeat(pad), card_style()));
    }
    out
}

/// An image slot of an item: `rows` placeholder lines from line `at`, where the view puts the
/// image (or its chip).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowImage {
    pub at: usize,
    pub rows: usize,
    pub source: ImageSource,
    pub label: String,
}

/// An item's lines and the image slots among them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Laid {
    pub lines: Vec<Line>,
    pub images: Vec<RowImage>,
}

/// The images an item shows, in order, with their labels (a prompt's are the files' names). A
/// prompt names its images in `[Image: <path>]` lines of its text.
pub fn item_images(item: &Item) -> Vec<(ImageSource, String)> {
    match item {
        Item::Prompt { text, .. } => text
            .split('\n')
            .filter_map(images::marker_path)
            .map(|path| {
                let label = std::path::Path::new(path)
                    .file_name()
                    .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
                (
                    ImageSource::Prompt {
                        path: path.to_string(),
                    },
                    label,
                )
            })
            .collect(),
        Item::Tool { images, .. } => images
            .iter()
            .map(|i| (ImageSource::Tool { index: i.index }, i.label.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

fn text_without_images(text: &str) -> String {
    text.split('\n')
        .filter(|l| images::marker_path(l).is_none())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Pushes the blank rows of each of `item`'s slots onto `out` and records the slots.
fn reserve(
    item: &Item,
    mode: Mode,
    out: &mut Vec<Line>,
    slots: &mut Vec<RowImage>,
    fill: fn(Line) -> Line,
) {
    let rows = match mode {
        Mode::Chip => 1,
        Mode::Inline => IMAGE_ROWS,
    };
    for (source, label) in item_images(item) {
        slots.push(RowImage {
            at: out.len(),
            rows,
            source,
            label,
        });
        out.extend((0..rows).map(|_| fill(Vec::new())));
    }
}

/// One item as lines at `width` columns, every line exactly the rows the viewport draws.
/// A prompt is a box on `--card` with a blank fill row above and below; everything else is
/// indented to line up with its text. `expanded` opens a tool call's input and output, a message
/// from someone else and a report.
pub fn item_lines(item: &Item, width: usize, expanded: bool, tz: &TimeZone) -> Vec<Line> {
    item_laid(item, width, expanded, tz, Mode::Chip).lines
}

/// [`item_lines`] with the rows its images take in `mode`, and where they are.
pub fn item_laid(item: &Item, width: usize, expanded: bool, tz: &TimeZone, mode: Mode) -> Laid {
    let width = width.max(1);
    if let Item::Prompt {
        at_ms,
        from: Some(from),
        ..
    } = item
        && !expanded
    {
        // A closed card is its header row alone.
        let style = match from.kind {
            SpeakerKind::Lead => plain().bold(),
            _ => speaker_colour(from).bold(),
        };
        let header = on_card(header(speaker_tag(from), style, *at_ms, tz));
        return Laid {
            lines: vec![card_row(header, width)],
            images: Vec::new(),
        };
    }
    let mut images = Vec::new();
    let body = body_lines(
        item,
        width.saturating_sub(INDENT).max(1),
        expanded,
        tz,
        mode,
        &mut images,
    );
    let mut out = Vec::new();
    let mut at = Vec::with_capacity(body.len());
    let mut in_card = false;
    for line in body {
        let card = is_card(&line);
        if card != in_card {
            out.push(card_row(vec![Span::new("", card_style())], width));
            in_card = card;
        }
        at.push(out.len());
        out.push(if card {
            card_row(line, width)
        } else {
            indented(vec![line], INDENT).remove(0)
        });
    }
    if in_card {
        out.push(card_row(vec![Span::new("", card_style())], width));
    }
    for image in &mut images {
        image.at = at[image.at];
    }
    Laid { lines: out, images }
}

/// A tool call inside an open run: its lines two cells further in.
pub fn call_lines(item: &Item, width: usize, expanded: bool, tz: &TimeZone) -> Vec<Line> {
    call_laid(item, width, expanded, tz, Mode::Chip).lines
}

pub fn call_laid(item: &Item, width: usize, expanded: bool, tz: &TimeZone, mode: Mode) -> Laid {
    let laid = item_laid(item, width.saturating_sub(2).max(1), expanded, tz, mode);
    Laid {
        lines: indented(laid.lines, 2),
        images: laid.images,
    }
}

/// The header of a run of tool calls: `▸ 14 tool calls · Bash ×11 · Write ×2 · Read ×1`, with a
/// `◌` after the marker while a call of a closed run is running (drawn as a spinner).
pub fn run_lines(tools: &[Item], open: bool, width: usize) -> Vec<Line> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for tool in tools {
        if let Item::Tool { name, .. } = tool {
            match counts.iter_mut().find(|c| c.0 == name.as_str()) {
                Some(c) => c.1 += 1,
                None => counts.push((name, 1)),
            }
        }
    }
    let running = !open
        && tools.iter().any(|t| {
            matches!(
                t,
                Item::Tool {
                    state: ToolState::Running,
                    ..
                }
            )
        });
    let mut text = format!("{} tool calls", tools.len());
    for (name, n) in counts {
        text.push_str(&format!(" · {name} ×{n}"));
    }
    let lead = INDENT + 2 + if running { 2 } else { 0 };
    let mut line = vec![
        Span::plain(" ".repeat(INDENT)),
        Span::new(if open { "▾ " } else { "▸ " }, muted()),
    ];
    if running {
        line.push(Span::new("◌ ", muted()));
    }
    line.push(Span::new(
        cut(&text, width.saturating_sub(lead).max(1)),
        tool_colour(),
    ));
    vec![line]
}

fn via_name(via: &claude_transcript::transcript::Via) -> &str {
    if via.mine {
        "this terminal"
    } else {
        via.by.as_deref().unwrap_or("another device")
    }
}

/// The item's lines at `width` columns less the indent; a prompt's rows are marked with
/// [`on_card`] and wrapped two cells short on each side.
fn body_lines(
    item: &Item,
    width: usize,
    expanded: bool,
    tz: &TimeZone,
    mode: Mode,
    slots: &mut Vec<RowImage>,
) -> Vec<Line> {
    let card_width = width.saturating_sub(INDENT).max(1);
    match item {
        Item::Prompt {
            at_ms,
            text,
            from,
            via,
            ..
        } => {
            let mut label = match from {
                Some(from) => speaker_tag(from),
                None => "You".to_string(),
            };
            if let Some(via) = via {
                label.push_str(&format!(" · from {}", via_name(via)));
            }
            let label_style = match from {
                Some(from) if from.kind != SpeakerKind::Lead => speaker_colour(from).bold(),
                _ => plain().bold(),
            };
            let mut out = vec![on_card(header(label, label_style, *at_ms, tz))];
            let text = text_without_images(text);
            if !text.trim().is_empty() {
                out.extend(
                    wrapped(&text, &plain(), card_width)
                        .into_iter()
                        .map(on_card),
                );
            }
            reserve(item, mode, &mut out, slots, on_card);
            out
        }
        Item::Reply {
            text, truncated, ..
        } => {
            let mut out = markdown_lines(text, width);
            if *truncated {
                out.push(vec![Span::new(TOOL_CUT, muted())]);
            }
            out
        }
        Item::Summary { text, .. } => {
            let mut out = markdown_lines(text, width);
            match out.last_mut() {
                Some(last) if line_width(last) + text_width(SUMMARY) <= width => {
                    last.push(Span::new(SUMMARY, muted()));
                }
                _ => out.push(vec![Span::new(SUMMARY.trim_start(), muted())]),
            }
            out
        }
        Item::Tool {
            name,
            target,
            input,
            output,
            state,
            truncated,
            ..
        } => {
            let word = match state {
                ToolState::Running => "running",
                ToolState::Ok => "",
                ToolState::Failed => "failed",
            };
            let fixed = 2 + text_width(name) + if word.is_empty() { 0 } else { 2 + word.len() };
            let room = width.saturating_sub(fixed + 2);
            let target = one_line(target);
            let mut mark = glyph(*state);
            if *state == ToolState::Ok {
                mark.style = tool_colour();
            }
            let mut line = vec![mark, Span::new(name.clone(), tool_colour().bold())];
            if !target.is_empty() && room > 0 {
                line.push(Span::plain(format!("  {}", cut(&target, room))));
            }
            if !word.is_empty() {
                let style = if *state == ToolState::Failed {
                    destructive()
                } else {
                    muted()
                };
                line.push(Span::new(format!("  {word}"), style));
            }
            let mut out = vec![line];
            reserve(item, mode, &mut out, slots, |l| l);
            if expanded {
                let inner = width.saturating_sub(2).max(1);
                if !input.is_empty() {
                    out.push(vec![Span::new("Input", muted().bold())]);
                    out.extend(indented(code_lines(input, inner, &code_style()), 2));
                }
                out.push(vec![Span::new("Output", muted().bold())]);
                match output {
                    None => {
                        let none = if *state == ToolState::Running {
                            "No result yet."
                        } else {
                            "No output."
                        };
                        out.push(vec![Span::new(none, muted())]);
                    }
                    Some(text) => {
                        let text = if text.is_empty() { "(empty)" } else { text };
                        let style = if *state == ToolState::Failed {
                            code_style().color(Color::var("--destructive"))
                        } else {
                            code_style()
                        };
                        out.extend(indented(code_lines(text, inner, &style), 2));
                    }
                }
                if *truncated {
                    out.push(vec![Span::new(TOOL_CUT, muted())]);
                }
            }
            out
        }
        Item::Agent {
            agent_type,
            description,
            background,
            report,
            state,
            ..
        } => {
            let (word, style) = match (state, background) {
                (ToolState::Failed, _) => ("failed", destructive()),
                (ToolState::Running, false) => ("running", muted()),
                (_, true) => ("background", muted()),
                (ToolState::Ok, false) => ("done", muted()),
            };
            let room = width
                .saturating_sub(text_width(agent_type) + 2 + 2 + word.len())
                .max(1);
            let mut out = vec![vec![
                Span::new(agent_type.clone(), agent_colour().bold()),
                Span::plain(format!("  {}", cut(&one_line(description), room))),
                Span::new(format!("  {word}"), style),
            ]];
            if let Some(report) = report.as_ref().filter(|_| expanded) {
                out.extend(markdown_lines(report, width));
            }
            out
        }
        Item::Report {
            from,
            summary,
            status,
            text,
            ..
        } => {
            let state = match status.as_str() {
                "completed" => ToolState::Ok,
                "failed" | "killed" => ToolState::Failed,
                _ => ToolState::Running,
            };
            let mut line = Vec::new();
            if let Some(from) = from {
                line.push(Span::new(
                    format!("{} ", speaker_tag(from)),
                    speaker_colour(from).bold(),
                ));
            }
            line.push(glyph(state));
            let summary_style = if from.is_some() {
                plain()
            } else {
                notice_colour()
            };
            line.push(Span::new(one_line(summary), summary_style));
            let mut out = wrapped_line(line, width);
            if let Some(text) = text.as_ref().filter(|_| expanded) {
                out.extend(markdown_lines(text, width));
            }
            out
        }
        Item::Question {
            questions,
            state,
            answers,
            by,
            result,
            sent,
            ..
        } => {
            let mut out = question_lines(questions, answers.as_ref(), width);
            let (word, style) = match state {
                QuestionState::Open => ("answering below".to_string(), warning()),
                QuestionState::Answered | QuestionState::Done => ("Answered".to_string(), plain()),
                QuestionState::AnsweredInTerminal => ("Answered in terminal".to_string(), plain()),
                QuestionState::Aborted => ("Dismissed".to_string(), muted()),
                QuestionState::Gone => ("Withdrawn".to_string(), muted()),
                QuestionState::Waiting => ("Asked".to_string(), muted()),
            };
            let mut word = word;
            if let Some(by) = by.as_deref().filter(|_| *state == QuestionState::Answered) {
                word.push_str(&format!(" · from {by}"));
            }
            out.extend(wrapped(&word, &style, width));
            if let Some(result) = result
                .as_deref()
                .filter(|r| answers.is_none() && !r.is_empty())
            {
                out.extend(wrapped(result, &muted(), width));
            }
            if let Some(sent) = sent {
                let style = match sent {
                    Sent::Refused { .. } => destructive(),
                    _ => muted(),
                };
                out.extend(wrapped(&sent_text(sent), &style, width));
            }
            out
        }
        Item::Notice { text, .. } => wrapped(text, &muted(), width),
        Item::Slash {
            text, at_ms, via, ..
        } => {
            let by = via
                .as_ref()
                .map(|v| format!(" · from {}", via_name(v)))
                .unwrap_or_default();
            wrapped(
                &format!("/ {text}  {}{by}", clock(*at_ms, tz)),
                &muted(),
                width,
            )
        }
        Item::Command {
            action,
            text,
            slash,
            state,
            reason,
            by,
            mine,
            at_ms,
            ..
        } => {
            let from = if *mine {
                "this terminal"
            } else {
                by.as_deref().unwrap_or("another device")
            };
            let mut status = command_state(*state, action).to_string();
            if let Some(reason) = reason
                .as_deref()
                .filter(|_| matches!(state, CommandState::Refused | CommandState::Lost))
            {
                status.push_str(&format!(" · {}", reason_text(reason)));
            }
            let status_style = match state {
                CommandState::Refused | CommandState::Lost => destructive(),
                _ => muted(),
            };
            let mut out = Vec::new();
            match (slash.as_deref(), *action) {
                (Some(slash), _) => out.extend(wrapped(
                    &format!("/ {slash}  {}", clock(*at_ms, tz)),
                    &muted(),
                    width,
                )),
                (None, "abort") => out.extend(wrapped(
                    &format!("Stop requested from {from}"),
                    &plain(),
                    width,
                )),
                (None, "stop") => out.extend(wrapped(
                    &format!("End requested from {from}"),
                    &plain(),
                    width,
                )),
                (None, "set_model") => out.extend(wrapped(
                    &format!(
                        "Switch to {} requested from {from}",
                        text.as_deref().unwrap_or_default()
                    ),
                    &plain(),
                    width,
                )),
                (None, action) => {
                    let label = if action == "note" {
                        format!("Note from {from}")
                    } else {
                        format!("Prompt from {from}")
                    };
                    out.push(on_card(header(label, plain().bold(), *at_ms, tz)));
                    if let Some(text) = text {
                        let text = images::command_text(text);
                        out.extend(
                            wrapped(&text, &plain(), card_width)
                                .into_iter()
                                .map(on_card),
                        );
                    }
                }
            }
            out.extend(wrapped(&status, &status_style, width));
            out
        }
    }
}

/// A line of spans, wrapped.
fn wrapped_line(spans: Line, width: usize) -> Vec<Line> {
    let mut rich = Rich::default();
    for s in &spans {
        rich.push(&s.text, &s.style);
    }
    wrap(&rich, width, false)
}

#[cfg(test)]
mod tests {
    use claude_transcript::transcript::Via;

    use super::*;

    fn text_of(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect()
    }

    fn reply(text: &str) -> Item {
        Item::Reply {
            id: "r".into(),
            at_ms: 0,
            text: text.into(),
            truncated: false,
        }
    }

    #[test]
    fn a_summary_ends_in_its_label() {
        let summary = |text: &str, width| {
            let item = Item::Summary {
                id: "s".into(),
                at_ms: 0,
                text: text.into(),
            };
            text_of(&item_lines(&item, width, false, &utc()))
        };
        assert_eq!(summary("It builds.", 40), [" It builds. · summary"]);
        assert_eq!(summary("It builds.", 13), [" It builds.", " · summary"]);
    }

    fn is_filled(line: &Line) -> bool {
        line.iter()
            .all(|s| s.style.background == Some(Color::var("--card")))
    }

    fn utc() -> TimeZone {
        TimeZone::UTC
    }

    fn tool(state: ToolState, output: Option<&str>) -> Item {
        Item::Tool {
            id: "t1".into(),
            at_ms: 0,
            name: "Read".into(),
            target: "src/main.rs".into(),
            input: "{\n  \"file_path\": \"/a\"\n}".into(),
            output: output.map(str::to_string),
            state,
            truncated: false,
            images: vec![],
        }
    }

    #[test]
    fn wrapping_breaks_at_spaces_and_keeps_every_word() {
        let lines = text_of(&wrapped("one two three four", &plain(), 9));
        assert_eq!(lines, ["one two", "three", "four"]);
        assert_eq!(text_of(&wrapped("a\n\nb", &plain(), 9)), ["a", "", "b"]);
    }

    #[test]
    fn long_words_break_at_the_width() {
        let lines = text_of(&wrapped("abcdefghij kl", &plain(), 4));
        assert_eq!(lines, ["abcd", "efgh", "ij", "kl"]);
        assert_eq!(lines.concat().replace(' ', ""), "abcdefghijkl");
    }

    #[test]
    fn wide_glyphs_count_two_columns() {
        let lines = wrapped("日本語のテキスト", &plain(), 5);
        let text = text_of(&lines);
        assert_eq!(text, ["日本", "語の", "テキ", "スト"]);
        assert!(lines.iter().all(|l| line_width(l) <= 5));
        // A glyph wider than the line still gets one.
        assert_eq!(text_of(&wrapped("日a", &plain(), 1)), ["日", "a"]);
    }

    #[test]
    fn styles_follow_the_text_across_a_wrap() {
        let mut rich = Rich::default();
        rich.push("ab ", &plain());
        rich.push("cd", &plain().bold());
        let lines = wrap(&rich, 4, false);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1], vec![Span::new("cd", plain().bold())]);
    }

    #[test]
    fn a_reply_is_markdown_indented_to_the_prompts_text() {
        let lines = item_lines(&reply("# Title\n\nsome **bold** words"), 40, false, &utc());
        assert_eq!(text_of(&lines), [" Title", " ", " some bold words"]);
        assert!(lines[0][1].style.bold, "{:?}", lines[0]);
        assert!(lines[2].iter().any(|s| s.style.bold && s.text == "bold"));
        assert!(!lines.iter().any(is_card));
    }

    #[test]
    fn a_reply_with_a_list_and_code_has_no_line_wider_than_the_width() {
        let text = "# Title is quite long here\n\n- item with `inline code` and a veryveryverylongword\n\n> quote text goes on\n\n```\ncode code code code\n```";
        for width in [8, 9, 17, 40] {
            for line in item_lines(&reply(text), width, false, &utc()) {
                // A row may run past the width by the whitespace it breaks after.
                let shown = text_of(&[line]).remove(0);
                assert!(
                    shown.trim_end().width() <= width.max(INDENT + 1),
                    "{width}: {shown:?}"
                );
            }
        }
    }

    #[test]
    fn a_prompt_is_a_card_with_a_fill_row_above_and_below() {
        let item = Item::Prompt {
            id: "p".into(),
            at_ms: 3_600_000 * 13 + 60_000 * 5,
            text: "hello there".into(),
            from: None,
            via: Some(Via {
                by: Some("phone".into()),
                mine: false,
            }),
        };
        let lines = item_lines(&item, 40, false, &utc());
        let text = text_of(&lines);
        assert_eq!(text.len(), 4);
        assert_eq!(text[0], " ".repeat(40));
        assert_eq!(text[1].trim_end(), " You · from phone  13:05");
        assert_eq!(text[2].trim_end(), " hello there");
        assert_eq!(text[3], " ".repeat(40));
        assert!(lines.iter().all(is_filled), "{lines:?}");
        assert!(lines.iter().all(|l| line_width(l) == 40));
        let you = lines[1].iter().find(|s| s.text.starts_with("You")).unwrap();
        assert!(you.style.bold);
        let time = lines[1].iter().find(|s| s.text.contains("13:05")).unwrap();
        assert_eq!(time.style.color, muted().color);
    }

    #[test]
    fn own_prompts_and_slashes_say_from_this_terminal() {
        let via = |mine, by: Option<&str>| {
            Some(Via {
                by: by.map(Into::into),
                mine,
            })
        };
        let prompt = |via| Item::Prompt {
            id: "p".into(),
            at_ms: 0,
            text: "hi".into(),
            from: None,
            via,
        };
        let slash = |via| Item::Slash {
            id: "s".into(),
            at_ms: 0,
            line: "/compact".into(),
            text: "compact".into(),
            via,
        };
        let head = |item: &Item| text_of(&item_lines(item, 60, false, &utc()));
        assert!(head(&prompt(via(true, Some("tui@box"))))[1].contains("You · from this terminal"));
        assert!(head(&prompt(via(false, Some("phone"))))[1].contains("from phone"));
        assert!(head(&prompt(via(false, None)))[1].contains("from another device"));
        assert!(head(&slash(via(true, Some("tui@box"))))[0].contains("from this terminal"));
        assert!(head(&slash(via(false, Some("phone"))))[0].contains("from phone"));
        assert!(head(&slash(via(false, None)))[0].contains("from another device"));
    }

    #[test]
    fn an_unanswered_question_shows_its_result_but_an_answered_one_does_not() {
        let item = |answers: Option<std::collections::BTreeMap<String, String>>| Item::Question {
            id: "q".into(),
            at_ms: 0,
            agent_id: None,
            questions: Vec::new(),
            state: QuestionState::Aborted,
            answers,
            by: None,
            result: Some("User declined".into()),
            sent: None,
        };
        assert_eq!(
            text_of(&item_lines(&item(None), 60, false, &utc())),
            [" Dismissed", " User declined"]
        );
        let with = item(Some([("Q?".to_string(), "A".to_string())].into()));
        let text = text_of(&item_lines(&with, 60, false, &utc()));
        assert!(
            !text.iter().any(|l| l.contains("User declined")),
            "{text:?}"
        );
    }

    #[test]
    fn a_prompt_from_an_agent_names_it() {
        let item = Item::Prompt {
            id: "p".into(),
            at_ms: 0,
            text: "do it".into(),
            from: Some(Speaker {
                kind: SpeakerKind::Agent,
                agent_id: Some("a1".into()),
                agent_type: Some("coder".into()),
                description: Some("Build".into()),
                name: None,
            }),
            via: None,
        };
        // Closed, it is its header row alone; open, the card with the text under it.
        let closed = text_of(&item_lines(&item, 40, false, &utc()));
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].trim_end(), " coder · Build  00:00");
        let open = text_of(&item_lines(&item, 40, true, &utc()));
        assert_eq!(open[1].trim_end(), " coder · Build  00:00");
        assert!(open.iter().any(|l| l.contains("do it")), "{open:?}");
    }

    #[test]
    fn a_prompt_from_a_session_is_headed_by_its_name_alone() {
        let item = Item::Prompt {
            id: "p".into(),
            at_ms: 0,
            text: "do it".into(),
            from: Some(Speaker {
                kind: SpeakerKind::Session,
                agent_id: None,
                agent_type: None,
                description: None,
                name: Some("peer-a".into()),
            }),
            via: None,
        };
        let closed = item_lines(&item, 40, false, &utc());
        assert_eq!(text_of(&closed).len(), 1);
        assert_eq!(text_of(&closed)[0].trim_end(), " peer-a  00:00");
        let open = text_of(&item_lines(&item, 40, true, &utc()));
        assert_eq!(open[1].trim_end(), " peer-a  00:00");
        assert!(open.iter().any(|l| l.contains("do it")), "{open:?}");
        assert_eq!(colour_of(&closed, "peer-a"), Some(Color::var("--chart-4")),);
    }

    #[test]
    fn a_run_says_how_many_calls_of_what() {
        let call = |id: &str, name: &str, state| Item::Tool {
            id: id.into(),
            at_ms: 0,
            name: name.into(),
            target: String::new(),
            input: String::new(),
            output: None,
            state,
            truncated: false,
            images: vec![],
        };
        let tools = vec![
            call("a", "Bash", ToolState::Ok),
            call("b", "Write", ToolState::Ok),
            call("c", "Bash", ToolState::Running),
        ];
        assert_eq!(
            text_of(&run_lines(&tools, true, 80))[0],
            " ▾ 3 tool calls · Bash ×2 · Write ×1"
        );
        assert_eq!(
            text_of(&run_lines(&tools, false, 80))[0],
            " ▸ ◌ 3 tool calls · Bash ×2 · Write ×1"
        );
        assert!(text_of(&run_lines(&tools, false, 20))[0].ends_with('…'));
    }

    #[test]
    fn a_tool_is_one_line_until_expanded() {
        let item = tool(ToolState::Ok, Some("fn main() {}"));
        assert_eq!(
            text_of(&item_lines(&item, 40, false, &utc())),
            [" ✓ Read  src/main.rs"]
        );
        let open = text_of(&item_lines(&item, 40, true, &utc()));
        assert_eq!(open[0], " ✓ Read  src/main.rs");
        assert!(open.contains(&" Input".to_string()));
        assert!(open.contains(&" Output".to_string()));
        assert!(open.iter().any(|l| l.trim_end() == "   fn main() {}"));
        let none = text_of(&item_lines(
            &tool(ToolState::Running, None),
            40,
            true,
            &utc(),
        ));
        assert_eq!(none[0], " ◌ Read  src/main.rs  running");
        assert!(none.contains(&" No result yet.".to_string()));
        let empty = text_of(&item_lines(
            &tool(ToolState::Ok, Some("")),
            40,
            true,
            &utc(),
        ));
        assert!(empty.iter().any(|l| l.contains("(empty)")));
    }

    #[test]
    fn a_failed_tool_is_marked_and_cuts_its_target_to_fit() {
        let item = tool(ToolState::Failed, Some("boom"));
        let lines = item_lines(&item, 40, false, &utc());
        assert_eq!(text_of(&lines), [" ✗ Read  src/main.rs  failed"]);
        assert_eq!(lines[0][1].style, destructive());
        let narrow = text_of(&item_lines(&item, 22, false, &utc()));
        assert_eq!(narrow, [" ✗ Read  src/…  failed"]);
        assert_eq!(line_width(&item_lines(&item, 22, false, &utc())[0]), 22);
    }

    #[test]
    fn an_agent_call_and_its_report() {
        let item = Item::Agent {
            id: "a".into(),
            at_ms: 0,
            agent_type: "Explore".into(),
            description: "Find it".into(),
            agent_id: Some("a1".into()),
            background: false,
            report: Some("**Found** it".into()),
            state: ToolState::Ok,
        };
        assert_eq!(
            text_of(&item_lines(&item, 40, false, &utc())),
            [" Explore  Find it  done"]
        );
        assert_eq!(
            text_of(&item_lines(&item, 40, true, &utc())),
            [" Explore  Find it  done", " Found it"]
        );
    }

    #[test]
    fn an_open_question_is_in_warning_colour() {
        let item = Item::Question {
            id: "q".into(),
            at_ms: 0,
            agent_id: None,
            questions: vec![Question {
                question: "Which?".into(),
                header: "Pick".into(),
                options: vec![claude_hub::protocol::QuestionOption {
                    label: "A".into(),
                    description: Some("first".into()),
                    preview: None,
                }],
                multi_select: false,
                extra: Default::default(),
            }],
            state: QuestionState::Open,
            answers: None,
            by: None,
            result: None,
            sent: None,
        };
        let lines = item_lines(&item, 60, false, &utc());
        assert_eq!(
            text_of(&lines),
            [" Pick", " Which?", " • A — first", " answering below"]
        );
        assert_eq!(lines[3][1].style, warning());
    }

    #[test]
    fn a_settled_question_shows_each_answer_who_gave_it_and_the_sent_line() {
        let question = |text: &str| Question {
            question: text.into(),
            header: String::new(),
            options: Vec::new(),
            multi_select: false,
            extra: Default::default(),
        };
        let item = Item::Question {
            id: "q".into(),
            at_ms: 0,
            agent_id: None,
            questions: vec![question("Colour?"), question("Size?")],
            state: QuestionState::Answered,
            answers: Some(
                [
                    ("Colour?".to_string(), "Red".to_string()),
                    ("Size?".to_string(), "S, M".to_string()),
                ]
                .into(),
            ),
            by: Some("phone".into()),
            result: None,
            sent: Some(Sent::Accepted),
        };
        assert_eq!(
            text_of(&item_lines(&item, 60, false, &utc())),
            [
                " Colour?",
                " → Red",
                " Size?",
                " → S, M",
                " Answered · from phone",
                " Sent"
            ]
        );
    }

    #[test]
    fn the_sent_line_is_worded_as_the_app_words_it() {
        assert_eq!(sent_text(&Sent::Sending), "Sending…");
        assert_eq!(
            sent_text(&Sent::Refused {
                reason: "stale".into()
            }),
            "Not sent · answered in terminal"
        );
        assert_eq!(
            sent_text(&Sent::Refused {
                reason: "unknown_question".into()
            }),
            "Refused · unknown_question"
        );
    }

    #[test]
    fn a_command_with_images_shows_their_count_not_their_lines() {
        let item = Item::Command {
            id: "c".into(),
            at_ms: 0,
            action: "prompt",
            text: Some("go\n[Image: /run/a-1.png]\n[Image: /run/a-2.png]".into()),
            slash: None,
            state: CommandState::Done,
            reason: None,
            by: None,
            mine: true,
            updated_ms: 0,
        };
        let text = text_of(&item_lines(&item, 60, false, &utc())).join("\n");
        assert!(text.contains("go · 2 images"), "{text}");
        assert!(!text.contains("[Image:"), "{text}");
    }

    #[test]
    fn a_command_shows_its_state_and_reason() {
        let item = Item::Command {
            id: "c".into(),
            at_ms: 0,
            action: "prompt",
            text: Some("go".into()),
            slash: None,
            state: CommandState::Refused,
            reason: Some("session_ended".into()),
            by: Some("phone".into()),
            mine: false,
            updated_ms: 0,
        };
        let lines = item_lines(&item, 60, false, &utc());
        let text: Vec<String> = text_of(&lines)
            .into_iter()
            .map(|l| l.trim_end().to_string())
            .collect();
        assert_eq!(
            text,
            [
                "",
                " Prompt from phone  00:00",
                " go",
                "",
                " Refused · the session has ended"
            ]
        );
        assert!(lines[..4].iter().all(is_filled));
        assert!(!is_filled(&lines[4]));
    }

    fn colour_of(lines: &[Line], text: &str) -> Option<Color> {
        lines
            .iter()
            .flatten()
            .find(|s| s.text.contains(text))
            .unwrap_or_else(|| panic!("no span with {text:?} in {lines:?}"))
            .style
            .color
            .clone()
    }

    fn agent_speaker() -> Speaker {
        Speaker {
            kind: SpeakerKind::Agent,
            agent_id: Some("a1".into()),
            agent_type: Some("worker".into()),
            description: Some("Build".into()),
            name: None,
        }
    }

    #[test]
    fn each_kind_of_row_has_its_own_colour() {
        let w = 60;
        let tool_item = tool(ToolState::Ok, None);
        let tool_colour = colour_of(&item_lines(&tool_item, w, false, &utc()), "Read");
        assert_eq!(tool_colour, Some(Color::var("--chart-2")));
        let run = run_lines(&[tool_item], false, w);
        assert_eq!(colour_of(&run, "1 tool calls"), tool_colour);

        let from_agent = Item::Report {
            id: "r".into(),
            at_ms: 0,
            from: Some(agent_speaker()),
            agent_id: Some("a1".into()),
            summary: "Agent is waiting".into(),
            status: "completed".into(),
            text: None,
        };
        let report = item_lines(&from_agent, w, false, &utc());
        let agent_colour = colour_of(&report, "worker · Build");
        assert_eq!(agent_colour, Some(Color::var("--chart-5")));
        assert!(
            report[0]
                .iter()
                .any(|s| s.text.contains("worker") && s.style.bold)
        );
        assert_eq!(colour_of(&report, "Agent is waiting"), None);

        let card = Item::Prompt {
            id: "p".into(),
            at_ms: 0,
            text: "do it".into(),
            from: Some(agent_speaker()),
            via: None,
        };
        assert_eq!(
            colour_of(&item_lines(&card, w, false, &utc()), "worker"),
            agent_colour
        );
        assert_eq!(
            colour_of(&item_lines(&card, w, true, &utc()), "worker"),
            agent_colour
        );
        let call = Item::Agent {
            id: "a".into(),
            at_ms: 0,
            agent_type: "Explore".into(),
            description: "Find it".into(),
            agent_id: None,
            background: false,
            report: None,
            state: ToolState::Ok,
        };
        assert_eq!(
            colour_of(&item_lines(&call, w, false, &utc()), "Explore"),
            agent_colour
        );

        let background = Item::Report {
            id: "b".into(),
            at_ms: 0,
            from: None,
            agent_id: None,
            summary: "Background command done".into(),
            status: "completed".into(),
            text: None,
        };
        let notice_colour = colour_of(
            &item_lines(&background, w, false, &utc()),
            "Background command",
        );
        assert_eq!(notice_colour, Some(Color::var("--chart-3")));

        let reply_colour = colour_of(&item_lines(&reply("hi"), w, false, &utc()), "hi");
        assert_eq!(reply_colour, None);
        let all = [tool_colour, agent_colour, notice_colour, reply_colour];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }
}
