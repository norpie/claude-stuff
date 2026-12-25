//! Starting sessions: the options from the config, the starts the hub was asked for, and each
//! start's checks and progress, whichever backend launches it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::backend::{Backend, Launch, Launched, Progress, claude};
use super::config::ensure_private_dir;
use super::{held, locks};
use crate::protocol::{
    FolderCreated, FolderListing, SessionRole, StartInfo, StartOptions, StartStatus,
};
use crate::state::within;

use super::{Shared, folders, now_ms};

pub const DEFAULT_MODELS: [&str; 3] = ["opus", "sonnet", "haiku"];
/// The user's `tmux-session` picker hides sessions named `__ai_*__`.
pub const DEFAULT_TMUX_SESSION: &str = "__ai_claude-hub__";
pub const DEFAULT_HELLO_TIMEOUT: Duration = Duration::from_secs(90);
/// The models a session that can switch is offered, by default.
pub const DEFAULT_SESSION_MODELS: [&str; 6] = [
    "claude-opus-5-6",
    "claude-opus-5-5",
    "claude-fable-5-2",
    "claude-sonnet-5-6",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
];
/// The orchestrator's agent type.
const ORCHESTRATOR: &str = "orchestrator";
/// The reason of a start refused because the orchestrator runs already.
const RUNNING: &str = "running";
/// Starts kept for answering a repeated id.
const KEPT: usize = 64;

#[derive(Debug, Clone)]
pub struct StartConfig {
    /// Absolute; empty turns starting off.
    pub roots: Vec<PathBuf>,
    /// Where the orchestrator's session runs; none: the hub has no orchestrator.
    pub orchestrator_dir: Option<PathBuf>,
    pub models: Vec<String>,
    pub default_model: Option<String>,
    /// The model ids a running session may be switched to.
    pub session_models: Vec<String>,
    pub tmux_session: String,
    /// `tmux -S`; none: the user's default server.
    pub tmux_socket: Option<PathBuf>,
    pub tmux: String,
    pub claude: String,
    pub claude_args: Vec<String>,
    /// Where Claude Code keeps a file per running session, which shows an orchestrator that runs
    /// but isn't on the board.
    pub sessions_dir: Option<PathBuf>,
    /// The user's agents (`$CLAUDE_CONFIG_DIR/agents` or `~/.claude/agents`).
    pub user_agents: Option<PathBuf>,
    pub hello_timeout: Duration,
    /// Make the tmux session through `systemd-run --user --scope`, so a tmux server it starts
    /// isn't in the hub's unit (see [`under_systemd`]); and run each claude started there in a
    /// scope of its own with `OOMPolicy=continue`, where one can be made, so that a child of it
    /// running out of memory doesn't end it.
    pub server_scope: bool,
    /// Answer claude's trust dialog in the sessions the hub starts (decision 14): under a root,
    /// which the user chose to start sessions in, or in `orchestrator_dir`.
    pub auto_trust: bool,
}

/// The hub runs as a systemd service, which sets `INVOCATION_ID`.
pub fn under_systemd() -> bool {
    std::env::var_os("INVOCATION_ID").is_some_and(|v| !v.is_empty())
}

impl Default for StartConfig {
    fn default() -> StartConfig {
        StartConfig {
            roots: Vec::new(),
            orchestrator_dir: None,
            models: DEFAULT_MODELS.map(String::from).to_vec(),
            default_model: None,
            session_models: DEFAULT_SESSION_MODELS.map(String::from).to_vec(),
            tmux_session: DEFAULT_TMUX_SESSION.to_string(),
            tmux_socket: None,
            tmux: "tmux".to_string(),
            claude: "claude".to_string(),
            claude_args: Vec::new(),
            sessions_dir: None,
            user_agents: None,
            hello_timeout: DEFAULT_HELLO_TIMEOUT,
            server_scope: false,
            auto_trust: true,
        }
    }
}

impl StartConfig {
    pub fn options(&self) -> StartOptions {
        StartOptions {
            backends: Vec::new(),
            roots: self.roots.iter().map(|r| r.display().to_string()).collect(),
            models: self.models.clone(),
            default_model: self.default_model.clone(),
        }
    }

    /// The root a client named, as the hub gave it.
    pub fn root(&self, given: &str) -> Option<&Path> {
        self.roots
            .iter()
            .find(|r| r.as_os_str() == given)
            .map(PathBuf::as_path)
    }

    /// The folder a client named, checked, with its canonical root.
    pub fn folder(&self, root: &str, path: &str) -> Result<(PathBuf, PathBuf), &'static str> {
        let root = self.root(root).ok_or("unknown_root")?;
        let folder = folders::resolve(root, path)?;
        let root = root.canonicalize().map_err(|_| "not_found")?;
        Ok((folder, root))
    }
}

/// Answers `ClientMsg::Folder`; reads the disk.
pub fn listing(cfg: &StartConfig, root: String, path: String) -> FolderListing {
    let mut out = FolderListing {
        root,
        path,
        folders: Vec::new(),
        git: false,
        branch: None,
        agents: Vec::new(),
        reason: None,
    };
    let read = cfg.folder(&out.root, &out.path).and_then(|(folder, root)| {
        let folders = folders::list(&folder, &root).map_err(|e| {
            eprintln!("can't list {}: {e}", folder.display());
            "read_failed"
        })?;
        Ok((folder, root, folders))
    });
    match read {
        Ok((folder, root, folders)) => {
            (out.git, out.branch) = folders::git_state(&folder);
            out.agents = folders::agents(&folder, &root, cfg.user_agents.as_deref());
            out.folders = folders;
        }
        Err(reason) => out.reason = Some(reason.to_string()),
    }
    out
}

/// Answers `ClientMsg::CreateFolder`; writes to the disk.
pub fn create_folder(cfg: &StartConfig, root: String, path: String, name: String) -> FolderCreated {
    let made = cfg
        .folder(&root, &path)
        .and_then(|(parent, _)| folders::create(&parent, &name));
    if let Ok(made) = &made {
        eprintln!("created {}", made.display());
    }
    FolderCreated {
        root,
        path,
        name,
        reason: made.err().map(str::to_string),
    }
}

/// `$CLAUDE_CONFIG_DIR/agents`, else `~/.claude/agents`.
pub fn default_user_agents() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join("agents"));
    }
    let home = std::env::var_os("HOME").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(home).join(".claude").join("agents"))
}

/// The last starts, oldest first.
#[derive(Debug, Default)]
pub struct Starts {
    list: VecDeque<StartInfo>,
}

impl Starts {
    pub fn get(&self, start_id: &str) -> Option<&StartInfo> {
        self.list.iter().find(|s| s.start_id == start_id)
    }

    fn get_mut(&mut self, start_id: &str) -> Option<&mut StartInfo> {
        self.list.iter_mut().find(|s| s.start_id == start_id)
    }

    pub fn insert(&mut self, start: StartInfo) {
        self.list.push_back(start);
        while self.list.len() > KEPT {
            self.list.pop_front();
        }
    }

    /// Whether a start made before `start_id` is still bringing the same past session up.
    fn resuming_before(&self, start_id: &str) -> bool {
        let Some(at) = self.list.iter().position(|s| s.start_id == start_id) else {
            return false;
        };
        let own = &self.list[at];
        own.resume.is_some()
            && self.list.iter().take(at).any(|s| {
                s.resume == own.resume
                    && s.backend == own.backend
                    && matches!(s.status, StartStatus::Starting | StartStatus::Launched)
            })
    }

    /// The session's hello: its start, if the hub made it and it wasn't ready yet, turns ready.
    pub fn hello(
        &mut self,
        session_id: &str,
        tmux_pane: Option<&str>,
        now: u64,
    ) -> Option<StartInfo> {
        // A resumed session's id is also in its earlier starts: the newest unfinished one.
        // One refused as `running` names a session it didn't start.
        let start = self.list.iter_mut().rev().find(|s| {
            s.session_id.as_deref() == Some(session_id)
                && s.status != StartStatus::Ready
                && s.reason.as_deref() != Some(RUNNING)
        })?;
        start.status = StartStatus::Ready;
        start.reason = None;
        start.output = None;
        if start.tmux_pane.is_none() {
            start.tmux_pane = tmux_pane.map(str::to_string);
        }
        start.updated_ms = now;
        Some(start.clone())
    }

    /// Applies `change` unless the start is ready already (its hello came first).
    fn update(
        &mut self,
        start_id: &str,
        now: u64,
        change: impl FnOnce(&mut StartInfo),
    ) -> Option<StartInfo> {
        let start = self.get_mut(start_id)?;
        if start.status == StartStatus::Ready {
            return None;
        }
        change(start);
        start.updated_ms = now;
        Some(start.clone())
    }
}

/// What a client's `ClientMsg::Start` asked for.
pub(super) struct Request {
    pub start_id: String,
    pub root: String,
    pub path: String,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub resume: Option<String>,
    pub backend: Option<String>,
    /// `ClientMsg::StartOrchestrator`, which names no folder.
    pub orchestrator: bool,
}

impl Request {
    pub(super) fn orchestrator(cfg: &StartConfig, start_id: String) -> Request {
        let dir = cfg.orchestrator_dir.as_deref();
        Request {
            start_id,
            root: dir.map_or_else(String::new, |d| d.display().to_string()),
            path: String::new(),
            model: None,
            agent: Some(ORCHESTRATOR.to_string()),
            resume: None,
            backend: None,
            orchestrator: true,
        }
    }
}

/// A start request after the login: a repeated id gets the start's state back; a new one is
/// checked and run in the background, its changes going to every client.
pub(super) fn request(sh: &Arc<Shared>, asked: Request, device_name: &str) -> Option<StartInfo> {
    let now = now_ms();
    let orchestrator = asked.orchestrator;
    let start_id = asked.start_id;
    let mut start = StartInfo {
        backend: asked.backend.filter(|b| b != claude::ID),
        start_id: start_id.clone(),
        root: asked.root,
        path: asked.path,
        model: asked.model,
        agent: asked.agent,
        resume: asked.resume,
        status: StartStatus::Starting,
        session_id: None,
        tmux_pane: None,
        reason: None,
        output: None,
        trusted: false,
        by: Some(device_name.to_string()),
        sent_ms: now,
        updated_ms: now,
    };
    if start_id.is_empty() || start_id.len() > 128 {
        start.status = StartStatus::Failed;
        start.reason = Some("bad_start".to_string());
        return Some(start);
    }
    let resuming = {
        let mut starts = sh.starts();
        if let Some(known) = starts.get(&start_id) {
            return Some(known.clone());
        }
        starts.insert(start.clone());
        starts.resuming_before(&start_id)
    };
    sh.publish_start(start.clone());
    let sh = sh.clone();
    tokio::spawn(async move {
        if orchestrator {
            run_orchestrator(sh, start).await;
        } else {
            run(sh, start, resuming).await;
        }
    });
    None
}

fn fail(sh: &Shared, start_id: &str, reason: &str, output: Option<String>) {
    let reason = reason.to_string();
    let changed = sh.starts().update(start_id, now_ms(), |s| {
        s.status = StartStatus::Failed;
        s.reason = Some(reason);
        s.output = output;
    });
    if let Some(s) = changed {
        sh.publish_start(s);
    }
}

/// `resuming`: an earlier start of the same past session hadn't ended when this one was asked for.
/// That is looked up before the state is, as a hello reaches the state before its start turns ready.
async fn run(sh: Arc<Shared>, start: StartInfo, resuming: bool) {
    let id = start.start_id.clone();
    let checked = {
        let cfg = sh.start.clone();
        let start = start.clone();
        tokio::task::spawn_blocking(move || check(&cfg, &start))
            .await
            .unwrap_or(Err("read_failed"))
    };
    let (folder, root) = match checked {
        Ok(found) => found,
        Err(reason) => return fail(&sh, &id, reason, None),
    };
    let live = resuming
        || start
            .resume
            .as_deref()
            .is_some_and(|resumed| sh.state().live_sessions().any(|(live, _)| live == resumed));
    let asked = start.backend.as_deref().unwrap_or(claude::ID);
    let Some(backend) = sh.backend(asked).cloned() else {
        return fail(&sh, &id, "unknown_backend", None);
    };
    let launch = Launch {
        start_id: id,
        folder,
        root,
        model: start.model,
        agent: start.agent,
        agent_model: false,
        resume: start.resume,
        live,
    };
    launch_with(&sh, backend, launch).await;
}

/// Holds `Shared::orchestrating` until the launch has ended, so of two requests the second sees
/// what became of the first.
async fn run_orchestrator(sh: Arc<Shared>, start: StartInfo) {
    let id = start.start_id;
    let Some(dir) = sh
        .start
        .orchestrator_dir
        .clone()
        .filter(|_| !sh.start.roots.is_empty())
    else {
        return fail(&sh, &id, "off", None);
    };
    let _one = sh.orchestrating.lock().await;
    if let Some(session_id) = running_orchestrator(&sh, &dir).await {
        return fail_running(&sh, &id, session_id);
    }
    let made = tokio::task::spawn_blocking(move || orchestrator_folder(&dir))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    let folder = match made {
        Ok(folder) => folder,
        Err(e) => return fail(&sh, &id, "launch_failed", Some(e)),
    };
    let Some(backend) = sh.backend(claude::ID).cloned() else {
        return fail(&sh, &id, "unknown_backend", None);
    };
    let launch = Launch {
        start_id: id,
        folder: folder.clone(),
        root: folder,
        model: None,
        agent: start.agent,
        agent_model: true,
        resume: None,
        live: false,
    };
    launch_with(&sh, backend, launch).await;
}

async fn launch_with(sh: &Arc<Shared>, backend: Arc<dyn Backend>, launch: Launch) {
    let id = launch.start_id.clone();
    let folder = launch.folder.clone();
    let resumed = launch.resume.is_some();
    let progress = StartProgress { sh, start_id: &id };
    match backend.launch(launch, &progress).await {
        Ok(Launched::Announced) => {}
        Ok(Launched::Held(session)) => {
            progress.session(&session.session_id);
            held::start(sh, backend, *session, held::Place { folder, resumed });
        }
        Err(e) => fail(sh, &id, e.reason, e.output),
    }
}

/// The orchestrator's session that runs now: the one on the board, else one a live process has
/// (a hub just restarted, a lost connection, a hello that came too late).
async fn running_orchestrator(sh: &Shared, dir: &Path) -> Option<String> {
    let on_board = {
        let state = sh.state();
        state
            .live_sessions()
            .map(|(id, _)| id)
            .find(|id| {
                state
                    .session_info(id)
                    .is_some_and(|i| i.connected && i.role == Some(SessionRole::Orchestrator))
            })
            .map(str::to_string)
    };
    if on_board.is_some() {
        return on_board;
    }
    let sessions = sh.start.sessions_dir.clone()?;
    let dir = dir.to_path_buf();
    let found = tokio::task::spawn_blocking(move || orchestrator_processes(&sessions, &dir))
        .await
        .unwrap_or_default();
    let state = sh.state();
    found
        .into_iter()
        .find(|id| !state.session_info(id).is_some_and(|i| i.ended.is_some()))
}

/// The sessions of the live `claude --agent orchestrator` processes in `dir`; reads the disk.
fn orchestrator_processes(sessions_dir: &Path, dir: &Path) -> Vec<String> {
    locks::running_sessions(sessions_dir)
        .into_iter()
        .filter(|(pid, _)| {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| runs_orchestrator(&c))
                && std::fs::read_link(format!("/proc/{pid}/cwd")).is_ok_and(|cwd| within(&cwd, dir))
        })
        .map(|(_, session)| session)
        .collect()
}

/// Whether a `/proc/<pid>/cmdline` names the orchestrator agent.
fn runs_orchestrator(cmdline: &[u8]) -> bool {
    let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
    args.contains(&b"--agent=orchestrator".as_slice())
        || args
            .windows(2)
            .any(|w| w[0] == b"--agent" && w[1] == ORCHESTRATOR.as_bytes())
}

/// The canonical directory, made private when it is missing; an existing one keeps its mode.
fn orchestrator_folder(dir: &Path) -> Result<PathBuf, String> {
    if !dir.is_dir() {
        ensure_private_dir(dir).map_err(|e| format!("{e:#}"))?;
    }
    dir.canonicalize()
        .map_err(|e| format!("can't resolve {}: {e}", dir.display()))
}

fn fail_running(sh: &Shared, start_id: &str, session_id: String) {
    let changed = sh.starts().update(start_id, now_ms(), |s| {
        s.status = StartStatus::Failed;
        s.reason = Some(RUNNING.to_string());
        s.session_id = Some(session_id);
    });
    if let Some(s) = changed {
        sh.publish_start(s);
    }
}

/// Publishes what a launch tells of itself as its start's state.
struct StartProgress<'a> {
    sh: &'a Shared,
    start_id: &'a str,
}

impl StartProgress<'_> {
    fn change(&self, change: impl FnOnce(&mut StartInfo)) {
        let changed = self.sh.starts().update(self.start_id, now_ms(), change);
        if let Some(s) = changed {
            self.sh.publish_start(s);
        }
    }
}

impl Progress for StartProgress<'_> {
    fn session(&self, id: &str) {
        self.change(|s| s.session_id = Some(id.to_string()));
    }

    fn pane(&self, pane: &str) {
        self.change(|s| {
            s.status = StartStatus::Launched;
            s.tmux_pane = Some(pane.to_string());
        });
    }

    fn trusted(&self) {
        self.change(|s| s.trusted = true);
    }

    fn waiting(&self) -> bool {
        self.sh
            .starts()
            .get(self.start_id)
            .is_some_and(|s| s.status == StartStatus::Launched)
    }
}

/// On a blocking thread: what every backend's start needs, the folder and its canonical root.
fn check(cfg: &StartConfig, start: &StartInfo) -> Result<(PathBuf, PathBuf), &'static str> {
    if cfg.roots.is_empty() {
        return Err("off");
    }
    if start.resume.is_some() && start.agent.is_some() {
        return Err("bad_start");
    }
    cfg.folder(&start.root, &start.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, session: &str) -> StartInfo {
        StartInfo {
            backend: None,
            start_id: id.into(),
            root: "/r".into(),
            path: String::new(),
            model: None,
            agent: None,
            resume: None,
            status: StartStatus::Launched,
            session_id: Some(session.into()),
            tmux_pane: None,
            reason: None,
            output: None,
            trusted: false,
            by: None,
            sent_ms: 1,
            updated_ms: 1,
        }
    }

    #[test]
    fn a_hello_makes_its_start_ready_once_and_a_late_one_still_counts() {
        let mut starts = Starts::default();
        starts.insert(info("a", "s1"));
        let mut failed = info("b", "s2");
        failed.status = StartStatus::Failed;
        failed.reason = Some("no_hello".into());
        starts.insert(failed);

        let ready = starts.hello("s1", Some("%4"), 5).unwrap();
        assert_eq!(ready.status, StartStatus::Ready);
        assert_eq!(ready.tmux_pane.as_deref(), Some("%4"));
        assert_eq!(starts.hello("s1", Some("%4"), 6), None);
        assert_eq!(
            starts.update("a", 7, |s| s.status = StartStatus::Failed),
            None
        );

        let late = starts.hello("s2", None, 8).unwrap();
        assert_eq!((late.status, late.reason), (StartStatus::Ready, None));
        assert_eq!(starts.hello("other", None, 9), None);
    }

    #[test]
    fn a_resumed_sessions_hello_turns_the_newest_unfinished_start_ready() {
        let mut starts = Starts::default();
        let mut first = info("a", "s1");
        first.status = StartStatus::Ready;
        starts.insert(first);
        starts.insert(info("b", "s1"));
        assert_eq!(starts.hello("s1", None, 5).unwrap().start_id, "b");
        assert_eq!(starts.hello("s1", None, 6), None);
    }

    #[test]
    fn a_past_session_is_being_resumed_until_its_earlier_start_ends() {
        let resume = |id: &str, session: &str, status: StartStatus| {
            let mut start = info(id, session);
            start.resume = Some(session.into());
            start.status = status;
            start
        };
        let mut other_backend = resume("codex", "s1", StartStatus::Launched);
        other_backend.backend = Some("codex".into());
        let mut starts = Starts::default();
        starts.insert(resume("failed", "s1", StartStatus::Failed));
        starts.insert(resume("ready", "s1", StartStatus::Ready));
        starts.insert(other_backend);
        starts.insert(resume("other", "s2", StartStatus::Starting));
        starts.insert(resume("first", "s1", StartStatus::Starting));
        assert!(!starts.resuming_before("first"));
        starts.insert(resume("second", "s1", StartStatus::Starting));
        assert!(starts.resuming_before("second"));
        assert!(!starts.resuming_before("first"));

        starts.update("first", 2, |s| s.status = StartStatus::Launched);
        starts.update("second", 2, |s| s.status = StartStatus::Failed);
        starts.insert(resume("third", "s1", StartStatus::Starting));
        assert!(starts.resuming_before("third"));
        starts.update("first", 3, |s| s.status = StartStatus::Failed);
        starts.update("third", 3, |s| s.status = StartStatus::Failed);
        starts.insert(resume("fourth", "s1", StartStatus::Starting));
        assert!(!starts.resuming_before("fourth"));

        starts.insert(info("new", "s3"));
        starts.insert(info("newer", "s3"));
        assert!(!starts.resuming_before("newer"));
    }

    #[test]
    fn only_the_last_starts_are_kept() {
        let mut starts = Starts::default();
        for i in 0..KEPT + 3 {
            starts.insert(info(&i.to_string(), &format!("s{i}")));
        }
        assert!(starts.get("0").is_none());
        assert!(starts.get("3").is_some());
        assert!(starts.get(&(KEPT + 2).to_string()).is_some());
    }

    #[test]
    fn the_orchestrator_agent_is_matched_as_whole_arguments() {
        let runs = |args: &[&str]| runs_orchestrator(args.join("\0").as_bytes());
        assert!(runs(&[
            "claude",
            "--agent",
            "orchestrator",
            "--verbose",
            ""
        ]));
        assert!(runs(&["claude", "--agent=orchestrator", ""]));
        assert!(!runs(&["claude", "--agent", "orchestrator-2", ""]));
        assert!(!runs(&["claude", "--agent=orchestrator-2", ""]));
        assert!(!runs(&["claude", "orchestrator", "--agent", ""]));
        assert!(!runs(&["sh", "-c", "claude --agent orchestrator", ""]));
    }

    #[test]
    fn a_root_is_named_as_the_hub_gave_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("p")).unwrap();
        let cfg = StartConfig {
            roots: vec![dir.path().to_path_buf()],
            ..StartConfig::default()
        };
        let given = &cfg.options().roots[0];
        let (folder, root) = cfg.folder(given, "p").unwrap();
        assert_eq!(folder, root.join("p"));
        assert_eq!(cfg.folder("/elsewhere", ""), Err("unknown_root"));
        assert_eq!(cfg.folder(given, "../p"), Err("bad_path"));
    }
}
