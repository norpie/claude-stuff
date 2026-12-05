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
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::Color;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ui::clock;

pub type Line = Vec<Span>;

const TOOL_CUT: &str = "Cut at 8,000 characters";

fn plain() -> SpanStyle {
    SpanStyle::default()
}

fn primary() -> SpanStyle {
    plain().color(Color::var("--primary"))
}

fn muted() -> SpanStyle {
    plain().color(Color::var("--muted-foreground"))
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

    fn append(&mut self, other: &Rich) {
        for (c, i) in &other.cells {
            let at = self.style_index(&other.styles[*i]);
            self.cells.push((*c, at));
        }
    }

    fn is_empty(&self) -> bool {
        self.cells.is_empty()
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

/// Markdown as styled lines: headings bold (the first two levels in `--primary`), paragraphs
/// wrapped with bold, italic, struck and code spans, code blocks on `--muted`, lists with a hanging
/// indent, task boxes, quotes behind `│ `, rules, tables as cells joined by ` │ `, links
/// underlined and raw HTML as text.
pub fn markdown_lines(text: &str, width: usize) -> Vec<Line> {
    let mut md = Markdown::new(width.max(1));
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(text, options) {
        md.event(event);
    }
    md.finish()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mod {
    Bold,
    Italic,
    Strike,
    Link,
    Heading(u8),
}

enum Ctx {
    Quote,
    Item {
        marker: Option<String>,
        indent: usize,
    },
}

struct Markdown {
    width: usize,
    out: Vec<Line>,
    ctx: Vec<Ctx>,
    mods: Vec<Mod>,
    /// Open lists: the next number of an ordered one.
    lists: Vec<Option<u64>>,
    inline: Rich,
    code: Option<String>,
    table: Option<Vec<Vec<Rich>>>,
    row: Vec<Rich>,
    in_head: bool,
}

impl Markdown {
    fn new(width: usize) -> Markdown {
        Markdown {
            width,
            out: Vec::new(),
            ctx: Vec::new(),
            mods: Vec::new(),
            lists: Vec::new(),
            inline: Rich::default(),
            code: None,
            table: None,
            row: Vec::new(),
            in_head: false,
        }
    }

    fn style(&self) -> SpanStyle {
        let mut style = plain();
        for m in &self.mods {
            style = match m {
                Mod::Bold => style.bold(),
                Mod::Italic => style.italic(),
                Mod::Strike => style.strikethrough(),
                Mod::Link => style.underline(),
                Mod::Heading(level) => {
                    let style = style.bold();
                    if *level <= 2 {
                        style.color(Color::var("--primary"))
                    } else {
                        style
                    }
                }
            };
        }
        if self.in_head {
            style = style.bold();
        }
        style
    }

    fn prefix_width(&self) -> usize {
        self.ctx
            .iter()
            .map(|c| match c {
                Ctx::Quote => 2,
                Ctx::Item { indent, .. } => *indent,
            })
            .sum()
    }

    fn avail(&self) -> usize {
        self.width.saturating_sub(self.prefix_width()).max(1)
    }

    fn marker_pending(&self) -> bool {
        self.ctx.iter().any(|c| {
            matches!(
                c,
                Ctx::Item {
                    marker: Some(_),
                    ..
                }
            )
        })
    }

    fn emit(&mut self, lines: Vec<Line>) {
        for line in lines {
            let mut full: Line = Vec::new();
            for c in &mut self.ctx {
                match c {
                    Ctx::Quote => full.push(Span::new("│ ", muted())),
                    Ctx::Item { marker, indent } => match marker.take() {
                        Some(m) => full.push(Span::plain(m)),
                        None => full.push(Span::plain(" ".repeat(*indent))),
                    },
                }
            }
            full.extend(line);
            self.out.push(full);
        }
    }

    fn blank(&mut self) {
        let line: Line = self
            .ctx
            .iter()
            .filter(|c| matches!(c, Ctx::Quote))
            .map(|_| Span::new("│ ", muted()))
            .collect();
        self.out.push(line);
    }

    /// A blank line before a block, unless it starts the output, an item or follows a blank.
    fn gap(&mut self) {
        let last_blank = self
            .out
            .last()
            .is_none_or(|l| l.iter().all(|s| s.text.trim().is_empty() || s.text == "│ "));
        if !last_blank && !self.marker_pending() {
            self.blank();
        }
    }

    fn flush(&mut self) {
        if self.inline.is_empty() {
            return;
        }
        let rich = std::mem::take(&mut self.inline);
        let lines = wrap(&rich, self.avail(), false);
        self.emit(lines);
    }

    fn text(&mut self, text: &str) {
        if let Some(code) = &mut self.code {
            code.push_str(text);
        } else {
            let style = self.style();
            self.inline.push(text, &style);
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => self.text(&t),
            Event::Code(t) => {
                let style = self.style().background(Color::var("--muted"));
                self.inline.push(&t, &style);
            }
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.flush();
                self.gap();
                let line = vec![Span::new("─".repeat(self.avail()), muted())];
                self.emit(vec![line]);
            }
            Event::TaskListMarker(done) => self.text(if done { "☑ " } else { "☐ " }),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.flush();
                self.gap();
            }
            Tag::Heading { level, .. } => {
                self.flush();
                self.gap();
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                self.mods.push(Mod::Heading(level));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.gap();
                self.ctx.push(Ctx::Quote);
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.gap();
                self.code = Some(String::new());
            }
            Tag::List(first) => {
                self.flush();
                if !self.ctx.iter().any(|c| matches!(c, Ctx::Item { .. })) {
                    self.gap();
                }
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => "• ".to_string(),
                };
                let indent = text_width(&marker);
                self.ctx.push(Ctx::Item {
                    marker: Some(marker),
                    indent,
                });
            }
            Tag::Table(_) => {
                self.flush();
                self.gap();
                self.table = Some(Vec::new());
            }
            Tag::TableHead => {
                self.in_head = true;
                self.row.clear();
            }
            Tag::TableRow => self.row.clear(),
            Tag::TableCell => self.inline = Rich::default(),
            Tag::Emphasis => self.mods.push(Mod::Italic),
            Tag::Strong => self.mods.push(Mod::Bold),
            Tag::Strikethrough => self.mods.push(Mod::Strike),
            Tag::Link { .. } | Tag::Image { .. } => self.mods.push(Mod::Link),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.mods.pop();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.ctx.pop();
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                let lines = code_lines(&code, self.avail(), &code_style());
                self.emit(lines);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                // An empty item still shows its marker.
                if matches!(
                    self.ctx.last(),
                    Some(Ctx::Item {
                        marker: Some(_),
                        ..
                    })
                ) {
                    self.emit(vec![Vec::new()]);
                }
                self.ctx.pop();
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inline);
                self.row.push(cell);
            }
            TagEnd::TableHead => {
                self.in_head = false;
                self.finish_row();
            }
            TagEnd::TableRow => self.finish_row(),
            TagEnd::Table => {
                let rows = self.table.take().unwrap_or_default();
                for row in rows {
                    let mut joined = Rich::default();
                    for (n, cell) in row.iter().enumerate() {
                        if n > 0 {
                            joined.push(" │ ", &muted());
                        }
                        joined.append(cell);
                    }
                    let lines = wrap(&joined, self.avail(), false);
                    self.emit(lines);
                }
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Link
            | TagEnd::Image => {
                self.mods.pop();
            }
            _ => {}
        }
    }

    fn finish_row(&mut self) {
        let row = std::mem::take(&mut self.row);
        if let Some(table) = &mut self.table {
            table.push(row);
        }
    }

    fn finish(mut self) -> Vec<Line> {
        self.flush();
        while self
            .out
            .last()
            .is_some_and(|l| l.iter().all(|s| s.text.trim().is_empty() || s.text == "│ "))
        {
            self.out.pop();
        }
        self.out
    }
}

fn speaker_tag(from: &Speaker) -> String {
    match from.kind {
        SpeakerKind::Lead => "lead".to_string(),
        SpeakerKind::Agent => {
            let kind = from.agent_type.as_deref().unwrap_or("agent");
            match from.description.as_deref() {
                Some(d) => format!("{kind}  {d}"),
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
        "reload" => "the session's mod reloaded",
        "hub_restarted" => "the hub restarted",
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

/// One item as lines at `width` columns. `expanded` opens a tool call's input and output.
pub fn item_lines(item: &Item, width: usize, expanded: bool, tz: &TimeZone) -> Vec<Line> {
    let width = width.max(1);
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
                label.push_str(&format!(
                    " · from {}",
                    via.by.as_deref().unwrap_or("another device")
                ));
            }
            let mut out = vec![header(label, plain().bold(), *at_ms, tz)];
            out.extend(wrapped(text, &primary(), width));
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
            let mut line = vec![glyph(*state), Span::new(name.clone(), plain().bold())];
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
                Span::new(agent_type.clone(), plain().bold()),
                Span::plain(format!("  {}", cut(&one_line(description), room))),
                Span::new(format!("  {word}"), style),
            ]];
            if let Some(report) = report {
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
                line.push(Span::new(format!("{} ", speaker_tag(from)), plain().bold()));
            }
            line.push(glyph(state));
            line.push(Span::plain(one_line(summary)));
            let mut out = wrapped_line(line, width);
            if let Some(text) = text {
                out.extend(markdown_lines(text, width));
            }
            out
        }
        Item::Question {
            questions,
            state,
            answers,
            by,
            sent,
            ..
        } => {
            let mut out = question_lines(questions, answers.as_ref(), width);
            let (word, style) = match state {
                QuestionState::Open => ("Open: Enter to answer".to_string(), warning()),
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
                .map(|v| format!(" · from {}", v.by.as_deref().unwrap_or("another device")))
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
                (None, action) => {
                    let label = if action == "note" {
                        format!("Note from {from}")
                    } else {
                        format!("Prompt from {from}")
                    };
                    out.push(header(label, plain().bold(), *at_ms, tz));
                    if let Some(text) = text {
                        out.extend(wrapped(text, &plain(), width));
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

    fn md(text: &str, width: usize) -> Vec<String> {
        text_of(&markdown_lines(text, width))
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
    fn headings_are_bold_and_the_first_levels_primary() {
        let lines = markdown_lines("# One\n\n### Three", 20);
        assert_eq!(text_of(&lines), ["One", "", "Three"]);
        assert_eq!(lines[0][0].style, primary().bold());
        assert_eq!(lines[2][0].style, plain().bold());
    }

    #[test]
    fn paragraphs_wrap_with_inline_styles() {
        let lines = markdown_lines(
            "some **bold** and _it_ ~~gone~~ `code` [link](http://x)",
            80,
        );
        assert_eq!(text_of(&lines), ["some bold and it gone code link"]);
        let styles: Vec<&SpanStyle> = lines[0].iter().map(|s| &s.style).collect();
        assert!(styles.iter().any(|s| s.bold));
        assert!(styles.iter().any(|s| s.italic));
        assert!(styles.iter().any(|s| s.strikethrough));
        assert!(styles.iter().any(|s| s.underline));
        assert!(styles.iter().any(|s| s.background.is_some()));
        assert_eq!(
            md("one two three four five six", 10),
            ["one two", "three four", "five six"]
        );
    }

    #[test]
    fn code_blocks_are_wrapped_hard_and_padded() {
        let lines = markdown_lines("```rust\nlet  x = 1234567;\n```", 8);
        assert_eq!(text_of(&lines), ["let  x =", " 1234567", ";       "]);
        assert!(lines.iter().flatten().all(|s| s.style.background.is_some()));
    }

    #[test]
    fn lists_have_a_hanging_indent() {
        assert_eq!(
            md("- one two three\n- four\n\n1. a\n2. b", 10),
            ["• one two", "  three", "• four", "", "1. a", "2. b"]
        );
        assert_eq!(
            md("- a\n  - b\n  - c\n- d", 20),
            ["• a", "  • b", "  • c", "• d"]
        );
    }

    #[test]
    fn task_boxes_show_their_state() {
        assert_eq!(md("- [x] done\n- [ ] todo", 20), ["• ☑ done", "• ☐ todo"]);
    }

    #[test]
    fn quotes_sit_behind_a_bar() {
        assert_eq!(
            md("> quoted words that wrap\n>\n> second", 12),
            ["│ quoted", "│ words that", "│ wrap", "│ ", "│ second"]
        );
    }

    #[test]
    fn rules_tables_and_html() {
        assert_eq!(md("a\n\n---\n\nb", 5), ["a", "", "─────", "", "b"]);
        assert_eq!(
            md("| a | b |\n|---|---|\n| 1 | 2 |", 20),
            ["a │ b", "1 │ 2"]
        );
        assert_eq!(md("<b>raw</b>", 20), ["<b>raw</b>"]);
    }

    #[test]
    fn a_prompt_has_its_header_and_text_in_primary() {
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
        assert_eq!(text_of(&lines), ["You · from phone  13:05", "hello there"]);
        assert_eq!(lines[1][0].style, primary());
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
            }),
            via: None,
        };
        assert_eq!(
            text_of(&item_lines(&item, 40, false, &utc()))[0],
            "coder  Build  00:00"
        );
    }

    #[test]
    fn a_tool_is_one_line_until_expanded() {
        let item = tool(ToolState::Ok, Some("fn main() {}"));
        assert_eq!(
            text_of(&item_lines(&item, 40, false, &utc())),
            ["✓ Read  src/main.rs"]
        );
        let open = text_of(&item_lines(&item, 40, true, &utc()));
        assert_eq!(open[0], "✓ Read  src/main.rs");
        assert!(open.contains(&"Input".to_string()));
        assert!(open.contains(&"Output".to_string()));
        assert!(open.iter().any(|l| l.trim_end() == "  fn main() {}"));
        let none = text_of(&item_lines(
            &tool(ToolState::Running, None),
            40,
            true,
            &utc(),
        ));
        assert_eq!(none[0], "◌ Read  src/main.rs  running");
        assert!(none.contains(&"No result yet.".to_string()));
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
        assert_eq!(text_of(&lines), ["✗ Read  src/main.rs  failed"]);
        assert_eq!(lines[0][0].style, destructive());
        let narrow = text_of(&item_lines(&item, 22, false, &utc()));
        assert_eq!(narrow, ["✗ Read  src/m…  failed"]);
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
            ["Explore  Find it  done", "Found it"]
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
            ["Pick", "Which?", "• A — first", "Open: Enter to answer"]
        );
        assert_eq!(lines[3][0].style, warning());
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
                "Colour?",
                "→ Red",
                "Size?",
                "→ S, M",
                "Answered · from phone",
                "Sent"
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
        assert_eq!(
            text_of(&item_lines(&item, 60, false, &utc())),
            [
                "Prompt from phone  00:00",
                "go",
                "Refused · the session has ended"
            ]
        );
    }

    #[test]
    fn no_line_is_wider_than_the_width() {
        let text = "# Title is quite long here\n\n- item with `inline code` and a veryveryverylongword\n\n> quote text goes on\n\n| a | b b b |\n|--|--|\n| cccccccc | d |\n\n```\ncode code code code\n```";
        for width in [8, 9, 17, 40] {
            for line in markdown_lines(text, width) {
                assert!(
                    line_width(&line) <= width,
                    "{width}: {:?}",
                    text_of(&[line])
                );
            }
        }
    }
}
