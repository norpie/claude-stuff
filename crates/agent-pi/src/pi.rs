//! Starting pi processes, and what the session files tell without one.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::files::{self, Image, Page, PastSession, SessionFiles};
use crate::session::{Error, Event, Session, Stderr, blocking};
use crate::wire::{Header, Model};

/// The lines of stderr kept for the error of a process that ends early.
const STDERR_TAIL: usize = 10;

#[derive(Debug, Clone)]
pub struct Config {
    pub program: String,
    pub args: Vec<String>,
    /// Added to this process's environment.
    pub env: Vec<(String, String)>,
    /// Pi's default when `None`.
    pub agent_dir: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            program: "little-coder".to_string(),
            args: vec!["--mode".to_string(), "rpc".to_string()],
            env: Vec::new(),
            agent_dir: None,
        }
    }
}

/// What is left `None` follows pi's config.
#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    pub cwd: Option<PathBuf>,
    /// The new session's id; a resume ignores it.
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub name: Option<String>,
}

impl StartOptions {
    fn args(&self) -> Vec<String> {
        [
            ("--model", &self.model),
            ("--thinking", &self.effort),
            ("--name", &self.name),
        ]
        .into_iter()
        .filter_map(|(flag, value)| Some([flag.to_string(), value.clone()?]))
        .flatten()
        .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Pi {
    config: Config,
}

impl Pi {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    pub async fn start(
        &self,
        options: StartOptions,
    ) -> Result<(Session, UnboundedReceiver<Event>), Error> {
        let mut args = options.args();
        if let Some(id) = &options.session_id {
            args.extend(["--session-id".to_string(), id.clone()]);
        }
        self.spawn(args, options.cwd.as_deref()).await
    }

    pub async fn resume(
        &self,
        session_id: &str,
        options: StartOptions,
    ) -> Result<(Session, UnboundedReceiver<Event>), Error> {
        let path = self.find(session_id).await?;
        let cwd = match &options.cwd {
            Some(cwd) => cwd.clone(),
            None => {
                let path = path.clone();
                blocking(move || header_cwd(&path))
                    .await?
                    .map_err(Error::Io)?
            }
        };
        let mut args = options.args();
        args.extend(["--session".to_string(), path.to_string_lossy().into_owned()]);
        self.spawn(args, Some(&cwd)).await
    }

    /// A process that keeps no session.
    pub async fn ephemeral(&self) -> Result<(Session, UnboundedReceiver<Event>), Error> {
        self.spawn(vec!["--no-session".to_string()], None).await
    }

    /// The models of a process that keeps no session.
    pub async fn models(&self) -> Result<Vec<Model>, Error> {
        let (session, _events) = self.ephemeral().await?;
        let models = session.models().await;
        session.close().await;
        models
    }

    /// The past sessions, newest first.
    pub async fn sessions(
        &self,
        cwd: Option<&Path>,
        limit: usize,
    ) -> Result<Vec<PastSession>, Error> {
        let (files, cwd) = (self.files(), cwd.map(Path::to_path_buf));
        blocking(move || files.list(cwd.as_deref(), limit))
            .await?
            .map_err(Error::Io)
    }

    /// The history of a session that needn't be open.
    pub async fn history(
        &self,
        session_id: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, Error> {
        let path = self.find(session_id).await?;
        let before = before.map(String::from);
        Ok(blocking(move || files::history(&path, None, before.as_deref(), limit)).await??)
    }

    pub async fn tool_image(
        &self,
        session_id: &str,
        call_id: &str,
        index: usize,
    ) -> Result<Option<Image>, Error> {
        let path = self.find(session_id).await?;
        let call_id = call_id.to_string();
        blocking(move || files::tool_image(&path, &call_id, index))
            .await?
            .map_err(Error::Io)
    }

    fn files(&self) -> SessionFiles {
        SessionFiles::new(
            self.config
                .agent_dir
                .clone()
                .unwrap_or_else(files::agent_dir),
        )
    }

    async fn find(&self, session_id: &str) -> Result<PathBuf, Error> {
        let (files, id) = (self.files(), session_id.to_string());
        blocking(move || files.find(&id))
            .await?
            .ok_or_else(|| Error::UnknownSession(session_id.to_string()))
    }

    async fn spawn(
        &self,
        args: Vec<String>,
        cwd: Option<&Path>,
    ) -> Result<(Session, UnboundedReceiver<Event>), Error> {
        let mut command = Command::new(&self.config.program);
        command
            .args(&self.config.args)
            .args(args)
            .envs(self.config.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = &self.config.agent_dir {
            command.env("PI_CODING_AGENT_DIR", dir);
        }
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        let mut child = command.spawn().map_err(Error::Spawn)?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(Error::Spawn(io::Error::other("a pipe is missing")));
        };
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let kept = tail.clone();
        let task = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!("pi: {line}");
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                if kept.len() == STDERR_TAIL {
                    kept.pop_front();
                }
                kept.push_back(line);
            }
        });
        Session::open(stdout, stdin, Some(child), Some(Stderr { task, tail })).await
    }
}

/// The directory a session file was started in.
fn header_cwd(path: &Path) -> io::Result<PathBuf> {
    let mut line = String::new();
    io::BufReader::new(File::open(path)?).read_line(&mut line)?;
    let header: Header = serde_json::from_str(&line)?;
    Ok(PathBuf::from(header.cwd))
}
