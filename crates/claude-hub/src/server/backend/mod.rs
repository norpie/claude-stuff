//! What the hub runs sessions with: a [`Backend`] starts them and reads their past. Commands go
//! through the hub's state, which a session takes them from.

use std::path::PathBuf;

use async_trait::async_trait;

use crate::history::Page;
use crate::protocol::ToolImageRef;

pub(super) mod claude;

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

#[derive(Debug)]
pub enum Launched {
    /// The session says hello by itself.
    Announced,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Past {
    pub session_id: String,
    pub cwd: String,
    /// The custom or AI title, else the first prompt's first line.
    pub title: String,
    pub last_ms: u64,
}
