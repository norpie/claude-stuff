//! The parts of pi's RPC replies and session files that are read (pi 1.10.0). Unknown fields are
//! ignored.

use serde::Deserialize;
use serde_json::Value;

/// A line of a session file after the header, or an element of `get_entries`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    /// ISO 8601.
    #[serde(default)]
    pub timestamp: String,
    #[serde(flatten)]
    pub kind: EntryKind,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EntryKind {
    Message {
        message: Message,
    },
    CustomMessage {
        #[serde(default)]
        content: Content,
        #[serde(default)]
        display: bool,
    },
    Compaction {},
    BranchSummary {},
    ModelChange {
        #[serde(default)]
        provider: String,
        #[serde(default)]
        model_id: String,
    },
    SessionInfo {
        #[serde(default)]
        name: Option<String>,
    },
    /// A type not read here, or one of the above in a shape that doesn't parse.
    #[serde(untagged)]
    Other(UnknownEntry),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UnknownEntry {
    #[serde(rename = "type")]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "role",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Message {
    System {},
    User {
        #[serde(default)]
        content: Content,
    },
    Assistant {
        #[serde(default)]
        content: Content,
        #[serde(default)]
        stop_reason: Option<String>,
        #[serde(default)]
        error_message: Option<String>,
        #[serde(default)]
        usage: Option<Usage>,
    },
    ToolResult {
        #[serde(default)]
        tool_call_id: String,
        #[serde(default)]
        content: Content,
        #[serde(default)]
        is_error: bool,
    },
    BashExecution {
        #[serde(default)]
        command: String,
        #[serde(default)]
        output: String,
        /// Absent for a cancelled command.
        #[serde(default)]
        exit_code: Option<i64>,
        #[serde(default)]
        cancelled: bool,
    },
    Custom {
        #[serde(default)]
        content: Content,
        #[serde(default)]
        display: bool,
    },
    /// A role not read here, or one of the above in a shape that doesn't parse.
    #[serde(untagged)]
    Unknown(UnknownMessage),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UnknownMessage {
    pub role: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Content {
    Text(String),
    Parts(Vec<Part>),
}

impl Default for Content {
    fn default() -> Self {
        Self::Parts(Vec::new())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Part {
    Text {
        #[serde(default)]
        text: String,
    },
    Thinking {},
    ToolCall {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        arguments: Value,
    },
    Image {
        /// Base64.
        #[serde(default)]
        data: String,
        #[serde(default)]
        mime_type: String,
    },
    #[serde(other)]
    Other,
}

/// One response's tokens.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total_tokens: u64,
}

/// The first line of a session file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Header {
    /// `session`.
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub id: String,
    pub timestamp: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Model {
    pub provider: String,
    pub id: String,
    pub name: String,
    pub reasoning: bool,
    /// `text`, `image`.
    pub input: Vec<String>,
    pub context_window: Option<u64>,
}

/// `get_state`'s data.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    pub model: Option<Model>,
    pub thinking_level: String,
    pub is_streaming: bool,
    pub is_compacting: bool,
    pub session_file: Option<String>,
    pub session_id: String,
    pub session_name: Option<String>,
    pub message_count: u64,
    pub pending_message_count: u64,
}

/// `get_session_stats`' data.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stats {
    pub session_id: String,
    pub user_messages: u64,
    pub assistant_messages: u64,
    pub tool_calls: u64,
    pub tool_results: u64,
    pub total_messages: u64,
    pub tokens: TokenTotals,
    pub cost: f64,
    pub context_usage: Option<ContextUsage>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TokenTotals {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ContextUsage {
    /// Null between a compaction and the next response.
    pub tokens: Option<u64>,
    pub context_window: Option<u64>,
}

/// `get_entries`' data.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Entries {
    pub entries: Vec<Entry>,
    /// The entry the current branch ends at; none in a session without entries.
    pub leaf_id: Option<String>,
}

/// `clear_queue`'s data, and the `queue_update` event.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Queued {
    pub steering: Vec<String>,
    pub follow_up: Vec<String>,
}

/// An `extension_ui_request` event: a dialog, or something for the terminal.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiRequest {
    pub id: String,
    pub method: String,
    pub title: String,
    pub message: String,
    pub options: Vec<String>,
    pub placeholder: Option<String>,
    pub prefill: Option<String>,
    /// Milliseconds after which pi gives the dialog up.
    pub timeout: Option<u64>,
    pub notify_type: Option<String>,
}

/// The `compaction_end` event.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompactionEnd {
    pub aborted: bool,
    pub error_message: Option<String>,
    pub result: Option<CompactionResult>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompactionResult {
    pub estimated_tokens_after: Option<u64>,
}
