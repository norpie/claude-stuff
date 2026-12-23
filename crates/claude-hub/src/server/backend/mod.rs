//! What the hub runs sessions with: a [`Backend`] starts them and reads their past. Commands go
//! through the hub's state, which a session takes them from.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::stream::BoxStream;

use crate::history::Page;
use crate::protocol::{
    Answers, Capabilities, ContextInfo, Controls, LimitInfo, ModEvent, Question, ToolImageRef,
};

mod approval;
pub(super) mod claude;
pub mod codex;
pub mod little_coder;

#[async_trait]
pub trait Backend: Send + Sync {
    /// "claude", "codex".
    fn id(&self) -> &'static str;
    /// "Claude", "Codex".
    fn name(&self) -> &'static str;
    async fn choices(&self) -> Result<Choices, String>;
    /// The whole start, until the session has said hello or the start has failed.
    async fn launch(
        &self,
        launch: Launch,
        progress: &dyn Progress,
    ) -> Result<Launched, LaunchError>;
    /// Every past session, of all folders.
    async fn past(&self) -> Result<Vec<Past>, String>;
    /// An error is a `HistoryPage` reason.
    async fn history(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, &'static str>;
    /// The media type and the bytes.
    async fn tool_image(&self, image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str>;
    async fn shutdown(&self) {}
}

/// The models a start can name.
#[derive(Debug, Clone)]
pub struct Choices {
    pub models: Vec<String>,
    pub default_model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Launch {
    /// The client's id for the start, which the log lines name it by.
    pub start_id: String,
    pub folder: PathBuf,
    /// The canonical root `folder` is under.
    pub root: PathBuf,
    pub model: Option<String>,
    pub agent: Option<String>,
    /// Give no model, the hub's default either, so the agent's own holds.
    pub agent_model: bool,
    pub resume: Option<String>,
    /// The session to resume is on the board.
    pub live: bool,
}

/// How a launch tells what it has so far.
pub trait Progress: Send + Sync {
    fn session(&self, id: &str);
    fn pane(&self, pane: &str);
    fn trusted(&self);
    /// False once the session said hello.
    fn waiting(&self) -> bool;
}

#[derive(Debug, Clone)]
pub struct LaunchError {
    /// The start's reason.
    pub reason: &'static str,
    pub output: Option<String>,
}

pub enum Launched {
    /// The session says hello by itself.
    Announced,
    /// The hub drives the session and says hello for it.
    Held(Box<Held>),
}

/// A session the hub drives: what it is like now, the calls to it and what it says.
pub struct Held {
    pub session_id: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub controls: Option<Controls>,
    pub capabilities: Capabilities,
    pub limits: Vec<LimitInfo>,
    pub session: Arc<dyn AgentSession>,
    pub events: BoxStream<'static, AgentEvent>,
}

/// What a held session says. Rows, turns, agents and the like come as the mod would send them.
// Nearly all of them are `Hub`, the large one.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum AgentEvent {
    Hub(ModEvent),
    Context {
        agent_id: Option<String>,
        context: ContextInfo,
    },
    Settings {
        model: String,
        effort: Option<String>,
        controls: Option<Controls>,
    },
    Name(Option<String>),
    Limits(Vec<LimitInfo>),
    /// A question for the user, under an id of the backend's.
    Ask {
        id: String,
        agent_id: Option<String>,
        questions: Vec<Question>,
    },
    /// The session settled its question itself.
    AskClosed {
        id: String,
    },
    /// The same process goes on under a new id.
    Replaced {
        session_id: String,
    },
    Closed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interrupted {
    NotBusy,
    Stopped {
        /// The texts of queued prompts that won't run.
        dropped: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    Unsupported,
    UnknownModel,
    NoEffort,
    Failed(String),
}

#[async_trait]
pub trait AgentSession: Send + Sync {
    /// Returns once the session took the prompt.
    async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<(), SessionError>;
    async fn interrupt(&self) -> Result<Interrupted, SessionError>;
    /// Text a running subagent reads at its next request.
    async fn note(&self, _agent_id: &str, _text: &str) -> Result<(), SessionError> {
        Err(SessionError::Unsupported)
    }
    async fn set_model(&self, model: &str) -> Result<(), SessionError>;
    async fn set_effort(&self, effort: &str) -> Result<(), SessionError>;
    async fn compact(&self) -> Result<(), SessionError>;
    async fn rename(&self, name: &str) -> Result<(), SessionError>;
    async fn answer(&self, id: &str, answers: &Answers) -> Result<(), SessionError>;
    async fn close(&self) -> Result<(), SessionError>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Past {
    pub session_id: String,
    pub cwd: String,
    /// The custom or AI title, else the first prompt's first line.
    pub title: String,
    pub last_ms: u64,
}
