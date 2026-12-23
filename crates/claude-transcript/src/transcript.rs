//! Transcripts: the rows of each conversation (a session's main one and each agent's) as the hub
//! sends them, and the items the page shows for them: prompts and replies in full, one line per
//! tool call paired with its result, agent reports, questions, and short notices. Thinking is left
//! out, but for the summaries Claude Code writes between tool calls.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use claude_hub::protocol::{
    Agent, Answers, Block, HistoryPage, OpenQuestion, Question, QuestionOption, QuestionOutcome,
    ResultImage, Role, Row,
};
use serde::Serialize;
use serde_json::Value;

use crate::{CommandState, slash};

/// The rows the app keeps per conversation, besides older pages loaded for the open transcript:
/// live rows go on past the hub's cap.
pub const APP_ROWS: usize = 1000;
/// Rows asked for per page of older history.
pub const PAGE_ROWS: u32 = 100;
/// Where a tool's one-line summary is cut, in characters.
const TARGET_CHARS: usize = 120;

#[derive(Debug, Clone)]
enum Entry {
    Row(Row),
    /// Events the session's mod lost before sending them.
    Gap(u64),
}

/// What is known of the conversation before its first kept row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Older {
    /// There may be older rows: ask the hub.
    #[default]
    More,
    /// A page was asked for, before this row (the newest page when None).
    Loading { before: Option<String>, ask: u64 },
    /// The first kept row is the conversation's first.
    Start,
    /// The hub can't give older rows.
    Refused { reason: String },
}

/// What came of a page of older rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageOutcome {
    /// Not the page this conversation waits for.
    Ignored,
    Applied,
    /// `before` isn't a row of the transcript: ask again before this one.
    Retry {
        before: Option<String>,
        ask: u64,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Conversation {
    entries: VecDeque<Entry>,
    uuids: HashSet<String>,
    older: Older,
    /// Rows the hub said aren't in the transcript (`unknown_row`), so not to page before.
    unfiled: HashSet<String>,
    /// Older pages were loaded for the open transcript: nothing is dropped until
    /// [`Conversation::trim`].
    paged: bool,
    /// Numbers the requests, so a late reply to an abandoned one is told apart.
    asks: u64,
}

impl Conversation {
    /// Adds a row unless it is here already; returns whether it was added.
    pub fn push(&mut self, row: Row) -> bool {
        if !self.uuids.insert(row.uuid.clone()) {
            return false;
        }
        self.entries.push_back(Entry::Row(row));
        if !self.paged {
            self.trim_to(APP_ROWS);
        }
        true
    }

    fn trim_to(&mut self, keep: usize) {
        while self.entries.len() > keep {
            if let Some(Entry::Row(old)) = self.entries.pop_front() {
                self.uuids.remove(&old.uuid);
            }
            if !matches!(self.older, Older::Loading { .. }) {
                self.older = Older::More;
            }
        }
    }

    /// Lets go of the older pages loaded for a transcript no longer shown.
    pub fn trim(&mut self) {
        self.paged = false;
        self.trim_to(APP_ROWS);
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
        let mut conversation = Conversation::default();
        for row in rows {
            conversation.push(row);
        }
        conversation
    }

    pub fn older(&self) -> &Older {
        &self.older
    }

    /// Starts a request for the page before the oldest row that can be asked about, unless one
    /// is out or the start is here. Returns its `before` and number.
    pub fn ask_older(&mut self) -> Option<(Option<String>, u64)> {
        if matches!(self.older, Older::Loading { .. } | Older::Start) {
            return None;
        }
        // A `queue` row is in no transcript file: the delivered message has another uuid.
        let before = self.entries.iter().find_map(|e| match e {
            Entry::Row(r) if r.door != "queue" && !self.unfiled.contains(&r.uuid) => {
                Some(r.uuid.clone())
            }
            _ => None,
        });
        self.asks += 1;
        self.older = Older::Loading {
            before: before.clone(),
            ask: self.asks,
        };
        Some((before, self.asks))
    }

    /// The request `ask` will get no answer: the connection dropped (no reason), or the hub took
    /// too long. Returns whether it was the one out.
    pub fn no_answer(&mut self, ask: u64, reason: Option<&str>) -> bool {
        if self.asking() != Some(ask) {
            return false;
        }
        self.older = match reason {
            Some(reason) => Older::Refused {
                reason: reason.to_string(),
            },
            None => Older::More,
        };
        true
    }

    /// The request out, if any.
    pub fn asking(&self) -> Option<u64> {
        match self.older {
            Older::Loading { ask, .. } => Some(ask),
            _ => None,
        }
    }

    /// Merges a page of older rows by uuid. A run of new rows goes before the kept row that
    /// follows it in the page; the run after the page's last kept row goes just after that row,
    /// or first when the page has none (rows before `before` here are in no transcript).
    pub fn apply_page(&mut self, page: &HistoryPage) -> PageOutcome {
        let Older::Loading { before, .. } = &self.older else {
            return PageOutcome::Ignored;
        };
        if *before != page.before {
            return PageOutcome::Ignored;
        }
        match page.reason.as_deref() {
            None => {}
            Some("unknown_row") if page.before.is_some() => {
                self.unfiled.extend(page.before.clone());
                self.older = Older::More;
                return match self.ask_older() {
                    Some((before, ask)) => PageOutcome::Retry { before, ask },
                    None => PageOutcome::Applied,
                };
            }
            // A session just started has no transcript file until its first prompt: with no rows
            // here either, there is nothing earlier.
            Some("unknown_session") if !self.entries.iter().any(|e| matches!(e, Entry::Row(_))) => {
                self.older = Older::Start;
                return PageOutcome::Applied;
            }
            Some(reason) => {
                self.older = Older::Refused {
                    reason: reason.to_string(),
                };
                return PageOutcome::Applied;
            }
        }
        let at: HashMap<&str, usize> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                Entry::Row(r) => Some((r.uuid.as_str(), i)),
                Entry::Gap(_) => None,
            })
            .collect();
        // Each new row with the index of the entry it goes before.
        let mut inserts: Vec<(usize, Row)> = Vec::new();
        let mut run: Vec<Row> = Vec::new();
        let mut last_kept = None;
        for row in &page.rows {
            match at.get(row.uuid.as_str()) {
                Some(&i) => {
                    inserts.extend(run.drain(..).map(|r| (i, r)));
                    last_kept = Some(i);
                }
                None if run.iter().any(|r| r.uuid == row.uuid) => {}
                None => run.push(row.clone()),
            }
        }
        let tail_at = last_kept.map_or(0, |i| i + 1);
        inserts.extend(run.into_iter().map(|r| (tail_at, r)));
        let added = inserts.len();
        if added > 0 {
            // Stable, so rows bound for the same place keep the page's order.
            inserts.sort_by_key(|(i, _)| *i);
            let old = std::mem::take(&mut self.entries);
            let mut new = VecDeque::with_capacity(old.len() + added);
            let mut inserts = inserts.into_iter().peekable();
            for (i, entry) in old.into_iter().enumerate() {
                while let Some((_, row)) = inserts.next_if(|(at, _)| *at == i) {
                    self.uuids.insert(row.uuid.clone());
                    new.push_back(Entry::Row(row));
                }
                new.push_back(entry);
            }
            for (_, row) in inserts {
                self.uuids.insert(row.uuid.clone());
                new.push_back(Entry::Row(row));
            }
            self.entries = new;
            self.paged = true;
        }
        self.older = if page.start {
            Older::Start
        } else {
            Older::More
        };
        PageOutcome::Applied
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

/// Who a message in a transcript is from, when it isn't the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Speaker {
    pub kind: SpeakerKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A session's name, or the socket it sends from when it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakerKind {
    Lead,
    Agent,
    Session,
}

impl Speaker {
    fn lead() -> Speaker {
        Speaker {
            kind: SpeakerKind::Lead,
            agent_id: None,
            agent_type: None,
            description: None,
            name: None,
        }
    }

    /// Another Claude session, by the name it gave or the socket it sends from.
    fn session(name: &str) -> Speaker {
        Speaker {
            kind: SpeakerKind::Session,
            agent_id: None,
            agent_type: None,
            description: None,
            name: Some(name.to_string()),
        }
    }

    /// An agent by id; one the app doesn't know has no type or description.
    fn agent(id: &str, cx: &Context<'_>) -> Speaker {
        let known = cx.agents.get(id).map(|a| &a.info);
        Speaker {
            kind: SpeakerKind::Agent,
            agent_id: Some(id.to_string()),
            agent_type: known.map(|i| i.agent_type.clone()),
            description: known
                .map(|i| i.description.clone())
                .filter(|d| !d.is_empty()),
            name: None,
        }
    }
}

/// An image of a tool call the hub can send: the `index`th of the call's result, or the `index`th
/// of a `SendUserFile` call's files.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolImage {
    pub index: u32,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Prompt {
        id: String,
        at_ms: u64,
        text: String,
        /// Who it is from when not the user: an agent's supervisor, or an agent's message.
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<Speaker>,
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
    /// Claude Code's summary of the work between two tool calls.
    Summary {
        id: String,
        at_ms: u64,
        text: String,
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
        /// Images the page can ask the hub for, by `index` (see `ToolImage`).
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<ToolImage>,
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
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<Speaker>,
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
    /// A command line the user sent (`/compact`), as the event it caused.
    Slash {
        id: String,
        at_ms: u64,
        /// The typed line, `/name args`.
        line: String,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        via: Option<Via>,
    },
    /// A command to the session (`prompt`, `abort`) or, in an agent's conversation, a note to it.
    Command {
        id: String,
        at_ms: u64,
        action: &'static str,
        text: Option<String>,
        /// The event text, when a prompt's text is a command line.
        #[serde(skip_serializing_if = "Option::is_none")]
        slash: Option<String>,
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
            | Item::Summary { id, .. }
            | Item::Tool { id, .. }
            | Item::Agent { id, .. }
            | Item::Report { id, .. }
            | Item::Question { id, .. }
            | Item::Notice { id, .. }
            | Item::Slash { id, .. }
            | Item::Command { id, .. } => id,
        }
    }

    pub fn at_ms(&self) -> u64 {
        match self {
            Item::Prompt { at_ms, .. }
            | Item::Reply { at_ms, .. }
            | Item::Summary { at_ms, .. }
            | Item::Tool { at_ms, .. }
            | Item::Agent { at_ms, .. }
            | Item::Report { at_ms, .. }
            | Item::Question { at_ms, .. }
            | Item::Notice { at_ms, .. }
            | Item::Slash { at_ms, .. }
            | Item::Command { at_ms, .. } => *at_ms,
        }
    }

    /// The Markdown the page shows rendered, if the item has any.
    pub fn markdown(&self) -> Option<&str> {
        match self {
            Item::Reply { text, .. } | Item::Summary { text, .. } => Some(text),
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
    let mut result_images: HashMap<&str, &[ResultImage]> = HashMap::new();
    let mut task_of_call: HashMap<String, String> = HashMap::new();
    for row in &rows {
        for block in &row.blocks {
            match block {
                Block::ToolResult {
                    tool_use_id,
                    is_error,
                    text,
                    truncated,
                    images,
                } => {
                    results.insert(tool_use_id, (text, *is_error, *truncated));
                    if !images.is_empty() {
                        result_images.insert(tool_use_id, images);
                    }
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
    let mut queued = HashMap::new();
    for entry in &conversation.entries {
        let row = match entry {
            Entry::Row(row) => row,
            Entry::Gap(dropped) => {
                gaps += 1;
                out.push(Item::Notice {
                    id: format!("gap:{gaps}"),
                    at_ms: out.last().map_or(0, Item::at_ms),
                    text: format!("{dropped} events lost"),
                });
                continue;
            }
        };
        if row.is_meta && !(row.role == Role::User && is_message(row)) {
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
                        images,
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
                            images: result_image_labels(images, None),
                        });
                    }
                }
                user_items(row, agent_id, &mut out, &mut queued, cx);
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
                        Block::Thinking {
                            summary: Some(summary),
                        } => {
                            flush(&mut out, &mut text, &mut truncated, text_at);
                            out.push(Item::Summary {
                                id: format!("{}:{i}", row.uuid),
                                at_ms: row.at_ms,
                                text: summary.clone(),
                            });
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
                                result_images.get(id.as_str()).copied().unwrap_or_default(),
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

const MESSAGE_FROM_AGENT: &str = "Another Claude session sent a message";
const MESSAGE_FROM_LEAD: &str = "The coordinator sent a message";
const MESSAGE_TAIL: &str = "Address this before completing your current task.";

fn first_text(row: &Row) -> Option<&str> {
    row.blocks.iter().find_map(|b| match b {
        Block::Text { text, .. } => Some(text.trim_start()),
        _ => None,
    })
}

/// A message between agents or sessions, as the delivered row or the bare queue row has it.
fn is_message(row: &Row) -> bool {
    first_text(row).is_some_and(|t| {
        t.starts_with(MESSAGE_FROM_AGENT)
            || t.starts_with(MESSAGE_FROM_LEAD)
            || t.starts_with("<agent-message")
            || t.starts_with("<cross-session-message")
    })
}

/// Who sent a message.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Sender {
    Lead,
    Agent(String),
    Session(String),
}

/// A session as its message names it: `from-name`, else `from`, a socket path as `session <pid>`.
fn session_label(from: Option<&str>, name: Option<&str>) -> String {
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        return name.to_string();
    }
    let from = from.unwrap_or_default();
    match from
        .strip_prefix("uds:")
        .and_then(|p| p.rsplit('/').next())
        .and_then(|f| f.strip_suffix(".sock"))
    {
        Some(pid) => format!("session {pid}"),
        None => from.to_string(),
    }
}

/// The value of attribute `key` in a tag's attribute text.
fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = attrs;
    while let Some(eq) = rest.find("=\"") {
        let name = rest[..eq].trim();
        let after = &rest[eq + 2..];
        let end = after.find('"')?;
        if name == key {
            return Some(&after[..end]);
        }
        rest = &after[end + 1..];
    }
    None
}

/// Who sent a message and what it says.
fn parse_message(text: &str) -> Option<(Sender, String)> {
    if text.starts_with(MESSAGE_FROM_LEAD) {
        let body = text.split_once('\n')?.1.trim();
        let body = body.strip_suffix(MESSAGE_TAIL).unwrap_or(body);
        return Some((Sender::Lead, body.trim().to_string()));
    }
    if let Some(open) = text.find("<cross-session-message") {
        let rest = &text[open + "<cross-session-message".len()..];
        let (attrs, rest) = rest.split_once('>')?;
        let body = rest
            .find("</cross-session-message>")
            .map_or(rest, |end| &rest[..end]);
        let label = session_label(attr(attrs, "from"), attr(attrs, "from-name"));
        return Some((Sender::Session(label), body.trim().to_string()));
    }
    let open = text.find("<agent-message from=\"")?;
    let rest = &text[open + "<agent-message from=\"".len()..];
    let (from, rest) = rest.split_once("\">")?;
    let body = rest
        .find("</agent-message>")
        .map_or(rest, |end| &rest[..end]);
    let sender = if from == "main" {
        Sender::Lead
    } else {
        Sender::Agent(from.to_string())
    };
    Some((sender, body.trim().to_string()))
}

fn slash_item(id: String, at_ms: u64, name: &str, args: &str) -> Item {
    Item::Slash {
        id,
        at_ms,
        line: slash::line(name, args),
        text: slash::describe(name, args),
        via: None,
    }
}

/// A message queued while the model was busy (a prompt, a task's notification) is appended again
/// when it is delivered, under another uuid. Each queue row waits under its key; a later row of
/// another door is the delivered copy of the oldest one waiting, whose uuid this takes and returns.
fn delivered_copy_of(
    queued: &mut HashMap<String, VecDeque<String>>,
    key: String,
    row: &Row,
) -> Option<String> {
    if row.door == "queue" {
        queued.entry(key).or_default().push_back(row.uuid.clone());
        return None;
    }
    queued.get_mut(&key)?.pop_front()
}

fn user_items(
    row: &Row,
    conversation: Option<&str>,
    out: &mut Vec<Item>,
    queued: &mut HashMap<String, VecDeque<String>>,
    cx: &Context<'_>,
) {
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
    if is_message(row)
        && let Some((from, body)) = parse_message(trimmed)
    {
        if body.is_empty() {
            return;
        }
        // The card stands where the session received the message, under the id history has.
        if let Some(uuid) = delivered_copy_of(queued, format!("message:{from:?}:{body}"), row) {
            let waiting = format!("{uuid}:0");
            out.retain(|item| item.id() != waiting);
        }
        out.push(Item::Prompt {
            id: format!("{}:0", row.uuid),
            at_ms: row.at_ms,
            text: body,
            from: Some(match from {
                Sender::Agent(id) => Speaker::agent(&id, cx),
                Sender::Session(name) => Speaker::session(&name),
                Sender::Lead => Speaker::lead(),
            }),
            via: None,
        });
        return;
    }
    // Claude Code files a task's notification as a queue row again when it delivers it, and no
    // two notifications are alike, so a repeat is always a copy; typed texts can repeat.
    let shown = if Notification::parse(trimmed).is_some() {
        let seen = queued.contains_key(trimmed);
        if row.door == "queue" {
            queued.entry(trimmed.to_string()).or_default();
        }
        !seen
    } else {
        delivered_copy_of(queued, trimmed.to_string(), row).is_none()
    };
    if !shown {
        return;
    }
    let id = row.uuid.clone();
    if let Some(n) = Notification::parse(trimmed) {
        let agent_id = n.task_id.filter(|t| cx.agents.contains_key(t));
        // Claude Code puts a copy of a sub-subagent's notice in the main queue though only its
        // supervisor gets it.
        if conversation.is_none()
            && row.door == "queue"
            && agent_id
                .as_ref()
                .and_then(|t| cx.agents[t].info.parent_id.as_ref())
                .is_some_and(|p| cx.agents.contains_key(p))
        {
            return;
        }
        out.push(Item::Report {
            id,
            at_ms: row.at_ms,
            from: agent_id.as_deref().map(|a| Speaker::agent(a, cx)),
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
        match slash::parse(&line) {
            Some((name, args)) => out.push(slash_item(id, row.at_ms, name, args)),
            None => out.push(Item::Notice {
                id,
                at_ms: row.at_ms,
                text: line.trim().to_string(),
            }),
        }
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
    } else if trimmed.starts_with("This session is being continued from a previous conversation") {
        // `/compact`'s summary: filed as a user row, but nobody typed it.
        out.push(Item::Notice {
            id,
            at_ms: row.at_ms,
            text: "Compacted".into(),
        });
    } else if trimmed.starts_with("[Request interrupted") {
        out.push(Item::Notice {
            id,
            at_ms: row.at_ms,
            text: "Interrupted by the user".into(),
        });
    } else if let Some((name, args)) = slash::parse(trimmed).filter(|_| conversation.is_none()) {
        out.push(slash_item(id, row.at_ms, name, args));
    } else {
        out.push(Item::Prompt {
            id: format!("{}:0", row.uuid),
            at_ms: row.at_ms,
            text: trimmed.to_string(),
            from: conversation.map(|a| {
                match cx.agents.get(a).and_then(|a| a.info.parent_id.as_deref()) {
                    Some(p) if cx.agents.contains_key(p) => Speaker::agent(p, cx),
                    _ => Speaker::lead(),
                }
            }),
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
    result_images: &[ResultImage],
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
        _ => {
            let sent = result
                .filter(|_| name == "SendMessage")
                .and_then(|(text, _, _)| send_message_result(text));
            let (output, state) = match sent {
                Some((message, true)) => (Some(message), state),
                Some((message, false)) => (Some(message), ToolState::Failed),
                None => (result.map(|(text, _, _)| text.to_string()), state),
            };
            Item::Tool {
                id: id.to_string(),
                at_ms: row.at_ms,
                name: tool_name(name),
                target: if name == "SendMessage" {
                    send_message_target(input, cx).unwrap_or_else(|| target(name, input, cx.cwd))
                } else {
                    target(name, input, cx.cwd)
                },
                input: if name == "SendMessage"
                    && let Some(message) = str_field(input, "message")
                {
                    message
                } else {
                    input_text(name, input)
                },
                output,
                state,
                truncated: result.is_some_and(|(_, _, t)| t),
                images: if name == "SendUserFile" {
                    sent_image_labels(input)
                } else {
                    let file = str_field(input, "file_path");
                    result_image_labels(result_images, file.as_deref())
                },
            }
        }
    }
}

/// One label per image of a result: the file's name when the call named one.
fn result_image_labels(images: &[ResultImage], file: Option<&str>) -> Vec<ToolImage> {
    let name = file
        .and_then(|f| f.rsplit('/').next())
        .filter(|n| !n.is_empty());
    (0..images.len())
        .map(|i| ToolImage {
            index: i as u32,
            label: name.map_or_else(|| format!("image {}", i + 1), str::to_string),
        })
        .collect()
}

/// The files of a `SendUserFile` call that have an image's extension, by their place in `files`.
fn sent_image_labels(input: &Value) -> Vec<ToolImage> {
    let files = input.get("files").and_then(Value::as_array);
    files
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, f)| {
            let path = f.as_str()?;
            let name = path.rsplit('/').next().unwrap_or(path);
            let (_, ext) = name.rsplit_once('.')?;
            ["png", "jpg", "jpeg", "gif", "webp"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
                .then(|| ToolImage {
                    index: i as u32,
                    label: name.to_string(),
                })
        })
        .collect()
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
        let field = |name| tag(body, name).map(|s| unescape(s.trim()));
        Some(Notification {
            task_id: field("task-id"),
            tool_use_id: field("tool-use-id"),
            status: field("status"),
            summary: field("summary"),
            result: field("result"),
        })
    }
}

/// Claude Code escapes a notification's fields as XML text (`&amp;`, `&lt;`, ...).
fn unescape(text: &str) -> String {
    const ENTITIES: [(&str, char); 6] = [
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
        ("&#39;", '\''),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match ENTITIES.iter().find(|(name, _)| rest.starts_with(name)) {
            Some((name, c)) => {
                out.push(*c);
                rest = &rest[name.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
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

/// Where a `SendMessage` goes: `→ <who>`, with its summary after a dot. An agent of this session
/// reads as its type and description, a `uds:` socket as `session <pid>`.
fn send_message_target(input: &Value, cx: &Context<'_>) -> Option<String> {
    let to = str_field(input, "to")?;
    let who = match cx
        .agents
        .values()
        .find(|a| a.info.id == to || a.info.name.as_deref() == Some(to.as_str()))
    {
        Some(a) if a.info.description.is_empty() => a.info.agent_type.clone(),
        Some(a) => format!("{} · {}", a.info.agent_type, a.info.description),
        None => session_label(Some(&to), None),
    };
    let line = match str_field(input, "summary").filter(|s| !s.trim().is_empty()) {
        Some(summary) => format!("→ {who} · {summary}"),
        None => format!("→ {who}"),
    };
    Some(first_line(&line, TARGET_CHARS))
}

/// The `message` of a `SendMessage` result's JSON, and whether the send worked.
fn send_message_result(text: &str) -> Option<(String, bool)> {
    let result: Value = serde_json::from_str(text).ok()?;
    let sent = !matches!(result.get("success"), Some(Value::Bool(false)));
    Some((str_field(&result, "message")?, sent))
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

#[cfg(test)]
mod tests {
    use super::*;
    use claude_hub::protocol::AgentInfo;
    use serde_json::json;

    #[test]
    fn notification_fields_are_unescaped() {
        let n = Notification::parse(
            "<task-notification>\n<status>completed</status>\n<summary>Background command \"a &amp;&amp; b 2&gt;&amp;1 &lt;x&gt; &quot;q&quot; &#39;s&#39; &amp;nbsp; &bogus\" completed</summary>\n</task-notification>",
        )
        .unwrap();
        assert_eq!(
            n.summary.as_deref(),
            Some("Background command \"a && b 2>&1 <x> \"q\" 's' &nbsp; &bogus\" completed")
        );
    }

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
            images: vec![],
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
    fn tool_images_come_from_a_result_or_from_delivered_files() {
        let image_result = |id: &str| Block::ToolResult {
            tool_use_id: id.into(),
            is_error: false,
            text: String::new(),
            truncated: false,
            images: vec![ResultImage {
                media_type: "image/png".into(),
                bytes: 9,
            }],
        };
        let c = conversation(vec![
            row(
                "a1",
                Role::Assistant,
                vec![
                    call("t1", "Read", json!({"file_path": "/w/shots/a.png"})),
                    call(
                        "t2",
                        "SendUserFile",
                        json!({"files": ["/tmp/x/one.PNG", "/tmp/x/notes.txt", "/tmp/x/two.webp"]}),
                    ),
                ],
            ),
            row("r1", Role::User, vec![image_result("t1")]),
            row(
                "r2",
                Role::User,
                vec![result("t2", "2 files delivered", false)],
            ),
            row("r3", Role::User, vec![image_result("old")]),
            row("r4", Role::User, vec![result("t3", "x", false)]),
        ]);
        let f = Fixture::new();
        let items = items(&c, None, &f.cx());
        let labels = |i: usize| -> Vec<(u32, String)> {
            let Item::Tool { images, .. } = &items[i] else {
                panic!("not a tool");
            };
            images.iter().map(|t| (t.index, t.label.clone())).collect()
        };
        assert_eq!(labels(0), [(0, "a.png".to_string())]);
        assert_eq!(
            labels(1),
            [(0, "one.PNG".to_string()), (2, "two.webp".to_string())]
        );
        assert_eq!(labels(2), [(0, "image 1".to_string())]);
        assert!(labels(3).is_empty());
    }

    #[test]
    fn a_summary_is_an_item_between_the_calls() {
        let c = conversation(vec![
            row("a1", Role::Assistant, vec![call("t1", "Bash", json!({}))]),
            row("r1", Role::User, vec![result("t1", "ok", false)]),
            row(
                "a2",
                Role::Assistant,
                vec![
                    Block::Thinking { summary: None },
                    Block::Thinking {
                        summary: Some("It **builds**.".into()),
                    },
                    call("t2", "Bash", json!({})),
                ],
            ),
        ]);
        let f = Fixture::new();
        let items = items(&c, None, &f.cx());
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[1], Item::Summary { id, text, .. }
            if id == "a2:1" && text == "It **builds**."));
        assert_eq!(items[1].markdown(), Some("It **builds**."));
    }

    #[test]
    fn calls_pair_with_results_and_thinking_is_left_out() {
        let c = conversation(vec![
            row("p", Role::User, vec![text("list the files")]),
            row(
                "a1",
                Role::Assistant,
                vec![Block::Thinking { summary: None }],
            ),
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
                Item::Notice { text, .. } | Item::Slash { text, .. } => text,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            [
                "Renamed the session to demo",
                "Renamed",
                "Interrupted by the user"
            ]
        );
    }

    #[test]
    fn command_rows_and_typed_lines_become_slash_items() {
        let tags = "<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args></command-args>";
        let c = conversation(vec![
            row("a", Role::User, vec![text(tags)]),
            row("b", Role::User, vec![text("  /compact keep notes\n")]),
            row("c", Role::User, vec![text("/home/x")]),
        ]);
        let f = Fixture::new();
        let got = items(&c, None, &f.cx());
        assert!(
            matches!(&got[0], Item::Slash { id, line, text, via: None, .. }
            if id == "a" && line == "/compact" && text == "Requested compaction")
        );
        assert!(matches!(&got[1], Item::Slash { line, text, .. }
            if line == "/compact keep notes" && text == "Requested compaction: keep notes"));
        assert!(matches!(&got[2], Item::Prompt { .. }));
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
                context: None,
                usage: None,
                cwd: None,
            },
            first_seen_ms: 1,
            ended_ms: None,
            report_status: None,
            busy: false,
            spend: None,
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

    fn uuids(c: &Conversation) -> Vec<&str> {
        c.entries
            .iter()
            .filter_map(|e| match e {
                Entry::Row(r) => Some(r.uuid.as_str()),
                Entry::Gap(_) => None,
            })
            .collect()
    }

    fn page(before: Option<&str>, rows: &[&str], start: bool) -> HistoryPage {
        HistoryPage {
            session_id: "s".into(),
            agent_id: None,
            before: before.map(str::to_string),
            rows: rows
                .iter()
                .map(|u| {
                    let mut r = row(u, Role::User, vec![text(u)]);
                    r.door = "history".into();
                    r
                })
                .collect(),
            start,
            reason: None,
        }
    }

    fn refusal(before: Option<&str>, reason: &str) -> HistoryPage {
        HistoryPage {
            reason: Some(reason.into()),
            ..page(before, &[], false)
        }
    }

    #[test]
    fn live_rows_are_capped_until_older_pages_are_loaded() {
        let mut c = Conversation::default();
        for i in 0..APP_ROWS + 5 {
            c.push(row(&format!("u{i}"), Role::User, vec![text("x")]));
        }
        assert_eq!(c.len(), APP_ROWS);
        assert_eq!(*c.older(), Older::More);
        // A duplicate is not added.
        assert!(!c.push(row(&format!("u{}", APP_ROWS + 4), Role::User, vec![])));

        let (before, _) = c.ask_older().unwrap();
        assert_eq!(before.as_deref(), Some("u5"));
        // One request at a time.
        assert_eq!(c.ask_older(), None);
        assert_eq!(
            c.apply_page(&page(Some("u5"), &["u3", "u4"], false)),
            PageOutcome::Applied
        );
        assert_eq!(uuids(&c)[..3], ["u3", "u4", "u5"]);
        // While older pages are loaded, live rows drop nothing.
        c.push(row("new", Role::User, vec![]));
        assert_eq!(c.len(), APP_ROWS + 3);
        assert_eq!(uuids(&c)[0], "u3");
        c.trim();
        assert_eq!(c.len(), APP_ROWS);
        assert_eq!(*c.older(), Older::More);
    }

    #[test]
    fn pages_go_on_to_the_start() {
        let mut c = conversation(vec![row("u9", Role::User, vec![text("x")])]);
        let pages = [
            (Some("u9"), vec!["u6", "u7", "u8"], false),
            (Some("u6"), vec!["u3", "u4", "u5"], false),
            (Some("u3"), vec!["u1", "u2"], true),
        ];
        for (before, rows, start) in pages {
            let (asked, _) = c.ask_older().unwrap();
            assert_eq!(asked.as_deref(), before);
            assert_eq!(
                c.apply_page(&page(before, &rows, start)),
                PageOutcome::Applied
            );
        }
        assert_eq!(
            uuids(&c),
            ["u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8", "u9"]
        );
        assert_eq!(*c.older(), Older::Start);
        assert_eq!(c.ask_older(), None);
    }

    #[test]
    fn rows_in_no_transcript_are_not_asked_about() {
        let mut queued = row("q", Role::User, vec![text("later")]);
        queued.door = "queue".into();
        let mut c = conversation(vec![
            queued,
            row(
                "note",
                Role::User,
                vec![text("[Request interrupted by user]")],
            ),
            row("r1", Role::User, vec![text("x")]),
        ]);
        // A queue row is skipped without asking.
        let (before, first) = c.ask_older().unwrap();
        assert_eq!(before.as_deref(), Some("note"));
        // A row the engine never filed: the hub doesn't know it, so ask before the next one.
        let retry = c.apply_page(&refusal(Some("note"), "unknown_row"));
        let PageOutcome::Retry { before, ask } = retry else {
            panic!("{retry:?}");
        };
        assert_eq!(before.as_deref(), Some("r1"));
        assert!(ask > first);
        // The older rows go above the rows no transcript has.
        c.apply_page(&page(Some("r1"), &["p1", "p2"], true));
        assert_eq!(uuids(&c), ["p1", "p2", "q", "note", "r1"]);
        assert_eq!(*c.older(), Older::Start);
    }

    #[test]
    fn a_page_merges_by_uuid() {
        // Nothing kept (a hub restart): the newest page is asked for. A row that arrives live
        // meanwhile is in it too, and stays once.
        let mut c = Conversation::default();
        assert_eq!(c.ask_older().unwrap().0, None);
        c.push(row("r3", Role::User, vec![]));
        c.apply_page(&page(None, &["r1", "r2", "r3"], false));
        assert_eq!(uuids(&c), ["r1", "r2", "r3"]);
        assert_eq!(*c.older(), Older::More);

        // A run of new rows goes before the kept row that follows it (rows `/compact` filed
        // between ones that came live), the last run after the last kept row.
        let mut c = Conversation::default();
        c.ask_older();
        c.push(row("a", Role::User, vec![]));
        c.push(row("d", Role::User, vec![]));
        c.apply_page(&page(None, &["x", "a", "b", "c", "d", "e"], true));
        assert_eq!(uuids(&c), ["x", "a", "b", "c", "d", "e"]);
    }

    #[test]
    fn stale_pages_refusals_and_lost_requests() {
        let mut c = conversation(vec![row("r5", Role::User, vec![])]);
        // A page nobody waits for.
        assert_eq!(
            c.apply_page(&page(Some("r5"), &["r4"], false)),
            PageOutcome::Ignored
        );
        let (_, ask) = c.ask_older().unwrap();
        assert_eq!(
            c.apply_page(&page(Some("other"), &["r4"], false)),
            PageOutcome::Ignored
        );
        // The connection dropped: asked again later, and the old request's timeout does nothing.
        assert!(c.no_answer(ask, None));
        assert_eq!(*c.older(), Older::More);
        let (_, again) = c.ask_older().unwrap();
        assert!(!c.no_answer(ask, Some("no_answer")));
        assert_eq!(
            c.apply_page(&refusal(Some("r5"), "read_failed")),
            PageOutcome::Applied
        );
        assert_eq!(
            *c.older(),
            Older::Refused {
                reason: "read_failed".into()
            }
        );
        assert!(!c.no_answer(again, Some("no_answer")));
        // A refusal can be tried again.
        assert!(c.ask_older().is_some());
        assert_eq!(uuids(&c), ["r5"]);
    }

    #[test]
    fn no_file_and_no_rows_is_the_start() {
        let mut fresh = Conversation::default();
        fresh.ask_older().unwrap();
        fresh.apply_page(&refusal(None, "unknown_session"));
        assert_eq!(*fresh.older(), Older::Start);
        assert!(fresh.ask_older().is_none());

        let mut c = conversation(vec![row("r5", Role::User, vec![])]);
        c.ask_older().unwrap();
        c.apply_page(&refusal(Some("r5"), "unknown_session"));
        assert_eq!(
            *c.older(),
            Older::Refused {
                reason: "unknown_session".into()
            }
        );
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
    fn messages_between_agents_show_who_sent_them() {
        let mut f = Fixture::new();
        f.agents
            .insert("ag1".into(), agent("ag1", "worker", "Build"));
        let mut sub = agent("ag2", "coder", "Code");
        sub.info.parent_id = Some("ag1".into());
        f.agents.insert("ag2".into(), sub);
        let meta = |uuid: &str, body: &str| {
            let mut r = row(uuid, Role::User, vec![text(body)]);
            r.is_meta = true;
            r
        };
        let wrapped = |from: &str| {
            format!(
                "Another Claude session sent a message:\n<agent-message from=\"{from}\">\nhello\n</agent-message>\n\nTreat it as a request."
            )
        };
        let c = conversation(vec![
            row("p", Role::User, vec![text("spawn prompt")]),
            meta("m1", &wrapped("ag1")),
            meta(
                "m2",
                "The coordinator sent a message while you were working:\nstop now\n\nAddress this before completing your current task.",
            ),
            meta("m3", &wrapped("zz9")),
            meta("m4", "[SYSTEM NOTIFICATION - NOT USER INPUT]\nsomething"),
        ]);
        let got: Vec<(String, Speaker)> = items(&c, Some("ag2"), &f.cx())
            .into_iter()
            .filter_map(|i| match i {
                Item::Prompt {
                    text,
                    from: Some(f),
                    ..
                } => Some((text, f)),
                _ => None,
            })
            .collect();
        let shown: Vec<(&str, SpeakerKind, Option<&str>, Option<&str>)> = got
            .iter()
            .map(|(t, f)| {
                (
                    t.as_str(),
                    f.kind,
                    f.agent_id.as_deref(),
                    f.agent_type.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "spawn prompt",
                    SpeakerKind::Agent,
                    Some("ag1"),
                    Some("worker")
                ),
                ("hello", SpeakerKind::Agent, Some("ag1"), Some("worker")),
                ("stop now", SpeakerKind::Lead, None, None),
                ("hello", SpeakerKind::Agent, Some("zz9"), None),
            ]
        );
    }

    #[test]
    fn a_message_from_main_is_the_leads() {
        let f = Fixture::new();
        let mut r = row(
            "m",
            Role::User,
            vec![text(
                "Another Claude session sent a message:\n<agent-message from=\"main\">\nhi\n</agent-message>",
            )],
        );
        r.is_meta = true;
        let got = items(&conversation(vec![r]), Some("ag1"), &f.cx());
        let Item::Prompt {
            from: Some(from), ..
        } = &got[0]
        else {
            panic!()
        };
        assert_eq!(from.kind, SpeakerKind::Lead);
    }

    fn typed(uuid: &str, door: &str, body: &str) -> Row {
        let mut r = row(uuid, Role::User, vec![text(body)]);
        r.door = door.into();
        r
    }

    fn prompts(rows: Vec<Row>) -> usize {
        let f = Fixture::new();
        items(&conversation(rows), None, &f.cx())
            .iter()
            .filter(|i| matches!(i, Item::Prompt { .. }))
            .count()
    }

    #[test]
    fn a_text_queued_twice_shows_twice() {
        let rows = vec![
            typed("q1", "queue", "plum"),
            typed("q2", "queue", "plum"),
            typed("d1", "prompt", "plum"),
            typed("d2", "prompt", "plum"),
        ];
        assert_eq!(prompts(rows), 2);
    }

    #[test]
    fn a_text_sent_again_after_its_queue_row_shows() {
        let rows = vec![
            typed("q1", "queue", "plum"),
            typed("d1", "prompt", "plum"),
            typed("later", "prompt", "plum"),
        ];
        assert_eq!(prompts(rows), 2);
        assert_eq!(
            prompts(vec![typed("a", "prompt", "hi"), typed("b", "prompt", "hi")]),
            2
        );
    }

    #[test]
    fn the_same_agent_message_queued_and_delivered_twice_shows_twice() {
        let mut f = Fixture::new();
        f.agents
            .insert("ag1".into(), agent("ag1", "worker", "Build"));
        let bare = "<agent-message from=\"ag1\">\nhi\n</agent-message>";
        let wrapped = "Another Claude session sent a message:\n<agent-message from=\"ag1\">\nhi\n</agent-message>\n\nNote.";
        let rows = vec![
            typed("q1", "queue", bare),
            typed("d1", "prompt", wrapped),
            typed("q2", "queue", bare),
            typed("d2", "prompt", wrapped),
        ];
        let got = items(&conversation(rows), None, &f.cx());
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn a_folded_text_shows_once() {
        let rows = vec![typed("q", "queue", "plum"), typed("d", "delivery", "plum")];
        assert_eq!(prompts(rows), 1);
    }

    #[test]
    fn the_same_text_folded_twice_in_a_turn_shows_twice() {
        let rows = vec![
            typed("q", "queue", "plum"),
            typed("d1", "delivery", "plum"),
            typed("d2", "delivery", "plum"),
        ];
        assert_eq!(prompts(rows), 2);
    }

    #[test]
    fn a_folded_agent_message_shows_once() {
        let bare = "<agent-message from=\"ag1\">\nhi\n</agent-message>";
        let rows = vec![typed("q", "queue", bare), typed("d", "delivery", bare)];
        assert_eq!(prompts(rows), 1);
    }

    #[test]
    fn a_message_to_the_lead_shows_once() {
        let mut f = Fixture::new();
        f.agents
            .insert("ag1".into(), agent("ag1", "worker", "Build"));
        let mut queue = row(
            "q",
            Role::User,
            vec![text(
                "<agent-message from=\"ag1\">\nsub ran twice\n</agent-message>",
            )],
        );
        queue.door = "queue".into();
        let mut delivered = row(
            "d",
            Role::User,
            vec![text(
                "Another Claude session sent a message:\n<agent-message from=\"ag1\">\nsub ran twice\n</agent-message>\n\nNote.",
            )],
        );
        delivered.is_meta = true;
        let got = items(&conversation(vec![queue, delivered]), None, &f.cx());
        assert_eq!(got.len(), 1);
        let Item::Prompt { text, from, .. } = &got[0] else {
            panic!()
        };
        assert_eq!(text, "sub ran twice");
        assert_eq!(from.as_ref().unwrap().description.as_deref(), Some("Build"));
    }

    const SESSION_FROM: &str = "uds:/run/user/1000/cc-socks/425439.sock";

    fn from_session(body: &str, attrs: &str) -> String {
        format!("<cross-session-message {attrs}>\n{body}\n</cross-session-message>")
    }

    fn session_prompts(rows: Vec<Row>) -> Vec<(String, Speaker)> {
        let f = Fixture::new();
        items(&conversation(rows), None, &f.cx())
            .into_iter()
            .filter_map(|i| match i {
                Item::Prompt {
                    text,
                    from: Some(from),
                    ..
                } => Some((text, from)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_delivered_message_from_a_session_shows_its_body_and_name() {
        let attrs = format!("from=\"{SESSION_FROM}\" from-name=\"peer-a\" from-mode=\"bypass\"");
        let body = format!(
            "Another Claude session sent a message:\n{}\n\nThis came from another Claude session. Reply if needed.",
            from_session("hello there", &attrs)
        );
        let mut r = typed("d", "prompt", &body);
        r.is_meta = true;
        let got = session_prompts(vec![r]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "hello there");
        assert_eq!(got[0].1.kind, SpeakerKind::Session);
        assert_eq!(got[0].1.name.as_deref(), Some("peer-a"));
    }

    #[test]
    fn a_message_from_a_session_while_working_shows_its_body() {
        let attrs = format!("from=\"{SESSION_FROM}\" from-name=\"peer-a\"");
        let body = format!(
            "Another Claude session sent a message while you were working:\n{}\n\nNote.",
            from_session("stop that", &attrs)
        );
        let mut r = typed("d", "prompt", &body);
        r.is_meta = true;
        let got = session_prompts(vec![r]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "stop that");
        assert_eq!(got[0].1.name.as_deref(), Some("peer-a"));
    }

    #[test]
    fn a_queued_and_a_delivered_message_from_a_session_show_once() {
        let queued_attrs = format!(
            "from=\"{SESSION_FROM}\" hop-chain=\"9470efbf\" from-name=\"peer-a\" from-mode=\"bypass\""
        );
        let delivered_attrs =
            format!("from=\"{SESSION_FROM}\" from-name=\"peer-a\" from-mode=\"bypass\"");
        let queue = typed("q", "queue", &from_session("hello", &queued_attrs));
        let mut delivered = typed(
            "d",
            "prompt",
            &format!(
                "Another Claude session sent a message:\n{}\n\nNote.",
                from_session("hello", &delivered_attrs)
            ),
        );
        delivered.is_meta = true;
        let got = session_prompts(vec![queue, delivered]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "hello");
        assert_eq!(got[0].1.name.as_deref(), Some("peer-a"));
    }

    /// A message that arrives while a Bash call runs: its `queue` row, the call, the result and the
    /// `delivery` row, which lacks the queue row's `hop-chain`.
    fn folded_mid_turn() -> Vec<Row> {
        let sent = |hop: &str| {
            let attrs =
                format!("from=\"{SESSION_FROM}\"{hop} from-name=\"peer-a\" from-mode=\"bypass\"");
            from_session("The build is done.", &attrs)
        };
        let mut delivery = typed("d", "delivery", &sent(""));
        delivery.is_meta = true;
        vec![
            typed(
                "q",
                "queue",
                &sent(" hop-chain=\"0123456789abcdef01234567\""),
            ),
            row(
                "a",
                Role::Assistant,
                vec![call("t1", "Bash", json!({"command": "true"}))],
            ),
            row("r", Role::User, vec![result("t1", "", false)]),
            delivery,
        ]
    }

    fn ids(rows: Vec<Row>) -> Vec<String> {
        let f = Fixture::new();
        items(&conversation(rows), None, &f.cx())
            .iter()
            .map(|i| i.id().to_string())
            .collect()
    }

    #[test]
    fn a_message_folded_mid_turn_stands_where_it_was_delivered() {
        assert_eq!(ids(folded_mid_turn()), ["t1", "d:0"]);
    }

    #[test]
    fn a_folded_message_from_history_has_the_same_card_at_the_same_place() {
        let mut rows = folded_mid_turn();
        rows.remove(0);
        assert_eq!(ids(rows), ["t1", "d:0"]);
    }

    #[test]
    fn a_waiting_message_shows_at_its_queue_row() {
        let mut rows = folded_mid_turn();
        rows.pop();
        assert_eq!(ids(rows), ["q:0", "t1"]);
    }

    #[test]
    fn a_message_from_a_session_without_a_name_is_named_by_its_socket() {
        let attrs = format!("from=\"{SESSION_FROM}\"");
        let got = session_prompts(vec![typed("q", "queue", &from_session("hi", &attrs))]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1.name.as_deref(), Some("session 425439"));

        let got = session_prompts(vec![typed(
            "q",
            "queue",
            &from_session("hi", "from=\"peer-b\""),
        )]);
        assert_eq!(got[0].1.name.as_deref(), Some("peer-b"));
    }

    fn send_message_tool(f: &Fixture, input: Value) -> (String, String) {
        let c = conversation(vec![row(
            "a",
            Role::Assistant,
            vec![call("t1", "SendMessage", input)],
        )]);
        match items(&c, None, &f.cx()).remove(0) {
            Item::Tool {
                name,
                target,
                input,
                ..
            } => {
                assert_eq!(name, "SendMessage");
                (target, input)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_outgoing_message_to_a_session_reads_as_a_message_to_it() {
        let f = Fixture::new();
        let (target, input) = send_message_tool(
            &f,
            json!({"to": "uds:/run/user/1000/cc-socks/677949.sock", "message": "go ahead", "summary": "approval"}),
        );
        assert_eq!(target, "→ session 677949 · approval");
        assert_eq!(input, "go ahead");

        let (target, input) = send_message_tool(&f, json!({"to": "peer-a", "message": "ping"}));
        assert_eq!(target, "→ peer-a");
        assert_eq!(input, "ping");
    }

    #[test]
    fn an_outgoing_message_to_an_agent_names_its_type_and_description() {
        let mut f = Fixture::new();
        let mut a = agent("ag1", "worker", "Build");
        a.info.name = Some("builder".into());
        f.agents.insert("ag1".into(), a);
        let (by_id, _) =
            send_message_tool(&f, json!({"to": "ag1", "message": "m", "summary": "s"}));
        assert_eq!(by_id, "→ worker · Build · s");
        let (by_name, input) = send_message_tool(&f, json!({"to": "builder", "message": "m"}));
        assert_eq!(by_name, "→ worker · Build");
        assert_eq!(input, "m");
    }

    fn send_message_output(result_text: &str) -> (Option<String>, ToolState) {
        let c = conversation(vec![
            row(
                "a",
                Role::Assistant,
                vec![call(
                    "t1",
                    "SendMessage",
                    json!({"to": "p", "message": "m"}),
                )],
            ),
            row("r", Role::User, vec![result("t1", result_text, false)]),
        ]);
        match items(&c, None, &Fixture::new().cx()).remove(0) {
            Item::Tool { output, state, .. } => (output, state),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_send_message_result_shows_its_message() {
        let shapes = [
            json!({"success": true, "message": "Sent.", "resumedAgentId": "a1", "pin": {}}),
            json!({"success": true, "message": "Sent.", "pin": {}}),
            json!({"success": true, "message": "Sent."}),
            json!({"success": true, "message": "Sent.", "msg_id": "m1"}),
        ];
        for shape in shapes {
            assert_eq!(
                send_message_output(&shape.to_string()),
                (Some("Sent.".into()), ToolState::Ok)
            );
        }
        let failed = json!({"success": false, "message": "No such agent."});
        assert_eq!(
            send_message_output(&failed.to_string()),
            (Some("No such agent.".into()), ToolState::Failed)
        );
    }

    #[test]
    fn a_send_message_result_without_a_message_stays_as_it_is() {
        for text in ["no such tool", r#"{"success":false}"#, r#"["message"]"#] {
            assert_eq!(
                send_message_output(text),
                (Some(text.into()), ToolState::Ok)
            );
        }
    }
}
