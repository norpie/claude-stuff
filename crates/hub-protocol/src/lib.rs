//! Wire types shared by the hub, the mod and clients. Times are milliseconds since the Unix epoch.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// First request of a session, and the re-announce after a reload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub session_id: String,
    pub cwd: String,
    /// Where the session started, or where `/cd` or a worktree move took it; a shell `cd` changes only
    /// `cwd` (mod 0.20.0 on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_dir: Option<String>,
    #[serde(default)]
    pub repo_root: Option<String>,
    #[serde(default)]
    pub repo_remote: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub tmux_pane: Option<String>,
    /// The `$TMUX` value: socket,pid,session.
    #[serde(default)]
    pub tmux: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub agent_type: Option<String>,
    pub mod_version: String,
    #[serde(default)]
    pub started_ms: u64,
    /// The session this one replaced by `/clear`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared_from: Option<String>,
    /// The mod runs the commands `/mod/poll` hands it (mod 0.3.0 on).
    #[serde(default)]
    pub commands: bool,
    /// The mod runs `set_model`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_model: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What runs the session; absent: `claude`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// The mod has the `peer` tool and submits a command with `from_peer` as a plugin's message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub peer: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventBatch {
    pub session_id: String,
    pub events: Vec<ModEvent>,
    /// Events the mod's queue lost since its last batch.
    #[serde(default)]
    pub dropped: u64,
    /// The main conversation's context, when it changed. Sent on a batch rather than as an event so a
    /// hub older than the mod still takes the batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextInfo>,
}

/// How full a conversation's context is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextInfo {
    /// Tokens the context holds as of the last response.
    #[serde(default)]
    pub tokens: u64,
    /// The model's context window.
    #[serde(default)]
    pub window: Option<u64>,
    /// The token count at which it compacts itself; absent when auto-compaction is off or unknown.
    #[serde(default)]
    pub autocompact_at: Option<u64>,
}

/// An agent's own requests, summed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// The uncached part of the input.
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModEvent {
    Row(Row),
    Agent(AgentInfo),
    AgentReport {
        agent_id: String,
        status: String,
        #[serde(default)]
        at_ms: u64,
    },
    TurnStart {
        #[serde(default)]
        agent_id: Option<String>,
        #[serde(default)]
        at_ms: u64,
    },
    TurnEnd {
        #[serde(default)]
        agent_id: Option<String>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        at_ms: u64,
    },
    End {
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        at_ms: u64,
    },
    /// How a question the mod raced ended on its side.
    QuestionDone {
        question_id: String,
        by: QuestionSide,
        #[serde(default)]
        answers: Option<Answers>,
        #[serde(default)]
        at_ms: u64,
    },
    /// What became of a command the mod took: `queued`, `done` or `refused`.
    CommandResult {
        command_id: String,
        status: CommandStatus,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        at_ms: u64,
    },
    /// The slash commands the session can run from a client, as the mod lists them; each one
    /// replaces the last list.
    SlashCommands {
        commands: Vec<SlashCommand>,
    },
    /// What the session still has running in the background; each one replaces the last list.
    Tasks {
        tasks: Vec<BackgroundTask>,
    },
    /// The session's cron jobs; each one replaces the last list.
    Crons {
        crons: Vec<CronJob>,
    },
    /// The main conversation's model and effort, sent on a change; a missing one stays as it was, except that a new
    /// model without an effort makes the effort unknown.
    Model {
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
        #[serde(default)]
        at_ms: u64,
    },
    /// An event kind a later mod added; ignored.
    #[serde(other)]
    Unknown,
}

/// A command, monitor or other task a session has running in the background.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundTask {
    pub id: String,
    /// As Claude Code names it: `shell`, `monitor`, `workflow`, `MCP task`, `cloud session`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
}

/// A cron job set in a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    /// The cron expression.
    #[serde(default)]
    pub cron: String,
    /// Claude Code's `humanSchedule`: the expression again where it has no words for it.
    #[serde(default)]
    pub human: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub recurring: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_ms: Option<u64>,
}

/// A slash command or skill a session can run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommand {
    /// Without the `/`.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Where Claude Code says it comes from: `user`, `plugin`, `builtin`, ...
    #[serde(default)]
    pub source: String,
    /// The plugin's name, for a plugin's.
    #[serde(default)]
    pub plugin: Option<String>,
    /// A skill rather than a command.
    #[serde(default)]
    pub skill: bool,
}

/// The slash commands a session can run from a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommandList {
    pub session_id: String,
    pub commands: Vec<SlashCommand>,
    /// Set when there is no list: `unknown_session`, or `unsupported` (the session's mod never
    /// sent one).
    #[serde(default)]
    pub reason: Option<String>,
}

/// What a client asks of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Submitted as if typed; it waits for the running turn to end. With `images` the text may be
    /// empty.
    Prompt {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<PromptImage>,
    },
    /// Stops the main conversation's running turn, as Esc does.
    Abort,
    /// Ends the session as `/exit` does in the terminal.
    Stop,
    /// Text a running subagent reads at its next request.
    Note { agent_id: String, text: String },
    /// Switches the main conversation's model, effort or both, for this session only.
    SetModel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
}

/// The effort levels, lowest first.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// What a client may offer to switch a session to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub efforts: Vec<String>,
}

/// A model id as Claude Code's picker names it: `claude-opus-5-6` is `Opus 5.6`, a trailing
/// `[1m]` is ` 1M`. Anything else is given back as it is.
pub fn model_label(id: &str) -> String {
    let (base, wide) = match id.strip_suffix("[1m]") {
        Some(base) => (base, " 1M"),
        None => (id, ""),
    };
    let label = || {
        let mut parts = base.strip_prefix("claude-")?.split('-');
        let family = parts.next()?;
        let mut version: Vec<&str> = parts.collect();
        let number = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        // The release date some ids end with.
        if version.last().is_some_and(|p| p.len() == 8 && number(p)) {
            version.pop();
        }
        let short = |p: &&str| p.len() <= 2 && number(p);
        if !(1..=2).contains(&version.len()) || !version.iter().all(short) {
            return None;
        }
        let mut letters = family.chars();
        let first = letters.next().filter(char::is_ascii_lowercase)?;
        if !letters.clone().all(|c| c.is_ascii_lowercase()) {
            return None;
        }
        Some(format!(
            "{}{} {}{wide}",
            first.to_ascii_uppercase(),
            letters.as_str(),
            version.join(".")
        ))
    };
    label().unwrap_or_else(|| id.to_string())
}

/// An image attached to a prompt. A client sends `media_type` and `data`; the hub writes the file
/// and keeps `path` only: `data` never leaves the hub, and a `path` from a client is ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptImage {
    /// `image/png`, `image/jpeg`, `image/webp` or `image/gif`.
    pub media_type: String,
    /// Base64, at most 5 MB decoded; at most 4 images in a prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Where the hub keeps the file, set by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandStatus {
    /// At the hub, waiting for the mod to take it.
    Pending,
    /// The mod took it.
    Delivered,
    /// A prompt waiting behind the running turn.
    Queued,
    /// The prompt's turn started, the turn was aborted, or the note was accepted.
    Done,
    /// Not carried out; `reason` says why.
    Refused,
    /// The mod took it and never said what became of it (a reload, the session's end).
    Lost,
}

impl CommandStatus {
    pub fn is_final(self) -> bool {
        matches!(
            self,
            CommandStatus::Done | CommandStatus::Refused | CommandStatus::Lost
        )
    }
}

/// A command and where it stands, as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandInfo {
    pub session_id: String,
    pub command_id: String,
    pub action: Action,
    pub status: CommandStatus,
    /// Why it was refused or lost: `unknown_session`, `bad_command`, `bad_image`, `image_too_big`, `unsupported` (the session's mod
    /// is too old), `session_ended`, `agent_gone`, `not_busy` (nothing to abort), `not_delivered`
    /// (the mod didn't take it in time), `no_result`, `reload`, for a `set_model` also
    /// `no_terminal`, `unknown_model`, `no_effort` or `not_switched`, or the session's own words.
    #[serde(default)]
    pub reason: Option<String>,
    /// The name of the device that sent it.
    #[serde(default)]
    pub by: Option<String>,
    pub sent_ms: u64,
    pub updated_ms: u64,
}

/// A command as the hub hands it to the mod.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModCommand {
    pub command_id: String,
    /// A prompt's text already ends with a line `[Image: <path>]` per image.
    #[serde(flatten)]
    pub action: Action,
    /// The files of the prompt's images, which the mod lets Claude read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// The machine whose orchestrator sent this prompt: it is not the user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_peer: Option<String>,
}

/// What two hubs say to each other, the same in both directions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PeerFrame {
    /// Whether this hub has an orchestrator: first after the login, then on each change.
    State { orchestrator: bool },
    Message {
        /// Random hex from the sending hub; a repeat is delivered once.
        id: String,
        text: String,
    },
    /// Answers a `Message`.
    Result {
        id: String,
        accepted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    #[serde(other)]
    Other,
}

/// `POST /mod/peer`: the orchestrator's `peer` tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRequest {
    pub session_id: String,
    #[serde(flatten)]
    pub action: PeerAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PeerAction {
    List,
    Send { to: String, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerReply {
    pub known: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<PeerInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    pub name: String,
    pub status: PeerStatus,
    /// The peer has an orchestrator, as it last said.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub orchestrator: bool,
    /// Since when the status has held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerStatus {
    Connected,
    Unreachable,
    /// Revoked, or a bad token: it has to be paired again.
    Refused,
    /// Listed in the config with no credential yet.
    NotPaired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionSide {
    /// The answer the hub gave reached the model.
    Hub,
    /// The terminal dialog was answered first.
    Terminal,
    /// The turn was aborted, or the dialog failed.
    Aborted,
}

/// Answers keyed by the question's text, as `AskUserQuestion`'s result has them: an option's label,
/// labels joined with ", " for a multi-select question, or free text (the "Other" answer).
pub type Answers = BTreeMap<String, String>;

/// One of an `AskUserQuestion` call's questions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
    /// Whatever else the tool's input had for this question (`kind`, `min`, `max`, ...), as given.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub preview: Option<String>,
}

/// `POST /mod/ask`: opens the question (or finds it) and waits for an answer, up to the poll hold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskRequest {
    pub session_id: String,
    /// The `AskUserQuestion` call's `tool_use_id`.
    pub question_id: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskStatus {
    /// No answer yet: ask again.
    Open,
    /// A client answered: `answers` holds it.
    Answered,
    /// Settled some other way: stop asking.
    Closed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskReply {
    pub known: bool,
    pub status: AskStatus,
    #[serde(default)]
    pub answers: Option<Answers>,
}

/// `POST /mod/question`: the mod's `ask` tool. Opens a detached question and answers at once; the
/// answer reaches the session later as a prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionRequest {
    pub session_id: String,
    /// `ask-` and letters, digits and dashes, 64 characters at most.
    pub question_id: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionReply {
    pub known: bool,
    pub status: AskStatus,
    /// `bad_question`: the request was refused.
    #[serde(default)]
    pub error: Option<String>,
}

/// A question waiting for an answer, as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenQuestion {
    pub session_id: String,
    pub question_id: String,
    pub agent_id: Option<String>,
    pub questions: Vec<Question>,
    pub asked_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionOutcome {
    /// A client's answer, sent to the session.
    Answered,
    AnsweredInTerminal,
    /// The turn was aborted.
    Aborted,
    /// Abandoned: the session ended, the mod reloaded or stopped asking.
    Gone,
}

/// The hub's answer to every mod request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModReply {
    pub known: bool,
    /// Commands for the mod to run, on `/mod/poll`'s reply.
    #[serde(default)]
    pub commands: Vec<ModCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub uuid: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub at_ms: u64,
    pub role: Role,
    pub door: String,
    #[serde(default)]
    pub is_meta: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Text {
        text: String,
        #[serde(default)]
        truncated: bool,
    },
    Thinking {
        /// Claude Code's summary of the turn so far, when the block holds one (2.1.332). Other
        /// thinking is sent without its text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
    },
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        #[serde(default)]
        is_error: bool,
        text: String,
        #[serde(default)]
        truncated: bool,
        /// The result's images, without their bytes: fetch one with `ClientMsg::ToolImage`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<ResultImage>,
    },
    Other {
        kind: String,
    },
}

/// An image in a tool result: what it is and how big, not the bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultImage {
    pub media_type: String,
    /// Decoded size.
    pub bytes: u64,
}

/// Names an image of a tool call: the `index`th image of the call `tool_use_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolImageRef {
    pub session_id: String,
    /// The agent whose transcript holds the call; none for the session's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub tool_use_id: String,
    pub index: u32,
}

/// An agent as the mod sends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub agent_type: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub name: Option<String>,
    pub status: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub started_ms: Option<u64>,
    /// The agent's context as of its last response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextInfo>,
    /// Tokens the agent's own requests used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
    /// The folder the agent works in: its own (a worktree), else the session's. None from an older mod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

/// An agent as the hub keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    #[serde(flatten)]
    pub info: AgentInfo,
    pub first_seen_ms: u64,
    pub ended_ms: Option<u64>,
    pub report_status: Option<String>,
    /// The agent has a turn running.
    #[serde(default)]
    pub busy: bool,
    /// Its share of the weekly limits: `own` is its file, `total` adds everything under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<SpendInfo>,
}

/// Percent of each weekly limit, as the usage daemon's weights and scales give it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spend {
    /// Of the all-models limit.
    pub all: f64,
    /// Of each model-scoped limit whose model was used in the window.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scoped: Vec<ScopedSpend>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopedSpend {
    /// The limit's model, by display name.
    pub model: String,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpendInfo {
    pub own: Spend,
    pub total: Spend,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ended {
    pub reason: Option<String>,
    pub at_ms: u64,
}

fn claude_backend() -> String {
    "claude".to_string()
}

/// What a session's backend can do, so a client hides what it can't. A hub that doesn't say means
/// all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub notes: bool,
    pub tool_images: bool,
    pub spend: bool,
}

impl Default for Capabilities {
    fn default() -> Capabilities {
        Capabilities {
            notes: true,
            tool_images: true,
            spend: true,
        }
    }
}

/// How much of one of a backend's limits is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitInfo {
    /// `5h`, `weekly`, ...
    pub label: String,
    pub percent: f64,
    #[serde(default)]
    pub resets_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub machine: String,
    pub cwd: String,
    pub repo_root: Option<String>,
    pub repo_remote: Option<String>,
    pub branch: Option<String>,
    pub tmux_pane: Option<String>,
    pub tmux: Option<String>,
    /// The session's title.
    pub name: Option<String>,
    pub model: Option<String>,
    /// The main conversation's effort level, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What a client may switch the session to; absent when it can't switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Controls>,
    pub agent_type: Option<String>,
    pub first_seen_ms: u64,
    pub last_hello_ms: u64,
    pub hellos: u32,
    pub connected: bool,
    /// The main conversation has a turn running.
    pub busy: bool,
    pub ended: Option<Ended>,
    /// The main conversation's context, once the mod has sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextInfo>,
    /// The session this one replaced by `/clear`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared_from: Option<String>,
    /// `own`: the main conversation; `total`: with every agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<SpendInfo>,
    /// When a turn of the session or one of its agents last started or ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_ms: Option<u64>,
    /// What the session has running in the background; only while it is connected and not ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<BackgroundTask>,
    /// The session's cron jobs; only while it is connected and not ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crons: Vec<CronJob>,
    /// What runs the session: `claude`, `codex`, ...
    #[serde(default = "claude_backend")]
    pub backend: String,
    #[serde(default)]
    pub capabilities: Capabilities,
    /// The plan limits the session's backend reports itself; Claude's are in `UsageInfo`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<LimitInfo>,
    /// Set on a session that isn't an ordinary one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SessionRole>,
    /// The repo the session started in, as the hub found it; `cwd`, `repo_root` and `branch`
    /// follow the shell. Boxed to keep `Event`'s variants close in size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Box<QueueProject>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionRole {
    /// The machine's orchestrator: clients show it apart from the other sessions.
    Orchestrator,
    #[serde(other)]
    Other,
}

/// What a notification is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    /// An open question.
    Question,
    /// A main-conversation turn ended.
    Turn,
    /// Sent by the session through `POST /mod/notify`.
    Notify,
    /// A decision or problem in the review queue; `Notification::item_id` names the item.
    Review,
    #[serde(other)]
    Other,
}

/// The question a `Question` notification stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationQuestion {
    pub question_id: String,
    /// The option labels; only when the question set holds exactly one question.
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub multi_select: bool,
}

/// Something a device may show the user. Standing until withdrawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub session_id: String,
    pub kind: NotificationKind,
    pub title: String,
    pub text: String,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<NotificationQuestion>,
    /// The review queue item a `Review` notification stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// The device ids it is for; empty for every device.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
}

impl Notification {
    pub fn is_for(&self, device_id: &str) -> bool {
        self.devices.is_empty() || self.devices.iter().any(|d| d == device_id)
    }
}

/// `POST /mod/notify`: a notification from the session itself, for every device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyRequest {
    pub session_id: String,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyReply {
    pub known: bool,
    #[serde(default)]
    pub notification_id: Option<String>,
    /// The paired devices connected now.
    #[serde(default)]
    pub devices: usize,
}

/// What kind of thing a review queue item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueKind {
    Done,
    Problem,
    Action,
    Decision,
    #[serde(other)]
    Other,
}

/// The project a queue item belongs to: the folder's git remote, so the same repo on two machines
/// is one project, or the folder on its machine when there is no remote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueProject {
    pub id: String,
    /// What to show: the folder's name, as [`project_name`] gives it.
    pub name: String,
    /// The folder on the machine that posted: the repo root, else the session's cwd.
    pub path: String,
}

impl QueueProject {
    /// The session's project: the one the hub found, else that of the folder in its last hello.
    pub fn of(info: &SessionInfo) -> QueueProject {
        info.project.as_deref().cloned().unwrap_or_else(|| {
            QueueProject::in_folder(
                &info.machine,
                info.repo_root.as_deref(),
                info.repo_remote.as_deref(),
                &info.cwd,
            )
        })
    }

    /// The project of a folder: the repo at `repo_root` with its `origin`, else `cwd` alone.
    pub fn in_folder(
        machine: &str,
        repo_root: Option<&str>,
        remote: Option<&str>,
        cwd: &str,
    ) -> QueueProject {
        let path = repo_root.unwrap_or(cwd).to_string();
        let name = project_name(repo_root, cwd);
        let id = remote
            .and_then(normalize_remote)
            .unwrap_or_else(|| format!("path:{machine}:{path}"));
        QueueProject { id, name, path }
    }
}

/// The repository's folder name, or the working directory's. A Claude Code worktree
/// (`<repo>/.claude/worktrees/<name>`) counts as its repository.
pub fn project_name(repo_root: Option<&str>, cwd: &str) -> String {
    let path = repo_root.filter(|r| !r.is_empty()).unwrap_or(cwd);
    let path = path
        .split_once("/.claude/worktrees/")
        .map_or(path, |(repo, _)| repo);
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if name.is_empty() {
        path.to_string()
    } else {
        name.to_string()
    }
}

/// A git remote as `host/path`: scheme, `user@`, port, a trailing `/` and `.git` dropped, the host
/// lowercased; the scp form `host:path` reads as `host/path`. `None` for a remote with no host
/// (`file://` URLs, plain paths) or no path.
pub fn normalize_remote(remote: &str) -> Option<String> {
    let remote = remote.trim();
    let (authority, path) = if let Some((_, rest)) = remote.split_once("://") {
        rest.split_once('/').unwrap_or((rest, ""))
    } else {
        let (host, path) = remote.split_once(':')?;
        if host.contains('/') {
            return None;
        }
        (host, path)
    };
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).trim_matches('/');
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("{}/{}", host.to_lowercase(), path))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A path or a URL.
    pub target: String,
}

/// A file the hub keeps for a queue item; fetch it with `ClientMsg::QueueFile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueFile {
    /// The copy's name in the hub's store; it changes when a post replaces the file.
    pub id: String,
    /// The source's file name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub size: u64,
    pub media_type: String,
}

/// A file a post attaches, by path (relative to the session's working directory).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRequest {
    pub path: String,
    #[serde(default)]
    pub label: Option<String>,
}

/// The most bytes one `QueueFileChunk` carries.
pub const FILE_CHUNK: usize = 1024 * 1024;

/// A chunk of a queue file, or why there is none. `reason` is `unknown_item`, `unknown_file`,
/// `bad_offset` or `read_failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueFileChunk {
    pub item_id: String,
    pub index: u32,
    pub offset: u64,
    /// The file's whole size.
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    /// Base64; the last chunk ends at `size`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The user's answer to a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueAnswer {
    pub text: String,
    /// The device's name.
    pub by: String,
    pub at_ms: u64,
    /// The session the answer went to.
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub project: QueueProject,
    /// The poster's key; a post with the same key in the same project updates the item.
    pub key: String,
    pub kind: QueueKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// Indexes of the lines the user hasn't seen, after an update.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_lines: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<QueueLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<QueueFile>,
    /// A decision's default.
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// The session that posted it.
    pub session_id: String,
    pub machine: String,
    pub posted_ms: u64,
    pub updated_ms: u64,
    pub updates: u32,
    /// Clients sort by it, oldest first.
    pub order_ms: u64,
    #[serde(default)]
    pub seen_ms: Option<u64>,
    #[serde(default)]
    pub done_ms: Option<u64>,
    /// A device's name, or `lead`.
    #[serde(default)]
    pub done_by: Option<String>,
    #[serde(default)]
    pub answer: Option<QueueAnswer>,
    /// When it was cleared (seen, done for an action, or closed by the lead); it is dropped 48 hours
    /// later.
    #[serde(default)]
    pub cleared_ms: Option<u64>,
}

/// The queue of every project, and when the user last opened it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueList {
    pub items: Vec<QueueItem>,
    #[serde(default)]
    pub last_opened_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueMark {
    Seen,
    /// To the back of the queue; changes the order only.
    Back,
    Done,
}

/// `POST /mod/review`: the session's use of the review queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRequest {
    pub session_id: String,
    #[serde(flatten)]
    pub action: ReviewAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReviewAction {
    Post {
        key: String,
        kind: QueueKind,
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        links: Vec<QueueLink>,
        #[serde(default)]
        files: Vec<FileRequest>,
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        options: Vec<String>,
    },
    List,
    Close {
        key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReviewReply {
    pub known: bool,
    #[serde(default)]
    pub error: Option<String>,
    /// The item a post or close touched.
    #[serde(default)]
    pub item: Option<QueueItem>,
    /// The session's project's items, for a list.
    #[serde(default)]
    pub items: Vec<QueueItem>,
    #[serde(default)]
    pub last_opened_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionState {
    pub info: SessionInfo,
    pub agents: Vec<Agent>,
    pub rows: Vec<Row>,
    /// Open questions, oldest first.
    #[serde(default)]
    pub questions: Vec<OpenQuestion>,
    /// Standing notifications, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notifications: Vec<Notification>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HubInfo {
    pub machine: String,
    /// The hub's identity, the one in the pairing payload.
    pub hub_id: String,
    /// Random per start, so a client can tell a restarted hub.
    pub run_id: String,
    pub started_ms: u64,
    pub version: String,
    /// What this hub offers beyond the base protocol.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum ServerMsg {
    Snapshot {
        hub: HubInfo,
        seq: u64,
        sessions: Vec<SessionState>,
        /// Standing review notifications whose poster isn't in `sessions`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notifications: Vec<Notification>,
    },
    Event {
        seq: u64,
        event: Event,
    },
    /// Answers `Pair` and `Auth`. `token` is the one to present next time.
    Welcome {
        device_id: String,
        token: String,
        hub: HubInfo,
        /// The hub's current addresses, in its order; empty when it has none or is older. A client
        /// replaces its saved list with them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        addresses: Vec<String>,
    },
    /// Answers an `Auth` whose `resume` could be honoured: the events after `from_seq` up to `seq`
    /// follow as ordinary `Event` messages, then live ones.
    Resumed {
        from_seq: u64,
        seq: u64,
    },
    /// `bad_code`, `bad_token`, `revoked` or `bad_message`; the hub closes after it.
    Refused {
        reason: String,
    },
    /// Answers `ClientMsg::Answer`. `reason` when refused: `stale` (settled already),
    /// `unknown_question`, `unknown_session` or `bad_answer`.
    AnswerResult {
        session_id: String,
        question_id: String,
        accepted: bool,
        #[serde(default)]
        reason: Option<String>,
    },
    /// A command's state: to every client on each change and after the login's catch-up; to the
    /// sender alone when the hub refused it outright or it was sent again.
    Command(CommandInfo),
    /// Answers `ClientMsg::History`, to the sender alone.
    History(HistoryPage),
    /// Answers `ClientMsg::Roots`, to the sender alone.
    Roots(StartOptions),
    /// Answers `ClientMsg::Folder`, to the sender alone.
    Folder(FolderListing),
    /// Answers `ClientMsg::CreateFolder`, to the sender alone.
    FolderCreated(FolderCreated),
    /// A start's state: to every client on each change; to the sender alone when it was sent again.
    /// Not in the numbered events and not replayed after a reconnect: send the start again to learn
    /// its state. `ready` may arrive just before the session's own `SessionUpdated`.
    Start(StartInfo),
    /// The machine's plan usage: after the login's catch-up, to every client when it changes, and
    /// to the sender alone in answer to `ClientMsg::Usage`.
    Usage(UsageInfo),
    /// The machine's locks and landings: after the login's catch-up and to every client when it
    /// changes. Only from a hub with feature `locks`.
    Locks(LocksInfo),
    /// To a peer hub, which gets nothing else after its `Welcome`.
    Peer {
        frame: PeerFrame,
    },
    /// Answers `ClientMsg::Projects`, to the sender alone.
    Projects(ProjectList),
    /// Answers `ClientMsg::ProjectSessions`, to the sender alone.
    ProjectSessions(ProjectSessions),
    /// Answers `ClientMsg::SlashCommands`, to the sender alone.
    SlashCommands(SlashCommandList),
    /// Answers `ClientMsg::Image`, to the sender alone.
    Image(ImageData),
    /// Answers `ClientMsg::QueueFile`, to the sender alone.
    QueueFile(QueueFileChunk),
    /// The sessions this device watches: answers `ClientMsg::Watch` and follows the login's catch-up.
    Watching {
        session_ids: Vec<String>,
    },
    /// The review queue of every project: after the login's catch-up, resumed or not, and again
    /// after a lag. Not in the numbered events.
    Queue(QueueList),
    /// A change to the queue, to every client: the items that changed or came, the ids dropped, and
    /// the user's last look (always the current value).
    QueueChanged {
        #[serde(default)]
        items: Vec<QueueItem>,
        #[serde(default)]
        removed: Vec<String>,
        #[serde(default)]
        last_opened_ms: Option<u64>,
    },
    /// Answers `ClientMsg::QueueMark` and `QueueAnswer`, to the sender alone. `reason` when
    /// refused: `unknown_item`, `not_action`, `not_decision`, `bad_answer` or `no_session`.
    QueueResult {
        item_id: String,
        accepted: bool,
        #[serde(default)]
        reason: Option<String>,
        /// The session an answer went to.
        #[serde(default)]
        session_id: Option<String>,
    },
    /// Answers `ClientMsg::GitLog`, to the sender alone.
    GitLog(GitLogPage),
    /// Answers `ClientMsg::GitCommit`, to the sender alone.
    GitCommit(GitCommitInfo),
    /// Answers `ClientMsg::GitStatus`, to the sender alone.
    GitStatus(GitStatusInfo),
    /// Answers `ClientMsg::GitDiff`, to the sender alone.
    GitDiff(GitDiffText),
}

/// A stored prompt image, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageData {
    /// The path asked for.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// `bad_path` or `not_found`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For a tool image: the request, echoed (`path` is empty). `reason` is `not_found`,
    /// `not_image`, `too_big`, `read_failed`, or a session lookup's (`bad_request`,
    /// `unknown_session`, `unknown_agent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolImageRef>,
}

/// The folders under the roots that have past sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectList {
    /// Most recently used first.
    pub projects: Vec<KnownProject>,
    /// Set when there is no list: `off` (no roots configured).
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownProject {
    /// As `StartOptions::roots` gives it.
    pub root: String,
    /// Under the root, `/`-separated; empty for the root itself.
    pub path: String,
    /// The folder's own name.
    pub name: String,
    /// Past sessions with a user prompt.
    pub sessions: u32,
    /// When the newest of their transcripts was written.
    pub last_ms: u64,
    /// Sessions in this folder on the board now, ended ones not counted.
    #[serde(default)]
    pub live: u32,
}

/// A project's past sessions, most recent first, at most 50.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessions {
    pub root: String,
    pub path: String,
    pub sessions: Vec<PastSession>,
    /// Set when there is no list: `unknown_root`, `bad_path`, `not_found`, `not_a_folder` or
    /// `read_failed`.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PastSession {
    pub session_id: String,
    /// The custom or AI title, else the first prompt's first line (at most 120 characters).
    pub title: String,
    /// When its transcript was last written.
    pub last_ms: u64,
    /// On the board and not ended: open it instead of resuming it.
    #[serde(default)]
    pub live: bool,
    /// Absent for Claude's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
}

/// The plan usage the local `claude-usage` daemon recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageInfo {
    pub available: bool,
    /// When available: the usage window's payload, the JSON of `claude_usage::view::View`
    /// (`generated_at`, `state` as in the daemon's `state.json`, and `history`).
    #[serde(default)]
    pub view: Option<serde_json::Value>,
    /// When unavailable: `off` (the hub reads no usage), `no_daemon` (no `state.json` or
    /// `usage.db` yet) or `read_failed`.
    #[serde(default)]
    pub reason: Option<String>,
    /// When the hub read it.
    pub updated_ms: u64,
}

/// Who holds and waits for the machine's locks, and the landings running, as the hub read them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocksInfo {
    pub machine: String,
    pub resources: Vec<LockResource>,
    pub landings: Vec<LandingRun>,
    /// When the hub read them.
    pub updated_ms: u64,
}

/// One lock: `machine` or `need-<name>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockResource {
    pub name: String,
    pub holders: Vec<LockRun>,
    /// The queue's order, then those of copies of `workflow-lock` without the queue (no `place`),
    /// by when they started waiting.
    pub waiters: Vec<LockRun>,
}

/// A process holding or waiting for a lock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockRun {
    pub pid: u32,
    pub repo: String,
    pub session: String,
    /// The hub's own session this one is, when it can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub command: String,
    pub since_ms: u64,
    /// `build`, `quiet` or `load`; only on the machine's entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// A waiter's place in the queue, from 1; waiters with the same place start together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<u32>,
    /// A `--first` ticket.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    /// In a group of builds that share a place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub together: bool,
}

/// `1st`, `2nd`, `3rd`, `4th`, `11th`, `21st`, `111th`.
pub fn ordinal(n: u32) -> String {
    let suffix = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// A `workflow-land` run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LandingRun {
    pub pid: u32,
    pub repo: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub command: String,
    pub since_ms: u64,
    pub branch: String,
    pub step: String,
}

/// Where sessions can be started and with what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartOptions {
    /// The roots from the hub's config, as absolute paths; empty when starting is off.
    pub roots: Vec<String>,
    /// The models a start may name.
    pub models: Vec<String>,
    /// What a start without a model gets; absent: claude's own default.
    #[serde(default)]
    pub default_model: Option<String>,
    /// Every backend, Claude first, when there is more than one; else empty. The fields above
    /// are Claude's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backends: Vec<BackendOptions>,
}

/// What a start can ask of one backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackendOptions {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    /// Whether a start may name an agent.
    #[serde(default)]
    pub agents: bool,
}

/// A folder's subfolders, its git state and the agents a session there can run as.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderListing {
    pub root: String,
    /// Under the root, `/`-separated; empty for the root itself.
    pub path: String,
    /// Sorted by name; hidden ones left out.
    pub folders: Vec<FolderEntry>,
    /// This folder is a git repo's top (it has a `.git`).
    #[serde(default)]
    pub git: bool,
    #[serde(default)]
    pub branch: Option<String>,
    /// The folder's and its parents' (up to the root) project agents, then the user's; one per name.
    #[serde(default)]
    pub agents: Vec<AgentChoice>,
    /// Set when there is no listing: `unknown_root`, `bad_path` (not a plain path under the root),
    /// `not_found`, `not_a_folder` or `read_failed`.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    #[serde(default)]
    pub git: bool,
    /// The checked-out branch, or the commit's first 12 hex digits when detached.
    #[serde(default)]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentChoice {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// `project` or `user`.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderCreated {
    pub root: String,
    /// The parent, under the root.
    pub path: String,
    pub name: String,
    /// Set when it wasn't created: `unknown_root`, `bad_path`, `not_found`, `not_a_folder`,
    /// `bad_name` (not one plain name, or hidden), `exists` or `create_failed`.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartStatus {
    /// Checked and being started.
    Starting,
    /// `claude` was typed into its tmux pane; waiting for the session's mod to say hello.
    Launched,
    /// The session's mod said hello: it is on the board.
    Ready,
    /// `reason` says why. A session that says hello later still turns `ready`.
    Failed,
}

/// A session the hub was asked to start, and where that stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartInfo {
    pub start_id: String,
    pub root: String,
    pub path: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    /// The session this start resumes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<String>,
    /// What runs the session; absent: Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    pub status: StartStatus,
    /// The id the session will have; set once the start was checked.
    #[serde(default)]
    pub session_id: Option<String>,
    /// The tmux pane (`%12`) the session runs in.
    #[serde(default)]
    pub tmux_pane: Option<String>,
    /// `off` (no roots configured), `unknown_root`, `bad_path`, `not_found`, `not_a_folder`,
    /// `unknown_model`, `unknown_agent`, `bad_start` (a malformed request, or an agent with a
    /// resume), `bad_resume` (no such transcript, or not of this folder), `live` (the session to
    /// resume is on the board: open it), `tmux_failed` (tmux's
    /// error in `output`), `untrusted` (claude asks in its pane whether to trust the folder and
    /// the hub didn't answer it; answered there, the start turns `ready`) or `no_hello` (no hello
    /// in time); for the last two `output` has the pane's last lines. `unknown_backend`, and
    /// `launch_failed` with the backend's words in `output`. `running` (an orchestrator runs
    /// already, and `session_id` is that session's).
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    /// The hub answered claude's trust dialog for the folder itself (a git repo not opened by hand
    /// before); set while `launched`, and kept.
    #[serde(default)]
    pub trusted: bool,
    /// The name of the device that asked.
    #[serde(default)]
    pub by: Option<String>,
    pub sent_ms: u64,
    pub updated_ms: u64,
}

/// A page of a conversation's older rows, read from the session's transcript files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub session_id: String,
    /// The subagent whose conversation it is; absent for the main one.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// The request's `before`, echoed.
    #[serde(default)]
    pub before: Option<String>,
    /// Oldest first, the rows just before `before` (the newest rows without it). Each is the row the
    /// mod sent live, with `door` `history` and `at_ms` the transcript's timestamp. The mod's `queue`
    /// rows are in no transcript, so never here.
    pub rows: Vec<Row>,
    /// No row comes before the first one: the conversation's start.
    pub start: bool,
    /// Set when there is no page: `unknown_session` (no transcript found for it), `unknown_agent`,
    /// `unknown_row` (`before` isn't in the transcript, such as a `queue` row: ask with an older
    /// one), `bad_request` or `read_failed`.
    #[serde(default)]
    pub reason: Option<String>,
}

/// The first message a client sends; the hub says nothing before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Pairing with a one-time code. `name` is the device's, as the user sees it in `clients`.
    Pair { code: String, name: String },
    Auth {
        token: String,
        #[serde(default)]
        resume: Option<Resume>,
    },
    /// After the login: answers an open question. The hub replies with `AnswerResult`.
    Answer {
        session_id: String,
        question_id: String,
        answers: Answers,
    },
    /// After the login: asks a session to act. `command_id` is the client's, unique per session; the
    /// same id again is answered with the command's state and not run twice. The hub answers with
    /// `ServerMsg::Command`.
    Command {
        session_id: String,
        command_id: String,
        action: Action,
    },
    /// After the login: asks for a page of a conversation's older rows, the main one or a
    /// subagent's, before the row `before` names (the newest without it). `limit` defaults to 100,
    /// at most 500. Works for sessions that ended or that the hub saw before a restart while their
    /// files are on disk. The hub answers with `ServerMsg::History`.
    History {
        session_id: String,
        #[serde(default)]
        agent_id: Option<String>,
        #[serde(default)]
        before: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// After the login: asks for the roots and models. The hub answers with `ServerMsg::Roots`.
    Roots,
    /// After the login: lists a folder under a root (`path` empty for the root itself). The hub
    /// answers with `ServerMsg::Folder`.
    Folder {
        root: String,
        #[serde(default)]
        path: String,
    },
    /// After the login: makes the folder `name` in the folder `path` under `root`. The hub answers
    /// with `ServerMsg::FolderCreated`.
    CreateFolder {
        root: String,
        #[serde(default)]
        path: String,
        name: String,
    },
    /// After the login: starts `claude` in a folder under a root, in a new window of the hub's tmux
    /// session. `start_id` is the client's, unique per hub; the same id again is answered with that
    /// start's state and starts nothing. `model` must be one of `StartOptions::models` and `agent`
    /// one of the folder's `agents`. The hub answers with `ServerMsg::Start`.
    Start {
        start_id: String,
        root: String,
        #[serde(default)]
        path: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        agent: Option<String>,
        /// A past session of this folder to resume (`claude --resume <id>`, the session keeps its
        /// id). No `agent`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume: Option<String>,
        /// Absent: Claude.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backend: Option<String>,
    },
    /// After the login: starts the machine's orchestrator session. `start_id` as for `Start`. The
    /// hub answers with `ServerMsg::Start`. Only for a hub with the feature `orchestrator`; an
    /// older one ignores it.
    StartOrchestrator { start_id: String },
    /// After the login: asks for the folders with past sessions. The hub answers with
    /// `ServerMsg::Projects`.
    Projects,
    /// After the login: asks for a folder's past sessions. The hub answers with
    /// `ServerMsg::ProjectSessions`.
    ProjectSessions {
        root: String,
        #[serde(default)]
        path: String,
    },
    /// After the login: asks for the slash commands a session can run. The hub answers with
    /// `ServerMsg::SlashCommands`. Run one by sending a prompt whose text is `/<name>[ args]`.
    SlashCommands { session_id: String },
    /// After the login: asks for an image the hub stored for a prompt, by the `path` of its
    /// `PromptImage`. The hub answers with `ServerMsg::Image`; an older hub doesn't answer.
    Image { path: String },
    /// After the login: asks for the usage again. The hub answers with `ServerMsg::Usage`.
    Usage,
    /// After the login: starts or stops watching a session, so its turn ends notify this device.
    /// The hub answers with `ServerMsg::Watching`.
    Watch { session_id: String, watch: bool },
    /// After the login: the user opened the session; its turn and notify notifications are withdrawn.
    Opened { session_id: String },
    /// After the login: asks for an image of a tool result, or of a file a `SendUserFile` call
    /// delivered. The hub answers with `ServerMsg::Image` whose `tool` echoes this; a hub without
    /// `tool_image` in its features doesn't answer.
    ToolImage(ToolImageRef),
    /// From a hub logged in as a peer; ignored from any other device.
    Peer { frame: PeerFrame },
    /// After the login: marks a queue item seen, sends it to the back, or marks an action done.
    /// The hub answers with `ServerMsg::QueueResult`.
    QueueMark { item_id: String, mark: QueueMark },
    /// After the login: asks for the bytes of a queue item's file from `offset`, at most
    /// `FILE_CHUNK`. The hub answers with `ServerMsg::QueueFile`; a hub without `queue_files` in
    /// its features doesn't answer.
    QueueFile {
        item_id: String,
        index: u32,
        offset: u64,
    },
    /// After the login: the user opened the queue. The hub tells every client with
    /// `ServerMsg::QueueChanged`.
    QueueOpened,
    /// After the login: answers a decision, which goes to a session of its project as a prompt.
    /// The hub answers with `ServerMsg::QueueResult`.
    QueueAnswer { item_id: String, text: String },
    /// After the login: pages the log of the repo a session (or one of its agents) is in. `tips`
    /// is empty on the first page; later pages send the first page's back with `skip`. `limit`
    /// defaults to 200, at most 500. The hub answers with `ServerMsg::GitLog`.
    GitLog {
        session_id: String,
        #[serde(default)]
        agent_id: Option<String>,
        #[serde(default)]
        skip: u32,
        #[serde(default)]
        tips: Vec<String>,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// After the login: asks for a commit's message and files. The hub answers with
    /// `ServerMsg::GitCommit`.
    GitCommit {
        session_id: String,
        #[serde(default)]
        agent_id: Option<String>,
        oid: String,
    },
    /// After the login: asks for the uncommitted changes. The hub answers with
    /// `ServerMsg::GitStatus`.
    GitStatus {
        session_id: String,
        #[serde(default)]
        agent_id: Option<String>,
    },
    /// After the login: asks for one file's diff. The hub answers with `ServerMsg::GitDiff`.
    GitDiff(GitDiffRef),
}

/// Which file's diff, in which folder; `ClientMsg::GitDiff` and its reply carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffRef {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub source: GitDiffSource,
    /// The commit, for `GitDiffSource::Commit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    pub path: String,
    /// The path before a rename or copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitDiffSource {
    Commit,
    Staged,
    Unstaged,
    Untracked,
}

/// A page of a repo's log, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLogPage {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The request's `skip`, echoed.
    #[serde(default)]
    pub skip: u32,
    /// The commits the log starts from: send them back to ask the next page.
    #[serde(default)]
    pub tips: Vec<String>,
    /// The work tree's top, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<GitHead>,
    #[serde(default)]
    pub commits: Vec<GitCommit>,
    /// More commits follow this page.
    #[serde(default)]
    pub more: bool,
    /// Set when there is no page: `bad_request`, `unknown_session`, `unknown_agent`, `no_folder`,
    /// `no_repo`, `no_git`, `unknown_commit`, `timeout`, `too_large` or `git_failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What HEAD is: the branch it is on (none when detached) and its commit (none in an empty repo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHead {
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub oid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommit {
    pub oid: String,
    #[serde(default)]
    pub parents: Vec<String>,
    pub author: String,
    #[serde(default)]
    pub email: String,
    /// The author time.
    pub time_ms: u64,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<GitRefLabel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitRefLabel {
    pub name: String,
    pub kind: GitRefKind,
    /// The local branch HEAD is on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitRefKind {
    /// A local branch.
    Branch,
    /// The remote branch a local one tracks.
    Remote,
    Tag,
    /// A detached HEAD.
    Head,
    #[serde(other)]
    Other,
}

/// A commit's message and the files it changed against its first parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommitInfo {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The request's, echoed.
    pub oid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<GitCommit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committer_time_ms: Option<u64>,
    /// The whole message.
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub files: Vec<GitFile>,
    /// There were more files than the list holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub files_cut: bool,
    /// Set when there is no commit: as `GitLogPage::reason`, plus `not_found`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// One letter: A, M, D, R, C, T or U.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletions: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
}

/// The uncommitted changes of a work tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusInfo {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// None when detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    #[serde(default)]
    pub staged: Vec<GitFile>,
    #[serde(default)]
    pub unstaged: Vec<GitFile>,
    #[serde(default)]
    pub untracked: Vec<GitFile>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub files_cut: bool,
    /// Set when there is no status: as `GitLogPage::reason`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One file's diff: the unified diff from the first `@@` on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffText {
    /// The request, echoed.
    pub diff: GitDiffRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default)]
    pub text: String,
    /// The diff's full line count when known.
    #[serde(default)]
    pub lines: u32,
    /// The text was cut short.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// Set when there is no diff: as `GitLogPage::reason`, plus `not_found`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The last event a client saw, and the hub run it saw it in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resume {
    pub run_id: String,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    SessionUpdated(SessionInfo),
    SessionRemoved {
        session_id: String,
    },
    AgentUpdated {
        session_id: String,
        agent: Agent,
    },
    Row {
        session_id: String,
        row: Row,
    },
    Turn {
        session_id: String,
        agent_id: Option<String>,
        busy: bool,
        reason: Option<String>,
        /// When the turn started or ended, as the hub saw it.
        #[serde(default)]
        at_ms: Option<u64>,
    },
    Gap {
        session_id: String,
        dropped: u64,
    },
    QuestionOpened(OpenQuestion),
    QuestionClosed {
        session_id: String,
        question_id: String,
        outcome: QuestionOutcome,
        /// The answers that reached the model, when known.
        answers: Option<Answers>,
        /// The name of the device that answered.
        by: Option<String>,
    },
    Notification(Notification),
    NotificationWithdrawn {
        session_id: String,
        notification_id: String,
        /// `settled`, `replaced`, `opened` or `dropped`.
        reason: String,
    },
}

/// A share of a usage limit, to a tenth of a percent: `0%` for none, `<0.1%` for one that would
/// round to `0.0%`.
pub fn pct(v: f64) -> String {
    if v <= 0.0 {
        return "0%".to_string();
    }
    let tenths = format!("{v:.1}");
    if tenths == "0.0" {
        "<0.1%".to_string()
    } else {
        format!("{tenths}%")
    }
}

/// A session's or an agent's share of a usage limit: one decimal from 1%, up to three below it, and
/// `<0.001%` for one that would round to none.
pub fn share_pct(v: f64) -> String {
    if v <= 0.0 {
        "0%".to_string()
    } else if v >= 1.0 {
        format!("{v:.1}%")
    } else {
        let thousandths = format!("{v:.3}");
        match thousandths.trim_end_matches('0').trim_end_matches('.') {
            "0" => "<0.001%".to_string(),
            short => format!("{short}%"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tool_result_images() {
        let old: Block =
            serde_json::from_value(json!({"type": "tool_result", "tool_use_id": "t", "text": "x"}))
                .unwrap();
        assert_eq!(
            old,
            Block::ToolResult {
                tool_use_id: "t".into(),
                is_error: false,
                text: "x".into(),
                truncated: false,
                images: vec![]
            }
        );
        assert!(serde_json::to_value(&old).unwrap().get("images").is_none());
        let with = Block::ToolResult {
            tool_use_id: "t".into(),
            is_error: false,
            text: String::new(),
            truncated: false,
            images: vec![ResultImage {
                media_type: "image/png".into(),
                bytes: 68,
            }],
        };
        let value = serde_json::to_value(&with).unwrap();
        assert_eq!(value["images"][0]["bytes"], 68);
        assert_eq!(serde_json::from_value::<Block>(value).unwrap(), with);
    }

    #[test]
    fn tool_image_messages() {
        let msg: ClientMsg = serde_json::from_value(json!({
            "type": "tool_image", "session_id": "s", "tool_use_id": "t", "index": 1
        }))
        .unwrap();
        let ClientMsg::ToolImage(r) = msg else {
            panic!("not a tool image")
        };
        assert_eq!((r.agent_id, r.index), (None, 1));
        let reply: ImageData =
            serde_json::from_value(json!({"path": "", "reason": "not_found"})).unwrap();
        assert_eq!(reply.tool, None);
    }

    #[test]
    fn hello_full_and_minimal() {
        let full: Hello = serde_json::from_value(json!({
            "session_id": "s1", "cwd": "/w", "repo_root": "/w", "repo_remote": "git@x:y.git",
            "branch": "main", "tmux_pane": "%3", "tmux": "/tmp/tmux-1/default,123,0",
            "transcript_path": "/t.jsonl", "model": "opus", "agent_type": "main",
            "mod_version": "0.1.0", "started_ms": 1700000000000u64, "extra": true
        }))
        .unwrap();
        assert_eq!(full.tmux_pane.as_deref(), Some("%3"));
        assert_eq!(full.started_ms, 1_700_000_000_000);

        let min: Hello = serde_json::from_value(
            json!({"session_id": "s1", "cwd": "/w", "mod_version": "0.1.0"}),
        )
        .unwrap();
        assert_eq!(min.repo_root, None);
        assert_eq!(min.started_ms, 0);
    }

    #[test]
    fn model_ids_read_as_the_picker_names_them() {
        for (id, label) in [
            ("claude-opus-5-6", "Opus 5.6"),
            ("claude-sonnet-5", "Sonnet 5"),
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("claude-opus-5-6[1m]", "Opus 5.6 1M"),
            ("opus", "opus"),
            ("claude-opus", "claude-opus"),
            ("claude-3-5-sonnet-20241022", "claude-3-5-sonnet-20241022"),
            ("gpt-5[1m]", "gpt-5[1m]"),
        ] {
            assert_eq!(model_label(id), label, "{id}");
        }
    }

    #[test]
    fn batch_with_every_event_kind() {
        let batch: EventBatch = serde_json::from_value(json!({
            "session_id": "s1",
            "events": [
                {"type": "row", "uuid": "u1", "agent_id": "a1", "at_ms": 5, "role": "assistant",
                 "door": "transcript", "is_meta": false, "name": null, "blocks": [
                    {"type": "text", "text": "hi", "truncated": true},
                    {"type": "thinking"},
                    {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}},
                    {"type": "tool_result", "tool_use_id": "t1", "is_error": true, "text": "x"},
                    {"type": "other", "kind": "image"}
                ]},
                {"type": "agent", "id": "a1", "parent_id": null, "agent_type": "Explore",
                 "description": "look", "name": null, "status": "running", "label": "x",
                 "model": null, "started_ms": 4},
                {"type": "agent_report", "agent_id": "a1", "status": "completed", "at_ms": 9},
                {"type": "turn_start", "at_ms": 1},
                {"type": "turn_end", "agent_id": "a1", "reason": "stop", "at_ms": 2},
                {"type": "end", "reason": "logout", "at_ms": 3}
            ]
        }))
        .unwrap();
        assert_eq!(batch.dropped, 0);
        assert_eq!(batch.events.len(), 6);
        let ModEvent::Row(row) = &batch.events[0] else {
            panic!("not a row")
        };
        assert_eq!(row.role, Role::Assistant);
        assert_eq!(row.blocks.len(), 5);
        assert_eq!(
            row.blocks[3],
            Block::ToolResult {
                tool_use_id: "t1".into(),
                is_error: true,
                text: "x".into(),
                truncated: false,
                images: vec![]
            }
        );
        assert!(matches!(
            batch.events[3],
            ModEvent::TurnStart {
                agent_id: None,
                at_ms: 1
            }
        ));
    }

    #[test]
    fn spend_is_optional_and_round_trips() {
        let old: Agent = serde_json::from_value(json!({
            "id": "a1", "agent_type": "Explore", "status": "running",
            "first_seen_ms": 1, "ended_ms": null, "report_status": null
        }))
        .unwrap();
        assert_eq!(old.spend, None);
        assert!(serde_json::to_value(&old).unwrap().get("spend").is_none());
        let mut s = serde_json::to_value(info()).unwrap();
        assert!(s.get("spend").is_none());
        s["spend"] = json!({
            "own": {"all": 1.5},
            "total": {"all": 2.5, "scoped": [{"model": "Fable", "percent": 1.0}]}
        });
        let s: SessionInfo = serde_json::from_value(s).unwrap();
        let spend = s.spend.clone().unwrap();
        assert!(spend.own.scoped.is_empty());
        assert_eq!(spend.total.scoped[0].model, "Fable");
        let out = serde_json::to_value(&s).unwrap();
        assert!(out["spend"]["own"].get("scoped").is_none());
        assert_eq!(serde_json::from_value::<SessionInfo>(out).unwrap(), s);
    }

    #[test]
    fn figures_are_optional_and_round_trip() {
        let old: AgentInfo = serde_json::from_value(
            json!({"id": "a1", "agent_type": "Explore", "status": "running"}),
        )
        .unwrap();
        assert_eq!((old.context, old.usage), (None, None));
        let batch: EventBatch =
            serde_json::from_value(json!({"session_id": "s1", "events": []})).unwrap();
        assert_eq!(batch.context, None);
        assert!(
            serde_json::to_value(&batch)
                .unwrap()
                .get("context")
                .is_none()
        );
        assert_eq!(info().context, None);
        assert!(
            serde_json::to_value(info())
                .unwrap()
                .get("context")
                .is_none()
        );

        let context = ContextInfo {
            tokens: 120_000,
            window: Some(200_000),
            autocompact_at: Some(167_000),
        };
        let usage = TokenUsage {
            input: 5,
            output: 600,
            cache_read: 70_000,
            cache_write: 900,
        };
        let mut a = agent();
        a.info.context = Some(context.clone());
        a.info.usage = Some(usage);
        let back: Agent = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(a, back);
        let mut s = info();
        s.context = Some(context.clone());
        let back: SessionInfo = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, back);
        let sent: EventBatch = serde_json::from_value(json!({
            "session_id": "s1", "events": [], "context": {"tokens": 7}
        }))
        .unwrap();
        assert_eq!(
            sent.context,
            Some(ContextInfo {
                tokens: 7,
                window: None,
                autocompact_at: None
            })
        );
        assert_eq!(TokenUsage::default().output, 0);
    }

    #[test]
    fn batch_with_an_unknown_event_keeps_the_known_ones() {
        let batch: EventBatch = serde_json::from_value(json!({
            "session_id": "s1",
            "events": [
                {"type": "turn_start", "at_ms": 1},
                {"type": "from_a_later_mod", "x": [1, 2]},
                {"type": "end", "at_ms": 3}
            ]
        }))
        .unwrap();
        assert_eq!(batch.events.len(), 3);
        assert_eq!(batch.events[1], ModEvent::Unknown);
        assert!(matches!(batch.events[2], ModEvent::End { at_ms: 3, .. }));
    }

    #[test]
    fn row_leaves_optionals_out() {
        let row: Row = serde_json::from_value(
            json!({"uuid": "u", "role": "user", "door": "prompt", "blocks": []}),
        )
        .unwrap();
        assert!(!row.is_meta);
        assert_eq!(row.agent_id, None);
    }

    #[test]
    fn mod_reply_round_trips() {
        let reply: ModReply =
            serde_json::from_value(json!({"known": true, "commands": []})).unwrap();
        let back: ModReply = serde_json::from_str(&serde_json::to_string(&reply).unwrap()).unwrap();
        assert_eq!(reply, back);
    }

    fn info() -> SessionInfo {
        SessionInfo {
            backend: "claude".into(),
            capabilities: Default::default(),
            limits: Vec::new(),
            session_id: "s1".into(),
            machine: "m".into(),
            cwd: "/w".into(),
            repo_root: None,
            repo_remote: Some("r".into()),
            branch: None,
            tmux_pane: None,
            tmux: None,
            name: None,
            model: Some("opus".into()),
            agent_type: None,
            first_seen_ms: 1,
            last_hello_ms: 2,
            hellos: 1,
            connected: true,
            busy: false,
            ended: Some(Ended {
                reason: None,
                at_ms: 7,
            }),
            context: None,
            cleared_from: None,
            effort: None,
            controls: None,
            spend: None,
            active_ms: None,
            tasks: Vec::new(),
            crons: Vec::new(),
            role: None,
            project: None,
        }
    }

    fn agent() -> Agent {
        Agent {
            info: AgentInfo {
                id: "a1".into(),
                parent_id: None,
                agent_type: "unknown".into(),
                description: String::new(),
                name: None,
                status: "running".into(),
                label: None,
                model: None,
                started_ms: None,
                context: None,
                usage: None,
                cwd: None,
            },
            first_seen_ms: 3,
            ended_ms: None,
            report_status: Some("completed".into()),
            busy: false,
            spend: None,
        }
    }

    fn row() -> Row {
        Row {
            uuid: "u".into(),
            agent_id: None,
            at_ms: 1,
            role: Role::System,
            door: "d".into(),
            is_meta: true,
            name: None,
            blocks: vec![
                Block::Thinking { summary: None },
                Block::Other { kind: "k".into() },
            ],
        }
    }

    fn open_question() -> OpenQuestion {
        serde_json::from_value(json!({
            "session_id": "s1", "question_id": "toolu_1", "agent_id": null, "asked_ms": 5,
            "questions": [{"question": "Which?", "header": "Pick", "multi_select": true,
                           "options": [{"label": "A", "description": "first"}, {"label": "B"}],
                           "kind": "choice"}]
        }))
        .unwrap()
    }

    #[test]
    fn question_keeps_fields_it_does_not_name() {
        let q = open_question();
        let first = &q.questions[0];
        assert!(first.multi_select);
        assert_eq!(first.options[1].description, None);
        assert_eq!(first.extra.get("kind"), Some(&json!("choice")));
        let back = serde_json::to_value(&q).unwrap();
        assert_eq!(back["questions"][0]["kind"], "choice");
    }

    #[test]
    fn question_messages_on_the_wire() {
        let done: ModEvent = serde_json::from_value(json!({
            "type": "question_done", "question_id": "toolu_1", "by": "terminal",
            "answers": {"Which?": "A"}
        }))
        .unwrap();
        assert!(matches!(
            done,
            ModEvent::QuestionDone {
                by: QuestionSide::Terminal,
                at_ms: 0,
                ..
            }
        ));
        let reply = serde_json::to_value(AskReply {
            known: true,
            status: AskStatus::Answered,
            answers: Some(Answers::from([("Which?".into(), "B".into())])),
        })
        .unwrap();
        assert_eq!(
            reply,
            json!({"known": true, "status": "answered", "answers": {"Which?": "B"}})
        );
        let answer: ClientMsg = serde_json::from_value(json!({
            "type": "answer", "session_id": "s1", "question_id": "toolu_1",
            "answers": {"Which?": "free text"}
        }))
        .unwrap();
        assert!(matches!(answer, ClientMsg::Answer { .. }));
        let closed = serde_json::to_value(Event::QuestionClosed {
            session_id: "s1".into(),
            question_id: "toolu_1".into(),
            outcome: QuestionOutcome::AnsweredInTerminal,
            answers: None,
            by: None,
        })
        .unwrap();
        assert_eq!(closed["type"], "question_closed");
        assert_eq!(closed["outcome"], "answered_in_terminal");
    }

    #[test]
    fn a_snapshot_without_questions_still_reads() {
        let state: SessionState = serde_json::from_value(json!({
            "info": serde_json::to_value(info()).unwrap(), "agents": [], "rows": []
        }))
        .unwrap();
        assert!(state.questions.is_empty());
    }

    #[test]
    fn server_msgs_round_trip() {
        let msgs = vec![
            ServerMsg::Snapshot {
                hub: HubInfo {
                    machine: "m".into(),
                    hub_id: "h".into(),
                    run_id: "r".into(),
                    started_ms: 1,
                    version: "0.1.0".into(),
                    features: Vec::new(),
                },
                seq: 4,
                sessions: vec![SessionState {
                    info: info(),
                    agents: vec![agent()],
                    rows: vec![row()],
                    questions: vec![open_question()],
                    notifications: vec![],
                }],
                notifications: vec![],
            },
            ServerMsg::Event {
                seq: 5,
                event: Event::SessionUpdated(info()),
            },
            ServerMsg::Event {
                seq: 6,
                event: Event::SessionRemoved {
                    session_id: "s1".into(),
                },
            },
            ServerMsg::Event {
                seq: 7,
                event: Event::AgentUpdated {
                    session_id: "s1".into(),
                    agent: agent(),
                },
            },
            ServerMsg::Event {
                seq: 8,
                event: Event::Row {
                    session_id: "s1".into(),
                    row: row(),
                },
            },
            ServerMsg::Event {
                seq: 9,
                event: Event::Turn {
                    session_id: "s1".into(),
                    agent_id: Some("a1".into()),
                    busy: true,
                    reason: None,
                    at_ms: None,
                },
            },
            ServerMsg::Event {
                seq: 10,
                event: Event::Gap {
                    session_id: "s1".into(),
                    dropped: 3,
                },
            },
            ServerMsg::Welcome {
                device_id: "d1".into(),
                token: "t".into(),
                hub: HubInfo {
                    machine: "m".into(),
                    hub_id: "h".into(),
                    run_id: "r".into(),
                    started_ms: 1,
                    version: "0.1.0".into(),
                    features: Vec::new(),
                },
                addresses: vec!["10.0.0.2:47810".into(), "box.ts.net:47810".into()],
            },
            ServerMsg::Resumed {
                from_seq: 3,
                seq: 9,
            },
            ServerMsg::Refused {
                reason: "bad_token".into(),
            },
            ServerMsg::Event {
                seq: 11,
                event: Event::QuestionOpened(open_question()),
            },
            ServerMsg::Event {
                seq: 12,
                event: Event::QuestionClosed {
                    session_id: "s1".into(),
                    question_id: "toolu_1".into(),
                    outcome: QuestionOutcome::Answered,
                    answers: Some(Answers::from([("Which?".into(), "A, B".into())])),
                    by: Some("phone".into()),
                },
            },
            ServerMsg::AnswerResult {
                session_id: "s1".into(),
                question_id: "toolu_1".into(),
                accepted: false,
                reason: Some("stale".into()),
            },
            ServerMsg::Locks(LocksInfo {
                machine: "m".into(),
                resources: vec![LockResource {
                    name: "machine".into(),
                    holders: vec![LockRun {
                        pid: 7,
                        repo: "claude".into(),
                        session: "w".into(),
                        session_id: Some("s1".into()),
                        command: "--build cargo test".into(),
                        since_ms: 5,
                        mode: Some("build".into()),
                        place: None,
                        first: false,
                        together: false,
                    }],
                    waiters: vec![LockRun {
                        pid: 9,
                        repo: "claude".into(),
                        session: "w".into(),
                        session_id: None,
                        command: "--first --need x sleep".into(),
                        since_ms: 6,
                        mode: None,
                        place: Some(2),
                        first: true,
                        together: true,
                    }],
                }],
                landings: vec![LandingRun {
                    pid: 8,
                    repo: "claude".into(),
                    session: "w".into(),
                    session_id: None,
                    command: "workflow-land b".into(),
                    since_ms: 6,
                    branch: "b".into(),
                    step: "checking".into(),
                }],
                updated_ms: 9,
            }),
        ];
        for msg in msgs {
            let text = serde_json::to_string(&msg).unwrap();
            let back: ServerMsg = serde_json::from_str(&text).unwrap();
            assert_eq!(msg, back, "{text}");
        }
    }

    #[test]
    fn a_locks_message_from_an_older_hub_has_no_places() {
        let text = r#"{"type":"locks","machine":"m","resources":[{"name":"machine","holders":[],"waiters":[{"pid":1,"repo":"r","session":"s","command":"c","since_ms":2}]}],"landings":[],"updated_ms":3}"#;
        let ServerMsg::Locks(info) = serde_json::from_str(text).unwrap() else {
            panic!("not locks");
        };
        let w = &info.resources[0].waiters[0];
        assert_eq!((w.place, w.first, w.together), (None, false, false));
        let out = serde_json::to_string(&info).unwrap();
        assert!(!out.contains("place") && !out.contains("first") && !out.contains("together"));
    }

    #[test]
    fn ordinals() {
        let got: Vec<String> = [1, 2, 3, 4, 10, 11, 12, 13, 21, 22, 23, 101, 111, 112, 121]
            .into_iter()
            .map(ordinal)
            .collect();
        let want: Vec<&str> =
            "1st 2nd 3rd 4th 10th 11th 12th 13th 21st 22nd 23rd 101st 111th 112th 121st"
                .split(' ')
                .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn a_welcome_without_addresses_parses_as_an_empty_list() {
        let text = r#"{"type":"welcome","device_id":"d","token":"t","hub":{"machine":"m","hub_id":"h","run_id":"r","started_ms":1,"version":"0.1.0"}}"#;
        let ServerMsg::Welcome { addresses, .. } = serde_json::from_str(text).unwrap() else {
            panic!("not a welcome");
        };
        assert!(addresses.is_empty());
    }

    #[test]
    fn client_msgs_round_trip() {
        let msgs = vec![
            ClientMsg::Pair {
                code: "abc".into(),
                name: "phone".into(),
            },
            ClientMsg::Auth {
                token: "t".into(),
                resume: None,
            },
            ClientMsg::Auth {
                token: "t".into(),
                resume: Some(Resume {
                    run_id: "r".into(),
                    seq: 12,
                }),
            },
        ];
        for msg in msgs {
            let text = serde_json::to_string(&msg).unwrap();
            let back: ClientMsg = serde_json::from_str(&text).unwrap();
            assert_eq!(msg, back, "{text}");
        }
    }

    #[test]
    fn a_session_role_is_optional_both_ways() {
        let mut value = serde_json::to_value(info()).unwrap();
        assert!(value.get("role").is_none());
        let plain: SessionInfo = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(plain.role, None);

        value["role"] = json!("later_role");
        let later: SessionInfo = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(later.role, Some(SessionRole::Other));

        let marked = SessionInfo {
            role: Some(SessionRole::Orchestrator),
            ..info()
        };
        let value = serde_json::to_value(&marked).unwrap();
        assert_eq!(value["role"], "orchestrator");
        assert_eq!(
            serde_json::from_value::<SessionInfo>(value.clone()).unwrap(),
            marked
        );

        #[derive(Deserialize)]
        struct OldSessionInfo {
            session_id: String,
        }
        let old: OldSessionInfo = serde_json::from_value(value).unwrap();
        assert_eq!(old.session_id, "s1");
    }

    #[test]
    fn a_sessions_project_is_optional_both_ways() {
        let value = serde_json::to_value(info()).unwrap();
        assert!(value.get("project").is_none());
        let old: SessionInfo = serde_json::from_value(value).unwrap();
        assert_eq!(old.project, None);
        assert_eq!(
            QueueProject::of(&old),
            QueueProject {
                id: "path:m:/w".into(),
                name: "w".into(),
                path: "/w".into(),
            }
        );

        let found = QueueProject {
            id: "h/u/r".into(),
            name: "r".into(),
            path: "/r".into(),
        };
        let started = SessionInfo {
            project: Some(Box::new(found.clone())),
            ..info()
        };
        assert_eq!(QueueProject::of(&started), found);
        let value = serde_json::to_value(&started).unwrap();
        assert_eq!(
            serde_json::from_value::<SessionInfo>(value.clone()).unwrap(),
            started
        );
        #[derive(Deserialize)]
        struct OldSessionInfo {
            session_id: String,
        }
        let old: OldSessionInfo = serde_json::from_value(value).unwrap();
        assert_eq!(old.session_id, "s1");
    }

    #[test]
    fn a_start_orchestrator_on_the_wire() {
        let msg = ClientMsg::StartOrchestrator {
            start_id: "c1".into(),
        };
        let value = json!({"type": "start_orchestrator", "start_id": "c1"});
        assert_eq!(serde_json::to_value(&msg).unwrap(), value);
        assert_eq!(serde_json::from_value::<ClientMsg>(value).unwrap(), msg);
    }

    #[test]
    fn client_msgs_on_the_wire() {
        let pair: ClientMsg =
            serde_json::from_str(r#"{"type":"pair","code":"c","name":"n"}"#).unwrap();
        assert!(matches!(pair, ClientMsg::Pair { .. }));
        let auth: ClientMsg = serde_json::from_str(r#"{"type":"auth","token":"t"}"#).unwrap();
        assert_eq!(
            auth,
            ClientMsg::Auth {
                token: "t".into(),
                resume: None
            }
        );
        let refused = serde_json::to_value(ServerMsg::Refused {
            reason: "revoked".into(),
        })
        .unwrap();
        assert_eq!(refused, json!({"type": "refused", "reason": "revoked"}));
    }

    #[test]
    fn command_messages_on_the_wire() {
        let msg: ClientMsg = serde_json::from_value(json!({
            "type": "command", "session_id": "s1", "command_id": "c1",
            "action": {"type": "note", "agent_id": "a1", "text": "stop"}
        }))
        .unwrap();
        assert_eq!(
            msg,
            ClientMsg::Command {
                session_id: "s1".into(),
                command_id: "c1".into(),
                action: Action::Note {
                    agent_id: "a1".into(),
                    text: "stop".into()
                }
            }
        );
        let abort: Action = serde_json::from_value(json!({"type": "abort"})).unwrap();
        assert_eq!(abort, Action::Abort);

        let reply = ModReply {
            known: true,
            commands: vec![ModCommand {
                command_id: "c1".into(),
                action: Action::Prompt {
                    text: "hi".into(),
                    images: Vec::new(),
                },
                images: Vec::new(),
                from_peer: None,
            }],
        };
        let wire = serde_json::to_value(&reply).unwrap();
        assert_eq!(
            wire,
            json!({"known": true, "commands": [{"command_id": "c1", "type": "prompt", "text": "hi"}]})
        );
        assert_eq!(serde_json::from_value::<ModReply>(wire).unwrap(), reply);

        let result: ModEvent = serde_json::from_value(json!({
            "type": "command_result", "command_id": "c1", "status": "refused", "reason": "not_busy"
        }))
        .unwrap();
        assert!(matches!(
            result,
            ModEvent::CommandResult {
                status: CommandStatus::Refused,
                at_ms: 0,
                ..
            }
        ));

        let info = CommandInfo {
            session_id: "s1".into(),
            command_id: "c1".into(),
            action: Action::Abort,
            status: CommandStatus::Queued,
            reason: None,
            by: Some("phone".into()),
            sent_ms: 1,
            updated_ms: 2,
        };
        let msg = ServerMsg::Command(info.clone());
        let wire = serde_json::to_value(&msg).unwrap();
        assert_eq!(wire["type"], "command");
        assert_eq!(wire["status"], "queued");
        assert_eq!(wire["action"], json!({"type": "abort"}));
        assert_eq!(serde_json::from_value::<ServerMsg>(wire).unwrap(), msg);
        let stop = serde_json::to_value(Action::Stop).unwrap();
        assert_eq!(stop, json!({"type": "stop"}));
        assert_eq!(
            serde_json::from_value::<Action>(stop).unwrap(),
            Action::Stop
        );
        assert!(!CommandStatus::Queued.is_final() && CommandStatus::Lost.is_final());
    }

    #[test]
    fn history_messages_on_the_wire() {
        let ask: ClientMsg =
            serde_json::from_value(json!({"type": "history", "session_id": "s1"})).unwrap();
        assert_eq!(
            ask,
            ClientMsg::History {
                session_id: "s1".into(),
                agent_id: None,
                before: None,
                limit: None
            }
        );
        let ask = ClientMsg::History {
            session_id: "s1".into(),
            agent_id: Some("a1".into()),
            before: Some("u9".into()),
            limit: Some(50),
        };
        let wire = serde_json::to_value(&ask).unwrap();
        assert_eq!(wire["type"], "history");
        assert_eq!(serde_json::from_value::<ClientMsg>(wire).unwrap(), ask);

        let page = ServerMsg::History(HistoryPage {
            session_id: "s1".into(),
            agent_id: None,
            before: Some("u9".into()),
            rows: vec![row()],
            start: true,
            reason: None,
        });
        let wire = serde_json::to_value(&page).unwrap();
        assert_eq!(wire["type"], "history");
        assert_eq!(wire["rows"][0]["uuid"], "u");
        assert_eq!(serde_json::from_value::<ServerMsg>(wire).unwrap(), page);
        let refused: ServerMsg = serde_json::from_value(json!({
            "type": "history", "session_id": "s1", "rows": [], "start": false,
            "reason": "unknown_row"
        }))
        .unwrap();
        assert!(
            matches!(refused, ServerMsg::History(HistoryPage { reason: Some(r), .. }) if r == "unknown_row")
        );
    }

    #[test]
    fn an_old_hello_does_not_run_commands() {
        let hello: Hello = serde_json::from_value(
            json!({"session_id": "s1", "cwd": "/w", "mod_version": "0.2.0"}),
        )
        .unwrap();
        assert!(!hello.commands);
    }

    #[test]
    fn notification_round_trips() {
        let n = Notification {
            id: "r-n1".into(),
            session_id: "s1".into(),
            kind: NotificationKind::Question,
            title: "t".into(),
            text: "x".into(),
            at_ms: 5,
            question: Some(NotificationQuestion {
                question_id: "q1".into(),
                options: vec!["a".into(), "b".into()],
                multi_select: true,
            }),
            item_id: None,
            devices: vec!["d1".into()],
        };
        let v = serde_json::to_value(Event::Notification(n.clone())).unwrap();
        assert_eq!(v["type"], "notification");
        assert_eq!(v["kind"], "question");
        assert_eq!(
            serde_json::from_value::<Event>(v).unwrap(),
            Event::Notification(n)
        );

        let plain = Notification {
            kind: NotificationKind::Turn,
            question: None,
            devices: vec![],
            ..serde_json::from_value(json!({
                "id": "i", "session_id": "s", "kind": "turn", "title": "", "text": "", "at_ms": 0
            }))
            .unwrap()
        };
        let v = serde_json::to_value(&plain).unwrap();
        assert!(v.get("question").is_none() && v.get("devices").is_none());
    }

    #[test]
    fn notification_targets() {
        let mut n: Notification = serde_json::from_value(json!({
            "id": "i", "session_id": "s", "kind": "notify", "title": "", "text": "", "at_ms": 0
        }))
        .unwrap();
        assert!(n.is_for("any"));
        n.devices = vec!["d1".into()];
        assert!(n.is_for("d1"));
        assert!(!n.is_for("d2"));
    }

    #[test]
    fn unknown_notification_kind_reads_as_other() {
        let n: Notification = serde_json::from_value(json!({
            "id": "i", "session_id": "s", "kind": "banner", "title": "", "text": "", "at_ms": 0
        }))
        .unwrap();
        assert_eq!(n.kind, NotificationKind::Other);
    }

    #[test]
    fn withdrawal_and_new_messages_round_trip() {
        let e = Event::NotificationWithdrawn {
            session_id: "s".into(),
            notification_id: "n".into(),
            reason: "settled".into(),
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "notification_withdrawn");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), e);

        let w = ClientMsg::Watch {
            session_id: "s".into(),
            watch: true,
        };
        let v = serde_json::to_value(&w).unwrap();
        assert_eq!(
            v,
            json!({"type": "watch", "session_id": "s", "watch": true})
        );
        assert_eq!(serde_json::from_value::<ClientMsg>(v).unwrap(), w);

        let o = ClientMsg::Opened {
            session_id: "s".into(),
        };
        let v = serde_json::to_value(&o).unwrap();
        assert_eq!(v, json!({"type": "opened", "session_id": "s"}));
        assert_eq!(serde_json::from_value::<ClientMsg>(v).unwrap(), o);

        let m = ServerMsg::Watching {
            session_ids: vec!["s".into()],
        };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v, json!({"type": "watching", "session_ids": ["s"]}));
        assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), m);

        let req = NotifyRequest {
            session_id: "s".into(),
            title: "t".into(),
            text: "x".into(),
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(serde_json::from_value::<NotifyRequest>(v).unwrap(), req);
        let rep = NotifyReply {
            known: true,
            notification_id: Some("n".into()),
            devices: 2,
        };
        let v = serde_json::to_value(&rep).unwrap();
        assert_eq!(serde_json::from_value::<NotifyReply>(v).unwrap(), rep);
    }

    #[test]
    fn peer_frames_round_trip_inside_both_directions() {
        let frames = [
            (
                PeerFrame::State { orchestrator: true },
                json!({"type": "state", "orchestrator": true}),
            ),
            (
                PeerFrame::Message {
                    id: "0a".into(),
                    text: "hi".into(),
                },
                json!({"type": "message", "id": "0a", "text": "hi"}),
            ),
            (
                PeerFrame::Result {
                    id: "0a".into(),
                    accepted: true,
                    reason: None,
                },
                json!({"type": "result", "id": "0a", "accepted": true}),
            ),
            (
                PeerFrame::Result {
                    id: "0b".into(),
                    accepted: false,
                    reason: Some("no_orchestrator".into()),
                },
                json!({"type": "result", "id": "0b", "accepted": false, "reason": "no_orchestrator"}),
            ),
        ];
        for (frame, wire) in frames {
            let up = ClientMsg::Peer {
                frame: frame.clone(),
            };
            let value = serde_json::to_value(&up).unwrap();
            assert_eq!(value, json!({"type": "peer", "frame": wire}));
            assert_eq!(serde_json::from_value::<ClientMsg>(value).unwrap(), up);
            let down = ServerMsg::Peer { frame };
            let value = serde_json::to_value(&down).unwrap();
            assert_eq!(value, json!({"type": "peer", "frame": wire}));
            assert_eq!(serde_json::from_value::<ServerMsg>(value).unwrap(), down);
        }
        let later: PeerFrame =
            serde_json::from_value(json!({"type": "from_the_future", "x": 1})).unwrap();
        assert_eq!(later, PeerFrame::Other);
    }

    #[test]
    fn the_mods_peer_messages_round_trip() {
        for (action, wire) in [
            (
                PeerAction::List,
                json!({"session_id": "s", "action": "list"}),
            ),
            (
                PeerAction::Send {
                    to: "mars".into(),
                    text: "hi".into(),
                },
                json!({"session_id": "s", "action": "send", "to": "mars", "text": "hi"}),
            ),
        ] {
            let request = PeerRequest {
                session_id: "s".into(),
                action,
            };
            assert_eq!(serde_json::to_value(&request).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<PeerRequest>(wire).unwrap(),
                request
            );
        }

        let reply = PeerReply {
            known: true,
            error: None,
            peers: vec![PeerInfo {
                name: "mars".into(),
                status: PeerStatus::NotPaired,
                orchestrator: false,
                since_ms: None,
                error: None,
            }],
        };
        let wire = serde_json::to_value(&reply).unwrap();
        assert_eq!(
            wire,
            json!({"known": true, "peers": [{"name": "mars", "status": "not_paired"}]})
        );
        assert_eq!(serde_json::from_value::<PeerReply>(wire).unwrap(), reply);
    }

    #[test]
    fn a_mod_command_and_a_hello_from_before_peers_parse_and_stay_as_they_were() {
        let wire = json!({"command_id": "c", "type": "prompt", "text": "hi"});
        let command: ModCommand = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(command.from_peer, None);
        assert_eq!(serde_json::to_value(&command).unwrap(), wire);
        let from_peer = ModCommand {
            from_peer: Some("mars".into()),
            ..command
        };
        let wire = serde_json::to_value(&from_peer).unwrap();
        assert_eq!(wire["from_peer"], "mars");
        assert_eq!(
            serde_json::from_value::<ModCommand>(wire).unwrap(),
            from_peer
        );

        let wire = json!({"session_id": "s", "cwd": "/w", "mod_version": "0.1"});
        let hello: Hello = serde_json::from_value(wire).unwrap();
        assert!(!hello.peer);
        assert!(serde_json::to_value(&hello).unwrap().get("peer").is_none());
    }

    #[test]
    fn session_state_without_notifications_parses() {
        let s = SessionState {
            info: info(),
            agents: vec![],
            rows: vec![],
            questions: vec![],
            notifications: vec![],
        };
        let mut v = serde_json::to_value(&s).unwrap();
        assert!(v.get("notifications").is_none());
        v.as_object_mut().unwrap().remove("questions");
        let back: SessionState = serde_json::from_value(v).unwrap();
        assert!(back.notifications.is_empty());
    }

    fn queue_item() -> QueueItem {
        QueueItem {
            files: vec![],
            id: "q1".into(),
            project: QueueProject {
                id: "github.com/u/r".into(),
                name: "r".into(),
                path: "/w".into(),
            },
            key: "k".into(),
            kind: QueueKind::Decision,
            title: "t".into(),
            lines: vec!["a".into(), "b".into()],
            new_lines: vec![1],
            links: vec![
                QueueLink {
                    label: None,
                    target: "/x.png".into(),
                },
                QueueLink {
                    label: Some("brief".into()),
                    target: "briefs/x.md".into(),
                },
            ],
            default: Some("yes".into()),
            options: vec!["yes".into(), "no".into()],
            session_id: "s1".into(),
            machine: "m".into(),
            posted_ms: 1,
            updated_ms: 2,
            updates: 1,
            order_ms: 2,
            seen_ms: Some(3),
            done_ms: None,
            done_by: Some("lead".into()),
            answer: Some(QueueAnswer {
                text: "yes".into(),
                by: "phone".into(),
                at_ms: 4,
                session_id: Some("s1".into()),
            }),
            cleared_ms: None,
        }
    }

    #[test]
    fn queue_item_round_trips() {
        let item = queue_item();
        let v = serde_json::to_value(&item).unwrap();
        assert_eq!(v["kind"], "decision");
        assert!(v["links"][0].get("label").is_none());
        assert_eq!(serde_json::from_value::<QueueItem>(v).unwrap(), item);

        let mut bare = queue_item();
        bare.lines.clear();
        bare.new_lines.clear();
        bare.links.clear();
        bare.options.clear();
        let v = serde_json::to_value(&bare).unwrap();
        for field in ["lines", "new_lines", "links", "options"] {
            assert!(v.get(field).is_none(), "{field}");
        }
        assert_eq!(serde_json::from_value::<QueueItem>(v).unwrap(), bare);
    }

    #[test]
    fn queue_client_messages() {
        let msg: ClientMsg =
            serde_json::from_value(json!({"type": "queue_mark", "item_id": "q1", "mark": "back"}))
                .unwrap();
        assert_eq!(
            msg,
            ClientMsg::QueueMark {
                item_id: "q1".into(),
                mark: QueueMark::Back
            }
        );
        assert_eq!(serde_json::to_value(&msg).unwrap()["mark"], "back");
        let msg: ClientMsg = serde_json::from_value(json!({"type": "queue_opened"})).unwrap();
        assert_eq!(msg, ClientMsg::QueueOpened);
        let msg = ClientMsg::QueueAnswer {
            item_id: "q1".into(),
            text: "yes".into(),
        };
        let v = serde_json::to_value(&msg).unwrap();
        assert_eq!(v["type"], "queue_answer");
        assert_eq!(serde_json::from_value::<ClientMsg>(v).unwrap(), msg);
    }

    #[test]
    fn queue_server_messages() {
        let list = ServerMsg::Queue(QueueList {
            items: vec![queue_item()],
            last_opened_ms: Some(9),
        });
        let v = serde_json::to_value(&list).unwrap();
        assert_eq!(v["type"], "queue");
        assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), list);

        let changed = ServerMsg::QueueChanged {
            items: vec![queue_item()],
            removed: vec!["q0".into()],
            last_opened_ms: None,
        };
        let v = serde_json::to_value(&changed).unwrap();
        assert_eq!(v["type"], "queue_changed");
        assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), changed);

        let result = ServerMsg::QueueResult {
            item_id: "q1".into(),
            accepted: false,
            reason: Some("no_session".into()),
            session_id: None,
        };
        let v = serde_json::to_value(&result).unwrap();
        assert_eq!(v["type"], "queue_result");
        assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), result);
        let sparse: ServerMsg = serde_json::from_value(
            json!({"type": "queue_result", "item_id": "q", "accepted": true}),
        )
        .unwrap();
        assert!(matches!(
            sparse,
            ServerMsg::QueueResult {
                reason: None,
                session_id: None,
                ..
            }
        ));
    }

    #[test]
    fn review_requests() {
        let post: ReviewRequest = serde_json::from_value(json!({
            "session_id": "s1", "action": "post", "key": "k", "kind": "problem", "title": "t"
        }))
        .unwrap();
        assert_eq!(
            post,
            ReviewRequest {
                session_id: "s1".into(),
                action: ReviewAction::Post {
                    files: vec![],
                    key: "k".into(),
                    kind: QueueKind::Problem,
                    title: "t".into(),
                    text: String::new(),
                    links: vec![],
                    default: None,
                    options: vec![],
                }
            }
        );
        let full = ReviewRequest {
            session_id: "s1".into(),
            action: ReviewAction::Post {
                files: vec![],
                key: "k".into(),
                kind: QueueKind::Decision,
                title: "t".into(),
                text: "a\nb".into(),
                links: vec![QueueLink {
                    label: None,
                    target: "/p".into(),
                }],
                default: Some("d".into()),
                options: vec!["d".into()],
            },
        };
        let v = serde_json::to_value(&full).unwrap();
        assert_eq!(v["action"], "post");
        assert_eq!(v["session_id"], "s1");
        assert_eq!(serde_json::from_value::<ReviewRequest>(v).unwrap(), full);
        for (v, action) in [
            (
                json!({"session_id": "s1", "action": "list"}),
                ReviewAction::List,
            ),
            (
                json!({"session_id": "s1", "action": "close", "key": "k"}),
                ReviewAction::Close { key: "k".into() },
            ),
        ] {
            let req: ReviewRequest = serde_json::from_value(v.clone()).unwrap();
            assert_eq!(req.action, action);
            assert_eq!(serde_json::to_value(&req).unwrap(), v);
        }
        let reply: ReviewReply = serde_json::from_value(json!({"known": true})).unwrap();
        assert_eq!(
            reply,
            ReviewReply {
                known: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn normalizes_remotes() {
        let cases = [
            ("git@github.com:u/r.git", Some("github.com/u/r")),
            ("https://GitHub.com/u/r/", Some("github.com/u/r")),
            ("ssh://git@host:22/u/r.git", Some("host/u/r")),
            (
                "https://user:pw@host.example:8443/a/b/c.git",
                Some("host.example/a/b/c"),
            ),
            ("file:///x/r", None),
            ("/srv/git/r.git", None),
            ("r", None),
            ("", None),
        ];
        for (remote, want) in cases {
            assert_eq!(normalize_remote(remote).as_deref(), want, "{remote}");
        }
    }

    #[test]
    fn queue_project_from_session() {
        let mut i = info();
        i.repo_remote = Some("git@github.com:u/r.git".into());
        i.repo_root = Some("/home/me/r".into());
        i.cwd = "/home/me/r/sub".into();
        assert_eq!(
            QueueProject::of(&i),
            QueueProject {
                id: "github.com/u/r".into(),
                name: "r".into(),
                path: "/home/me/r".into()
            }
        );
        i.repo_remote = None;
        assert_eq!(
            QueueProject::of(&i),
            QueueProject {
                id: "path:m:/home/me/r".into(),
                name: "r".into(),
                path: "/home/me/r".into()
            }
        );
        i.repo_root = None;
        assert_eq!(
            QueueProject::of(&i),
            QueueProject {
                id: "path:m:/home/me/r/sub".into(),
                name: "sub".into(),
                path: "/home/me/r/sub".into()
            }
        );
        // A remote that gives no host falls back to the folder.
        i.repo_remote = Some("/srv/git/r.git".into());
        assert_eq!(QueueProject::of(&i).id, "path:m:/home/me/r/sub");
    }

    #[test]
    fn queue_project_named_by_folder() {
        let mut i = info();
        i.repo_remote = Some("git@github.com:u/claude-stuff.git".into());
        i.repo_root = Some("/home/me/repos/claude".into());
        i.cwd = "/home/me/repos/claude/crates".into();
        let p = QueueProject::of(&i);
        assert_eq!(
            (p.id.as_str(), p.name.as_str()),
            ("github.com/u/claude-stuff", "claude")
        );

        let wt = "/home/me/repos/claude/.claude/worktrees/agent-a1b2";
        i.repo_root = Some(wt.into());
        i.cwd = format!("{wt}/crates");
        let p = QueueProject::of(&i);
        assert_eq!(
            (p.id.as_str(), p.name.as_str(), p.path.as_str()),
            ("github.com/u/claude-stuff", "claude", wt)
        );

        i.repo_remote = None;
        let p = QueueProject::of(&i);
        assert_eq!(p.id, format!("path:m:{wt}"));
        assert_eq!(p.name, "claude");

        i.repo_root = None;
        i.cwd = "/home/me/notes/".into();
        assert_eq!(QueueProject::of(&i).name, "notes");
    }

    #[test]
    fn project_names() {
        assert_eq!(project_name(Some("/home/u/repos/claude"), "/x"), "claude");
        assert_eq!(
            project_name(Some("/home/u/repos/claude/.claude/worktrees/agent-1"), "/x"),
            "claude"
        );
        assert_eq!(project_name(None, "/home/u/notes/"), "notes");
        assert_eq!(project_name(Some(""), "/home/u/notes"), "notes");
        assert_eq!(project_name(None, "/"), "/");
    }

    #[test]
    fn queue_kinds_and_notifications_read_leniently() {
        let kind: QueueKind = serde_json::from_value(json!("poll")).unwrap();
        assert_eq!(kind, QueueKind::Other);
        let kind: NotificationKind = serde_json::from_value(json!("review")).unwrap();
        assert_eq!(kind, NotificationKind::Review);
        let n: Notification = serde_json::from_value(json!({
            "id": "n", "session_id": "s", "kind": "notify", "title": "t", "text": "x", "at_ms": 1
        }))
        .unwrap();
        assert_eq!(n.item_id, None);
        assert!(serde_json::to_value(&n).unwrap().get("item_id").is_none());
        let n = Notification {
            kind: NotificationKind::Review,
            item_id: Some("q1".into()),
            ..n
        };
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["item_id"], "q1");
        assert_eq!(serde_json::from_value::<Notification>(v).unwrap(), n);
    }

    #[test]
    fn a_snapshot_carries_hub_level_notifications_only_when_there_are_some() {
        let hub = json!({
            "machine": "m", "hub_id": "h", "run_id": "r", "started_ms": 1, "version": "0"
        });
        let bare = json!({"type": "snapshot", "hub": hub, "seq": 1, "sessions": []});
        let msg = serde_json::from_value::<ServerMsg>(bare).unwrap();
        assert_eq!(
            serde_json::to_value(&msg).unwrap().get("notifications"),
            None
        );
        let ServerMsg::Snapshot {
            hub, seq, sessions, ..
        } = msg
        else {
            panic!("a snapshot")
        };
        let n = Notification {
            id: "review-q1-0".into(),
            session_id: "s".into(),
            kind: NotificationKind::Review,
            title: "t".into(),
            text: "x".into(),
            at_ms: 1,
            question: None,
            item_id: Some("q1".into()),
            devices: Vec::new(),
        };
        let msg = ServerMsg::Snapshot {
            hub,
            seq,
            sessions,
            notifications: vec![n],
        };
        let v = serde_json::to_value(&msg).unwrap();
        assert_eq!(v["notifications"][0]["id"], "review-q1-0");
        assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), msg);
    }

    #[test]
    fn git_messages_round_trip() {
        let diff = GitDiffRef {
            session_id: "s".into(),
            agent_id: Some("a".into()),
            source: GitDiffSource::Commit,
            oid: Some("abc1234".into()),
            path: "b.txt".into(),
            old_path: Some("a.txt".into()),
        };
        let file = |status: &str, binary: bool| GitFile {
            path: "b.txt".into(),
            old_path: (status == "R").then(|| "a.txt".into()),
            status: status.into(),
            additions: (!binary).then_some(3),
            deletions: (!binary).then_some(1),
            binary,
        };
        let commit = GitCommit {
            oid: "abc1234".into(),
            parents: vec!["def5678".into()],
            author: "Me".into(),
            email: "me@x".into(),
            time_ms: 5,
            subject: "feat: x".into(),
            refs: vec![
                GitRefLabel {
                    name: "main".into(),
                    kind: GitRefKind::Branch,
                    current: true,
                },
                GitRefLabel {
                    name: "origin/main".into(),
                    kind: GitRefKind::Remote,
                    current: false,
                },
            ],
        };
        let clients = vec![
            ClientMsg::GitLog {
                session_id: "s".into(),
                agent_id: None,
                skip: 200,
                tips: vec!["abc1234".into()],
                limit: Some(100),
            },
            ClientMsg::GitCommit {
                session_id: "s".into(),
                agent_id: Some("a".into()),
                oid: "abc1234".into(),
            },
            ClientMsg::GitStatus {
                session_id: "s".into(),
                agent_id: None,
            },
            ClientMsg::GitDiff(diff.clone()),
        ];
        for msg in clients {
            let text = serde_json::to_string(&msg).unwrap();
            assert_eq!(serde_json::from_str::<ClientMsg>(&text).unwrap(), msg);
        }
        let servers = vec![
            ServerMsg::GitLog(GitLogPage {
                session_id: "s".into(),
                agent_id: None,
                skip: 0,
                tips: vec!["abc1234".into()],
                folder: Some("/r".into()),
                head: Some(GitHead {
                    branch: Some("main".into()),
                    oid: Some("abc1234".into()),
                }),
                commits: vec![commit.clone()],
                more: true,
                reason: None,
            }),
            ServerMsg::GitLog(GitLogPage {
                session_id: "s".into(),
                agent_id: None,
                skip: 0,
                tips: vec![],
                folder: None,
                head: None,
                commits: vec![],
                more: false,
                reason: Some("no_repo".into()),
            }),
            ServerMsg::GitCommit(GitCommitInfo {
                session_id: "s".into(),
                agent_id: None,
                oid: "abc1234".into(),
                folder: Some("/r".into()),
                commit: Some(commit),
                committer: Some("Me".into()),
                committer_time_ms: Some(6),
                message: "feat: x\n\nbody".into(),
                files: vec![file("R", false), file("M", true)],
                files_cut: true,
                reason: None,
            }),
            ServerMsg::GitStatus(GitStatusInfo {
                session_id: "s".into(),
                agent_id: Some("a".into()),
                folder: Some("/r".into()),
                branch: Some("main".into()),
                oid: Some("abc1234".into()),
                upstream: Some("origin/main".into()),
                ahead: Some(1),
                behind: Some(0),
                staged: vec![file("A", false)],
                unstaged: vec![file("M", false)],
                untracked: vec![file("A", true)],
                files_cut: false,
                reason: None,
            }),
            ServerMsg::GitDiff(GitDiffText {
                diff,
                folder: Some("/r".into()),
                text: "@@ -1 +1 @@\n-a\n+b\n".into(),
                lines: 3,
                cut: true,
                binary: false,
                reason: None,
            }),
        ];
        for msg in servers {
            let text = serde_json::to_string(&msg).unwrap();
            assert_eq!(serde_json::from_str::<ServerMsg>(&text).unwrap(), msg);
        }
    }

    #[test]
    fn git_fields_are_optional_and_lenient() {
        let kind: GitRefKind = serde_json::from_value(json!("stash")).unwrap();
        assert_eq!(kind, GitRefKind::Other);
        let label: GitRefLabel =
            serde_json::from_value(json!({"name": "v1", "kind": "tag"})).unwrap();
        assert!(!label.current);
        assert!(
            serde_json::to_value(&label)
                .unwrap()
                .get("current")
                .is_none()
        );
        let agent: AgentInfo = serde_json::from_value(json!({
            "id": "a1", "agent_type": "Explore", "status": "running"
        }))
        .unwrap();
        assert_eq!(agent.cwd, None);
        assert!(serde_json::to_value(&agent).unwrap().get("cwd").is_none());
        let msg: ClientMsg =
            serde_json::from_value(json!({"type": "git_log", "session_id": "s"})).unwrap();
        assert_eq!(
            msg,
            ClientMsg::GitLog {
                session_id: "s".into(),
                agent_id: None,
                skip: 0,
                tips: vec![],
                limit: None,
            }
        );
    }

    #[test]
    fn tasks_and_crons_are_optional_on_the_wire() {
        // An older hub's session info has neither field, and an empty list isn't written.
        let json = serde_json::to_value(info()).unwrap();
        assert!(json.get("tasks").is_none() && json.get("crons").is_none());
        let back: SessionInfo = serde_json::from_value(json).unwrap();
        assert!(back.tasks.is_empty() && back.crons.is_empty());

        // A later mod's entries with fewer or more fields still parse.
        let events: Vec<ModEvent> = serde_json::from_value(json!([
            {"type": "tasks", "tasks": [
                {"id": "b1", "future": 1},
                {"id": "b2", "kind": "monitor", "description": "d", "command": "c", "started_ms": 5}
            ]},
            {"type": "crons", "crons": [{"id": "c1", "extra": true}]},
            {"type": "from_a_later_mod"}
        ]))
        .unwrap();
        let ModEvent::Tasks { tasks } = &events[0] else {
            panic!("not tasks")
        };
        assert_eq!(tasks[0].kind, "");
        assert_eq!(tasks[1].started_ms, Some(5));
        let ModEvent::Crons { crons } = &events[1] else {
            panic!("not crons")
        };
        assert!(!crons[0].recurring && crons[0].next_ms.is_none());
        assert_eq!(events[2], ModEvent::Unknown);
    }

    #[test]
    fn an_old_hubs_session_is_claude_and_can_do_everything() {
        let old = json!({
            "session_id": "s", "machine": "m", "cwd": "/w", "repo_root": null,
            "repo_remote": null, "branch": null, "tmux_pane": null, "tmux": null, "name": null,
            "model": null, "agent_type": null, "first_seen_ms": 1, "last_hello_ms": 1,
            "hellos": 1, "connected": true, "busy": false, "ended": null
        });
        let info: SessionInfo = serde_json::from_value(old).unwrap();
        assert_eq!(info.backend, "claude");
        assert_eq!(info.capabilities, Capabilities::default());
        assert!(
            info.capabilities.notes && info.capabilities.tool_images && info.capabilities.spend
        );
        assert!(info.limits.is_empty());
        let part: Capabilities = serde_json::from_value(json!({"notes": false})).unwrap();
        assert!(!part.notes && part.tool_images && part.spend);
    }
}
