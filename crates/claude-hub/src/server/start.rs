//! Starting sessions: the options from the config, the starts the hub was asked for, and `claude`
//! typed into a new window of the hub's own tmux session.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use crate::protocol::{FolderCreated, FolderListing, StartInfo, StartOptions, StartStatus};

use super::{Shared, folders, now_ms, projects, short};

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
pub(super) const CURSOR: char = '❯';
/// Rounds of answering the dialog before the start is given up as `untrusted`.
const TRUST_TRIES: u32 = 3;
/// How long the pane gets to redraw after a key.
pub(super) const REDRAW: Duration = Duration::from_millis(300);

#[derive(Debug, Clone)]
pub struct StartConfig {
    /// Absolute; empty turns starting off.
    pub roots: Vec<PathBuf>,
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

/// A random version 4 UUID, the form `claude --session-id` takes.
pub fn new_session_id() -> anyhow::Result<String> {
    let hex = super::devices::random_hex(16)?;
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
pub fn shell_word(word: &str) -> Option<String> {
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
pub fn claude_line(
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

pub(super) struct Tmux<'a> {
    pub cfg: &'a StartConfig,
    /// `-S` for a session's own tmux server, over the config's.
    pub socket: Option<&'a Path>,
}

impl Tmux<'_> {
    /// Runs tmux and gives its output, or its error text.
    pub(super) async fn run(&self, args: &[&str]) -> Result<String, String> {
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

    async fn type_line(&self, pane: &str, line: &str) -> Result<(), String> {
        self.run(&["send-keys", "-t", pane, "-l", line]).await?;
        self.run(&["send-keys", "-t", pane, "Enter"]).await?;
        Ok(())
    }

    pub(super) async fn key(&self, pane: &str, key: &str) -> Result<(), String> {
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

/// What a client's `ClientMsg::Start` asked for.
pub(super) struct Request {
    pub start_id: String,
    pub root: String,
    pub path: String,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub resume: Option<String>,
}

/// A start request after the login: a repeated id gets the start's state back; a new one is
/// checked and run in the background, its changes going to every client.
pub(super) fn request(sh: &Arc<Shared>, asked: Request, device_name: &str) -> Option<StartInfo> {
    let now = now_ms();
    let start_id = asked.start_id;
    let mut start = StartInfo {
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
    let cfg = &sh.start;
    let checked = {
        let sh = sh.clone();
        let start = start.clone();
        tokio::task::spawn_blocking(move || check(&sh, &start))
            .await
            .unwrap_or(Err("read_failed"))
    };
    let (folder, model) = match checked {
        Ok(found) => found,
        Err(reason) => return fail(&sh, &id, reason, None),
    };
    let session_id = match &start.resume {
        Some(resumed) => resumed.clone(),
        None => match new_session_id() {
            Ok(sid) => sid,
            Err(e) => return fail(&sh, &id, "tmux_failed", Some(e.to_string())),
        },
    };
    let Some(line) = claude_line(
        cfg,
        &session_id,
        start.resume.is_some(),
        model.as_deref(),
        start.agent.as_deref(),
    ) else {
        return fail(&sh, &id, "bad_start", None);
    };
    if let Some(s) = sh.starts().update(&id, now_ms(), |s| {
        s.session_id = Some(session_id.clone());
    }) {
        sh.publish_start(s);
    }
    let name = folder
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("claude")
        .to_string();
    let tmux = Tmux { cfg, socket: None };
    let launched = {
        // One at a time, so two starts don't both make the tmux session.
        let _one = sh.launching.lock().await;
        match tmux.window(&folder, &name).await {
            Ok(pane) => tmux.type_line(&pane, &line).await.map(|()| pane),
            Err(e) => Err(e),
        }
    };
    let pane = match launched {
        Ok(pane) => pane,
        Err(e) => {
            eprintln!("start {id} failed: {e}");
            return fail(&sh, &id, "tmux_failed", Some(e));
        }
    };
    eprintln!(
        "start {id}: session {} in {} ({pane}) in {}",
        short(&session_id),
        cfg.tmux_session,
        folder.display()
    );
    if let Some(s) = sh.starts().update(&id, now_ms(), |s| {
        s.status = StartStatus::Launched;
        s.tmux_pane = Some(pane.clone());
    }) {
        sh.publish_start(s);
    }
    let deadline = tokio::time::Instant::now() + cfg.hello_timeout;
    let mut trust_tries = 0;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        tokio::time::sleep(left.min(WATCH_EVERY)).await;
        let waiting = sh
            .starts()
            .get(&id)
            .is_some_and(|s| s.status == StartStatus::Launched);
        if !waiting {
            return;
        }
        let tail = tmux.tail(&pane).await;
        if let Some(seen) = tail.as_deref().filter(|t| t.contains(TRUST_DIALOG)) {
            if !cfg.auto_trust || trust_tries >= TRUST_TRIES {
                eprintln!("start {id}: the folder isn't trusted");
                return fail(&sh, &id, "untrusted", tail);
            }
            trust_tries += 1;
            if tmux.trust(&pane, seen).await {
                eprintln!("start {id}: trusted the folder in {pane}");
                if let Some(s) = sh.starts().update(&id, now_ms(), |s| s.trusted = true) {
                    sh.publish_start(s);
                }
            }
            continue;
        }
        if left.is_zero() {
            eprintln!("start {id}: no hello from {}", short(&session_id));
            return fail(&sh, &id, "no_hello", tail);
        }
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

/// On a blocking thread: the folder, and the model the session gets.
fn check(sh: &Shared, start: &StartInfo) -> Result<(PathBuf, Option<String>), &'static str> {
    let cfg = &sh.start;
    if cfg.roots.is_empty() {
        return Err("off");
    }
    if start.resume.is_some() && start.agent.is_some() {
        return Err("bad_start");
    }
    let (folder, root) = cfg.folder(&start.root, &start.path)?;
    let model = match &start.model {
        Some(m) if !cfg.models.contains(m) => return Err("unknown_model"),
        Some(m) => Some(m.clone()),
        None => cfg.default_model.clone(),
    };
    if let Some(agent) = &start.agent {
        let known = folders::agents(&folder, &root, cfg.user_agents.as_deref());
        if !known.iter().any(|a| &a.name == agent) {
            return Err("unknown_agent");
        }
    }
    if let Some(id) = &start.resume {
        projects::check_resume(sh, &folder, id)?;
    }
    Ok((folder, model))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn info(id: &str, session: &str) -> StartInfo {
        StartInfo {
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
