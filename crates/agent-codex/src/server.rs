//! One `codex app-server` process, holding every session.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hub_protocol::{ModEvent, Question, QuestionOption, Row};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::convert::{
    Phase, agent_info, context, item_rows, turn_end_rows, turn_reason, unwrap_shell,
};
use crate::rpc::{Handler, METHOD_NOT_FOUND, Rpc, RpcError};
use crate::session::{Approval, Asks, Decision, Event, Limits, Session, Waiting, What};
use crate::wire::{
    ApprovalRequest, FileUpdateChange, ItemKind, ItemNotification, Model, NameNotification,
    Page as WirePage, RateLimitsMessage, ResolvedNotification, SettingsNotification, Thread,
    ThreadReply, TokenUsageNotification, Turn, TurnNotification, TurnStatus, UserInputRequest,
};

const LIVE_DOOR: &str = "codex";
const HISTORY_DOOR: &str = "history";
const TURNS_PER_PAGE: u32 = 20;
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// How long a server that ended while starting may take to finish its stderr.
const STDERR_WAIT: Duration = Duration::from_secs(1);
/// The lines of stderr kept for the error of such a server.
const STDERR_TAIL: usize = 10;

#[derive(Debug)]
pub enum Error {
    Rpc(RpcError),
    Spawn(std::io::Error),
    /// The server ended while starting, with the last it wrote to stderr.
    Exited(String),
    /// A reply that doesn't parse.
    Shape(serde_json::Error),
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
    /// The answer is of the wrong kind, or a decision that wasn't offered.
    WrongAnswer,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rpc(e) => e.fmt(f),
            Self::Spawn(e) => write!(f, "starting the app server failed: {e}"),
            Self::Exited(said) => write!(f, "the app server ended while starting:\n{said}"),
            Self::Shape(e) => write!(f, "a reply of the app server doesn't parse: {e}"),
            Self::UnknownModel { name, known } => {
                write!(f, "unknown model {name}; known: {}", known.join(", "))
            }
            Self::UnknownEffort { name, known } => {
                write!(f, "unknown effort {name}; known: {}", known.join(", "))
            }
            Self::UnknownRequest => f.write_str("no request waits under that id"),
            Self::WrongAnswer => f.write_str("not an answer to this request"),
        }
    }
}

impl std::error::Error for Error {}

impl From<RpcError> for Error {
    fn from(e: RpcError) -> Self {
        Self::Rpc(e)
    }
}

#[derive(Debug)]
pub enum HistoryError {
    UnknownRow,
    Server(Error),
}

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRow => f.write_str("no such row in the thread's history"),
            Self::Server(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for HistoryError {}

impl From<Error> for HistoryError {
    fn from(e: Error) -> Self {
        Self::Server(e)
    }
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub program: String,
    pub args: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            program: "codex".to_string(),
            args: vec!["app-server".to_string()],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approvals {
    Untrusted,
    OnRequest,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sandbox {
    ReadOnly,
    WorkspaceWrite,
    DangerFullAccess,
}

/// What is left `None` follows the user's Codex config.
#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    pub cwd: Option<PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub approvals: Option<Approvals>,
    /// Set at a start, Codex may add the folder to its config as trusted (0.174.0).
    pub sandbox: Option<Sandbox>,
}

impl StartOptions {
    fn params(&self) -> Map<String, Value> {
        let mut params = Map::new();
        let mut set = |key: &str, value: Value| {
            params.insert(key.to_string(), value);
        };
        if let Some(cwd) = &self.cwd {
            set("cwd", json!(cwd));
        }
        if let Some(model) = &self.model {
            set("model", json!(model));
        }
        if let Some(effort) = &self.effort {
            set("config", json!({ "model_reasoning_effort": effort }));
        }
        if let Some(approvals) = self.approvals {
            let approvals = match approvals {
                Approvals::Untrusted => "untrusted",
                Approvals::OnRequest => "on-request",
                Approvals::Never => "never",
            };
            set("approvalPolicy", json!(approvals));
        }
        if let Some(sandbox) = self.sandbox {
            let sandbox = match sandbox {
                Sandbox::ReadOnly => "read-only",
                Sandbox::WorkspaceWrite => "workspace-write",
                Sandbox::DangerFullAccess => "danger-full-access",
            };
            set("sandbox", json!(sandbox));
        }
        params
    }
}

/// A thread of the past, as `thread/list` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadInfo {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub model: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Oldest first.
    pub rows: Vec<Row>,
    /// No row comes before the first.
    pub start: bool,
}

struct Route {
    /// The session's own thread.
    root: String,
    agent_id: Option<String>,
}

struct SessionState {
    events: mpsc::UnboundedSender<Event>,
    model: String,
    active: Option<String>,
    ended: Option<String>,
    waiting: HashMap<String, Waiting>,
    /// The changes of the file changes under way, by thread and item.
    changes: HashMap<(String, String), Vec<FileUpdateChange>>,
}

#[derive(Default)]
pub(crate) struct State {
    /// By thread.
    routes: HashMap<String, Route>,
    /// By the session's own thread.
    sessions: HashMap<String, SessionState>,
    /// By thread and turn: the cursor of the history page the turn was last seen in.
    cursors: HashMap<String, HashMap<String, Option<String>>>,
}

impl State {
    fn open(&mut self, reply: &ThreadReply) -> mpsc::UnboundedReceiver<Event> {
        let (events, receiver) = mpsc::unbounded_channel();
        let id = reply.thread.id.clone();
        self.remove(&id);
        // A closed receiver only means nobody reads the events.
        let _ = events.send(Event::Settings {
            model: reply.model.clone(),
            effort: reply.reasoning_effort.clone(),
        });
        self.routes.insert(
            id.clone(),
            Route {
                root: id.clone(),
                agent_id: None,
            },
        );
        self.sessions.insert(
            id,
            SessionState {
                events,
                model: reply.model.clone(),
                active: None,
                ended: None,
                waiting: HashMap::new(),
                changes: HashMap::new(),
            },
        );
        receiver
    }

    pub(crate) fn remove(&mut self, root: &str) {
        self.sessions.remove(root);
        self.routes.retain(|_, route| route.root != root);
    }

    /// The session that `thread` belongs to, and the agent it is there.
    fn route(&mut self, thread: &str) -> Option<(&mut SessionState, Option<String>)> {
        let route = self.routes.get(thread)?;
        let session = self.sessions.get_mut(&route.root)?;
        Some((session, route.agent_id.clone()))
    }

    /// Records a `turn/start` reply; true when the turn was running already.
    pub(crate) fn prompted(&mut self, root: &str, turn_id: &str) -> bool {
        let Some(session) = self.sessions.get_mut(root) else {
            return false;
        };
        if session.ended.as_deref() == Some(turn_id) {
            return true;
        }
        session.active.replace(turn_id.to_string()).as_deref() == Some(turn_id)
    }

    pub(crate) fn active_turn(&self, root: &str) -> Option<String> {
        self.sessions.get(root)?.active.clone()
    }

    pub(crate) fn model(&self, root: &str) -> Option<String> {
        Some(self.sessions.get(root)?.model.clone())
    }

    pub(crate) fn waiting(&mut self, root: &str) -> Option<&mut HashMap<String, Waiting>> {
        Some(&mut self.sessions.get_mut(root)?.waiting)
    }

    fn item(&mut self, method: &str, n: ItemNotification) {
        let Some(route) = self.routes.get(&n.thread_id) else {
            return;
        };
        let (root, agent_id) = (route.root.clone(), route.agent_id.clone());
        let started = method == "item/started";
        if let ItemKind::SubAgentActivity {
            agent_thread_id, ..
        } = &n.item.kind
        {
            self.routes
                .entry(agent_thread_id.clone())
                .or_insert_with(|| Route {
                    root: root.clone(),
                    agent_id: Some(agent_thread_id.clone()),
                });
        }
        let Some(session) = self.sessions.get_mut(&root) else {
            return;
        };
        if let ItemKind::FileChange { changes, .. } = &n.item.kind {
            let key = (n.thread_id.clone(), n.item.id.clone());
            if started {
                session.changes.insert(key, changes.clone());
            } else {
                session.changes.remove(&key);
            }
        }
        // Both notifications carry the activity; the agent is told of at the first.
        if started && let Some(agent) = agent_info(&n.item, agent_id.as_deref()) {
            let ended = matches!(agent.status.as_str(), "completed" | "killed");
            let (id, status) = (agent.id.clone(), agent.status.clone());
            session.hub(ModEvent::Agent(agent));
            if ended {
                session.hub(ModEvent::AgentReport {
                    agent_id: id,
                    status,
                    at_ms: n.item.started_at_ms.unwrap_or(0),
                });
            }
        }
        let phase = if started {
            Phase::Started
        } else {
            Phase::Completed
        };
        for row in item_rows(&n.item, &n.turn_id, agent_id.as_deref(), phase, LIVE_DOOR) {
            session.hub(ModEvent::Row(row));
        }
    }

    fn turn_started(&mut self, n: TurnNotification) {
        let Some((session, agent_id)) = self.route(&n.thread_id) else {
            return;
        };
        if agent_id.is_none() {
            session.active = Some(n.turn.id);
        }
        session.hub(ModEvent::TurnStart {
            agent_id,
            at_ms: n.turn.started_at.map_or(0, |s| s.saturating_mul(1000)),
        });
    }

    fn turn_completed(&mut self, n: TurnNotification) {
        let Some((session, agent_id)) = self.route(&n.thread_id) else {
            return;
        };
        if agent_id.is_none() {
            if session.active.as_ref() == Some(&n.turn.id) {
                session.active = None;
            }
            session.ended = Some(n.turn.id.clone());
        }
        for row in turn_end_rows(&n.turn, agent_id.as_deref(), LIVE_DOOR) {
            session.hub(ModEvent::Row(row));
        }
        session.hub(ModEvent::TurnEnd {
            agent_id,
            reason: Some(turn_reason(n.turn.status).to_string()),
            at_ms: n.turn.completed_at.map_or(0, |s| s.saturating_mul(1000)),
        });
    }

    fn approval(&mut self, id: &Value, method: &str, params: ApprovalRequest) -> bool {
        let Some((session, agent_id)) = self.route(&params.thread_id) else {
            return false;
        };
        let mut decisions = vec![Decision::Accept, Decision::Decline, Decision::Cancel];
        let offered = params
            .available_decisions
            .is_some_and(|d| d.iter().any(|d| d == "acceptForSession"));
        if offered || method != "item/commandExecution/requestApproval" {
            decisions.insert(1, Decision::AcceptForSession);
        }
        let (what, asks) = match method {
            "item/commandExecution/requestApproval" => (
                What::Command {
                    command: unwrap_shell(params.command.as_deref().unwrap_or_default()),
                    cwd: params.cwd.unwrap_or_default(),
                },
                Asks::Command(decisions.clone()),
            ),
            "item/fileChange/requestApproval" => {
                let key = (params.thread_id, params.item_id.clone());
                (
                    What::FileChange {
                        changes: session.changes.get(&key).cloned().unwrap_or_default(),
                    },
                    Asks::FileChange(decisions.clone()),
                )
            }
            _ => (
                What::Permissions {
                    permissions: params.permissions.clone(),
                },
                Asks::Permissions {
                    asked: params.permissions,
                    thread_id: params.thread_id,
                    turn_id: params.turn_id,
                },
            ),
        };
        let key = request_key(id);
        session.waiting.insert(
            key.clone(),
            Waiting {
                request: id.clone(),
                asks,
            },
        );
        session.send(Event::Approval(Approval {
            id: key,
            agent_id,
            item_id: params.item_id,
            reason: params.reason,
            what,
            decisions,
        }));
        true
    }

    fn question(&mut self, id: &Value, params: UserInputRequest) -> bool {
        let Some((session, agent_id)) = self.route(&params.thread_id) else {
            return false;
        };
        let asked = params
            .questions
            .iter()
            .map(|q| (q.id.clone(), q.question.clone()))
            .collect();
        let questions = params
            .questions
            .into_iter()
            .map(|q| Question {
                question: q.question,
                header: q.header,
                options: q
                    .options
                    .unwrap_or_default()
                    .into_iter()
                    .map(|o| QuestionOption {
                        label: o.label,
                        description: o.description,
                        preview: None,
                    })
                    .collect(),
                multi_select: false,
                extra: Map::new(),
            })
            .collect();
        let key = request_key(id);
        session.waiting.insert(
            key.clone(),
            Waiting {
                request: id.clone(),
                asks: Asks::Questions(asked),
            },
        );
        session.send(Event::Question {
            id: key,
            agent_id,
            questions,
        });
        true
    }
}

impl SessionState {
    fn send(&self, event: Event) {
        // A closed receiver only means nobody reads the events.
        let _ = self.events.send(event);
    }

    fn hub(&self, event: ModEvent) {
        self.send(Event::Hub(event));
    }
}

fn request_key(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), String::from)
}

fn parse<T: DeserializeOwned>(method: &str, params: Value) -> Option<T> {
    serde_json::from_value(params)
        .inspect_err(|e| tracing::warn!("{method} doesn't parse: {e}"))
        .ok()
}

#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<State>>);

impl Shared {
    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Handler for Shared {
    fn notification(&mut self, method: &str, params: Value) {
        let mut state = self.lock();
        match method {
            "item/started" | "item/completed" => {
                if let Some(n) = parse(method, params) {
                    state.item(method, n);
                }
            }
            "turn/started" => {
                if let Some(n) = parse(method, params) {
                    state.turn_started(n);
                }
            }
            "turn/completed" => {
                if let Some(n) = parse(method, params) {
                    state.turn_completed(n);
                }
            }
            "thread/tokenUsage/updated" => {
                if let Some(n) = parse::<TokenUsageNotification>(method, params)
                    && let Some((session, agent_id)) = state.route(&n.thread_id)
                {
                    session.send(Event::Context {
                        agent_id,
                        context: context(&n.token_usage),
                    });
                }
            }
            "thread/settings/updated" => {
                if let Some(n) = parse::<SettingsNotification>(method, params)
                    && let Some((session, None)) = state.route(&n.thread_id)
                {
                    session.model.clone_from(&n.thread_settings.model);
                    session.send(Event::Settings {
                        model: n.thread_settings.model,
                        effort: n.thread_settings.effort,
                    });
                }
            }
            "thread/name/updated" => {
                if let Some(n) = parse::<NameNotification>(method, params)
                    && let Some((session, None)) = state.route(&n.thread_id)
                {
                    session.send(Event::Name(n.thread_name));
                }
            }
            "serverRequest/resolved" => {
                if let Some(n) = parse::<ResolvedNotification>(method, params)
                    && let Some((session, _)) = state.route(&n.thread_id)
                {
                    let id = request_key(&n.request_id);
                    if session.waiting.remove(&id).is_some() {
                        session.send(Event::RequestClosed { id });
                    }
                }
            }
            "account/rateLimits/updated" => {
                if let Some(n) = parse::<RateLimitsMessage>(method, params) {
                    for session in state.sessions.values() {
                        session.send(Event::Limits(n.rate_limits.clone()));
                    }
                }
            }
            _ => {}
        }
    }

    fn request(
        &mut self,
        id: &Value,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, RpcError>> {
        let held = match method {
            "item/commandExecution/requestApproval"
            | "item/fileChange/requestApproval"
            | "item/permissions/requestApproval" => {
                parse(method, params).is_some_and(|p| self.lock().approval(id, method, p))
            }
            "item/tool/requestUserInput" => {
                parse(method, params).is_some_and(|p| self.lock().question(id, p))
            }
            "mcpServer/elicitation/request"
                if params["threadId"]
                    .as_str()
                    .is_some_and(|t| self.lock().routes.contains_key(t)) =>
            {
                return Some(Ok(
                    json!({ "action": "decline", "content": null, "_meta": null }),
                ));
            }
            _ => false,
        };
        (!held).then(|| {
            Err(RpcError::Server {
                code: METHOD_NOT_FOUND,
                message: format!("{method} isn't handled"),
            })
        })
    }

    fn closed(&mut self, reason: &str) {
        let mut state = self.lock();
        for session in state.sessions.values() {
            session.send(Event::Closed {
                reason: reason.to_string(),
            });
        }
        state.sessions.clear();
        state.routes.clear();
    }
}

struct Inner {
    rpc: Rpc,
    state: Shared,
    child: Mutex<Option<Child>>,
}

#[derive(Clone)]
pub struct AppServer {
    inner: Arc<Inner>,
}

impl AppServer {
    pub async fn spawn(config: &ServerConfig) -> Result<Self, Error> {
        let mut child = Command::new(&config.program)
            .args(&config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(Error::Spawn)?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(Error::Spawn(std::io::Error::other("a pipe is missing")));
        };
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let kept = tail.clone();
        let read = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!("app server: {line}");
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                if kept.len() == STDERR_TAIL {
                    kept.pop_front();
                }
                kept.push_back(line);
            }
        });
        let opened = Self::handshake(stdout, stdin, Some(child)).await;
        if !matches!(opened, Err(Error::Rpc(RpcError::Closed))) {
            return opened;
        }
        let _ = tokio::time::timeout(STDERR_WAIT, read).await;
        let said: Vec<String> = tail
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect();
        match said.is_empty() {
            true => opened,
            false => Err(Error::Exited(said.join("\n"))),
        }
    }

    /// Speaks to a server over a stream that is already open.
    pub async fn connect(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Result<Self, Error> {
        Self::handshake(reader, writer, None).await
    }

    async fn handshake(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<Child>,
    ) -> Result<Self, Error> {
        let state = Shared::default();
        let rpc = Rpc::new(reader, writer, state.clone());
        rpc.call(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "agent-codex",
                    "title": null,
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": { "experimentalApi": true, "requestAttestation": false },
            }),
        )
        .await?;
        rpc.notify("initialized")?;
        Ok(Self {
            inner: Arc::new(Inner {
                rpc,
                state,
                child: Mutex::new(child),
            }),
        })
    }

    /// The server went away or was shut down; a closed one is of no further use.
    pub fn is_closed(&self) -> bool {
        self.inner.rpc.is_closed()
    }

    pub(crate) fn rpc(&self) -> &Rpc {
        &self.inner.rpc
    }

    pub(crate) fn state(&self) -> Shared {
        self.inner.state.clone()
    }

    async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T, Error> {
        let reply = self.inner.rpc.call(method, params).await?;
        serde_json::from_value(reply).map_err(Error::Shape)
    }

    pub async fn start(
        &self,
        options: StartOptions,
    ) -> Result<(Session, mpsc::UnboundedReceiver<Event>), Error> {
        self.open("thread/start", options.params()).await
    }

    pub async fn resume(
        &self,
        thread_id: &str,
        options: StartOptions,
    ) -> Result<(Session, mpsc::UnboundedReceiver<Event>), Error> {
        let mut params = options.params();
        params.insert("threadId".into(), json!(thread_id));
        params.insert("excludeTurns".into(), json!(true));
        self.open("thread/resume", params).await
    }

    async fn open(
        &self,
        method: &str,
        params: Map<String, Value>,
    ) -> Result<(Session, mpsc::UnboundedReceiver<Event>), Error> {
        let state = self.state();
        let (thread_id, events) = self
            .inner
            .rpc
            .call_then(method, Value::Object(params), move |reply| {
                let reply: ThreadReply = serde_json::from_value(reply)?;
                let events = state.lock().open(&reply);
                Ok::<_, serde_json::Error>((reply.thread.id, events))
            })
            .await?
            .map_err(Error::Shape)?;
        Ok((Session::new(self.clone(), thread_id), events))
    }

    pub async fn models(&self) -> Result<Vec<Model>, Error> {
        let mut models = Vec::new();
        let mut cursor = None::<String>;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page: WirePage<Model> = self.call("model/list", params).await?;
            models.extend(page.data);
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(models);
            }
        }
    }

    pub async fn limits(&self) -> Result<Limits, Error> {
        let reply: RateLimitsMessage = self.call("account/rateLimits/read", Value::Null).await?;
        Ok(reply.rate_limits)
    }

    pub async fn threads(
        &self,
        cwd: Option<&Path>,
        limit: usize,
    ) -> Result<Vec<ThreadInfo>, Error> {
        let mut threads = Vec::new();
        let mut cursor = None::<String>;
        while threads.len() < limit {
            let mut params = json!({
                "limit": limit - threads.len(),
                "sortKey": "updated_at",
                "sourceKinds": ["appServer", "cli", "vscode", "exec"],
            });
            if let Some(cwd) = cwd {
                params["cwd"] = json!(cwd);
            }
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let page: WirePage<Thread> = self.call("thread/list", params).await?;
            threads.extend(page.data.into_iter().map(|t| ThreadInfo {
                id: t.id,
                title: t.name.unwrap_or(t.preview),
                cwd: t.cwd,
                model: t.model,
                created_ms: t.created_at.saturating_mul(1000),
                updated_ms: t.updated_at.saturating_mul(1000),
            }));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        threads.truncate(limit);
        Ok(threads)
    }

    /// Up to `limit` rows that come before the row `before`, or the last ones.
    pub async fn history(
        &self,
        thread_id: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, HistoryError> {
        let wanted = before.and_then(|row| row.split_once('/')).map(|(t, _)| t);
        if before.is_some() && wanted.is_none() {
            return Err(HistoryError::UnknownRow);
        }
        let kept = wanted.and_then(|turn| {
            let state = self.inner.state.lock();
            state.cursors.get(thread_id)?.get(turn).cloned()?
        });

        let mut cursor = kept.clone();
        let mut from_kept = kept.is_some();
        // Newest turn first, each turn's rows oldest first.
        let mut turns: Vec<Vec<Row>> = Vec::new();
        let mut count = 0;
        let mut found = before.is_none();
        loop {
            let page = self.turns(thread_id, cursor.as_deref()).await?;
            for turn in page.data {
                let mut rows = turn_rows(&turn);
                if !found {
                    if Some(turn.id.as_str()) != wanted {
                        continue;
                    }
                    let at = rows
                        .iter()
                        .position(|r| Some(r.uuid.as_str()) == before)
                        .ok_or(HistoryError::UnknownRow)?;
                    rows.truncate(at);
                    found = true;
                }
                count += rows.len();
                turns.push(rows);
                // One row more than asked for tells that the page isn't the start.
                if count > limit {
                    break;
                }
            }
            if count > limit {
                break;
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                if !found && from_kept {
                    from_kept = false;
                    continue;
                }
                break;
            }
        }
        if !found {
            return Err(HistoryError::UnknownRow);
        }
        let mut rows: Vec<Row> = turns.into_iter().rev().flatten().collect();
        let start = rows.len() <= limit;
        rows.drain(..rows.len().saturating_sub(limit));
        Ok(Page { rows, start })
    }

    async fn turns(&self, thread_id: &str, cursor: Option<&str>) -> Result<WirePage<Turn>, Error> {
        let mut params = json!({
            "threadId": thread_id,
            "itemsView": "full",
            "sortDirection": "desc",
            "limit": TURNS_PER_PAGE,
        });
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        let page: WirePage<Turn> = self.call("thread/turns/list", params).await?;
        let mut state = self.inner.state.lock();
        let seen = state.cursors.entry(thread_id.to_string()).or_default();
        for turn in &page.data {
            seen.insert(turn.id.clone(), cursor.map(String::from));
        }
        Ok(page)
    }

    /// Ends the server's input and waits for it to exit, killing it after 5 seconds.
    pub async fn shutdown(&self) {
        self.inner.rpc.close_input();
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
            tracing::warn!("killing the app server failed: {e}");
        }
    }
}

fn turn_rows(turn: &Turn) -> Vec<Row> {
    let mut rows: Vec<Row> = turn
        .items
        .iter()
        .flat_map(|item| {
            let running = turn.status == TurnStatus::InProgress && item.completed_at_ms.is_none();
            let phase = if running {
                Phase::Started
            } else {
                Phase::Whole
            };
            item_rows(item, &turn.id, None, phase, HISTORY_DOOR)
        })
        .collect();
    rows.extend(turn_end_rows(turn, None, HISTORY_DOOR));
    rows
}
