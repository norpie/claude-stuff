//! Codex's items and turns as the hub's rows. Live notifications and history give the same row
//! ids.

use claude_hub::protocol::{AgentInfo, Block, ContextInfo, ResultImage, Role, Row};
use serde_json::{Map, Value, json};

use crate::wire::{
    FileUpdateChange, Item, ItemKind, TokenUsage, Turn, TurnStatus, UnknownItem, UserInput,
};

// The hub's cuts, in UTF-16 units.
const TEXT_MAX: usize = 8000;
const INPUT_STRING_MAX: usize = 2000;
const INPUT_DEPTH_MAX: usize = 8;

const AGENT_TYPE: &str = "default";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// `item/started`: a call's `tool_use` row.
    Started,
    /// `item/completed`: a message, or a call's `tool_result` row.
    Completed,
    /// An item from history: everything it has.
    Whole,
}

struct Call {
    /// Name and input of each `tool_use`.
    uses: Vec<(String, Value)>,
    text: String,
    is_error: bool,
    images: Vec<ResultImage>,
}

impl Call {
    fn one(name: impl Into<String>, input: Value) -> Self {
        Self {
            uses: vec![(name.into(), input)],
            text: String::new(),
            is_error: false,
            images: Vec::new(),
        }
    }

    fn result(mut self, text: impl Into<String>, is_error: bool) -> Self {
        self.text = text.into();
        self.is_error = is_error;
        self
    }
}

pub fn item_rows(
    item: &Item,
    turn_id: &str,
    agent_id: Option<&str>,
    phase: Phase,
    door: &str,
) -> Vec<Row> {
    let row = |id: String, at_ms: Option<u64>, role, blocks| Row {
        uuid: id,
        agent_id: agent_id.map(String::from),
        at_ms: at_ms.unwrap_or(0),
        role,
        door: door.to_string(),
        is_meta: false,
        name: None,
        blocks,
    };
    let id = format!("{turn_id}/{}", item.id);

    if let Some(call) = call(&item.kind) {
        let use_ids: Vec<String> = (0..call.uses.len())
            .map(|n| match n {
                0 => item.id.clone(),
                n => format!("{}#{n}", item.id),
            })
            .collect();
        let mut rows = Vec::new();
        if phase != Phase::Completed {
            let blocks = use_ids
                .iter()
                .zip(&call.uses)
                .map(|(use_id, (name, input))| Block::ToolUse {
                    id: use_id.clone(),
                    name: name.clone(),
                    input: cut_strings(input, 0),
                })
                .collect();
            rows.push(row(id.clone(), item.started_at_ms, Role::Assistant, blocks));
        }
        if phase != Phase::Started {
            let (text, truncated) = cut(&call.text, TEXT_MAX);
            let blocks = use_ids
                .into_iter()
                .map(|tool_use_id| Block::ToolResult {
                    tool_use_id,
                    is_error: call.is_error,
                    text: text.clone(),
                    truncated,
                    images: call.images.clone(),
                })
                .collect();
            let id = format!("{id}/result");
            rows.push(row(id, item.completed_at_ms, Role::User, blocks));
        }
        return rows;
    }

    if phase == Phase::Started {
        return Vec::new();
    }
    let (role, block) = match &item.kind {
        ItemKind::UserMessage { content } => (Role::User, text_block(&user_text(content))),
        ItemKind::AgentMessage { text } | ItemKind::Plan { text } => {
            (Role::Assistant, text_block(text))
        }
        ItemKind::Reasoning { summary } => {
            let text = summary.join("\n\n");
            let summary = (!text.trim().is_empty()).then(|| cut(&text, TEXT_MAX).0);
            (Role::Assistant, Block::Thinking { summary })
        }
        ItemKind::ContextCompaction {} => (
            Role::User,
            text_block("This session is being continued from a previous conversation"),
        ),
        ItemKind::Unknown(UnknownItem { name }) => {
            (Role::Assistant, Block::Other { kind: name.clone() })
        }
        _ => return Vec::new(),
    };
    vec![row(id, item.started_at_ms, role, vec![block])]
}

/// The item as a tool call, when it is one.
fn call(kind: &ItemKind) -> Option<Call> {
    Some(match kind {
        ItemKind::CommandExecution {
            command,
            status,
            aggregated_output,
            exit_code,
            ..
        } => {
            let call = Call::one("Bash", json!({ "command": unwrap_shell(command) }));
            if status == "declined" {
                return Some(call.result("Declined", true));
            }
            let output = aggregated_output.as_deref().unwrap_or_default();
            let code = exit_code.filter(|c| *c != 0);
            let text = match code {
                Some(code) if output.is_empty() => format!("Exit code {code}"),
                Some(code) => format!("Exit code {code}\n{output}"),
                None => output.to_string(),
            };
            call.result(text, status == "failed" || code.is_some())
        }
        ItemKind::FileChange { changes, status } => {
            let (text, is_error) = match status.as_str() {
                "declined" => ("Declined", true),
                "failed" => ("Failed", true),
                _ => ("", false),
            };
            if changes.is_empty() {
                return None;
            }
            Call {
                uses: changes.iter().map(file_use).collect(),
                text: text.to_string(),
                is_error,
                images: Vec::new(),
            }
        }
        ItemKind::McpToolCall {
            server,
            tool,
            status,
            arguments,
            result,
            error,
        } => {
            let mut call = Call::one(format!("mcp__{server}__{tool}"), arguments.clone());
            call.is_error = error.is_some() || status == "failed";
            let content = result.as_ref().map_or(&[][..], |r| &r.content);
            match error {
                Some(error) => call.text = error.message.clone(),
                None => {
                    call.text = joined_texts(content, "text");
                    call.images = content.iter().filter_map(mcp_image).collect();
                }
            }
            call
        }
        ItemKind::DynamicToolCall {
            namespace,
            tool,
            arguments,
            content_items,
            success,
        } => {
            let name = match namespace {
                Some(namespace) => format!("{namespace}__{tool}"),
                None => tool.clone(),
            };
            let text = joined_texts(content_items.as_deref().unwrap_or_default(), "inputText");
            Call::one(name, arguments.clone()).result(text, *success == Some(false))
        }
        ItemKind::WebSearch { query } => Call::one("WebSearch", json!({ "query": query })),
        ItemKind::ImageView { path } => Call::one("Read", json!({ "file_path": path })),
        ItemKind::SubAgentActivity {
            kind, agent_path, ..
        } if kind == "started" => Call::one(
            "Agent",
            json!({
                "description": last_part(agent_path),
                "subagent_type": AGENT_TYPE,
                "run_in_background": true,
            }),
        )
        .result("Async agent launched", false),
        ItemKind::CollabAgentToolCall {
            tool,
            status,
            prompt,
            receiver_thread_ids,
        } => {
            let mut input = Map::new();
            if let Some(prompt) = prompt {
                input.insert("prompt".into(), json!(prompt));
            }
            if !receiver_thread_ids.is_empty() {
                input.insert("agents".into(), json!(receiver_thread_ids));
            }
            Call::one(tool.clone(), Value::Object(input)).result("", status == "failed")
        }
        _ => return None,
    })
}

fn file_use(change: &FileUpdateChange) -> (String, Value) {
    let path = &change.path;
    let (name, input) = match change.kind.name.as_str() {
        "add" => (
            "Write",
            json!({ "file_path": path, "content": change.diff }),
        ),
        "delete" => ("Delete", json!({ "file_path": path })),
        _ => {
            let (old, new) = hunk_sides(&change.diff);
            let mut input = json!({ "file_path": path, "old_string": old, "new_string": new });
            if let Some(move_path) = &change.kind.move_path {
                input["move_path"] = json!(move_path);
            }
            ("Edit", input)
        }
    };
    (name.to_string(), input)
}

/// The removed and the added lines of unified hunks.
fn hunk_sides(diff: &str) -> (String, String) {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for line in diff.lines().skip_while(|l| !l.starts_with("@@")) {
        if let Some(line) = line.strip_prefix('-') {
            old.push(line);
        } else if let Some(line) = line.strip_prefix('+') {
            new.push(line);
        }
    }
    (old.join("\n"), new.join("\n"))
}

fn user_text(content: &[UserInput]) -> String {
    let mut texts = Vec::new();
    let mut images = Vec::new();
    for input in content {
        match input {
            UserInput::Text { text } => texts.push(text.clone()),
            UserInput::LocalImage { path } => images.push(format!("[Image: {path}]")),
            UserInput::Image {} => images.push("[Image]".to_string()),
            UserInput::Other => {}
        }
    }
    texts.extend(images);
    texts.join("\n")
}

/// The `text` of the content parts of type `kind`, one per line.
fn joined_texts(content: &[Value], kind: &str) -> String {
    content
        .iter()
        .filter(|c| c["type"] == kind)
        .filter_map(|c| c["text"].as_str())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn mcp_image(content: &Value) -> Option<ResultImage> {
    if content["type"] != "image" {
        return None;
    }
    let data = content["data"].as_str()?.trim_end();
    let padding = data.bytes().rev().take_while(|c| *c == b'=').count() as u64;
    Some(ResultImage {
        media_type: content["mimeType"].as_str().unwrap_or_default().to_string(),
        bytes: (data.len() as u64 / 4 * 3).saturating_sub(padding),
    })
}

fn last_part(agent_path: &str) -> &str {
    agent_path
        .rsplit_once('/')
        .map_or(agent_path, |(_, last)| last)
}

/// The script of `<path>/<shell> -lc <word>` (or `-c`), else the command as it is.
pub fn unwrap_shell(command: &str) -> String {
    script(command).unwrap_or_else(|| command.to_string())
}

fn script(command: &str) -> Option<String> {
    let (program, rest) = command.split_once(' ')?;
    let (_, shell) = program.rsplit_once('/')?;
    if !matches!(shell, "sh" | "bash" | "zsh" | "fish") {
        return None;
    }
    let word = rest
        .strip_prefix("-lc ")
        .or_else(|| rest.strip_prefix("-c "))?;
    unquote(word)
}

/// `text` as one shell-quoted word; `None` when it is empty, several words or unterminated.
fn unquote(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    c => out.push(c),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => match chars.next()? {
                        c @ ('$' | '`' | '"' | '\\') => out.push(c),
                        '\n' => {}
                        c => out.extend(['\\', c]),
                    },
                    c => out.push(c),
                }
            },
            '\\' => match chars.next()? {
                '\n' => {}
                c => out.push(c),
            },
            c if c.is_whitespace() => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

/// The notice that a turn was interrupted or failed; nothing for another.
pub fn turn_end_rows(turn: &Turn, agent_id: Option<&str>, door: &str) -> Vec<Row> {
    let block = match turn.status {
        TurnStatus::Interrupted => text_block("[Request interrupted by user]"),
        TurnStatus::Failed => {
            let message = turn.error.as_ref().map_or("", |e| &e.message);
            let (message, truncated) = cut(message, TEXT_MAX);
            Block::Text {
                text: format!("<local-command-stderr>{message}</local-command-stderr>"),
                truncated,
            }
        }
        TurnStatus::Completed | TurnStatus::InProgress => return Vec::new(),
    };
    vec![Row {
        uuid: format!("{}/end", turn.id),
        agent_id: agent_id.map(String::from),
        at_ms: turn.completed_at.map_or(0, |s| s.saturating_mul(1000)),
        role: Role::User,
        door: door.to_string(),
        is_meta: false,
        name: None,
        blocks: vec![block],
    }]
}

/// The subagent a `subAgentActivity` item tells of; `None` for another item. `parent` is the
/// agent whose thread holds the item.
pub fn agent_info(item: &Item, parent: Option<&str>) -> Option<AgentInfo> {
    let ItemKind::SubAgentActivity {
        kind,
        agent_thread_id,
        agent_path,
        model,
    } = &item.kind
    else {
        return None;
    };
    let status = match kind.as_str() {
        "started" | "interacted" => "running",
        "completed" => "completed",
        "interrupted" => "killed",
        _ => return None,
    };
    let name = last_part(agent_path);
    Some(AgentInfo {
        id: agent_thread_id.clone(),
        parent_id: parent.map(String::from),
        agent_type: AGENT_TYPE.to_string(),
        description: name.to_string(),
        name: Some(name.to_string()),
        status: status.to_string(),
        label: None,
        model: model.clone(),
        started_ms: item.started_at_ms.filter(|_| kind == "started"),
        context: None,
        usage: None,
        cwd: None,
    })
}

pub fn context(usage: &TokenUsage) -> ContextInfo {
    ContextInfo {
        tokens: usage.last.total_tokens,
        window: usage.model_context_window,
        autocompact_at: None,
    }
}

/// The reason of the hub's `TurnEnd`; it sends no turn notice for `aborted`.
pub fn turn_reason(status: TurnStatus) -> &'static str {
    match status {
        TurnStatus::Completed | TurnStatus::InProgress => "completed",
        TurnStatus::Interrupted => "aborted",
        TurnStatus::Failed => "failed",
    }
}

/// The first `max` UTF-16 units of `text`, without splitting a surrogate pair.
fn cut(text: &str, max: usize) -> (String, bool) {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return (text[..i].to_string(), true);
        }
    }
    (text.to_string(), false)
}

fn text_block(text: &str) -> Block {
    let (text, truncated) = cut(text, TEXT_MAX);
    Block::Text { text, truncated }
}

fn cut_strings(v: &Value, depth: usize) -> Value {
    match v {
        Value::String(s) => Value::String(cut(s, INPUT_STRING_MAX).0),
        _ if depth > INPUT_DEPTH_MAX => v.clone(),
        Value::Array(items) => {
            Value::Array(items.iter().map(|i| cut_strings(i, depth + 1)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, i)| (k.clone(), cut_strings(i, depth + 1)))
                .collect::<Map<_, _>>(),
        ),
        _ => v.clone(),
    }
}
