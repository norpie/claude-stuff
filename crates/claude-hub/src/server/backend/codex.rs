//! Codex behind the [`Backend`] trait: one `codex app-server` holds every session.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use agent_codex::rpc::RpcError;
use agent_codex::server::{AppServer, Error, HistoryError, ServerConfig, StartOptions};
use agent_codex::session::{Answer, Decision, Event, Limits, Session, What};
use agent_codex::wire::Model;
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use futures_util::stream::{self, StreamExt};
use tokio::sync::Mutex;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use super::approval::{self, Choice, Verdict};
use super::{
    AgentEvent, AgentSession, Backend, Choices, Held, Interrupted, Launch, LaunchError, Launched,
    Past, Progress, SessionError,
};
use crate::history::{self, Page};
use crate::protocol::{Answers, Capabilities, Controls, LimitInfo, ToolImageRef};

const LAUNCH_WAIT: Duration = Duration::from_secs(30);
const CONNECT_WAIT: Duration = Duration::from_secs(30);
/// A launch goes on without the limits after this.
const LIMITS_WAIT: Duration = Duration::from_secs(5);
const MODELS_KEPT: Duration = Duration::from_secs(3600);
/// The most threads listed, the last updated first.
const THREADS_MAX: usize = 500;
const NAME_MAX: usize = 80;

type Connect = Box<dyn Fn() -> BoxFuture<'static, Result<AppServer, Error>> + Send + Sync>;
/// The listed models that aren't hidden.
type Models = Arc<Vec<Model>>;
/// The approvals put to the user, by request id. Other requests are Codex's own questions.
type Approvals = Arc<StdMutex<HashMap<String, Approval>>>;

struct Approval {
    question: String,
    offered: Vec<Choice>,
    /// The main conversation asked.
    main: bool,
}

pub struct Codex {
    connect: Connect,
    server: Mutex<Option<AppServer>>,
    stopped: AtomicBool,
    models: Mutex<Option<(Instant, Models)>>,
}

impl Codex {
    pub fn new(config: ServerConfig) -> Self {
        Self::with_connect(move || {
            let config = config.clone();
            async move { AppServer::spawn(&config).await }
        })
    }

    /// `connect` gives a new app server, at the first use and after one has closed.
    pub fn with_connect<F, Fut>(connect: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<AppServer, Error>> + Send + 'static,
    {
        Self {
            connect: Box::new(move || Box::pin(connect())),
            server: Mutex::new(None),
            stopped: AtomicBool::new(false),
            models: Mutex::new(None),
        }
    }

    async fn server(&self) -> Result<AppServer, String> {
        let mut slot = self.server.lock().await;
        if self.stopped.load(Ordering::SeqCst) {
            return Err("the hub is stopping".to_string());
        }
        if let Some(server) = slot.as_ref().filter(|s| !s.is_closed()) {
            return Ok(server.clone());
        }
        let server = tokio::time::timeout(CONNECT_WAIT, (self.connect)())
            .await
            .map_err(|_| "the app server didn't answer".to_string())?
            .map_err(|e| e.to_string())?;
        *slot = Some(server.clone());
        Ok(server)
    }

    async fn cached_models(&self) -> Option<Models> {
        let kept = self.models.lock().await;
        kept.as_ref()
            .filter(|(at, _)| at.elapsed() < MODELS_KEPT)
            .map(|(_, models)| models.clone())
    }

    async fn models(&self) -> Result<Models, String> {
        if let Some(models) = self.cached_models().await {
            return Ok(models);
        }
        let server = self.server().await?;
        let listed = server.models().await.map_err(|e| e.to_string())?;
        let models: Models = Arc::new(listed.into_iter().filter(|m| !m.hidden).collect());
        *self.models.lock().await = Some((Instant::now(), models.clone()));
        Ok(models)
    }

    async fn open(&self, launch: Launch) -> Result<Launched, LaunchError> {
        if launch.agent.is_some() {
            return Err(refused("bad_start"));
        }
        if launch.live {
            return Err(refused("live"));
        }
        let server = self.server().await.map_err(failed)?;
        let models = self.models().await.map_err(failed)?;
        if let Some(model) = &launch.model
            && !models.iter().any(|m| &m.model == model)
        {
            return Err(refused("unknown_model"));
        }
        let mut name = None;
        if let Some(id) = &launch.resume {
            let threads = server
                .threads(Some(&launch.folder), THREADS_MAX)
                .await
                .map_err(|e| failed(e.to_string()))?;
            let thread = threads
                .into_iter()
                .find(|t| &t.id == id)
                .ok_or_else(|| refused("bad_resume"))?;
            name = Some(first_line(&thread.title)).filter(|n| !n.is_empty());
        }
        let options = StartOptions {
            cwd: Some(launch.folder),
            model: launch.model,
            ..StartOptions::default()
        };
        let opened = match &launch.resume {
            Some(id) => server.resume(id, options).await,
            None => server.start(options).await,
        };
        let (session, mut events) = opened.map_err(|e| failed(e.to_string()))?;
        // The reply's model and effort are the first event.
        let (model, effort) = match events.try_recv() {
            Ok(Event::Settings { model, effort }) => (Some(model), effort),
            _ => (None, None),
        };
        let limits = match tokio::time::timeout(LIMITS_WAIT, server.limits()).await {
            Ok(Ok(read)) => limit_infos(&read),
            Ok(Err(e)) => {
                eprintln!("codex limits: {e}");
                Vec::new()
            }
            Err(_) => Vec::new(),
        };
        let approvals = Approvals::default();
        Ok(Launched::Held(Box::new(Held {
            session_id: session.thread_id().to_string(),
            name,
            controls: Some(controls(&models, model.as_deref())),
            model,
            effort,
            capabilities: Capabilities {
                notes: false,
                tool_images: false,
                spend: false,
            },
            limits,
            session: Arc::new(CodexSession {
                session,
                approvals: approvals.clone(),
            }),
            events: translated(events, approvals, models),
        })))
    }
}

fn refused(reason: &'static str) -> LaunchError {
    LaunchError {
        reason,
        output: None,
    }
}

fn failed(output: String) -> LaunchError {
    LaunchError {
        reason: "launch_failed",
        output: Some(output),
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    line.unwrap_or_default().chars().take(NAME_MAX).collect()
}

/// All the models, and the efforts of the current one; of every one when it isn't listed.
fn controls(models: &[Model], current: Option<&str>) -> Controls {
    let listed = models.iter().any(|m| Some(m.model.as_str()) == current);
    let mut efforts = Vec::new();
    for option in models
        .iter()
        .filter(|m| !listed || Some(m.model.as_str()) == current)
        .flat_map(|m| &m.supported_reasoning_efforts)
    {
        if !efforts.contains(&option.reasoning_effort) {
            efforts.push(option.reasoning_effort.clone());
        }
    }
    Controls {
        models: models.iter().map(|m| m.model.clone()).collect(),
        efforts,
    }
}

fn limit_infos(limits: &Limits) -> Vec<LimitInfo> {
    [&limits.primary, &limits.secondary]
        .into_iter()
        .flatten()
        .map(|window| LimitInfo {
            label: match window.window_duration_mins {
                Some(300) => "5h".to_string(),
                Some(10080) => "weekly".to_string(),
                Some(minutes) => format!("{}h", minutes / 60),
                None => "limit".to_string(),
            },
            percent: window.used_percent,
            resets_ms: window.resets_at.map(|s| s.saturating_mul(1000)),
        })
        .collect()
}

fn approval_text(what: &What, reason: Option<&str>) -> String {
    let (title, detail) = match what {
        What::Command { command, cwd } => ("Run this command?", format!("{command}\n\nin {cwd}")),
        What::FileChange { changes } => {
            let paths: Vec<String> = changes
                .iter()
                .map(|c| match &c.kind.move_path {
                    Some(to) => format!("{} -> {to}", c.path),
                    None => c.path.clone(),
                })
                .collect();
            ("Change these files?", paths.join("\n"))
        }
        What::Permissions { permissions } => ("Allow this access?", format!("{permissions:#}")),
    };
    let mut text = format!("{title}\n\n{detail}");
    if let Some(reason) = reason {
        text.push_str("\n\nReason: ");
        text.push_str(reason);
    }
    text
}

fn choice(decision: Decision) -> Choice {
    match decision {
        Decision::Accept => Choice::Allow,
        Decision::AcceptForSession => Choice::AllowForSession,
        Decision::Decline => Choice::Refuse,
        Decision::Cancel => Choice::RefuseAndStop,
    }
}

fn decision(choice: Choice) -> Decision {
    match choice {
        Choice::Allow => Decision::Accept,
        Choice::AllowForSession => Decision::AcceptForSession,
        Choice::Refuse => Decision::Decline,
        Choice::RefuseAndStop => Decision::Cancel,
    }
}

fn translated(
    events: UnboundedReceiver<Event>,
    approvals: Approvals,
    models: Models,
) -> stream::BoxStream<'static, AgentEvent> {
    stream::unfold(events, |mut events| async move {
        events.recv().await.map(|event| (event, events))
    })
    .map(move |event| translate(event, &approvals, &models))
    .boxed()
}

fn translate(event: Event, approvals: &Approvals, models: &[Model]) -> AgentEvent {
    let lock = || approvals.lock().unwrap_or_else(PoisonError::into_inner);
    match event {
        Event::Hub(event) => AgentEvent::Hub(event),
        Event::Context { agent_id, context } => AgentEvent::Context { agent_id, context },
        Event::Settings { model, effort } => AgentEvent::Settings {
            controls: Some(controls(models, Some(&model))),
            model,
            effort,
        },
        Event::Name(name) => AgentEvent::Name(name),
        Event::Approval(asked) => {
            let question = approval_text(&asked.what, asked.reason.as_deref());
            let offered: Vec<Choice> = asked.decisions.iter().copied().map(choice).collect();
            let shown = approval::question(question.clone(), &offered);
            let kept = Approval {
                question,
                offered,
                main: asked.agent_id.is_none(),
            };
            lock().insert(asked.id.clone(), kept);
            AgentEvent::Ask {
                id: asked.id,
                agent_id: asked.agent_id,
                questions: vec![shown],
            }
        }
        Event::Question {
            id,
            agent_id,
            questions,
        } => AgentEvent::Ask {
            id,
            agent_id,
            questions,
        },
        Event::RequestClosed { id } => {
            lock().remove(&id);
            AgentEvent::AskClosed { id }
        }
        Event::Limits(limits) => AgentEvent::Limits(limit_infos(&limits)),
        Event::Closed { reason } => AgentEvent::Closed { reason },
    }
}

struct CodexSession {
    session: Session,
    approvals: Approvals,
}

fn session_error(error: Error) -> SessionError {
    match error {
        Error::UnknownModel { .. } => SessionError::UnknownModel,
        Error::UnknownEffort { .. } => SessionError::NoEffort,
        e => SessionError::Failed(e.to_string()),
    }
}

#[async_trait]
impl AgentSession for CodexSession {
    async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<(), SessionError> {
        let prompted = self.session.prompt(text, images).await;
        prompted.map(drop).map_err(session_error)
    }

    async fn interrupt(&self) -> Result<Interrupted, SessionError> {
        Ok(match self.session.interrupt().await {
            Ok(true) => Interrupted::Stopped {
                dropped: Vec::new(),
            },
            Ok(false) => Interrupted::NotBusy,
            Err(e) => return Err(session_error(e)),
        })
    }

    async fn set_model(&self, model: &str) -> Result<(), SessionError> {
        self.session.set_model(model).await.map_err(session_error)
    }

    async fn set_effort(&self, effort: &str) -> Result<(), SessionError> {
        self.session.set_effort(effort).await.map_err(session_error)
    }

    async fn compact(&self) -> Result<(), SessionError> {
        self.session.compact().await.map_err(session_error)
    }

    async fn rename(&self, name: &str) -> Result<(), SessionError> {
        self.session.rename(name).await.map_err(session_error)
    }

    async fn answer(&self, id: &str, answers: &Answers) -> Result<(), SessionError> {
        let asked = self
            .approvals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        let Some(asked) = asked else {
            let answer = Answer::Answers(answers.clone());
            return self.session.answer(id, answer).await.map_err(session_error);
        };
        let (decision, say) = match approval::verdict(&asked.question, &asked.offered, answers) {
            Verdict::Chosen(choice) => (decision(choice), None),
            Verdict::Refused { say } => (Decision::Decline, say),
        };
        self.session
            .answer(id, Answer::Decision(decision))
            .await
            .map_err(session_error)?;
        match say.filter(|_| asked.main) {
            Some(text) => self.prompt(&text, &[]).await,
            None => Ok(()),
        }
    }

    async fn close(&self) -> Result<(), SessionError> {
        self.session.close().await.map_err(session_error)
    }
}

#[async_trait]
impl Backend for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn name(&self) -> &'static str {
        "Codex"
    }

    async fn choices(&self) -> Result<Choices, String> {
        let models = self.models().await?;
        Ok(Choices {
            models: models.iter().map(|m| m.model.clone()).collect(),
            default_model: None,
        })
    }

    async fn launch(
        &self,
        launch: Launch,
        _progress: &dyn Progress,
    ) -> Result<Launched, LaunchError> {
        tokio::time::timeout(LAUNCH_WAIT, self.open(launch))
            .await
            .unwrap_or_else(|_| Err(failed("no answer in 30 s".to_string())))
    }

    async fn past(&self) -> Result<Vec<Past>, String> {
        let server = self.server().await?;
        let threads = server
            .threads(None, THREADS_MAX)
            .await
            .map_err(|e| e.to_string())?;
        Ok(threads
            .into_iter()
            .map(|t| Past {
                title: first_line(&t.title),
                session_id: t.id,
                cwd: t.cwd,
                last_ms: t.updated_ms,
            })
            .collect())
    }

    async fn history(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, &'static str> {
        if !history::is_plain_id(session_id) || agent_id.is_some_and(|a| !history::is_plain_id(a)) {
            return Err("bad_request");
        }
        let server = self.server().await.map_err(|e| {
            eprintln!("codex history: {e}");
            "read_failed"
        })?;
        let thread = agent_id.unwrap_or(session_id);
        match server.history(thread, before, limit).await {
            Ok(page) => {
                let mut rows = page.rows;
                for row in &mut rows {
                    row.agent_id = agent_id.map(String::from);
                }
                Ok(Page {
                    rows,
                    start: page.start,
                })
            }
            Err(HistoryError::UnknownRow) => Err("unknown_row"),
            Err(HistoryError::Server(Error::Rpc(RpcError::Server { .. }))) => {
                Err("unknown_session")
            }
            Err(e) => {
                eprintln!("codex history: {e}");
                Err("read_failed")
            }
        }
    }

    async fn tool_image(&self, _image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str> {
        Err("unsupported")
    }

    async fn shutdown(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let server = self.server.lock().await.take();
        if let Some(server) = server {
            server.shutdown().await;
        }
    }
}
