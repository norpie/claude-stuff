//! One pi process holding one session, and what comes out of it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use claude_hub::protocol::{Answers, ContextInfo, ModEvent, Question, QuestionOption, Row};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{AbortHandle, JoinHandle};

use crate::convert::{entry_rows, slash_commands};
use crate::files::{self, HistoryError, Page};
use crate::rpc::{Client, Handler, Rpc, RpcError};
use crate::wire::{
    CompactionEnd, Entries, Entry, EntryKind, Model, Queued, State as PiState, Stats, UiRequest,
};

const LIVE_DOOR: &str = "little-coder";
const HISTORY_DOOR: &str = "history";
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// How long a process that ended early may take to finish its stderr.
const STDERR_WAIT: Duration = Duration::from_secs(1);
/// The slots of a new session's `Settings` and `Name`, and of its `SlashCommands`.
const SETTINGS_SLOT: u64 = 1;
const COMMANDS_SLOT: u64 = 2;

#[derive(Debug, Clone)]
pub enum Event {
    /// Rows, turns and the slash commands.
    Hub(ModEvent),
    Context(ContextInfo),
    Settings {
        /// `provider/id`.
        model: String,
        effort: Option<String>,
    },
    Name(Option<String>),
    Approval(Approval),
    Question {
        id: String,
        question: Question,
    },
    /// An approval or question was settled without an answer from here.
    RequestClosed {
        id: String,
    },
    /// The prompts waiting for the running turn.
    Queue {
        steering: Vec<String>,
        follow_up: Vec<String>,
    },
    Notice {
        level: Level,
        message: String,
    },
    /// The process now holds another session (`/clear`).
    Replaced {
        session_id: String,
    },
    /// The process went away.
    Closed {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub id: String,
    /// The call asked about, when one tool alone is running.
    pub item_id: Option<String>,
    pub title: String,
    pub message: String,
    pub decisions: Vec<Decision>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accept,
    Decline,
    /// Declines and stops the turn.
    Cancel,
}

#[derive(Debug, Clone)]
pub enum Answer {
    Decision(Decision),
    Answers(Answers),
}

/// Where a prompt goes while a turn runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// After the running tool call.
    Steer,
    /// When the turn would end.
    FollowUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompted {
    Started,
    Queued,
    /// An extension's command, which is over.
    Handled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interrupted {
    /// No turn or compaction was running, and no dialog was open.
    NotBusy,
    Stopped {
        /// The queued prompts that won't be sent, as `prompt` was given them.
        dropped: Vec<String>,
    },
}

/// A queued prompt: pi's text of it, with skills and templates expanded, and the caller's.
struct Pair {
    when: When,
    queued: String,
    given: String,
}

#[derive(Debug)]
pub enum Error {
    Rpc(RpcError),
    Spawn(io::Error),
    /// The process ended while the session was starting.
    Exited(String),
    /// A reply that doesn't parse.
    Shape(serde_json::Error),
    Io(io::Error),
    History(HistoryError),
    UnknownSession(String),
    UnknownModel {
        name: String,
        known: Vec<String>,
    },
    UnknownEffort {
        name: String,
        known: Vec<String>,
    },
    /// No approval or question waits under that id: answered or closed already.
    UnknownRequest,
    /// The answer is of the wrong kind, or not among the options.
    WrongAnswer,
    /// A turn is running.
    Busy,
    /// Pi takes no prompt during a compaction.
    Compacting,
    /// Not a png, jpeg, webp or gif by its name.
    UnknownImage(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rpc(e) => e.fmt(f),
            Self::Spawn(e) => write!(f, "starting pi failed: {e}"),
            Self::Exited(reason) => write!(f, "pi ended early: {reason}"),
            Self::Shape(e) => write!(f, "a reply of pi's doesn't parse: {e}"),
            Self::Io(e) => e.fmt(f),
            Self::History(e) => e.fmt(f),
            Self::UnknownSession(id) => write!(f, "no session {id}"),
            Self::UnknownModel { name, known } => {
                write!(f, "unknown model {name}; known: {}", known.join(", "))
            }
            Self::UnknownEffort { name, known } => {
                write!(f, "unknown effort {name}; known: {}", known.join(", "))
            }
            Self::UnknownRequest => f.write_str("no request waits under that id"),
            Self::WrongAnswer => f.write_str("not an answer to this request"),
            Self::Busy => f.write_str("a turn is running"),
            Self::Compacting => f.write_str("the session is being compacted"),
            Self::UnknownImage(path) => write!(f, "not an image pi takes: {}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

impl From<RpcError> for Error {
    fn from(e: RpcError) -> Self {
        Self::Rpc(e)
    }
}

impl From<HistoryError> for Error {
    fn from(e: HistoryError) -> Self {
        Self::History(e)
    }
}

/// The process's standard error, as far as it was read.
pub(crate) struct Stderr {
    pub(crate) task: JoinHandle<()>,
    pub(crate) tail: Arc<Mutex<VecDeque<String>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Agent,
    /// A compaction outside an agent's run.
    Compaction,
}

struct Dialog {
    title: String,
    kind: DialogKind,
    timer: Option<AbortHandle>,
}

enum DialogKind {
    Confirm,
    Select(Vec<String>),
    Text,
}

/// A place in the event order: events, or `None` while their reply is still to come.
type Slot = (u64, Option<Vec<Event>>);

struct State {
    me: Weak<Mutex<State>>,
    client: Client,
    /// `None` once the connection is closed.
    events: Option<mpsc::UnboundedSender<Event>>,
    outbox: VecDeque<Slot>,
    next_slot: u64,
    session_id: String,
    session_file: Option<PathBuf>,
    model: String,
    effort: Option<String>,
    window: Option<u64>,
    last_entry: Option<String>,
    turn: Option<Turn>,
    /// A prompt started a run whose `agent_start` hasn't come.
    starting: bool,
    compacting: bool,
    /// The last assistant message ended with an error.
    failed: bool,
    /// The running tool calls.
    tools: Vec<String>,
    dialogs: HashMap<String, Dialog>,
    /// The `abort`s without a reply; dialogs are cancelled meanwhile.
    aborting: usize,
    /// The last `queue_update`.
    queue: Queued,
    /// The prompts queued in this run.
    pairs: Vec<Pair>,
    stderr: Option<Stderr>,
}

type Shared = Arc<Mutex<State>>;

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn parse<T: DeserializeOwned>(data: Value) -> Result<T, Error> {
    serde_json::from_value(data).map_err(Error::Shape)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn model_name(model: &Model) -> String {
    format!("{}/{}", model.provider, model.id)
}

impl State {
    fn send(&self, event: Event) {
        // A closed receiver only means nobody reads the events.
        if let Some(events) = &self.events {
            let _ = events.send(event);
        }
    }

    /// Sends the event after those of every slot before it.
    fn emit(&mut self, event: Event) {
        if self.outbox.is_empty() {
            self.send(event);
        } else {
            let id = self.new_slot_id();
            self.outbox.push_back((id, Some(vec![event])));
        }
    }

    fn hub(&mut self, event: ModEvent) {
        self.emit(Event::Hub(event));
    }

    fn notice(&mut self, level: Level, message: String) {
        self.emit(Event::Notice { level, message });
    }

    fn new_slot_id(&mut self) -> u64 {
        self.next_slot += 1;
        self.next_slot
    }

    fn reserve(&mut self) -> u64 {
        let id = self.new_slot_id();
        self.outbox.push_back((id, None));
        id
    }

    /// A new empty slot right behind `slot`.
    fn insert_after(&mut self, slot: u64) -> u64 {
        let id = self.new_slot_id();
        let at = self.outbox.iter().position(|(i, _)| *i == slot);
        let at = at.map_or(self.outbox.len(), |at| at + 1);
        self.outbox.insert(at, (id, None));
        id
    }

    fn fill(&mut self, slot: u64, events: Vec<Event>) {
        if let Some((_, waiting)) = self.outbox.iter_mut().find(|(id, _)| *id == slot) {
            *waiting = Some(events);
        }
        while self.outbox.front().is_some_and(|(_, e)| e.is_some()) {
            let events = self.outbox.pop_front().and_then(|(_, e)| e);
            for event in events.into_iter().flatten() {
                self.send(event);
            }
        }
    }

    /// Sends a command whose result goes to `then`, with the state locked. `false` when it can't
    /// be sent, and `then` isn't called.
    fn ask(
        &mut self,
        command: &str,
        fields: Value,
        then: impl FnOnce(&mut State, Result<Value, RpcError>) + Send + 'static,
    ) -> bool {
        let me = self.me.clone();
        let reply = move |result| {
            if let Some(me) = me.upgrade() {
                then(&mut lock(&me), result);
            }
        };
        self.client.start(command, fields, reply).is_ok()
    }

    /// [`Self::ask`] for the events of `slot`.
    fn ask_into(
        &mut self,
        slot: u64,
        command: &str,
        fields: Value,
        then: impl FnOnce(&mut State, u64, Result<Value, RpcError>) + Send + 'static,
    ) {
        if !self.ask(command, fields, move |state, result| {
            then(state, slot, result);
        }) {
            self.fill(slot, Vec::new());
        }
    }

    fn request_entries(&mut self) {
        let slot = self.reserve();
        let fields = match &self.last_entry {
            Some(since) => json!({ "since": since }),
            None => json!({}),
        };
        self.ask_into(slot, "get_entries", fields, State::entries_reply);
    }

    fn entries_reply(&mut self, slot: u64, result: Result<Value, RpcError>) {
        let events = match result {
            Ok(data) => match parse::<Entries>(data) {
                Ok(data) => self.new_rows(&data.entries),
                Err(e) => {
                    tracing::warn!("{e}");
                    Vec::new()
                }
            },
            // The entry asked from is gone, with its session perhaps.
            Err(RpcError::Refused { message, .. }) => {
                tracing::warn!("get_entries was refused: {message}");
                return self.check_replaced(slot);
            }
            Err(RpcError::Closed) => Vec::new(),
        };
        self.fill(slot, events);
    }

    /// The events of the entries after the last one seen.
    fn new_rows(&mut self, entries: &[Entry]) -> Vec<Event> {
        let seen = self.last_entry.as_ref();
        let skip = entries
            .iter()
            .position(|e| Some(&e.id) == seen)
            .map_or(0, |at| at + 1);
        let mut events = Vec::new();
        for entry in &entries[skip..] {
            if let EntryKind::ModelChange { provider, model_id } = &entry.kind {
                self.model = format!("{provider}/{model_id}");
                events.push(self.settings());
            }
            let rows = entry_rows(entry, LIVE_DOOR);
            events.extend(rows.into_iter().map(|r| Event::Hub(ModEvent::Row(r))));
            self.last_entry = Some(entry.id.clone());
        }
        events
    }

    fn settings(&self) -> Event {
        Event::Settings {
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }

    /// Takes a `get_state` reply as this session's.
    fn adopt(&mut self, state: PiState) {
        self.session_id = state.session_id;
        self.session_file = state.session_file.map(PathBuf::from);
        self.model = state.model.as_ref().map_or_else(String::new, model_name);
        self.window = state.model.and_then(|m| m.context_window);
        self.effort = Some(state.thinking_level).filter(|l| !l.is_empty());
    }

    /// Looks whether the process holds another session, into `slot`.
    fn check_replaced(&mut self, slot: u64) {
        self.ask_into(slot, "get_state", json!({}), State::state_checked);
    }

    fn state_checked(&mut self, slot: u64, result: Result<Value, RpcError>) {
        let state = result
            .ok()
            .and_then(|data| parse::<PiState>(data).ok())
            .filter(|s| s.session_id != self.session_id);
        let Some(state) = state else {
            return self.fill(slot, Vec::new());
        };
        // The old session's dialogs end, and its turn state with them.
        let mut opening = Vec::new();
        for (id, dialog) in std::mem::take(&mut self.dialogs) {
            if let Some(timer) = dialog.timer {
                timer.abort();
            }
            // A connection that is gone has no dialog left to answer.
            let _ = self.respond(&id, json!({ "cancelled": true }));
            opening.push(Event::RequestClosed { id });
        }
        let name = state.session_name.clone();
        self.adopt(state);
        self.last_entry = None;
        self.turn = None;
        self.starting = false;
        self.compacting = false;
        self.failed = false;
        self.tools.clear();
        self.queue = Queued::default();
        self.pairs.clear();
        opening.push(Event::Replaced {
            session_id: self.session_id.clone(),
        });
        opening.push(self.settings());
        if name.is_some() {
            opening.push(Event::Name(name));
        }

        let commands = self.insert_after(slot);
        let entries = self.insert_after(commands);
        self.ask_into(
            commands,
            "get_commands",
            json!({}),
            |state, slot, result| {
                let events = result.map_or_else(
                    |_| Vec::new(),
                    |data| {
                        let commands = slash_commands(&data);
                        vec![Event::Hub(ModEvent::SlashCommands { commands })]
                    },
                );
                state.fill(slot, events);
            },
        );
        self.ask_into(entries, "get_entries", json!({}), State::entries_reply);
        self.fill(slot, opening);
    }

    /// The caller's texts of what `clear_queue` took out. Pi delivers a list in order, so what
    /// is left of it belongs to the last pairs.
    fn unpair(&mut self, queued: Queued) -> Vec<String> {
        let mut given = Vec::new();
        for (when, texts) in [
            (When::Steer, queued.steering),
            (When::FollowUp, queued.follow_up),
        ] {
            let mut list: Vec<String> = texts
                .iter()
                .rev()
                .filter_map(|text| {
                    let at = self
                        .pairs
                        .iter()
                        .rposition(|p| p.when == when && p.queued == *text)?;
                    Some(self.pairs.remove(at).given)
                })
                .collect();
            list.reverse();
            given.extend(list);
        }
        given
    }

    fn request_stats(&mut self) {
        let slot = self.reserve();
        self.ask_into(
            slot,
            "get_session_stats",
            json!({}),
            |state, slot, result| {
                let usage = result
                    .ok()
                    .and_then(|data| parse::<Stats>(data).ok())
                    .and_then(|stats| stats.context_usage);
                let mut events = Vec::new();
                if let Some(usage) = usage {
                    state.window = usage.context_window.or(state.window);
                    if let Some(tokens) = usage.tokens {
                        events.push(state.context(tokens));
                    }
                }
                state.fill(slot, events);
            },
        );
    }

    fn context(&self, tokens: u64) -> Event {
        Event::Context(ContextInfo {
            tokens,
            window: self.window,
            autocompact_at: None,
        })
    }

    fn turn_start(&mut self, turn: Turn) {
        self.turn = Some(turn);
        self.hub(ModEvent::TurnStart {
            agent_id: None,
            at_ms: now_ms(),
        });
    }

    fn turn_end(&mut self, reason: &str) {
        self.turn = None;
        self.hub(ModEvent::TurnEnd {
            agent_id: None,
            reason: Some(reason.to_string()),
            at_ms: now_ms(),
        });
    }

    fn message_end(&mut self, message: &Value) {
        let role = message["role"].as_str().unwrap_or_default();
        if role == "system" {
            return;
        }
        if role == "assistant" {
            self.failed = message["stopReason"] == "error";
        }
        self.request_entries();
    }

    fn compaction_end(&mut self, end: CompactionEnd) {
        self.compacting = false;
        self.request_entries();
        if let Some(message) = &end.error_message {
            self.notice(Level::Error, message.clone());
        }
        if let Some(tokens) = end.result.and_then(|r| r.estimated_tokens_after) {
            let context = self.context(tokens);
            self.emit(context);
        }
        if self.turn == Some(Turn::Compaction) {
            self.turn_end(if end.aborted {
                "aborted"
            } else if end.error_message.is_some() {
                "failed"
            } else {
                "completed"
            });
        }
    }

    fn ui_request(&mut self, request: UiRequest) {
        let id = request.id;
        let kind = match request.method.as_str() {
            "confirm" => DialogKind::Confirm,
            "select" => DialogKind::Select(request.options.clone()),
            "input" | "editor" => DialogKind::Text,
            "notify" => {
                let level = match request.notify_type.as_deref() {
                    Some("warning") => Level::Warning,
                    Some("error") => Level::Error,
                    _ => Level::Info,
                };
                return self.notice(level, request.message);
            }
            // The terminal's status line, widgets, title and editor.
            _ => return,
        };
        let event = if matches!(kind, DialogKind::Confirm) {
            let item_id = match self.tools.as_slice() {
                [one] => Some(one.clone()),
                _ => None,
            };
            Event::Approval(Approval {
                id: id.clone(),
                item_id,
                title: request.title.clone(),
                message: request.message,
                decisions: vec![Decision::Accept, Decision::Decline, Decision::Cancel],
            })
        } else {
            let mut extra = Map::new();
            extra.insert("kind".into(), json!(request.method));
            if let Some(placeholder) = request.placeholder {
                extra.insert("placeholder".into(), json!(placeholder));
            }
            if let Some(prefill) = request.prefill {
                extra.insert("prefill".into(), json!(prefill));
            }
            Event::Question {
                id: id.clone(),
                question: Question {
                    question: request.title.clone(),
                    header: String::new(),
                    options: request
                        .options
                        .into_iter()
                        .map(|label| QuestionOption {
                            label,
                            description: None,
                            preview: None,
                        })
                        .collect(),
                    multi_select: false,
                    extra,
                },
            }
        };
        self.emit(event);
        if self.aborting > 0 {
            return self.cancel_dialog(id);
        }
        let timer = request.timeout.map(|ms| self.expire(id.clone(), ms));
        let dialog = Dialog {
            title: request.title,
            kind,
            timer,
        };
        self.dialogs.insert(id, dialog);
    }

    /// Closes the dialog once pi has given it up, which it doesn't say.
    fn expire(&self, id: String, ms: u64) -> AbortHandle {
        let me = self.me.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            let Some(me) = me.upgrade() else {
                return;
            };
            let mut state = lock(&me);
            if state.dialogs.remove(&id).is_some() {
                state.emit(Event::RequestClosed { id });
            }
        })
        .abort_handle()
    }

    fn respond(&self, id: &str, mut response: Value) -> Result<(), RpcError> {
        response["type"] = json!("extension_ui_response");
        response["id"] = json!(id);
        self.client.send(&response)
    }

    fn cancel_dialog(&mut self, id: String) {
        // A connection that is gone has no dialog left to answer.
        let _ = self.respond(&id, json!({ "cancelled": true }));
        self.emit(Event::RequestClosed { id });
    }

    fn cancel_dialogs(&mut self) {
        let dialogs: Vec<_> = self.dialogs.drain().collect();
        for (id, dialog) in dialogs {
            if let Some(timer) = dialog.timer {
                timer.abort();
            }
            self.cancel_dialog(id);
        }
    }

    fn event(&mut self, mut message: Value) {
        let kind = message["type"].as_str().unwrap_or_default().to_string();
        match kind.as_str() {
            "agent_start" => {
                self.starting = false;
                match self.turn {
                    None => {
                        self.failed = false;
                        self.turn_start(Turn::Agent);
                    }
                    Some(_) => self.turn = Some(Turn::Agent),
                }
            }
            "agent_settled" => {
                self.starting = false;
                self.tools.clear();
                self.pairs.clear();
                self.request_entries();
                if self.turn == Some(Turn::Agent) {
                    let reason = if message["aborted"] == true {
                        "aborted"
                    } else if self.failed {
                        "failed"
                    } else {
                        "completed"
                    };
                    self.turn_end(reason);
                }
            }
            "message_end" => self.message_end(&message["message"]),
            "entry_appended" => self.request_entries(),
            "turn_end" => self.request_stats(),
            "compaction_start" => {
                self.compacting = true;
                if self.turn.is_none() {
                    self.turn_start(Turn::Compaction);
                }
            }
            "compaction_end" => match parse(message) {
                Ok(end) => self.compaction_end(end),
                Err(e) => tracing::warn!("{kind}: {e}"),
            },
            "tool_execution_start" => {
                if let Some(id) = message["toolCallId"].as_str() {
                    self.tools.push(id.to_string());
                }
            }
            "tool_execution_end" => {
                self.tools.retain(|t| message["toolCallId"] != t.as_str());
            }
            "queue_update" => match parse::<Queued>(message) {
                Ok(queued) => {
                    self.queue = queued.clone();
                    self.emit(Event::Queue {
                        steering: queued.steering,
                        follow_up: queued.follow_up,
                    });
                }
                Err(e) => tracing::warn!("{kind}: {e}"),
            },
            "thinking_level_changed" => {
                self.effort = message["level"].as_str().map(String::from);
                let settings = self.settings();
                self.emit(settings);
            }
            "session_info_changed" => {
                let name = message["name"].as_str().filter(|n| !n.is_empty());
                self.emit(Event::Name(name.map(String::from)));
            }
            "extension_ui_request" => match parse(message) {
                Ok(request) => self.ui_request(request),
                Err(e) => tracing::warn!("{kind}: {e}"),
            },
            "extension_error" => {
                let error = message["error"].take();
                let error = error.as_str().unwrap_or("an extension failed");
                self.notice(Level::Error, error.to_string());
            }
            _ => {}
        }
    }

    /// Sends what is ready, then `Closed`.
    fn closed(&mut self, reason: &str) {
        for (_, events) in std::mem::take(&mut self.outbox) {
            for event in events.into_iter().flatten() {
                self.send(event);
            }
        }
        for (_, dialog) in self.dialogs.drain() {
            if let Some(timer) = dialog.timer {
                timer.abort();
            }
        }
        let Some(events) = self.events.take() else {
            return;
        };
        let reason = reason.to_string();
        let Some(stderr) = self.stderr.take() else {
            let _ = events.send(Event::Closed { reason });
            return;
        };
        tokio::spawn(async move {
            // What it has by then is all there will be.
            let _ = tokio::time::timeout(STDERR_WAIT, stderr.task).await;
            let tail = stderr.tail.lock().unwrap_or_else(PoisonError::into_inner);
            let mut reason = reason;
            for line in tail.iter() {
                reason.push('\n');
                reason.push_str(line);
            }
            let _ = events.send(Event::Closed { reason });
        });
    }
}

struct Events(Shared);

impl Handler for Events {
    fn event(&mut self, message: Value) {
        lock(&self.0).event(message);
    }

    fn closed(&mut self, reason: &str) {
        lock(&self.0).closed(reason);
    }
}

struct Inner {
    rpc: Rpc,
    state: Shared,
    child: Mutex<Option<Child>>,
}

/// Dropping every clone kills the process.
#[derive(Clone)]
pub struct Session {
    inner: Arc<Inner>,
}

impl Session {
    /// Speaks to a pi over a stream that is already open.
    pub async fn connect(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Event>), Error> {
        Self::open(reader, writer, None, None).await
    }

    pub(crate) async fn open(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<Child>,
        stderr: Option<Stderr>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Event>), Error> {
        let (events, mut receiver) = mpsc::unbounded_channel();
        let mut shared = None;
        let rpc = Rpc::new(reader, writer, |client| {
            let state = Arc::new_cyclic(|me| {
                Mutex::new(State {
                    me: me.clone(),
                    client,
                    events: Some(events),
                    // What a session opens with goes ahead of anything pi says meanwhile.
                    outbox: VecDeque::from([(SETTINGS_SLOT, None), (COMMANDS_SLOT, None)]),
                    next_slot: COMMANDS_SLOT,
                    session_id: String::new(),
                    session_file: None,
                    model: String::new(),
                    effort: None,
                    window: None,
                    last_entry: None,
                    turn: None,
                    starting: false,
                    compacting: false,
                    failed: false,
                    tools: Vec::new(),
                    dialogs: HashMap::new(),
                    aborting: 0,
                    queue: Queued::default(),
                    pairs: Vec::new(),
                    stderr,
                })
            });
            shared = Some(state.clone());
            Events(state)
        });
        let state = shared.ok_or(RpcError::Closed)?;
        let spawned = child.is_some();
        let session = Self {
            inner: Arc::new(Inner {
                rpc,
                state,
                child: Mutex::new(child),
            }),
        };
        match session.handshake().await {
            Ok(()) => Ok((session, receiver)),
            // The `Closed` event has what the process said.
            Err(Error::Rpc(RpcError::Closed)) if spawned => {
                let reason = tokio::time::timeout(EXIT_WAIT, async {
                    while let Some(event) = receiver.recv().await {
                        if let Event::Closed { reason } = event {
                            return Some(reason);
                        }
                    }
                    None
                });
                match reason.await {
                    Ok(Some(reason)) => Err(Error::Exited(reason)),
                    _ => Err(RpcError::Closed.into()),
                }
            }
            Err(e) => Err(e),
        }
    }

    async fn handshake(&self) -> Result<(), Error> {
        let state = self.inner.state.clone();
        self.client()
            .call_then("get_state", json!({}), move |reply| {
                let pi: PiState = parse(reply?)?;
                let name = pi.session_name.clone();
                let mut state = lock(&state);
                state.adopt(pi);
                let mut events = vec![state.settings()];
                if name.is_some() {
                    events.push(Event::Name(name));
                }
                state.fill(SETTINGS_SLOT, events);
                Ok::<_, Error>(())
            })
            .await??;
        let state = self.inner.state.clone();
        self.client()
            .call_then("get_commands", json!({}), move |reply| {
                let commands = slash_commands(&reply?);
                let event = Event::Hub(ModEvent::SlashCommands { commands });
                lock(&state).fill(COMMANDS_SLOT, vec![event]);
                Ok::<_, Error>(())
            })
            .await??;
        // Those of a resumed session give no rows.
        let state = self.inner.state.clone();
        self.client()
            .call_then("get_entries", json!({}), move |reply| {
                let data: Entries = parse(reply?)?;
                lock(&state).last_entry = data.entries.last().map(|e| e.id.clone());
                Ok::<_, Error>(())
            })
            .await?
    }

    fn client(&self) -> &Client {
        self.inner.rpc.client()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.inner.state)
    }

    async fn call<T: DeserializeOwned>(&self, command: &str, fields: Value) -> Result<T, Error> {
        parse(self.client().call(command, fields).await?)
    }

    /// Another after `/clear`.
    pub fn session_id(&self) -> String {
        self.state().session_id.clone()
    }

    /// Starts a turn, or queues behind the running one.
    pub async fn prompt(
        &self,
        text: &str,
        images: &[PathBuf],
        when: When,
    ) -> Result<Prompted, Error> {
        let behavior = match when {
            When::Steer => "steer",
            When::FollowUp => "followUp",
        };
        let mut fields = json!({ "message": text, "streamingBehavior": behavior });
        if !images.is_empty() {
            fields["images"] = Value::Array(read_images(images).await?);
        }
        if self.state().compacting {
            return Err(Error::Compacting);
        }
        let state = self.inner.state.clone();
        let given = text.to_string();
        let prompted = self
            .client()
            .call_then("prompt", fields, move |reply| {
                let data = reply?;
                let mut state = lock(&state);
                Ok(match data["disposition"].as_str() {
                    Some("queued") => {
                        // Pi's `queue_update` comes just before the reply.
                        let list = match when {
                            When::Steer => &state.queue.steering,
                            When::FollowUp => &state.queue.follow_up,
                        };
                        if let Some(queued) = list.last().cloned() {
                            state.pairs.push(Pair {
                                when,
                                queued,
                                given,
                            });
                        }
                        Prompted::Queued
                    }
                    Some("handled") => {
                        let slot = state.reserve();
                        state.check_replaced(slot);
                        Prompted::Handled
                    }
                    _ => {
                        state.starting = state.turn.is_none();
                        Prompted::Started
                    }
                })
            })
            .await?;
        prompted.map_err(|e| match e {
            RpcError::Refused { message, .. } if message.contains("compaction is in progress") => {
                Error::Compacting
            }
            e => e.into(),
        })
    }

    /// Stops the running turn or compaction, or the command waiting on a dialog, and drops the
    /// queued prompts.
    pub async fn interrupt(&self) -> Result<Interrupted, Error> {
        {
            let state = self.state();
            if state.turn.is_none()
                && !state.starting
                && !state.compacting
                && state.dialogs.is_empty()
            {
                return Ok(Interrupted::NotBusy);
            }
        }
        let shared = self.inner.state.clone();
        // The `abort` follows from the reader task, so that a caller that gives up can't leave
        // the queue cleared and the turn running.
        let cleared = self
            .client()
            .call_then("clear_queue", json!({}), move |reply| {
                let queued: Queued = parse(reply?)?;
                let dropped = lock(&shared).unpair(queued);
                let aborted = abort(&shared)?;
                Ok::<_, Error>((dropped, aborted))
            })
            .await?;
        let (dropped, aborted) = cleared?;
        aborted.await.map_err(|_| RpcError::Closed)??;
        Ok(Interrupted::Stopped { dropped })
    }

    pub async fn models(&self) -> Result<Vec<Model>, Error> {
        let mut data: Value = self.call("get_available_models", json!({})).await?;
        parse(data["models"].take())
    }

    /// `name` is `provider/id`.
    pub async fn set_model(&self, name: &str) -> Result<(), Error> {
        let models = self.models().await?;
        let wanted = name
            .split_once('/')
            .filter(|(p, id)| models.iter().any(|m| m.provider == *p && m.id == *id));
        let Some((provider, id)) = wanted else {
            return Err(Error::UnknownModel {
                name: name.to_string(),
                known: models.iter().map(model_name).collect(),
            });
        };
        let state = self.inner.state.clone();
        let fields = json!({ "provider": provider, "modelId": id });
        self.client()
            .call_then("set_model", fields, move |reply| {
                let data = reply?;
                let mut state = lock(&state);
                state.window = data["contextWindow"].as_u64();
                state.request_entries();
                Ok::<_, RpcError>(())
            })
            .await??;
        Ok(())
    }

    pub async fn efforts(&self) -> Result<Vec<String>, Error> {
        let mut data: Value = self
            .call("get_available_thinking_levels", json!({}))
            .await?;
        parse(data["levels"].take())
    }

    pub async fn set_effort(&self, level: &str) -> Result<(), Error> {
        let known = self.efforts().await?;
        if !known.iter().any(|k| k == level) {
            return Err(Error::UnknownEffort {
                name: level.to_string(),
                known,
            });
        }
        self.client()
            .call("set_thinking_level", json!({ "level": level }))
            .await?;
        Ok(())
    }

    /// Returns when the compaction is done.
    pub async fn compact(&self) -> Result<(), Error> {
        let compacted = {
            let state = self.state();
            // Pi would abort the turn.
            if state.turn.is_some() || state.starting {
                return Err(Error::Busy);
            }
            self.client().start("compact", json!({}), |reply| reply)?
        };
        compacted.await.map_err(|_| RpcError::Closed)??;
        Ok(())
    }

    pub async fn rename(&self, name: &str) -> Result<(), Error> {
        self.client()
            .call("set_session_name", json!({ "name": name }))
            .await?;
        Ok(())
    }

    pub async fn stats(&self) -> Result<Stats, Error> {
        self.call("get_session_stats", json!({})).await
    }

    pub async fn answer(&self, request_id: &str, answer: Answer) -> Result<(), Error> {
        let cancel = {
            let mut state = self.state();
            let dialog = state.dialogs.get(request_id).ok_or(Error::UnknownRequest)?;
            let response = match (&dialog.kind, &answer) {
                (DialogKind::Confirm, Answer::Decision(decision)) => {
                    json!({ "confirmed": *decision == Decision::Accept })
                }
                (DialogKind::Select(options), Answer::Answers(answers)) => {
                    match answers.get(&dialog.title) {
                        Some(value) if !options.contains(value) => return Err(Error::WrongAnswer),
                        Some(value) => json!({ "value": value }),
                        None => json!({ "cancelled": true }),
                    }
                }
                (DialogKind::Text, Answer::Answers(answers)) => {
                    answers.get(&dialog.title).map_or_else(
                        || json!({ "cancelled": true }),
                        |value| json!({ "value": value }),
                    )
                }
                _ => return Err(Error::WrongAnswer),
            };
            let dialog = state.dialogs.remove(request_id);
            if let Some(timer) = dialog.and_then(|d| d.timer) {
                timer.abort();
            }
            state.respond(request_id, response)?;
            matches!(answer, Answer::Decision(Decision::Cancel))
        };
        if cancel {
            self.interrupt().await?;
        }
        Ok(())
    }

    /// Up to `limit` rows of the current branch that come before the row `before`, or the last
    /// ones.
    pub async fn history(&self, before: Option<&str>, limit: usize) -> Result<Page, Error> {
        let (since, path) = {
            let state = self.state();
            (state.last_entry.clone(), state.session_file.clone())
        };
        // Asking from the last entry seen keeps the reply small.
        let fields = since.map_or_else(|| json!({}), |since| json!({ "since": since }));
        let data: Entries = match self.call("get_entries", fields).await {
            Err(Error::Rpc(RpcError::Refused { .. })) => {
                self.call("get_entries", json!({})).await?
            }
            data => data?,
        };
        let Some(leaf) = data.leaf_id else {
            return Ok(Page {
                rows: Vec::new(),
                start: true,
            });
        };
        if let Some(path) = path
            && let Some(page) = file_page(path, &leaf, before, limit).await?
        {
            return Ok(page);
        }
        let data: Entries = self.call("get_entries", json!({})).await?;
        Ok(entries_page(&data.entries, &leaf, before, limit)?)
    }

    /// Ends the process's input and waits for it to exit, killing it after 5 seconds.
    pub async fn close(&self) {
        self.client().close_input();
        let child = self
            .inner
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(mut child) = child else {
            return;
        };
        if tokio::time::timeout(EXIT_WAIT, child.wait()).await.is_err()
            && let Err(e) = child.kill().await
        {
            tracing::warn!("killing pi failed: {e}");
        }
    }
}

/// Sends `abort` and answers the dialogs; those that open before its reply are cancelled too.
/// Pi's `abort` waits for the run, which may wait for a dialog.
fn abort(shared: &Shared) -> Result<oneshot::Receiver<Result<(), RpcError>>, RpcError> {
    let me = shared.clone();
    let mut state = lock(shared);
    let aborted = state.client.start("abort", json!({}), move |reply| {
        lock(&me).aborting -= 1;
        reply.map(drop)
    })?;
    state.aborting += 1;
    state.cancel_dialogs();
    Ok(aborted)
}

/// Runs what blocks off the runtime.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::Io(io::Error::other(e)))
}

async fn read_images(paths: &[PathBuf]) -> Result<Vec<Value>, Error> {
    let typed = paths
        .iter()
        .map(|path| match media_type(path) {
            Some(media_type) => Ok((path.clone(), media_type)),
            None => Err(Error::UnknownImage(path.clone())),
        })
        .collect::<Result<Vec<_>, _>>()?;
    blocking(move || {
        typed
            .into_iter()
            .map(|(path, media_type)| {
                let data = STANDARD.encode(std::fs::read(path)?);
                Ok(json!({ "type": "image", "data": data, "mimeType": media_type }))
            })
            .collect::<io::Result<Vec<_>>>()
    })
    .await?
    .map_err(Error::Io)
}

fn media_type(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            _ => return None,
        },
    )
}

/// The page from the session file; `None` when there is no file or it doesn't hold the leaf yet.
async fn file_page(
    path: PathBuf,
    leaf: &str,
    before: Option<&str>,
    limit: usize,
) -> Result<Option<Page>, Error> {
    let (wanted, before) = (leaf.to_string(), before.map(String::from));
    let page = blocking(move || files::history(&path, Some(&wanted), before.as_deref(), limit));
    match page.await? {
        Ok(page) => Ok(Some(page)),
        Err(HistoryError::Io(e)) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(HistoryError::UnknownRow(row)) if row == leaf => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// [`files::history`] over entries in memory, for a session whose file doesn't hold them.
fn entries_page(
    entries: &[Entry],
    leaf: &str,
    before: Option<&str>,
    limit: usize,
) -> Result<Page, HistoryError> {
    let by_id: HashMap<&str, &Entry> = entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut branch = Vec::new();
    let mut visited = HashSet::new();
    let mut next = Some(leaf);
    while let Some(entry) = next
        .filter(|id| visited.insert(*id))
        .and_then(|id| by_id.get(id))
    {
        branch.push(*entry);
        next = entry.parent_id.as_deref();
    }
    let mut rows: Vec<Row> = branch
        .iter()
        .rev()
        .flat_map(|e| entry_rows(e, HISTORY_DOOR))
        .collect();
    if let Some(before) = before {
        let at = rows
            .iter()
            .position(|r| r.uuid == before)
            .ok_or_else(|| HistoryError::UnknownRow(before.to_string()))?;
        rows.truncate(at);
    }
    let start = rows.len() <= limit;
    rows.drain(..rows.len().saturating_sub(limit));
    Ok(Page { rows, start })
}
