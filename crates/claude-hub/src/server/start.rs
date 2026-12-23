//! Starting sessions: the options from the config, the starts the hub was asked for, and each
//! start's checks and progress, whichever backend launches it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::backend::{Launch, Launched, Progress, claude};
use super::held;
use crate::protocol::{FolderCreated, FolderListing, StartInfo, StartOptions, StartStatus};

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
    /// The user's agents (`$CLAUDE_CONFIG_DIR/agents` or `~/.claude/agents`).
    pub user_agents: Option<PathBuf>,
    pub hello_timeout: Duration,
    /// Make the tmux session through `systemd-run --user --scope`, so a tmux server it starts
    /// isn't in the hub's unit (see [`under_systemd`]).
    pub server_scope: bool,
    /// Answer claude's trust dialog in the sessions the hub starts (decision 14). They are all
    /// under a root, which the user chose to start sessions in.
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

    /// The session's hello: its start, if the hub made it and it wasn't ready yet, turns ready.
    pub fn hello(
        &mut self,
        session_id: &str,
        tmux_pane: Option<&str>,
        now: u64,
    ) -> Option<StartInfo> {
        // A resumed session's id is also in its earlier starts: the newest unfinished one.
        let start = self.list.iter_mut().rev().find(|s| {
            s.session_id.as_deref() == Some(session_id) && s.status != StartStatus::Ready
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
}

/// `ClientMsg::StartOrchestrator`: the hub can't start it yet.
pub(super) fn request_orchestrator(start_id: String, device_name: &str) -> StartInfo {
    let now = now_ms();
    StartInfo {
        backend: None,
        start_id,
        root: String::new(),
        path: String::new(),
        model: None,
        agent: Some("orchestrator".to_string()),
        resume: None,
        status: StartStatus::Failed,
        session_id: None,
        tmux_pane: None,
        reason: Some("off".to_string()),
        output: None,
        trusted: false,
        by: Some(device_name.to_string()),
        sent_ms: now,
        updated_ms: now,
    }
}

/// A start request after the login: a repeated id gets the start's state back; a new one is
/// checked and run in the background, its changes going to every client.
pub(super) fn request(sh: &Arc<Shared>, asked: Request, device_name: &str) -> Option<StartInfo> {
    let now = now_ms();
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
    {
        let mut starts = sh.starts();
        if let Some(known) = starts.get(&start_id) {
            return Some(known.clone());
        }
        starts.insert(start.clone());
    }
    sh.publish_start(start.clone());
    let sh = sh.clone();
    tokio::spawn(async move { run(sh, start).await });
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

async fn run(sh: Arc<Shared>, start: StartInfo) {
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
    let live = start
        .resume
        .as_deref()
        .is_some_and(|resumed| sh.state().live_sessions().any(|(live, _)| live == resumed));
    let asked = start.backend.as_deref().unwrap_or(claude::ID);
    let Some(backend) = sh.backend(asked).cloned() else {
        return fail(&sh, &id, "unknown_backend", None);
    };
    let resumed = start.resume.is_some();
    let launch = Launch {
        start_id: id.clone(),
        folder: folder.clone(),
        root,
        model: start.model,
        agent: start.agent,
        resume: start.resume,
        live,
    };
    let progress = StartProgress {
        sh: &sh,
        start_id: &id,
    };
    match backend.launch(launch, &progress).await {
        Ok(Launched::Announced) => {}
        Ok(Launched::Held(session)) => {
            progress.session(&session.session_id);
            held::start(&sh, backend, *session, held::Place { folder, resumed });
        }
        Err(e) => fail(&sh, &id, e.reason, e.output),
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
