//! little-coder behind the [`Backend`] trait: one process per session, and past sessions read from
//! its session files.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use agent_pi::files::HistoryError;
use agent_pi::pi::{Config, Pi, StartOptions};
use agent_pi::session::{
    Answer, Decision, Error, Event, Interrupted as PiInterrupted, Level, Session, When,
};
use async_trait::async_trait;
use futures_util::future::{BoxFuture, join_all};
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
use crate::protocol::{Answers, Capabilities, Controls, ToolImageRef};
use crate::server::{devices, images};

const LAUNCH_WAIT: Duration = Duration::from_secs(30);
const MODELS_WAIT: Duration = Duration::from_secs(30);
/// The efforts stay as they were when a session doesn't say them by then.
const EFFORTS_WAIT: Duration = Duration::from_secs(10);
/// A process still running then is killed; less than the hub gives [`Backend::shutdown`].
const CLOSE_WAIT: Duration = Duration::from_secs(4);
const MODELS_KEPT: Duration = Duration::from_secs(3600);
/// The most past sessions listed, the last written first.
const SESSIONS_MAX: usize = 500;
const NAME_MAX: usize = 80;

/// What a process is started for.
#[derive(Debug, Clone)]
pub enum Open {
    /// Only to list the models.
    Models,
    New(StartOptions),
    Resume(String, StartOptions),
}

pub type Opened = (Session, UnboundedReceiver<Event>);

type Connect = Box<dyn Fn(Open) -> BoxFuture<'static, Result<Opened, Error>> + Send + Sync>;
/// `provider/id`.
type Models = Arc<Vec<String>>;
/// The sessions with a process; `None` once the hub is stopping.
type Sessions = Arc<StdMutex<Option<HashMap<u64, Session>>>>;
/// The open dialogs, by request id.
type Asks = Arc<StdMutex<HashMap<String, Asked>>>;

enum Asked {
    Approval {
        question: String,
        offered: Vec<Choice>,
    },
    /// pi's own question, with its text.
    Question(String),
}

fn lock<T>(mutex: &StdMutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct LittleCoder {
    connect: Connect,
    /// Reads the session files; starts nothing.
    files: Pi,
    sessions: Sessions,
    next_key: AtomicU64,
    models: Mutex<Option<(Instant, Models)>>,
}

impl LittleCoder {
    pub fn new(config: Config) -> Self {
        let agent_dir = config.agent_dir.clone();
        let pi = Pi::new(config);
        Self::build(
            Pi::new(Config {
                agent_dir,
                ..Config::default()
            }),
            move |open| {
                let pi = pi.clone();
                async move {
                    match open {
                        Open::Models => pi.ephemeral().await,
                        Open::New(options) => pi.start(options).await,
                        Open::Resume(id, options) => pi.resume(&id, options).await,
                    }
                }
            },
        )
    }

    /// `connect` stands in for starting processes; `agent_dir` is where past sessions are read.
    pub fn with_connect<F, Fut>(agent_dir: PathBuf, connect: F) -> Self
    where
        F: Fn(Open) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Opened, Error>> + Send + 'static,
    {
        let config = Config {
            agent_dir: Some(agent_dir),
            ..Config::default()
        };
        Self::build(Pi::new(config), connect)
    }

    fn build<F, Fut>(files: Pi, connect: F) -> Self
    where
        F: Fn(Open) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Opened, Error>> + Send + 'static,
    {
        Self {
            connect: Box::new(move |open| Box::pin(connect(open))),
            files,
            sessions: Arc::new(StdMutex::new(Some(HashMap::new()))),
            next_key: AtomicU64::new(0),
            models: Mutex::new(None),
        }
    }

    fn stopping(&self) -> Result<(), String> {
        match *lock(&self.sessions) {
            Some(_) => Ok(()),
            None => Err("the hub is stopping".to_string()),
        }
    }

    /// Starts a process to ask it, at most once an hour.
    async fn models(&self) -> Result<Models, String> {
        let mut kept = self.models.lock().await;
        if let Some((at, models)) = kept.as_ref()
            && at.elapsed() < MODELS_KEPT
        {
            return Ok(models.clone());
        }
        self.stopping()?;
        let listed = async {
            let (session, _events) = (self.connect)(Open::Models).await?;
            let models = session.models().await;
            session.close().await;
            models
        };
        let listed = tokio::time::timeout(MODELS_WAIT, listed)
            .await
            .map_err(|_| "little-coder didn't answer".to_string())?
            .map_err(|e| e.to_string())?;
        let models: Models = Arc::new(
            listed
                .into_iter()
                .map(|m| format!("{}/{}", m.provider, m.id))
                .collect(),
        );
        *kept = Some((Instant::now(), models.clone()));
        Ok(models)
    }

    fn live(&self, session_id: &str) -> Option<Session> {
        let sessions = lock(&self.sessions);
        let found = sessions.as_ref()?.values();
        found
            .into_iter()
            .find(|s| s.session_id() == session_id)
            .cloned()
    }

    async fn open(&self, launch: Launch) -> Result<Launched, LaunchError> {
        if launch.agent.is_some() {
            return Err(refused("bad_start"));
        }
        if launch.live {
            return Err(refused("live"));
        }
        self.stopping().map_err(failed)?;
        let models = self.models().await.map_err(failed)?;
        if let Some(model) = &launch.model
            && !models.contains(model)
        {
            return Err(refused("unknown_model"));
        }
        let mut options = StartOptions {
            cwd: Some(launch.folder.clone()),
            model: launch.model,
            ..StartOptions::default()
        };
        let mut name = None;
        let open = match launch.resume {
            Some(id) => {
                let past = self
                    .files
                    .sessions(Some(&launch.folder), SESSIONS_MAX)
                    .await
                    .map_err(|e| failed(e.to_string()))?;
                let past = past
                    .into_iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| refused("bad_resume"))?;
                name = Some(first_line(&past.title)).filter(|n| !n.is_empty());
                Open::Resume(id, options)
            }
            None => {
                options.session_id = Some(new_session_id().map_err(|e| failed(e.to_string()))?);
                Open::New(options)
            }
        };
        let (session, mut events) = (self.connect)(open)
            .await
            .map_err(|e| failed(e.to_string()))?;
        // The process's model and effort are the first event.
        let (model, effort) = match events.try_recv() {
            Ok(Event::Settings { model, effort }) => {
                (Some(model).filter(|m| !m.is_empty()), effort)
            }
            _ => (None, None),
        };
        let asks = Asks::default();
        let key = self.next_key.fetch_add(1, Ordering::Relaxed);
        let mut translator = Translator {
            session: session.clone(),
            sessions: self.sessions.clone(),
            key,
            asks: asks.clone(),
            models: models.clone(),
            efforts: Vec::new(),
        };
        translator.ask_efforts().await;
        // Kept only here, past the last wait: a launch given up before drops the process.
        let registered = match lock(&self.sessions).as_mut() {
            Some(sessions) => {
                sessions.insert(key, session.clone());
                true
            }
            None => false,
        };
        if !registered {
            session.close().await;
            return Err(failed("the hub is stopping".to_string()));
        }
        Ok(Launched::Held(Box::new(Held {
            session_id: session.session_id(),
            name,
            model,
            effort,
            controls: Some(translator.controls()),
            capabilities: Capabilities {
                notes: false,
                tool_images: true,
                spend: false,
            },
            limits: Vec::new(),
            session: Arc::new(LittleCoderSession {
                session,
                sessions: self.sessions.clone(),
                key,
                asks,
            }),
            events: translated(events, translator),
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

/// A random version 4 UUID.
fn new_session_id() -> anyhow::Result<String> {
    let mut hex: Vec<char> = devices::random_hex(16)?.chars().collect();
    hex[12] = '4';
    hex[16] = ['8', '9', 'a', 'b'][hex[16].to_digit(16).unwrap_or(0) as usize % 4];
    let s: String = hex.into_iter().collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    ))
}

fn choice(decision: Decision) -> Choice {
    match decision {
        Decision::Accept => Choice::Allow,
        Decision::Decline => Choice::Refuse,
        Decision::Cancel => Choice::RefuseAndStop,
    }
}

fn decision(choice: Choice) -> Decision {
    match choice {
        // Never offered for the session.
        Choice::Allow | Choice::AllowForSession => Decision::Accept,
        Choice::Refuse => Decision::Decline,
        Choice::RefuseAndStop => Decision::Cancel,
    }
}

/// What a session's events need to be told in the hub's terms.
struct Translator {
    session: Session,
    sessions: Sessions,
    key: u64,
    asks: Asks,
    models: Models,
    efforts: Vec<String>,
}

impl Translator {
    async fn ask_efforts(&mut self) {
        match tokio::time::timeout(EFFORTS_WAIT, self.session.efforts()).await {
            Ok(Ok(efforts)) => self.efforts = efforts,
            Ok(Err(e)) => eprintln!("little-coder efforts: {e}"),
            Err(_) => eprintln!("little-coder efforts: no answer"),
        }
    }

    fn controls(&self) -> Controls {
        Controls {
            models: self.models.to_vec(),
            efforts: self.efforts.clone(),
        }
    }

    /// `None` for what the hub has no use for.
    async fn translate(&mut self, event: Event) -> Option<AgentEvent> {
        Some(match event {
            Event::Hub(event) => AgentEvent::Hub(event),
            Event::Context(context) => AgentEvent::Context {
                agent_id: None,
                context,
            },
            Event::Settings { model, effort } => {
                self.ask_efforts().await;
                AgentEvent::Settings {
                    model,
                    effort,
                    controls: Some(self.controls()),
                }
            }
            Event::Name(name) => AgentEvent::Name(name),
            Event::Approval(asked) => {
                let mut question = asked.title;
                if !asked.message.is_empty() {
                    question = format!("{question}\n\n{}", asked.message);
                }
                let offered: Vec<Choice> = asked.decisions.into_iter().map(choice).collect();
                let shown = approval::question(question.clone(), &offered);
                let kept = Asked::Approval { question, offered };
                lock(&self.asks).insert(asked.id.clone(), kept);
                AgentEvent::Ask {
                    id: asked.id,
                    agent_id: None,
                    questions: vec![shown],
                }
            }
            Event::Question { id, question } => {
                let kept = Asked::Question(question.question.clone());
                lock(&self.asks).insert(id.clone(), kept);
                AgentEvent::Ask {
                    id,
                    agent_id: None,
                    questions: vec![question],
                }
            }
            Event::RequestClosed { id } => {
                lock(&self.asks).remove(&id);
                AgentEvent::AskClosed { id }
            }
            Event::Queue { .. } => return None,
            Event::Notice { level, message } => {
                let level = match level {
                    Level::Info => "info",
                    Level::Warning => "warning",
                    Level::Error => "error",
                };
                eprintln!("little-coder {level}: {message}");
                return None;
            }
            Event::Replaced { session_id } => {
                lock(&self.asks).clear();
                AgentEvent::Replaced { session_id }
            }
            Event::Closed { reason } => {
                if let Some(sessions) = lock(&self.sessions).as_mut() {
                    sessions.remove(&self.key);
                }
                AgentEvent::Closed { reason }
            }
        })
    }
}

fn translated(
    events: UnboundedReceiver<Event>,
    translator: Translator,
) -> stream::BoxStream<'static, AgentEvent> {
    stream::unfold((events, translator), |(mut events, mut translator)| async {
        loop {
            let event = events.recv().await?;
            if let Some(event) = translator.translate(event).await {
                return Some((event, (events, translator)));
            }
        }
    })
    .boxed()
}

struct LittleCoderSession {
    session: Session,
    sessions: Sessions,
    key: u64,
    asks: Asks,
}

fn session_error(error: Error) -> SessionError {
    match error {
        Error::UnknownModel { .. } => SessionError::UnknownModel,
        Error::UnknownEffort { .. } => SessionError::NoEffort,
        e => SessionError::Failed(e.to_string()),
    }
}

#[async_trait]
impl AgentSession for LittleCoderSession {
    async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<(), SessionError> {
        let prompted = self.session.prompt(text, images, When::Steer).await;
        prompted.map(drop).map_err(session_error)
    }

    async fn interrupt(&self) -> Result<Interrupted, SessionError> {
        Ok(
            match self.session.interrupt().await.map_err(session_error)? {
                PiInterrupted::NotBusy => Interrupted::NotBusy,
                PiInterrupted::Stopped { dropped } => Interrupted::Stopped { dropped },
            },
        )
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
        let asked = lock(&self.asks).remove(id);
        let say = match asked {
            None => return Err(session_error(Error::UnknownRequest)),
            Some(Asked::Approval { question, offered }) => {
                let (decision, say) = match approval::verdict(&question, &offered, answers) {
                    Verdict::Chosen(choice) => (decision(choice), None),
                    Verdict::Refused { say } => (Decision::Decline, say),
                };
                self.session
                    .answer(id, Answer::Decision(decision))
                    .await
                    .map_err(session_error)?;
                say
            }
            Some(Asked::Question(question)) => {
                let answer = Answer::Answers(answers.clone());
                match self.session.answer(id, answer).await {
                    Err(Error::WrongAnswer) => {
                        self.session
                            .answer(id, Answer::Answers(Answers::new()))
                            .await
                            .map_err(session_error)?;
                        answers
                            .get(&question)
                            .filter(|text| !text.trim().is_empty())
                            .cloned()
                    }
                    answered => return answered.map_err(session_error),
                }
            }
        };
        match say {
            Some(text) => self.prompt(&text, &[]).await,
            None => Ok(()),
        }
    }

    async fn close(&self) -> Result<(), SessionError> {
        self.session.close().await;
        if let Some(sessions) = lock(&self.sessions).as_mut() {
            sessions.remove(&self.key);
        }
        Ok(())
    }
}

#[async_trait]
impl Backend for LittleCoder {
    fn id(&self) -> &'static str {
        "little-coder"
    }

    fn name(&self) -> &'static str {
        "little-coder"
    }

    async fn choices(&self) -> Result<Choices, String> {
        Ok(Choices {
            models: self.models().await?.to_vec(),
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
        let sessions = self.files.sessions(None, SESSIONS_MAX).await;
        Ok(sessions
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| Past {
                title: first_line(&s.title),
                session_id: s.id,
                cwd: s.cwd,
                last_ms: s.updated_ms,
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
        if !history::is_plain_id(session_id) {
            return Err("bad_request");
        }
        if agent_id.is_some() {
            return Err("unknown_agent");
        }
        // An open session may have rows that no file holds yet.
        let read = match self.live(session_id) {
            Some(session) => session.history(before, limit).await,
            None => self.files.history(session_id, before, limit).await,
        };
        match read {
            Ok(page) => Ok(Page {
                rows: page.rows,
                start: page.start,
            }),
            Err(Error::UnknownSession(_)) => Err("unknown_session"),
            Err(Error::History(HistoryError::UnknownRow(_))) => Err("unknown_row"),
            Err(e) => {
                eprintln!("little-coder history: {e}");
                Err("read_failed")
            }
        }
    }

    async fn tool_image(&self, image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str> {
        if !history::is_plain_id(&image.session_id) {
            return Err("bad_request");
        }
        if image.agent_id.is_some() {
            return Err("unknown_agent");
        }
        let index = image.index as usize;
        let found = self
            .files
            .tool_image(&image.session_id, &image.tool_use_id, index)
            .await;
        match found {
            Ok(Some(found)) => images::decode_base64(&found.data)
                .map(|bytes| (found.media_type, bytes))
                .ok_or("read_failed"),
            Ok(None) => Err("not_found"),
            Err(Error::UnknownSession(_)) => Err("unknown_session"),
            Err(e) => {
                eprintln!("little-coder image: {e}");
                Err("read_failed")
            }
        }
    }

    async fn shutdown(&self) {
        let open = lock(&self.sessions).take().unwrap_or_default();
        let closing = open.into_values().map(|session| async move {
            // Giving up on the close drops the process, which kills it.
            let _ = tokio::time::timeout(CLOSE_WAIT, session.close()).await;
        });
        join_all(closing).await;
    }
}
