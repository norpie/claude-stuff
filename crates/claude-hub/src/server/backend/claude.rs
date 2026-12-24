//! Claude Code: `claude` typed into a new window of the hub's own tmux session, and its
//! transcripts, which history, titles and past sessions are read from. Its commands are carried
//! out by the mod in the session.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use super::super::start::StartConfig;
use super::super::{Shared, exit, folders, picker, projects, short};
use super::{Backend, Choices, Launch, LaunchError, Launched, Past, Progress};
use crate::history::{self, Anchors, HistoryError, Page};
use crate::protocol::{Action, Block, EventBatch, ModCommand, ModEvent, Role, Row, ToolImageRef};
use crate::title::TitleReader;

pub(in crate::server) const ID: &str = "claude";

/// How much of a transcript is read for the folder it began in.
const START_BYTES: u64 = 1024 * 1024;
const TMUX_TIMEOUT: Duration = Duration::from_secs(10);
/// Pane lines sent with `no_hello` and `untrusted`.
const TAIL_LINES: usize = 15;
/// How often a launched pane is looked at until its session says hello.
const WATCH_EVERY: Duration = Duration::from_secs(2);
/// In claude 2.1.332's dialog for a folder not yet trusted. A git repo isn't trusted through a
/// trusted parent folder; a plain folder is.
const TRUST_DIALOG: &str = "Yes, I trust this folder";
/// The dialog's other choice, where its cursor starts; Enter there ends claude.
const DISTRUST: &str = "No, exit";
/// The dialog's cursor.
pub(in crate::server) const CURSOR: char = '❯';
/// Rounds of answering the dialog before the start is given up as `untrusted`.
const TRUST_TRIES: u32 = 3;
/// How long the pane gets to redraw after a key.
pub(in crate::server) const REDRAW: Duration = Duration::from_millis(300);

/// A cheap clone, so its disk reads can go to blocking threads.
#[derive(Clone)]
pub(in crate::server) struct Claude(Arc<Inner>);

struct Inner {
    start: Arc<StartConfig>,
    /// Each session's transcript file, from its hellos or found under `projects_dir`.
    transcripts: Mutex<HashMap<String, PathBuf>>,
    /// Where Claude Code keeps transcripts, one folder per project.
    projects_dir: Option<PathBuf>,
    anchors: Mutex<Anchors>,
    /// Past sessions read from `projects_dir`.
    projects: Mutex<projects::Cache>,
    titles: Mutex<HashMap<String, TitleReader>>,
    /// Held while a start runs tmux.
    launching: tokio::sync::Mutex<()>,
}

impl Claude {
    pub(in crate::server) fn new(start: Arc<StartConfig>, projects_dir: Option<PathBuf>) -> Claude {
        Claude(Arc::new(Inner {
            start,
            transcripts: Mutex::new(HashMap::new()),
            projects_dir,
            anchors: Mutex::new(Anchors::default()),
            projects: Mutex::new(projects::Cache::default()),
            titles: Mutex::new(HashMap::new()),
            launching: tokio::sync::Mutex::new(()),
        }))
    }

    pub(in crate::server) fn transcripts(&self) -> MutexGuard<'_, HashMap<String, PathBuf>> {
        self.0
            .transcripts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::server) fn projects_dir(&self) -> Option<&Path> {
        self.0.projects_dir.as_deref()
    }

    fn anchors(&self) -> MutexGuard<'_, Anchors> {
        self.0
            .anchors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn titles(&self) -> MutexGuard<'_, HashMap<String, TitleReader>> {
        self.0.titles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A hello named the session's transcript.
    pub(in crate::server) fn transcript(&self, session_id: &str, path: &str) {
        self.transcripts()
            .insert(session_id.to_string(), PathBuf::from(path));
        let mut titles = self.titles();
        if titles
            .get(session_id)
            .is_none_or(|r| r.path() != Path::new(path))
        {
            titles.insert(session_id.to_string(), TitleReader::new(path));
        }
    }

    pub(in crate::server) fn forget_title(&self, session_id: &str) {
        self.titles().remove(session_id);
    }

    /// The titles that changed since the last call; reads the disk.
    pub(in crate::server) fn poll_titles(&self) -> Vec<(String, String)> {
        self.titles()
            .iter_mut()
            .filter_map(|(id, reader)| {
                let title = reader.poll().ok().flatten()?.to_string();
                Some((id.clone(), title))
            })
            .collect()
    }

    /// What the hub does in the pane while the session's mod carries out a command.
    pub(in crate::server) fn assist(
        &self,
        sh: &Arc<Shared>,
        session_id: &str,
        command: &ModCommand,
    ) {
        let (sh, session, id) = (
            sh.clone(),
            session_id.to_string(),
            command.command_id.clone(),
        );
        match &command.action {
            Action::Stop => {
                tokio::spawn(exit::answer(sh, session, id));
            }
            Action::SetModel { model, effort } => {
                tokio::spawn(picker::switch(
                    sh,
                    session,
                    id,
                    model.clone(),
                    effort.clone(),
                ));
            }
            Action::Prompt { .. } | Action::Abort | Action::Note { .. } => {}
        }
    }

    /// On a blocking thread: the checks of a launch that are Claude's own; the model the session
    /// gets.
    fn check(&self, launch: &Launch) -> Result<Option<String>, &'static str> {
        let cfg = &self.0.start;
        let model = match &launch.model {
            Some(m) if !cfg.models.contains(m) => return Err("unknown_model"),
            Some(m) => Some(m.clone()),
            None if launch.agent_model => None,
            None => cfg.default_model.clone(),
        };
        if let Some(agent) = &launch.agent {
            let known = folders::agents(&launch.folder, &launch.root, cfg.user_agents.as_deref());
            if !known.iter().any(|a| &a.name == agent) {
                return Err("unknown_agent");
            }
        }
        if let Some(id) = &launch.resume {
            self.check_resume(&launch.folder, id)?;
            if launch.live {
                return Err("live");
            }
        }
        Ok(model)
    }

    /// Every past session; reads the disk.
    fn found(&self) -> Vec<Past> {
        match self.projects_dir() {
            Some(dir) => self
                .0
                .projects
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .scan(dir),
            None => Vec::new(),
        }
    }

    /// Whether `id` has a transcript whose `cwd` is `folder`; reads the disk.
    fn check_resume(&self, folder: &Path, id: &str) -> Result<(), &'static str> {
        if !history::is_plain_id(id) {
            return Err("bad_resume");
        }
        let known = self.transcripts().get(id).cloned().filter(|p| p.is_file());
        let path = known
            .or_else(|| {
                self.projects_dir()
                    .and_then(|dir| history::find_transcript(dir, id))
            })
            .ok_or("bad_resume")?;
        let cwd = projects::read_cwd(&path).ok_or("bad_resume")?;
        if Path::new(&cwd).canonicalize().ok().as_deref() != Some(folder) {
            return Err("bad_resume");
        }
        Ok(())
    }

    /// Runs on a blocking thread: the transcript file of a session, or of one of its agents.
    fn conversation_file(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
    ) -> Result<PathBuf, &'static str> {
        if !history::is_plain_id(session_id) || agent_id.is_some_and(|a| !history::is_plain_id(a)) {
            return Err("bad_request");
        }
        let known = self
            .transcripts()
            .get(session_id)
            .cloned()
            .filter(|p| p.is_file());
        let main = match known {
            Some(path) => path,
            None => {
                let found = self
                    .projects_dir()
                    .and_then(|dir| history::find_transcript(dir, session_id))
                    .ok_or("unknown_session")?;
                self.transcripts()
                    .insert(session_id.to_string(), found.clone());
                found
            }
        };
        match agent_id {
            None => Ok(main),
            Some(agent) => history::agent_path(&main, agent)
                .filter(|p| p.is_file())
                .ok_or("unknown_agent"),
        }
    }

    /// Runs on a blocking thread: finds the conversation's file and reads the page from it.
    fn read_history(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, &'static str> {
        let path = self.conversation_file(session_id, agent_id)?;
        self.anchors()
            .page(&path, agent_id, before, limit)
            .map_err(|e| match e {
                HistoryError::UnknownRow => "unknown_row",
                HistoryError::Io(err) => {
                    eprintln!("can't read {}: {err}", path.display());
                    "read_failed"
                }
            })
    }

    /// Takes from the transcript what the rows a mod read back are missing.
    pub(in crate::server) fn complete_backfill(&self, batch: &mut EventBatch) {
        self.fill_bare_rows(batch);
        self.add_folded_prompts(batch);
    }

    /// Gives bare rows their blocks from the transcript. Those it can't find stay as they are.
    fn fill_bare_rows(&self, batch: &mut EventBatch) {
        let mut pages: HashMap<Option<String>, HashMap<String, Vec<Block>>> = HashMap::new();
        for event in batch.events.iter_mut().filter(|e| is_bare(e)) {
            let ModEvent::Row(row) = event else { continue };
            let page = pages.entry(row.agent_id.clone()).or_insert_with(|| {
                let agent = row.agent_id.as_deref();
                self.conversation_file(&batch.session_id, agent)
                    .ok()
                    .and_then(|path| {
                        let limit = history::DEFAULT_LIMIT;
                        self.anchors().page(&path, agent, None, limit).ok()
                    })
                    .map(|page| page.rows.into_iter().map(|r| (r.uuid, r.blocks)).collect())
                    .unwrap_or_default()
            });
            if let Some(blocks) = page.remove(&row.uuid) {
                row.blocks = blocks;
            }
        }
    }

    /// Puts each folded prompt the mod couldn't read back after the row it follows.
    fn add_folded_prompts(&self, batch: &mut EventBatch) {
        let sent: HashSet<&str> = batch
            .events
            .iter()
            .filter(|e| is_backfill(e))
            .filter_map(|e| match e {
                ModEvent::Row(row) if row.agent_id.is_none() => Some(row.uuid.as_str()),
                _ => None,
            })
            .collect();
        if sent.is_empty() {
            return;
        }
        let Ok(path) = self.conversation_file(&batch.session_id, None) else {
            return;
        };
        let mut after = match history::folded_after(&path, &sent) {
            Ok(after) => after,
            Err(err) => {
                eprintln!("can't read {}: {err}", path.display());
                return;
            }
        };
        let held: HashSet<String> = batch
            .events
            .iter()
            .filter_map(|e| match e {
                ModEvent::Row(row) => Some(row.uuid.clone()),
                _ => None,
            })
            .collect();
        for event in std::mem::take(&mut batch.events) {
            let follows = match &event {
                ModEvent::Row(row) => after.remove(&row.uuid).map(|rows| (row.at_ms, rows)),
                _ => None,
            };
            batch.events.push(event);
            // The snapshot sorts by time, and the rows read back all have the time of the reading.
            if let Some((at_ms, rows)) = follows {
                let new = rows.into_iter().filter(|r| !held.contains(&r.uuid));
                batch
                    .events
                    .extend(new.map(|r| ModEvent::Row(Row { at_ms, ..r })));
            }
        }
    }
}

#[async_trait]
impl Backend for Claude {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Claude"
    }

    async fn choices(&self) -> Result<Choices, String> {
        Ok(Choices {
            models: self.0.start.models.clone(),
            default_model: self.0.start.default_model.clone(),
        })
    }

    async fn launch(
        &self,
        launch: Launch,
        progress: &dyn Progress,
    ) -> Result<Launched, LaunchError> {
        fn failed(reason: &'static str, output: Option<String>) -> LaunchError {
            LaunchError { reason, output }
        }
        let cfg = &self.0.start;
        let this = self.clone();
        let (launch, model) =
            tokio::task::spawn_blocking(move || this.check(&launch).map(|model| (launch, model)))
                .await
                .unwrap_or(Err("read_failed"))
                .map_err(|reason| failed(reason, None))?;
        let id = &launch.start_id;
        let folder = &launch.folder;
        let session_id = match &launch.resume {
            Some(resumed) => resumed.clone(),
            None => new_session_id().map_err(|e| failed("tmux_failed", Some(e.to_string())))?,
        };
        let line = claude_line(
            cfg,
            &session_id,
            launch.resume.is_some(),
            model.as_deref(),
            launch.agent.as_deref(),
        )
        .ok_or_else(|| failed("bad_start", None))?;
        progress.session(&session_id);
        let name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("claude")
            .to_string();
        let tmux = Tmux { cfg, socket: None };
        let typed = {
            // One at a time, so two starts don't both make the tmux session.
            let _one = self.0.launching.lock().await;
            match tmux.window(folder, &name).await {
                Ok(pane) => {
                    let prefix = tmux.scope_for(&pane).await.unwrap_or_default();
                    let line = format!("{prefix}{line}");
                    tmux.type_line(&pane, &line).await.map(|()| pane)
                }
                Err(e) => Err(e),
            }
        };
        let pane = match typed {
            Ok(pane) => pane,
            Err(e) => {
                eprintln!("start {id} failed: {e}");
                return Err(failed("tmux_failed", Some(e)));
            }
        };
        eprintln!(
            "start {id}: session {} in {} ({pane}) in {}",
            short(&session_id),
            cfg.tmux_session,
            folder.display()
        );
        progress.pane(&pane);
        let deadline = tokio::time::Instant::now() + cfg.hello_timeout;
        let mut trust_tries = 0;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            tokio::time::sleep(left.min(WATCH_EVERY)).await;
            if !progress.waiting() {
                return Ok(Launched::Announced);
            }
            let tail = tmux.tail(&pane).await;
            if let Some(seen) = tail.as_deref().filter(|t| t.contains(TRUST_DIALOG)) {
                if !cfg.auto_trust || trust_tries >= TRUST_TRIES {
                    eprintln!("start {id}: the folder isn't trusted");
                    return Err(failed("untrusted", tail));
                }
                trust_tries += 1;
                if tmux.trust(&pane, seen).await {
                    eprintln!("start {id}: trusted the folder in {pane}");
                    progress.trusted();
                }
                continue;
            }
            if left.is_zero() {
                eprintln!("start {id}: no hello from {}", short(&session_id));
                return Err(failed("no_hello", tail));
            }
        }
    }

    async fn past(&self) -> Result<Vec<Past>, String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.found())
            .await
            .map_err(|e| e.to_string())
    }

    async fn history(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, &'static str> {
        let this = self.clone();
        let session_id = session_id.to_string();
        let agent_id = agent_id.map(str::to_string);
        let before = before.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            this.read_history(&session_id, agent_id.as_deref(), before.as_deref(), limit)
        })
        .await
        .unwrap_or(Err("read_failed"))
    }

    async fn tool_image(&self, image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str> {
        let this = self.clone();
        let image = image.clone();
        tokio::task::spawn_blocking(move || {
            let path = this.conversation_file(&image.session_id, image.agent_id.as_deref())?;
            history::tool_image(&path, &image.tool_use_id, image.index as usize)
        })
        .await
        .unwrap_or(Err("read_failed"))
    }
}

/// A random version 4 UUID, the form `claude --session-id` takes.
fn new_session_id() -> anyhow::Result<String> {
    let hex = super::super::devices::random_hex(16)?;
    let mut b: Vec<char> = hex.chars().collect();
    b[12] = '4';
    b[16] = ['8', '9', 'a', 'b'][b[16].to_digit(16).unwrap_or(0) as usize % 4];
    let s: String = b.into_iter().collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    ))
}

/// `word` as one word for a POSIX shell or fish: as it is when plain, else in single quotes.
/// `None` when it has a quote, backslash or control character, which the two quote differently.
fn shell_word(word: &str) -> Option<String> {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:=@+,".contains(c))
    {
        return Some(word.to_string());
    }
    if word.contains(['\'', '\\']) || word.chars().any(char::is_control) {
        return None;
    }
    Some(format!("'{word}'"))
}

/// The line typed into the new pane. The shell, and with it the pane, goes once claude ends well;
/// after a failure it stays, so its output can be read.
fn claude_line(
    cfg: &StartConfig,
    session_id: &str,
    resume: bool,
    model: Option<&str>,
    agent: Option<&str>,
) -> Option<String> {
    let id_flag = if resume { "--resume" } else { "--session-id" };
    let mut words = vec![cfg.claude.as_str(), id_flag, session_id];
    if let Some(model) = model {
        words.extend(["--model", model]);
    }
    if let Some(agent) = agent {
        words.extend(["--agent", agent]);
    }
    words.extend(cfg.claude_args.iter().map(String::as_str));
    let quoted: Option<Vec<String>> = words.into_iter().map(shell_word).collect();
    Some(format!("{} && exit", quoted?.join(" ")))
}

/// The unit a process runs in, from its `/proc/<pid>/cgroup`: the last part that names a service
/// or a scope. `None` when that name doesn't read the same in fish and bash without quotes.
fn unit_of(cgroup: &str) -> Option<&str> {
    cgroup
        .lines()
        .flat_map(|line| line.split('/'))
        .rfind(|part| part.ends_with(".service") || part.ends_with(".scope"))
        .filter(|part| {
            part.chars()
                .all(|c| c.is_ascii_alphanumeric() || ":_.@-".contains(c))
        })
}

/// The command that runs another in a systemd scope where an out-of-memory kill under it ends
/// nothing else.
fn scope_command(unit: Option<&str>) -> Vec<String> {
    let mut words: Vec<String> = [
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--collect",
        "--expand-environment=no",
        "-p",
        "OOMPolicy=continue",
    ]
    .map(String::from)
    .to_vec();
    // As tmux does for its pane scopes, so that stopping the server's unit still ends what runs in
    // the pane.
    if let Some(unit) = unit {
        words.extend(["-p".to_string(), format!("PartOf={unit}")]);
    }
    words.push("--".to_string());
    words
}

/// [`scope_command`] as the start of a typed line.
fn scope_prefix(words: &[String]) -> Option<String> {
    let quoted: Option<Vec<String>> = words.iter().map(|w| shell_word(w)).collect();
    Some(format!("{} ", quoted?.join(" ")))
}

/// Whether `words` can make a scope here; why not.
async fn try_scope(words: &[String]) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(&words[0]);
    cmd.args(&words[1..])
        .arg("true")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let out = match tokio::time::timeout(TMUX_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(format!("can't run {}: {e}", words[0])),
        Err(_) => return Err(format!("{} took over {TMUX_TIMEOUT:?}", words[0])),
    };
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(format!("{}: {} {err}", words[0], out.status))
}

pub(in crate::server) struct Tmux<'a> {
    pub(in crate::server) cfg: &'a StartConfig,
    /// `-S` for a session's own tmux server, over the config's.
    pub(in crate::server) socket: Option<&'a Path>,
}

impl Tmux<'_> {
    /// Runs tmux and gives its output, or its error text.
    pub(in crate::server) async fn run(&self, args: &[&str]) -> Result<String, String> {
        self.run_in(args, false).await
    }

    /// `own_scope`: in a systemd scope of its own when the config says so, for a call that may
    /// start the tmux server. tmux makes each pane's scope `PartOf` the unit its server runs in,
    /// so a server in the hub's service would have every session stopped with the hub.
    async fn run_in(&self, args: &[&str], own_scope: bool) -> Result<String, String> {
        let mut cmd = if own_scope && self.cfg.server_scope {
            let mut cmd = tokio::process::Command::new("systemd-run");
            cmd.args([
                "--user",
                "--scope",
                "--quiet",
                "--collect",
                "--description=tmux server started by claude-hub",
            ])
            .arg(&self.cfg.tmux);
            cmd
        } else {
            tokio::process::Command::new(&self.cfg.tmux)
        };
        if let Some(socket) = self.socket.or(self.cfg.tmux_socket.as_deref()) {
            cmd.arg("-S").arg(socket);
        }
        cmd.args(args)
            .env_remove("TMUX")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        // Under systemd there is no TERM, and a tmux server started here would give its panes
        // what the user's tmux.conf makes of it (`default-terminal "$TERM"`: an empty one).
        if std::env::var_os("TERM").is_none_or(|t| t.is_empty()) {
            cmd.env("TERM", "tmux-256color");
        }
        let out = match tokio::time::timeout(TMUX_TIMEOUT, cmd.output()).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => return Err(format!("can't run {}: {e}", self.cfg.tmux)),
            Err(_) => return Err(format!("{} took over {TMUX_TIMEOUT:?}", self.cfg.tmux)),
        };
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() {
                format!("tmux {}: {}", args[0], out.status)
            } else {
                err
            })
        }
    }

    /// A new window in the hub's session (made when missing, its first window used) running the
    /// user's shell in `dir`; the pane's id.
    async fn window(&self, dir: &Path, name: &str) -> Result<String, String> {
        let session = &self.cfg.tmux_session;
        let dir = dir.to_str().ok_or("the folder's path isn't UTF-8")?;
        let exact = format!("={session}");
        if self.run(&["has-session", "-t", &exact]).await.is_ok() {
            let target = format!("={session}:");
            self.run(&[
                "new-window",
                "-d",
                "-P",
                "-F",
                "#{pane_id}",
                "-t",
                &target,
                "-c",
                dir,
                "-n",
                name,
            ])
            .await
        } else {
            self.run_in(
                &[
                    "new-session",
                    "-d",
                    "-P",
                    "-F",
                    "#{pane_id}",
                    "-s",
                    session,
                    "-c",
                    dir,
                    "-n",
                    name,
                ],
                true,
            )
            .await
        }
    }

    /// What goes before the line typed into `pane`, so that claude outlives a child of it that
    /// runs out of memory; `None` when the config wants no scopes or none can be made.
    async fn scope_for(&self, pane: &str) -> Option<String> {
        if !self.cfg.server_scope {
            return None;
        }
        let cgroup = match self
            .run(&["display-message", "-p", "-t", pane, "#{pid}"])
            .await
        {
            Ok(pid) => std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok(),
            Err(_) => None,
        };
        let words = scope_command(cgroup.as_deref().and_then(unit_of));
        match try_scope(&words).await {
            Ok(()) => scope_prefix(&words),
            Err(e) => {
                eprintln!("starting without a scope of its own: {e}");
                None
            }
        }
    }

    async fn type_line(&self, pane: &str, line: &str) -> Result<(), String> {
        self.run(&["send-keys", "-t", pane, "-l", line]).await?;
        self.run(&["send-keys", "-t", pane, "Enter"]).await?;
        Ok(())
    }

    pub(in crate::server) async fn key(&self, pane: &str, key: &str) -> Result<(), String> {
        self.run(&["send-keys", "-t", pane, key]).await.map(drop)
    }

    /// Moves the trust dialog's cursor to Yes and confirms; true once Enter went with the cursor
    /// on Yes. Never sends Enter with the cursor anywhere else, which could end claude.
    async fn trust(&self, pane: &str, seen: &str) -> bool {
        let mut dialog = trust_dialog(seen);
        if dialog == Some(Choice::No) {
            if self.key(pane, "Down").await.is_err() {
                return false;
            }
            tokio::time::sleep(REDRAW).await;
            dialog = self.tail(pane).await.as_deref().and_then(trust_dialog);
        }
        dialog == Some(Choice::Yes) && self.key(pane, "Enter").await.is_ok()
    }

    /// The pane's last non-empty lines.
    async fn tail(&self, pane: &str) -> Option<String> {
        let text = self.run(&["capture-pane", "-p", "-t", pane]).await.ok()?;
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        Some(lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Yes,
    No,
}

/// Where the trust dialog's cursor is, when the pane shows the dialog; `None` when it doesn't, or
/// the cursor can't be told.
fn trust_dialog(pane: &str) -> Option<Choice> {
    let on = |choice: &str| {
        pane.lines()
            .any(|l| l.contains(choice) && l.trim_start().starts_with(CURSOR))
    };
    if !pane.contains(TRUST_DIALOG) {
        return None;
    }
    match (on(TRUST_DIALOG), on(DISTRUST)) {
        (true, false) => Some(Choice::Yes),
        (false, true) => Some(Choice::No),
        _ => None,
    }
}

/// A row the mod read back when it loaded.
pub(in crate::server) fn is_backfill(event: &ModEvent) -> bool {
    matches!(event, ModEvent::Row(r) if r.door == "backfill")
}

/// A row read back without blocks: the API the mod reads leaves thinking out, and with it the
/// summaries.
fn is_bare(event: &ModEvent) -> bool {
    is_backfill(event)
        && matches!(event, ModEvent::Row(r) if r.role == Role::Assistant && r.blocks.is_empty())
}

/// The folder the session of `transcript` started in: the first `cwd` its lines name that the
/// transcript's folder is named after, else the first. Reads the disk.
pub(in crate::server) fn start_folder(transcript: &Path) -> Option<String> {
    let mut head = Vec::new();
    File::open(transcript)
        .ok()?
        .take(START_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    let folder = transcript.parent()?.file_name()?.to_str()?;
    let named = |cwd: &str| {
        cwd.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .eq(folder.chars())
    };
    let mut first = None;
    for line in head.split(|b| *b == b'\n') {
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let Some(cwd) = line.get("cwd").and_then(Value::as_str) else {
            continue;
        };
        if named(cwd) {
            return Some(cwd.to_string());
        }
        first.get_or_insert_with(|| cwd.to_string());
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(dir: &Path, folder: &str, cwds: &[&str]) -> PathBuf {
        let folder = dir.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut text = "{\"type\":\"mode\"}\nnot json\n".to_string();
        for cwd in cwds {
            text += &format!("{}\n", serde_json::json!({ "cwd": cwd }));
        }
        let path = folder.join("s.jsonl");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_transcript_names_the_folder_it_began_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = transcript(dir.path(), "-w-a-b-c", &["/w/other", "/w/x"]);
        assert_eq!(start_folder(&path).as_deref(), Some("/w/other"));
        let path = transcript(dir.path(), "-w-my-repo--x", &["/w/other", "/w/my_repo/.x"]);
        assert_eq!(start_folder(&path).as_deref(), Some("/w/my_repo/.x"));
        let path = transcript(dir.path(), "-w-none", &[]);
        assert_eq!(start_folder(&path), None);
        assert_eq!(start_folder(&dir.path().join("gone.jsonl")), None);
    }

    #[test]
    fn words_are_quoted_for_both_shells_or_refused() {
        assert_eq!(shell_word("opus").as_deref(), Some("opus"));
        assert_eq!(
            shell_word("/nix/store/x-claude/bin/claude").as_deref(),
            Some("/nix/store/x-claude/bin/claude")
        );
        assert_eq!(
            shell_word(r#"{"enabledPlugins":{"hub@claude-stuff":false}}"#).as_deref(),
            Some(r#"'{"enabledPlugins":{"hub@claude-stuff":false}}'"#)
        );
        assert_eq!(shell_word("a b").as_deref(), Some("'a b'"));
        assert_eq!(shell_word("$(x)").as_deref(), Some("'$(x)'"));
        assert_eq!(shell_word("").as_deref(), Some("''"));
        assert_eq!(shell_word("it's"), None);
        assert_eq!(shell_word(r"a\b"), None);
        assert_eq!(shell_word("a\nb"), None);
    }

    #[test]
    fn the_unit_is_the_last_service_or_scope_of_the_cgroup() {
        let app = "0::/user.slice/user-1000.slice/user@1000.service/app.slice";
        assert_eq!(
            unit_of(&format!("{app}/tmux.service\n")),
            Some("tmux.service")
        );
        assert_eq!(
            unit_of(&format!("{app}/tmux-spawn-b678.scope\n")),
            Some("tmux-spawn-b678.scope")
        );
        assert_eq!(
            unit_of(&format!("{app}/claude-hub.service/sub\n")),
            Some("claude-hub.service")
        );
        assert_eq!(unit_of(&format!("{app}/app-a\\x2db.scope\n")), None);
        assert_eq!(unit_of("0::/\n"), None);
    }

    #[test]
    fn the_scope_prefix_keeps_claude_alive_and_is_part_of_the_server_unit() {
        let start = "systemd-run --user --scope --quiet --collect --expand-environment=no \
                     -p OOMPolicy=continue";
        assert_eq!(
            scope_prefix(&scope_command(Some("tmux.service"))),
            Some(format!("{start} -p PartOf=tmux.service -- "))
        );
        assert_eq!(
            scope_prefix(&scope_command(None)),
            Some(format!("{start} -- "))
        );
    }

    #[test]
    fn the_line_names_the_session_model_agent_and_extra_arguments() {
        let cfg = StartConfig {
            claude_args: vec!["--settings".into(), "{\"a\":1}".into()],
            ..StartConfig::default()
        };
        assert_eq!(
            claude_line(&cfg, "u-1", false, Some("haiku"), Some("worker")).as_deref(),
            Some(
                "claude --session-id u-1 --model haiku --agent worker --settings '{\"a\":1}' && exit"
            )
        );
        assert_eq!(
            claude_line(&StartConfig::default(), "u-1", false, None, None).as_deref(),
            Some("claude --session-id u-1 && exit")
        );
        let bad = StartConfig {
            claude_args: vec!["it's".into()],
            ..StartConfig::default()
        };
        assert_eq!(claude_line(&bad, "u", false, None, None), None);
        assert_eq!(
            claude_line(&StartConfig::default(), "u-1", true, Some("opus"), None).as_deref(),
            Some("claude --resume u-1 --model opus && exit")
        );
    }

    #[test]
    fn session_ids_are_version_4_uuids() {
        let id = new_session_id().unwrap();
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('4'));
        assert!(parts[3].starts_with(['8', '9', 'a', 'b']));
        assert_ne!(id, new_session_id().unwrap());
    }

    #[test]
    fn the_trust_dialogs_cursor_is_read_from_the_pane() {
        let dialog = |no: &str, yes: &str| {
            format!(
                " Accessing workspace:\n /tmp/r/repo\n Quick safety check: Is this a project you created or one you trust?\n Security guide\n {no}No, exit\n {yes}Yes, I trust this folder\n Enter to confirm · Esc to cancel"
            )
        };
        assert_eq!(trust_dialog(&dialog("❯ ", "  ")), Some(Choice::No));
        assert_eq!(trust_dialog(&dialog("  ", "❯ ")), Some(Choice::Yes));
        assert_eq!(trust_dialog(&dialog("  ", "  ")), None);
        assert_eq!(trust_dialog(&dialog("❯ ", "❯ ")), None);
        assert_eq!(trust_dialog("$ claude --session-id x\n❯ "), None);
    }
}
