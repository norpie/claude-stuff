//! Transcripts: the rows of each conversation (a session's main one and each agent's) as the hub
//! sends them, and the items the page shows for them: prompts and replies in full, one line per
//! tool call paired with its result, agent reports, questions, and short notices. Thinking is left
//! out.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use claude_hub::protocol::{
    Agent, Answers, Block, OpenQuestion, Question, QuestionOption, QuestionOutcome, Role, Row,
};
use serde::Serialize;
use serde_json::Value;

use crate::commands::CommandState;

/// The rows the hub keeps per conversation (`claude_hub::state::ROWS_PER_CONVERSATION`, which is
/// behind the library's `server` feature). A snapshot with this many has likely lost older ones.
const HUB_ROWS: usize = 200;
/// The rows the app keeps per conversation: live rows go on past the hub's cap.
pub const APP_ROWS: usize = 1000;
/// Where a tool's one-line summary is cut, in characters.
const TARGET_CHARS: usize = 120;

#[derive(Debug, Clone)]
enum Entry {
    Row(Row),
    /// Events the session's mod lost before sending them.
    Gap(u64),
}

#[derive(Debug, Clone, Default)]
pub struct Conversation {
    entries: VecDeque<Entry>,
    uuids: HashSet<String>,
    /// Older rows are missing: dropped by the hub or here.
    dropped: bool,
}

impl Conversation {
    /// Adds a row unless it is here already; returns whether it was added.
    pub fn push(&mut self, row: Row) -> bool {
        if !self.uuids.insert(row.uuid.clone()) {
            return false;
        }
        self.entries.push_back(Entry::Row(row));
        while self.entries.len() > APP_ROWS {
            if let Some(Entry::Row(old)) = self.entries.pop_front() {
                self.uuids.remove(&old.uuid);
            }
            self.dropped = true;
        }
        true
    }

    pub fn gap(&mut self, dropped: u64) {
        self.entries.push_back(Entry::Gap(dropped));
    }

    /// The conversation after a snapshot that holds `rows` for it. What the app already has stays
    /// when the snapshot overlaps it (the snapshot's newer rows are added); otherwise the snapshot's
    /// rows replace it.
    pub fn from_snapshot(old: Option<Conversation>, rows: Vec<Row>) -> Conversation {
        if let Some(mut old) = old
            && rows.iter().any(|r| old.uuids.contains(&r.uuid))
        {
            for row in rows {
                old.push(row);
            }
            return old;
        }
        let mut conversation = Conversation {
            dropped: rows.len() >= HUB_ROWS,
            ..Conversation::default()
        };
        for row in rows {
            conversation.push(row);
        }
        conversation
    }

    /// Whether the kept rows start after the conversation did: older ones were dropped, or the
    /// first are the mod's backfill (the mod was loaded into a running session).
    pub fn cut(&self) -> bool {
        self.dropped || matches!(self.entries.front(), Some(Entry::Row(r)) if r.door == "backfill")
    }

    pub fn first_ms(&self) -> Option<u64> {
        self.entries.iter().find_map(|e| match e {
            Entry::Row(r) => Some(r.at_ms),
            Entry::Gap(_) => None,
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// How a closed question ended, as the hub said last (a question can be closed twice: the last
/// word stands).
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub outcome: QuestionOutcome,
    pub answers: Option<Answers>,
    pub by: Option<String>,
}

/// Who sent a prompt that came as a command.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Via {
    pub by: Option<String>,
    /// This app.
    pub mine: bool,
}

/// This app's own answer to a question, and what the hub said to it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Sent {
    Sending,
    Accepted,
    Refused { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    /// No result yet.
    Running,
    Ok,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionState {
    /// Waiting for an answer; the app can answer it.
    Open,
    /// Answered by a client (`by` names it).
    Answered,
    AnsweredInTerminal,
    Aborted,
    /// Abandoned: the session ended or its mod stopped asking.
    Gone,
    /// The call is in the transcript but the hub hasn't opened it (yet, or it was settled before
    /// the app connected) and no result has come.
    Waiting,
    /// The call has its result, and the hub's account of it isn't known here.
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Prompt {
        id: String,
        at_ms: u64,
        text: String,
        /// The client that sent it as a command, when it came from one.
        #[serde(skip_serializing_if = "Option::is_none")]
        via: Option<Via>,
    },
    Reply {
        id: String,
        at_ms: u64,
        text: String,
        truncated: bool,
    },
    Tool {
        id: String,
        at_ms: u64,
        name: String,
        /// What it acted on, in one line (a command, a path, a pattern).
        target: String,
        /// The input as the expanded line shows it.
        input: String,
        output: Option<String>,
        state: ToolState,
        /// The output was cut by the mod.
        truncated: bool,
    },
    /// A call of the Agent tool: the agent it started, and the report when it ran in the
    /// foreground.
    Agent {
        id: String,
        at_ms: u64,
        agent_type: String,
        description: String,
        agent_id: Option<String>,
        background: bool,
        report: Option<String>,
        state: ToolState,
    },
    /// A background task's end (`<task-notification>`): an agent's report, or a command's.
    Report {
        id: String,
        at_ms: u64,
        agent_id: Option<String>,
        summary: String,
        status: String,
        text: Option<String>,
    },
    Question {
        id: String,
        at_ms: u64,
        agent_id: Option<String>,
        questions: Vec<Question>,
        state: QuestionState,
        answers: Option<Answers>,
        by: Option<String>,
        /// The call's result, as the model got it.
        result: Option<String>,
        sent: Option<Sent>,
    },
    Notice {
        id: String,
        at_ms: u64,
        text: String,
    },
    /// A command to the session (`prompt`, `abort`) or, in an agent's conversation, a note to it.
    Command {
        id: String,
        at_ms: u64,
        action: &'static str,
        text: Option<String>,
        state: CommandState,
        reason: Option<String>,
        /// The device that sent it.
        by: Option<String>,
        /// Sent by this app.
        mine: bool,
        updated_ms: u64,
    },
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Item::Prompt { id, .. }
            | Item::Reply { id, .. }
            | Item::Tool { id, .. }
            | Item::Agent { id, .. }
            | Item::Report { id, .. }
            | Item::Question { id, .. }
            | Item::Notice { id, .. }
            | Item::Command { id, .. } => id,
        }
    }

    pub fn at_ms(&self) -> u64 {
        match self {
            Item::Prompt { at_ms, .. }
            | Item::Reply { at_ms, .. }
            | Item::Tool { at_ms, .. }
            | Item::Agent { at_ms, .. }
            | Item::Report { at_ms, .. }
            | Item::Question { at_ms, .. }
            | Item::Notice { at_ms, .. }
            | Item::Command { at_ms, .. } => *at_ms,
        }
    }

    /// The Markdown the page shows rendered, if the item has any.
    pub fn markdown(&self) -> Option<&str> {
        match self {
            Item::Reply { text, .. } => Some(text),
            Item::Report { text, .. } => text.as_deref(),
            Item::Agent { report, .. } => report.as_deref(),
            _ => None,
        }
    }
}

/// What items are made from besides the rows.
pub struct Context<'a> {
    /// The session's working directory: paths under it are shown relative to it.
    pub cwd: &'a str,
    pub agents: &'a BTreeMap<String, Agent>,
    pub open: &'a BTreeMap<String, OpenQuestion>,
    pub settled: &'a BTreeMap<String, Settled>,
    pub sent: &'a BTreeMap<String, Sent>,
}

/// The items for one conversation. `agent_id` is the conversation's (None for the main one): open
/// questions of that conversation whose call isn't among the rows go at the end.
pub fn items(conversation: &Conversation, agent_id: Option<&str>, cx: &Context<'_>) -> Vec<Item> {
    let rows: Vec<&Row> = conversation
        .entries
        .iter()
        .filter_map(|e| match e {
            Entry::Row(r) => Some(r),
            Entry::Gap(_) => None,
        })
        .collect();
    // Results by call, and the agent each background Agent call started (from its notification).
    let mut results: HashMap<&str, (&str, bool, bool)> = HashMap::new();
    let mut task_of_call: HashMap<String, String> = HashMap::new();
    for row in &rows {
        for block in &row.blocks {
            match block {
                Block::ToolResult {
                    tool_use_id,
                    is_error,
                    text,
                    truncated,
                } => {
                    results.insert(tool_use_id, (text, *is_error, *truncated));
                }
                Block::Text { text, .. } if row.role == Role::User => {
                    if let Some(n) = Notification::parse(text)
                        && let (Some(call), Some(task)) = (n.tool_use_id, n.task_id)
                    {
                        task_of_call.insert(call, task);
                    }
                }
                _ => {}
            }
        }
    }

    let mut out = Vec::new();
    let mut calls = HashSet::new();
    let mut claimed: HashSet<String> = task_of_call.values().cloned().collect();
    let mut gaps = 0;
    let mut queued = HashSet::new();
    for entry in &conversation.entries {
        let row = match entry {
            Entry::Row(row) => row,
            Entry::Gap(dropped) => {
                gaps += 1;
                out.push(Item::Notice {
                    id: format!("gap:{gaps}"),
                    at_ms: out.last().map_or(0, Item::at_ms),
                    text: format!("{dropped} events from the session were lost on the way"),
                });
                continue;
            }
        };
        if row.is_meta {
            continue;
        }
        match row.role {
            Role::User => {
                // A result whose call is older than the kept rows: shown so that nothing the
                // model saw is missing.
                for block in &row.blocks {
                    if let Block::ToolResult {
                        tool_use_id,
                        is_error,
                        text,
                        truncated,
                    } = block
                        && !calls.contains(tool_use_id.as_str())
                    {
                        out.push(Item::Tool {
                            id: tool_use_id.clone(),
                            at_ms: row.at_ms,
                            name: "Earlier call".into(),
                            target: first_line(text, TARGET_CHARS),
                            input: String::new(),
                            output: Some(text.clone()),
                            state: if *is_error {
                                ToolState::Failed
                            } else {
                                ToolState::Ok
                            },
                            truncated: *truncated,
                        });
                    }
                }
                user_items(row, &mut out, &mut queued, cx);
            }
            Role::Assistant => {
                let mut text = String::new();
                let mut truncated = false;
                let mut text_at = 0;
                let flush = |out: &mut Vec<Item>, text: &mut String, truncated: &mut bool, i| {
                    if !text.trim().is_empty() {
                        out.push(Item::Reply {
                            id: format!("{}:{i}", row.uuid),
                            at_ms: row.at_ms,
                            text: std::mem::take(text),
                            truncated: *truncated,
                        });
                    }
                    text.clear();
                    *truncated = false;
                };
                for (i, block) in row.blocks.iter().enumerate() {
                    match block {
                        Block::Text {
                            text: t,
                            truncated: cut,
                        } => {
                            if text.is_empty() {
                                text_at = i;
                            } else {
                                text.push_str("\n\n");
                            }
                            text.push_str(t);
                            truncated |= cut;
                        }
                        Block::ToolUse { id, name, input } => {
                            flush(&mut out, &mut text, &mut truncated, text_at);
                            calls.insert(id.as_str());
                            let result = results.get(id.as_str()).copied();
                            out.push(call_item(
                                row,
                                id,
                                name,
                                input,
                                result,
                                task_of_call.get(id).cloned(),
                                &mut claimed,
                                cx,
                            ));
                        }
                        _ => {}
                    }
                }
                flush(&mut out, &mut text, &mut truncated, text_at);
            }
            Role::System => {}
        }
    }

    for (id, open) in cx.open {
        if open.agent_id.as_deref() == agent_id && !calls.contains(id.as_str()) {
            out.push(question_item(
                id,
                open.asked_ms,
                &open.questions,
                None,
                cx,
                open.agent_id.clone(),
            ));
        }
    }
    out
}

fn user_items(row: &Row, out: &mut Vec<Item>, queued: &mut HashSet<String>, cx: &Context<'_>) {
    let text: Vec<&str> = row
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if text.is_empty() {
        return;
    }
    let text = text.join("\n\n");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    // A message queued while the model was busy (a prompt, a task's notification) is appended
    // again when it is delivered, under another uuid.
    if queued.contains(trimmed) {
        return;
    }
    if row.door == "queue" {
        queued.insert(trimmed.to_string());
    }
    let id = row.uuid.clone();
    if let Some(n) = Notification::parse(trimmed) {
        let agent_id = n.task_id.filter(|t| cx.agents.contains_key(t));
        out.push(Item::Report {
            id,
            at_ms: row.at_ms,
            agent_id,
            summary: n
                .summary
                .unwrap_or_else(|| "A background task ended".into()),
            status: n.status.unwrap_or_default(),
            text: n.result.filter(|r| !r.trim().is_empty()),
        });
    } else if let Some(name) = tag(trimmed, "command-name") {
        let args = tag(trimmed, "command-args").unwrap_or_default();
        let line = format!("{} {}", name.trim(), args.trim());
        out.push(Item::Notice {
            id,
            at_ms: row.at_ms,
            text: line.trim().to_string(),
        });
    } else if let Some(stdout) =
        tag(trimmed, "local-command-stdout").or_else(|| tag(trimmed, "local-command-stderr"))
    {
        let stdout = strip_ansi(stdout.trim());
        if !stdout.is_empty() {
            out.push(Item::Notice {
                id,
                at_ms: row.at_ms,
                text: stdout,
            });
        }
    } else if trimmed.starts_with("<local-command-caveat>")
        || trimmed.starts_with("<system-reminder>")
    {
    } else if trimmed.starts_with("[Request interrupted") {
        out.push(Item::Notice {
            id,
            at_ms: row.at_ms,
            text: "Interrupted by the user".into(),
        });
    } else {
        out.push(Item::Prompt {
            id: format!("{}:0", row.uuid),
            at_ms: row.at_ms,
            text: trimmed.to_string(),
            via: None,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn call_item(
    row: &Row,
    id: &str,
    name: &str,
    input: &Value,
    result: Option<(&str, bool, bool)>,
    notified_task: Option<String>,
    claimed: &mut HashSet<String>,
    cx: &Context<'_>,
) -> Item {
    let state = match result {
        None => ToolState::Running,
        Some((_, true, _)) => ToolState::Failed,
        Some(_) => ToolState::Ok,
    };
    match name {
        "Agent" | "Task" => {
            let description = str_field(input, "description").unwrap_or_default();
            let agent_type = str_field(input, "subagent_type").unwrap_or("general-purpose".into());
            let background = matches!(input.get("run_in_background"), Some(Value::Bool(true)))
                || matches!(input.get("run_in_background"), Some(Value::String(s)) if s == "true")
                || result.is_some_and(|(text, _, _)| text.starts_with("Async agent launched"));
            let agent_id = notified_task.or_else(|| {
                let found = cx
                    .agents
                    .values()
                    .filter(|a| !claimed.contains(&a.info.id))
                    .find(|a| {
                        a.info.description == description
                            && (a.info.agent_type == agent_type || a.info.agent_type == "unknown")
                    })
                    .map(|a| a.info.id.clone());
                if let Some(found) = &found {
                    claimed.insert(found.clone());
                }
                found
            });
            let report = result
                .filter(|_| !background)
                .map(|(text, _, _)| text.to_string());
            Item::Agent {
                id: id.to_string(),
                at_ms: row.at_ms,
                agent_type,
                description,
                agent_id,
                background,
                report,
                state,
            }
        }
        "AskUserQuestion" => {
            let questions = match cx.open.get(id) {
                Some(open) => open.questions.clone(),
                None => questions_of_input(input),
            };
            question_item(
                id,
                row.at_ms,
                &questions,
                result.map(|(text, failed, _)| (text, failed)),
                cx,
                row.agent_id.clone(),
            )
        }
        _ => Item::Tool {
            id: id.to_string(),
            at_ms: row.at_ms,
            name: tool_name(name),
            target: target(name, input, cx.cwd),
            input: input_text(name, input),
            output: result.map(|(text, _, _)| text.to_string()),
            state,
            truncated: result.is_some_and(|(_, _, t)| t),
        },
    }
}

fn question_item(
    id: &str,
    at_ms: u64,
    questions: &[Question],
    result: Option<(&str, bool)>,
    cx: &Context<'_>,
    agent_id: Option<String>,
) -> Item {
    let (state, answers, by) = if cx.open.contains_key(id) {
        (QuestionState::Open, None, None)
    } else if let Some(s) = cx.settled.get(id) {
        let state = match s.outcome {
            QuestionOutcome::Answered => QuestionState::Answered,
            QuestionOutcome::AnsweredInTerminal => QuestionState::AnsweredInTerminal,
            QuestionOutcome::Aborted => QuestionState::Aborted,
            QuestionOutcome::Gone => QuestionState::Gone,
        };
        (state, s.answers.clone(), s.by.clone())
    } else if result.is_some() {
        (QuestionState::Done, None, None)
    } else {
        (QuestionState::Waiting, None, None)
    };
    Item::Question {
        id: id.to_string(),
        at_ms,
        agent_id,
        questions: questions.to_vec(),
        state,
        answers,
        by,
        result: result.map(|(text, _)| text.to_string()),
        sent: cx.sent.get(id).cloned(),
    }
}

/// `AskUserQuestion`'s input as the hub's `Question`s (the input spells `multiSelect`).
fn questions_of_input(input: &Value) -> Vec<Question> {
    let Some(list) = input.get("questions").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|q| {
            Some(Question {
                question: q.get("question")?.as_str()?.to_string(),
                header: str_field(q, "header").unwrap_or_default(),
                options: q
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|options| {
                        options
                            .iter()
                            .filter_map(|o| {
                                Some(QuestionOption {
                                    label: o.get("label")?.as_str()?.to_string(),
                                    description: str_field(o, "description"),
                                    preview: str_field(o, "preview"),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                multi_select: q
                    .get("multiSelect")
                    .or_else(|| q.get("multi_select"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                extra: serde_json::Map::new(),
            })
        })
        .collect()
}

/// The parts of a `<task-notification>` the transcript shows.
#[derive(Debug, Default, PartialEq)]
struct Notification {
    task_id: Option<String>,
    tool_use_id: Option<String>,
    status: Option<String>,
    summary: Option<String>,
    result: Option<String>,
}

impl Notification {
    fn parse(text: &str) -> Option<Notification> {
        let body = tag(text.trim_start(), "task-notification")?;
        let field = |name| tag(body, name).map(|s| s.trim().to_string());
        Some(Notification {
            task_id: field("task-id"),
            tool_use_id: field("tool-use-id"),
            status: field("status"),
            summary: field("summary"),
            result: field("result"),
        })
    }
}

/// The text between `<name>` and `</name>`, the first pair in `text`. A missing end tag takes the
/// rest, since the mod may have cut the text.
fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = text.find(&open)? + open.len();
    let rest = &text[start..];
    let close = format!("</{name}>");
    Some(rest.find(&close).map_or(rest, |end| &rest[..end]))
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn str_field(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

/// An MCP tool's name (`mcp__server__tool`) as `server: tool`; others as they are.
fn tool_name(name: &str) -> String {
    match name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((server, tool)) => format!("{server}: {tool}"),
        None => name.to_string(),
    }
}

/// A path under the session's directory, relative to it.
fn short_path(path: &str, cwd: &str) -> String {
    let cwd = cwd.trim_end_matches('/');
    if !cwd.is_empty()
        && let Some(rest) = path.strip_prefix(cwd)
        && let Some(rest) = rest.strip_prefix('/')
        && !rest.is_empty()
    {
        return rest.to_string();
    }
    path.to_string()
}

fn first_line(text: &str, max: usize) -> String {
    let line = text.trim().lines().next().unwrap_or("").trim();
    if line.chars().count() > max {
        let cut: String = line.chars().take(max).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

/// The one-line summary of a call: what it acted on.
pub fn target(name: &str, input: &Value, cwd: &str) -> String {
    let s = |key| str_field(input, key);
    let path = |key| s(key).map(|p| short_path(&p, cwd));
    let line = match name {
        "Bash" => s("command"),
        "Read" | "Write" | "Edit" | "MultiEdit" => path("file_path"),
        "NotebookEdit" => path("notebook_path"),
        "Grep" => s("pattern").map(|p| match path("path") {
            Some(dir) => format!("{p}  in {dir}"),
            None => p,
        }),
        "Glob" => s("pattern"),
        "WebFetch" => s("url"),
        "WebSearch" => s("query"),
        "Skill" => s("skill").or_else(|| s("command")),
        "TodoWrite" => input
            .get("todos")
            .and_then(Value::as_array)
            .map(|t| format!("{} items", t.len())),
        _ => None,
    };
    let line = line.or_else(|| {
        // Anything else: its first short string field.
        input.as_object().and_then(|o| {
            o.values()
                .filter_map(Value::as_str)
                .find(|v| !v.trim().is_empty())
                .map(str::to_string)
        })
    });
    first_line(&line.unwrap_or_default(), TARGET_CHARS)
}

/// The input as the expanded call shows it: the command or content itself for the common tools,
/// else the JSON.
pub fn input_text(name: &str, input: &Value) -> String {
    let s = |key| str_field(input, key);
    match name {
        "Bash" => {
            if let Some(command) = s("command") {
                return command;
            }
        }
        "Edit" => {
            if let (Some(old), Some(new)) = (s("old_string"), s("new_string")) {
                let mark = |prefix: &str, text: &str| {
                    text.lines()
                        .map(|l| format!("{prefix} {l}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                return format!("{}\n{}", mark("-", &old), mark("+", &new));
            }
        }
        "Write" => {
            if let Some(content) = s("content") {
                return content;
            }
        }
        _ => {}
    }
    match input {
        Value::Null => String::new(),
        Value::Object(o) if o.is_empty() => String::new(),
        _ => serde_json::to_string_pretty(input).unwrap_or_default(),
    }
}

/// Markdown as HTML for the page. Raw HTML in the text is shown as text, and links and images keep
/// only their text, so nothing from a session becomes markup the page acts on.
pub fn markdown_html(text: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(text, options).filter_map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Some(Event::Text(raw)),
        Event::Start(Tag::Link { .. } | Tag::Image { .. })
        | Event::End(TagEnd::Link | TagEnd::Image) => None,
        other => Some(other),
    });
    let mut out = String::with_capacity(text.len() * 5 / 4);
    html::push_html(&mut out, events);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_hub::protocol::AgentInfo;
    use serde_json::json;

    fn row(uuid: &str, role: Role, blocks: Vec<Block>) -> Row {
        Row {
            uuid: uuid.into(),
            agent_id: None,
            at_ms: 1,
            role,
            door: "response".into(),
            is_meta: false,
            name: None,
            blocks,
        }
    }

    fn text(t: &str) -> Block {
        Block::Text {
            text: t.into(),
            truncated: false,
        }
    }

    fn call(id: &str, name: &str, input: Value) -> Block {
        Block::ToolUse {
            id: id.into(),
            name: name.into(),
            input,
        }
    }

    fn result(id: &str, text: &str, is_error: bool) -> Block {
        Block::ToolResult {
            tool_use_id: id.into(),
            is_error,
            text: text.into(),
            truncated: false,
        }
    }

    struct Fixture {
        agents: BTreeMap<String, Agent>,
        open: BTreeMap<String, OpenQuestion>,
        settled: BTreeMap<String, Settled>,
        sent: BTreeMap<String, Sent>,
    }

    impl Fixture {
        fn new() -> Self {
            Fixture {
                agents: BTreeMap::new(),
                open: BTreeMap::new(),
                settled: BTreeMap::new(),
                sent: BTreeMap::new(),
            }
        }
        fn cx(&self) -> Context<'_> {
            Context {
                cwd: "/w",
                agents: &self.agents,
                open: &self.open,
                settled: &self.settled,
                sent: &self.sent,
            }
        }
    }

    fn conversation(rows: Vec<Row>) -> Conversation {
        let mut c = Conversation::default();
        for r in rows {
            c.push(r);
        }
        c
    }

    #[test]
    fn calls_pair_with_results_and_thinking_is_left_out() {
        let c = conversation(vec![
            row("p", Role::User, vec![text("list the files")]),
            row("a1", Role::Assistant, vec![Block::Thinking]),
            row(
                "a2",
                Role::Assistant,
                vec![
                    text("Looking."),
                    call(
                        "t1",
                        "Bash",
                        json!({"command": "ls src\necho", "description": "x"}),
                    ),
                ],
            ),
            row("r1", Role::User, vec![result("t1", "a.rs\nb.rs", false)]),
            row(
                "a3",
                Role::Assistant,
                vec![call("t2", "Read", json!({"file_path": "/w/src/a.rs"}))],
            ),
            row("r2", Role::User, vec![result("t2", "no such file", true)]),
            row(
                "a4",
                Role::Assistant,
                vec![call(
                    "t3",
                    "Grep",
                    json!({"pattern": "fn", "path": "/elsewhere"}),
                )],
            ),
        ]);
        let f = Fixture::new();
        let items = items(&c, None, &f.cx());
        let kinds: Vec<&str> = items
            .iter()
            .map(|i| match i {
                Item::Prompt { .. } => "prompt",
                Item::Reply { .. } => "reply",
                Item::Tool { .. } => "tool",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["prompt", "reply", "tool", "tool", "tool"]);
        let Item::Tool {
            target,
            input,
            output,
            state,
            ..
        } = &items[2]
        else {
            panic!()
        };
        assert_eq!(target, "ls src");
        assert_eq!(input, "ls src\necho");
        assert_eq!(output.as_deref(), Some("a.rs\nb.rs"));
        assert_eq!(*state, ToolState::Ok);
        let Item::Tool { target, state, .. } = &items[3] else {
            panic!()
        };
        assert_eq!((target.as_str(), *state), ("src/a.rs", ToolState::Failed));
        let Item::Tool { target, state, .. } = &items[4] else {
            panic!()
        };
        assert_eq!(
            (target.as_str(), *state),
            ("fn  in /elsewhere", ToolState::Running)
        );
    }

    #[test]
    fn a_result_whose_call_was_dropped_still_shows() {
        let c = conversation(vec![
            row("r0", Role::User, vec![result("old", "done earlier", false)]),
            row("p", Role::User, vec![text("next")]),
        ]);
        let f = Fixture::new();
        let items = items(&c, None, &f.cx());
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], Item::Tool { name, .. } if name == "Earlier call"));
        assert!(matches!(&items[1], Item::Prompt { .. }));
    }

    #[test]
    fn notices_and_meta_rows() {
        let mut meta = row(
            "m",
            Role::User,
            vec![text("<system-reminder>x</system-reminder>")],
        );
        meta.is_meta = true;
        let c = conversation(vec![
            meta,
            row(
                "c",
                Role::User,
                vec![text(
                    "<command-name>/rename</command-name>\n <command-message>rename</command-message>\n <command-args>demo</command-args>",
                )],
            ),
            row(
                "o",
                Role::User,
                vec![text(
                    "<local-command-stdout>\u{1b}[1mRenamed\u{1b}[22m</local-command-stdout>",
                )],
            ),
            row("i", Role::User, vec![text("[Request interrupted by user]")]),
            row("s", Role::System, vec![]),
        ]);
        let f = Fixture::new();
        let texts: Vec<String> = items(&c, None, &f.cx())
            .into_iter()
            .map(|i| match i {
                Item::Notice { text, .. } => text,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            ["/rename demo", "Renamed", "Interrupted by the user"]
        );
    }

    fn agent(id: &str, kind: &str, description: &str) -> Agent {
        Agent {
            info: AgentInfo {
                id: id.into(),
                parent_id: None,
                agent_type: kind.into(),
                description: description.into(),
                name: None,
                status: "running".into(),
                label: None,
                model: None,
                started_ms: Some(1),
            },
            first_seen_ms: 1,
            ended_ms: None,
            report_status: None,
        }
    }

    #[test]
    fn agents_link_to_their_conversation_and_reports_show_in_full() {
        let mut f = Fixture::new();
        f.agents
            .insert("ag1".into(), agent("ag1", "Explore", "Look"));
        f.agents
            .insert("ag2".into(), agent("ag2", "general-purpose", "Count"));
        let c = conversation(vec![
            row(
                "a1",
                Role::Assistant,
                vec![call(
                    "t1",
                    "Agent",
                    json!({"description": "Look", "subagent_type": "Explore", "run_in_background": "true", "prompt": "p"}),
                )],
            ),
            row(
                "r1",
                Role::User,
                vec![result(
                    "t1",
                    "Async agent launched successfully. (internal)",
                    false,
                )],
            ),
            row(
                "a2",
                Role::Assistant,
                vec![call(
                    "t2",
                    "Agent",
                    json!({"description": "Count", "subagent_type": "general-purpose"}),
                )],
            ),
            row("r2", Role::User, vec![result("t2", "371 lines", false)]),
            row(
                "n",
                Role::User,
                vec![text(
                    "<task-notification>\n<task-id>ag1</task-id>\n<tool-use-id>t1</tool-use-id>\n<status>completed</status>\n<summary>Agent \"Look\" finished</summary>\n<result>- one\n- two</result>\n</task-notification>",
                )],
            ),
        ]);
        let items = items(&c, None, &f.cx());
        assert_eq!(items.len(), 3);
        let Item::Agent {
            agent_id,
            background,
            report,
            ..
        } = &items[0]
        else {
            panic!()
        };
        assert_eq!(
            (agent_id.as_deref(), *background, report),
            (Some("ag1"), true, &None)
        );
        let Item::Agent {
            agent_id, report, ..
        } = &items[1]
        else {
            panic!()
        };
        assert_eq!(agent_id.as_deref(), Some("ag2"));
        assert_eq!(report.as_deref(), Some("371 lines"));
        let Item::Report {
            agent_id,
            summary,
            text,
            status,
            ..
        } = &items[2]
        else {
            panic!()
        };
        assert_eq!(agent_id.as_deref(), Some("ag1"));
        assert_eq!(summary, "Agent \"Look\" finished");
        assert_eq!(status, "completed");
        assert_eq!(text.as_deref(), Some("- one\n- two"));
        assert_eq!(items[2].markdown(), Some("- one\n- two"));
    }

    fn open_question(id: &str, agent: Option<&str>) -> OpenQuestion {
        serde_json::from_value(json!({
            "session_id": "s", "question_id": id, "agent_id": agent, "asked_ms": 9,
            "questions": [{"question": "Which?", "header": "Pick", "multi_select": false,
                           "options": [{"label": "A", "description": "first"}, {"label": "B"}]}]
        }))
        .unwrap()
    }

    #[test]
    fn a_question_follows_the_hub() {
        let input = json!({"questions": [{"question": "Which?", "header": "Pick", "multiSelect": true,
            "options": [{"label": "A"}, {"label": "B", "description": "second"}]}]});
        let c = conversation(vec![row(
            "a",
            Role::Assistant,
            vec![call("q1", "AskUserQuestion", input)],
        )]);
        let mut f = Fixture::new();
        let state = |f: &Fixture| match &items(&c, None, &f.cx())[0] {
            Item::Question {
                state,
                questions,
                answers,
                sent,
                ..
            } => (*state, questions.clone(), answers.clone(), sent.clone()),
            other => panic!("{other:?}"),
        };
        let (s, questions, _, _) = state(&f);
        assert_eq!(s, QuestionState::Waiting);
        assert!(questions[0].multi_select);
        assert_eq!(
            questions[0].options[1].description.as_deref(),
            Some("second")
        );

        f.open.insert("q1".into(), open_question("q1", None));
        assert_eq!(state(&f).0, QuestionState::Open);
        f.sent.insert("q1".into(), Sent::Sending);
        assert_eq!(state(&f).3, Some(Sent::Sending));

        f.open.clear();
        f.settled.insert(
            "q1".into(),
            Settled {
                outcome: QuestionOutcome::AnsweredInTerminal,
                answers: Some(Answers::from([("Which?".into(), "B".into())])),
                by: None,
            },
        );
        let (s, _, answers, _) = state(&f);
        assert_eq!(s, QuestionState::AnsweredInTerminal);
        assert_eq!(answers.unwrap()["Which?"], "B");
    }

    #[test]
    fn an_open_question_without_its_call_goes_at_the_end_of_its_conversation() {
        let c = conversation(vec![row("p", Role::User, vec![text("hi")])]);
        let mut f = Fixture::new();
        f.open.insert("q1".into(), open_question("q1", None));
        f.open.insert("q2".into(), open_question("q2", Some("ag1")));
        let main = items(&c, None, &f.cx());
        assert_eq!(main.len(), 2);
        assert!(
            matches!(&main[1], Item::Question { id, state: QuestionState::Open, .. } if id == "q1")
        );
        let agent = items(&Conversation::default(), Some("ag1"), &f.cx());
        assert!(matches!(&agent[..], [Item::Question { id, .. }] if id == "q2"));
    }

    #[test]
    fn the_kept_history_says_where_it_starts() {
        let mut c = Conversation::default();
        for i in 0..APP_ROWS + 5 {
            c.push(row(&format!("u{i}"), Role::User, vec![text("x")]));
        }
        assert_eq!(c.len(), APP_ROWS);
        assert!(c.cut());
        // A duplicate is not added.
        assert!(!c.push(row(&format!("u{}", APP_ROWS + 4), Role::User, vec![])));

        let mut backfill = row("b", Role::User, vec![text("x")]);
        backfill.door = "backfill".into();
        assert!(conversation(vec![backfill]).cut());
        assert!(!conversation(vec![row("a", Role::User, vec![])]).cut());

        let full: Vec<Row> = (0..HUB_ROWS)
            .map(|i| row(&format!("h{i}"), Role::User, vec![]))
            .collect();
        assert!(Conversation::from_snapshot(None, full).cut());
    }

    #[test]
    fn a_snapshot_that_overlaps_keeps_the_older_rows() {
        let old = conversation(vec![
            row("1", Role::User, vec![]),
            row("2", Role::User, vec![]),
        ]);
        let merged = Conversation::from_snapshot(
            Some(old.clone()),
            vec![row("2", Role::User, vec![]), row("3", Role::User, vec![])],
        );
        assert_eq!(merged.len(), 3);
        let replaced = Conversation::from_snapshot(Some(old), vec![row("9", Role::User, vec![])]);
        assert_eq!(replaced.len(), 1);
    }

    #[test]
    fn targets_and_inputs() {
        assert_eq!(
            target("mcp__x__y", &json!({"n": 1, "q": "find it"}), "/w"),
            "find it"
        );
        assert_eq!(tool_name("mcp__claude-notify__ask"), "claude-notify: ask");
        assert_eq!(target("Write", &json!({"file_path": "/w"}), "/w"), "/w");
        assert_eq!(
            target("TodoWrite", &json!({"todos": [1, 2]}), "/w"),
            "2 items"
        );
        let long = "x".repeat(300);
        assert_eq!(
            target("Bash", &json!({"command": long}), "/")
                .chars()
                .count(),
            TARGET_CHARS + 1
        );
        assert_eq!(
            input_text("Edit", &json!({"old_string": "a\nb", "new_string": "c"})),
            "- a\n- b\n+ c"
        );
        assert_eq!(input_text("Read", &json!({})), "");
        assert!(input_text("Read", &json!({"file_path": "/a"})).contains("\"file_path\""));
    }

    #[test]
    fn markdown_keeps_no_markup_from_the_text() {
        let html = markdown_html(
            "# T\n\n<script>alert(1)</script>\n\n[link](javascript:x) ![img](http://x/y.png) `a<b`\n\n| a | b |\n|---|---|\n| 1 | 2 |",
        );
        assert!(html.contains("<h1>T</h1>"));
        assert!(!html.contains("<script"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("href") && !html.contains("<img"));
        assert!(html.contains("link"));
        assert!(html.contains("<code>a&lt;b</code>"));
        assert!(html.contains("<table>"));
    }
}
