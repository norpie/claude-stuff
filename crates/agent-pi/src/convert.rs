//! Pi's session entries as the hub's rows. Live entries and a session file give the same row ids.

use claude_hub::protocol::{Block, ResultImage, Role, Row, SlashCommand};
use serde_json::{Map, Value, json};

use crate::wire::{Content, Entry, EntryKind, Message, Part};

// The hub's cuts, in UTF-16 units.
const TEXT_MAX: usize = 8000;
const INPUT_STRING_MAX: usize = 2000;
const INPUT_DEPTH_MAX: usize = 8;

pub fn entry_rows(entry: &Entry, door: &str) -> Vec<Row> {
    let at_ms = time_ms(&entry.timestamp);
    let row = |suffix: &str, role, blocks| Row {
        uuid: format!("{}{suffix}", entry.id),
        agent_id: None,
        at_ms,
        role,
        door: door.to_string(),
        is_meta: false,
        name: None,
        blocks,
    };
    let one = |role, block| vec![row("", role, vec![block])];

    match &entry.kind {
        EntryKind::Message { message } => match message {
            Message::System {} => Vec::new(),
            Message::User { content } => one(Role::User, text_block(&user_text(content))),
            Message::Assistant {
                content,
                stop_reason,
                error_message,
                ..
            } => {
                let mut rows = Vec::new();
                let blocks = assistant_blocks(content);
                if !blocks.is_empty() {
                    rows.push(row("", Role::Assistant, blocks));
                }
                let end = match stop_reason.as_deref() {
                    Some("aborted") => text_block("[Request interrupted by user]"),
                    Some("error") => tagged(
                        "local-command-stderr",
                        error_message.as_deref().unwrap_or_default(),
                    ),
                    _ => return rows,
                };
                let unrun = unrun_results(content);
                if !unrun.is_empty() {
                    rows.push(row("/unrun", Role::User, unrun));
                }
                rows.push(row("/end", Role::User, vec![end]));
                rows
            }
            Message::ToolResult {
                tool_call_id,
                content,
                is_error,
            } => {
                let (text, truncated) = cut(&joined_texts(content), TEXT_MAX);
                one(
                    Role::User,
                    Block::ToolResult {
                        tool_use_id: tool_call_id.clone(),
                        is_error: *is_error,
                        text,
                        truncated,
                        images: images(content),
                    },
                )
            }
            Message::BashExecution {
                command,
                output,
                exit_code,
                cancelled,
            } => {
                let code = exit_code.filter(|c| *c != 0);
                let text = match code {
                    Some(code) if output.is_empty() => format!("Exit code {code}"),
                    Some(code) => format!("Exit code {code}\n{output}"),
                    None => output.clone(),
                };
                let (text, truncated) = cut(&text, TEXT_MAX);
                let call = Block::ToolUse {
                    id: entry.id.clone(),
                    name: "Bash".to_string(),
                    input: cut_strings(&json!({ "command": command }), 0),
                };
                let result = Block::ToolResult {
                    tool_use_id: entry.id.clone(),
                    is_error: code.is_some() || *cancelled,
                    text,
                    truncated,
                    images: Vec::new(),
                };
                vec![
                    row("", Role::Assistant, vec![call]),
                    row("/result", Role::User, vec![result]),
                ]
            }
            Message::Custom { content, display } if *display => one(Role::User, notice(content)),
            Message::Custom { .. } => Vec::new(),
            Message::Unknown(unknown) => one(
                Role::Assistant,
                Block::Other {
                    kind: unknown.role.clone(),
                },
            ),
        },
        EntryKind::CustomMessage { content, display } if *display => {
            one(Role::User, notice(content))
        }
        EntryKind::Compaction {} => one(
            Role::User,
            text_block("This session is being continued from a previous conversation"),
        ),
        EntryKind::BranchSummary {} => one(
            Role::User,
            tagged("local-command-stdout", "Went back to an earlier message"),
        ),
        EntryKind::CustomMessage { .. }
        | EntryKind::ModelChange { .. }
        | EntryKind::SessionInfo { .. }
        | EntryKind::Other(_) => Vec::new(),
    }
}

/// A tool call's name and input as the hub's clients know them.
pub fn tool_use(name: &str, arguments: &Value) -> (String, Value) {
    let known = match name {
        "bash" => "Bash",
        "read" => "Read",
        "write" => "Write",
        "edit" => "Edit",
        "grep" => "Grep",
        "find" | "glob" => "Glob",
        "ls" => "LS",
        "websearch" => "WebSearch",
        "webfetch" => "WebFetch",
        other => other,
    };
    let Value::Object(arguments) = arguments else {
        return (known.to_string(), arguments.clone());
    };
    let mut input = arguments.clone();
    input.remove("_rawJson");
    match name {
        "read" | "write" => rename(&mut input, "path", "file_path"),
        "edit" => {
            rename(&mut input, "path", "file_path");
            let (old, new) = edit_sides(&mut input);
            input.insert("old_string".into(), Value::String(old));
            input.insert("new_string".into(), Value::String(new));
        }
        "websearch" => rename(&mut input, "prompt", "query"),
        _ => {}
    }
    (known.to_string(), Value::Object(input))
}

fn rename(input: &mut Map<String, Value>, from: &str, to: &str) {
    if let Some(value) = input.remove(from) {
        input.insert(to.to_string(), value);
    }
}

/// Takes an edit's old and new texts out of its arguments: from `edits`, else the top level.
fn edit_sides(input: &mut Map<String, Value>) -> (String, String) {
    let top = |input: &mut Map<String, Value>, key: &str| match input.remove(key) {
        Some(Value::String(text)) => text,
        _ => String::new(),
    };
    let old = top(input, "oldText");
    let new = top(input, "newText");
    let Some(edits) = input.get("edits").and_then(Value::as_array) else {
        return (old, new);
    };
    let side = |key: &str| {
        edits
            .iter()
            .filter_map(|e| e[key].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let sides = (side("oldText"), side("newText"));
    input.remove("edits");
    sides
}

/// The commands of `get_commands`' data.
pub fn slash_commands(data: &Value) -> Vec<SlashCommand> {
    let commands = data["commands"].as_array().map_or(&[][..], Vec::as_slice);
    commands
        .iter()
        .filter_map(|command| {
            let text = |key: &str| command[key].as_str().unwrap_or_default().to_string();
            let source = text("source");
            Some(SlashCommand {
                name: command["name"].as_str()?.to_string(),
                description: text("description"),
                skill: source == "skill",
                source,
                plugin: None,
            })
        })
        .collect()
}

/// Milliseconds since the Unix epoch of an ISO 8601 time; 0 for one that doesn't parse.
pub(crate) fn time_ms(timestamp: &str) -> u64 {
    timestamp
        .parse::<jiff::Timestamp>()
        .ok()
        .and_then(|t| u64::try_from(t.as_millisecond()).ok())
        .unwrap_or(0)
}

fn assistant_blocks(content: &Content) -> Vec<Block> {
    let parts = match content {
        Content::Text(text) if text.trim().is_empty() => return Vec::new(),
        Content::Text(text) => return vec![text_block(text)],
        Content::Parts(parts) => parts,
    };
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Text { text } if !text.trim().is_empty() => Some(text_block(text)),
            Part::Thinking {} => Some(Block::Thinking { summary: None }),
            Part::ToolCall {
                id,
                name,
                arguments,
            } => {
                let (name, input) = tool_use(name, arguments);
                Some(Block::ToolUse {
                    id: id.clone(),
                    name,
                    input: cut_strings(&input, 0),
                })
            }
            _ => None,
        })
        .collect()
}

fn unrun_results(content: &Content) -> Vec<Block> {
    let Content::Parts(parts) = content else {
        return Vec::new();
    };
    parts
        .iter()
        .filter_map(|part| match part {
            Part::ToolCall { id, .. } => Some(Block::ToolResult {
                tool_use_id: id.clone(),
                is_error: true,
                text: "Not run".to_string(),
                truncated: false,
                images: Vec::new(),
            }),
            _ => None,
        })
        .collect()
}

/// The text parts, one per line.
pub(crate) fn joined_texts(content: &Content) -> String {
    match content {
        Content::Text(text) => text.clone(),
        Content::Parts(parts) => parts
            .iter()
            .filter_map(|part| match part {
                Part::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn user_text(content: &Content) -> String {
    let mut lines = Vec::new();
    let text = joined_texts(content);
    if !text.is_empty() {
        lines.push(text);
    }
    lines.extend(images(content).iter().map(|_| "[Image]".to_string()));
    lines.join("\n")
}

fn images(content: &Content) -> Vec<ResultImage> {
    let Content::Parts(parts) = content else {
        return Vec::new();
    };
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Image { data, mime_type } => {
                let data = data.trim_end();
                let padding = data.bytes().rev().take_while(|c| *c == b'=').count() as u64;
                Some(ResultImage {
                    media_type: mime_type.clone(),
                    bytes: (data.len() as u64 / 4 * 3).saturating_sub(padding),
                })
            }
            _ => None,
        })
        .collect()
}

/// An extension's displayed message, which clients show as a notice.
fn notice(content: &Content) -> Block {
    tagged("local-command-stdout", &joined_texts(content))
}

fn tagged(tag: &str, text: &str) -> Block {
    let (text, truncated) = cut(text, TEXT_MAX);
    Block::Text {
        text: format!("<{tag}>{text}</{tag}>"),
        truncated,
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
