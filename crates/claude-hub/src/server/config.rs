//! The config file, the default paths and the small file helpers for the state directory.

use std::ffi::OsString;
use std::io::Write as _;
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use agent_codex::server::ServerConfig;
use agent_pi::pi::Config as PiConfig;
use anyhow::Context;
use serde::Deserialize;

use super::folders::expand_home;
use super::locks::LocksConfig;
use super::start::StartConfig;
use super::usage::UsageConfig;

/// `config.toml`; every key is optional and a flag overrides it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileConfig {
    pub listen: Option<SocketAddr>,
    pub machine: Option<String>,
    /// What clients should try, in order: `host`, `host:port` or an IP address.
    pub addresses: Vec<String>,
    pub state_dir: Option<PathBuf>,
    /// Folders sessions may be started under; `~/` is the home folder. None: starting is off.
    pub roots: Vec<String>,
    /// Where the orchestrator's session runs (default `~/.claude/orchestrator`).
    pub orchestrator_dir: Option<String>,
    /// The machines whose hubs `peer add` may pair with, by machine name.
    pub peers: Vec<String>,
    /// The models a client may pick; empty: `opus`, `sonnet`, `haiku`.
    pub models: Vec<String>,
    /// The model of a start that names none; unset: claude's own default.
    pub default_model: Option<String>,
    /// The model ids a running session may be switched to; empty: the hub's own list.
    pub session_models: Vec<String>,
    /// The tmux session started sessions go in (default `__ai_claude-hub__`).
    pub tmux_session: Option<String>,
    /// A tmux server socket (`tmux -S`); unset: the user's default server.
    pub tmux_socket: Option<String>,
    /// The tmux command, run by the hub (default `tmux` from PATH).
    pub tmux: Option<String>,
    /// The claude command, typed into the new pane's shell (default `claude`).
    pub claude: Option<String>,
    /// Arguments added after the hub's own on every started `claude`.
    pub claude_args: Vec<String>,
    /// Answer claude's trust dialog in sessions the hub starts (default true).
    pub auto_trust: Option<bool>,
    /// The codex command; set: the hub offers Codex sessions.
    pub codex: Option<String>,
    /// Arguments added after `app-server`.
    pub codex_args: Vec<String>,
    /// The little-coder command; set: the hub offers little-coder sessions.
    pub little_coder: Option<String>,
    /// Passed to it as `LITTLE_CODER_PERMISSION_MODE`; unset, its own setting decides.
    pub little_coder_permission_mode: Option<String>,
    /// The `claude-usage` daemon's state directory (default the daemon's own:
    /// `$XDG_STATE_HOME/claude-usage`, else `~/.local/state/claude-usage`).
    pub usage_dir: Option<String>,
    /// Weekly windows of usage history sent to clients, counting the current one (default 4).
    pub usage_windows: Option<usize>,
    /// Where `workflow-lock`'s records are read (default `$XDG_RUNTIME_DIR/workflow-locks`).
    pub locks_dir: Option<String>,
}

impl FileConfig {
    pub fn parse(text: &str) -> anyhow::Result<FileConfig> {
        toml::from_str(text).context("bad config file")
    }

    /// A missing file is an empty config.
    pub fn load(path: &Path) -> anyhow::Result<FileConfig> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).with_context(|| path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FileConfig::default()),
            Err(e) => Err(e).with_context(|| format!("can't read {}", path.display())),
        }
    }
}

fn under(
    base: Option<OsString>,
    home: Option<OsString>,
    fallback: &str,
    leaf: &str,
) -> Option<PathBuf> {
    let root = match base.filter(|b| !b.is_empty()) {
        Some(base) => PathBuf::from(base),
        None => PathBuf::from(home.filter(|h| !h.is_empty())?).join(fallback),
    };
    Some(root.join("claude-hub").join(leaf))
}

/// `$XDG_STATE_HOME/claude-hub`, else `~/.local/state/claude-hub`.
pub fn state_dir_from(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    under(xdg, home, ".local/state", "").map(|p| p.components().collect())
}

/// `$XDG_CONFIG_HOME/claude-hub/config.toml`, else `~/.config/claude-hub/config.toml`.
pub fn config_path_from(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    under(xdg, home, ".config", "config.toml")
}

pub fn default_state_dir() -> Option<PathBuf> {
    state_dir_from(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"))
}

pub fn default_config_path() -> Option<PathBuf> {
    config_path_from(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

/// Creates the directory (and parents) and makes it 0700.
pub fn ensure_private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("can't create {}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("can't restrict {}", dir.display()))
}

/// Writes to a temp name in the same directory, syncs, and renames over `path`.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> anyhow::Result<()> {
    let name = path
        .file_name()
        .context("path has no file name")?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("can't write {}", path.display()))
}

impl FileConfig {
    /// The start options, `~/` expanded under `home`.
    pub fn start_config(&self, home: Option<&Path>) -> anyhow::Result<StartConfig> {
        let path = |p: &str| {
            expand_home(p, home)
                .with_context(|| format!("{p} in the config is not an absolute or `~/` path"))
        };
        let defaults = StartConfig::default();
        Ok(StartConfig {
            roots: self
                .roots
                .iter()
                .map(|r| path(r))
                .collect::<anyhow::Result<_>>()?,
            models: if self.models.is_empty() {
                defaults.models
            } else {
                self.models.clone()
            },
            orchestrator_dir: match &self.orchestrator_dir {
                Some(d) => Some(path(d)?),
                None => home
                    .filter(|h| !h.as_os_str().is_empty())
                    .map(|h| h.join(".claude/orchestrator")),
            },
            default_model: self.default_model.clone(),
            session_models: if self.session_models.is_empty() {
                defaults.session_models
            } else {
                self.session_models.clone()
            },
            tmux_session: self.tmux_session.clone().unwrap_or(defaults.tmux_session),
            tmux_socket: self.tmux_socket.as_deref().map(path).transpose()?,
            tmux: self.tmux.clone().unwrap_or(defaults.tmux),
            claude: self.claude.clone().unwrap_or(defaults.claude),
            claude_args: self.claude_args.clone(),
            auto_trust: self.auto_trust.unwrap_or(defaults.auto_trust),
            ..defaults
        })
    }

    /// How to start Codex's app server; `None`: no Codex, which would start a process and spend
    /// another plan.
    pub fn codex_config(&self) -> Option<ServerConfig> {
        let program = self.codex.clone()?;
        let mut args = vec!["app-server".to_string()];
        args.extend(self.codex_args.iter().cloned());
        Some(ServerConfig { program, args })
    }

    /// How to start a little-coder session's process; `None`: no little-coder.
    pub fn little_coder_config(&self) -> Option<PiConfig> {
        let mode = self.little_coder_permission_mode.clone();
        Some(PiConfig {
            program: self.little_coder.clone()?,
            env: mode
                .map(|mode| ("LITTLE_CODER_PERMISSION_MODE".to_string(), mode))
                .into_iter()
                .collect(),
            ..PiConfig::default()
        })
    }

    /// Where usage is read, `~/` expanded under `home`; `default_dir` when the file names none.
    pub fn usage_config(
        &self,
        home: Option<&Path>,
        default_dir: Option<PathBuf>,
    ) -> anyhow::Result<UsageConfig> {
        let dir =
            match &self.usage_dir {
                Some(d) => Some(expand_home(d, home).with_context(|| {
                    format!("{d} in the config is not an absolute or `~/` path")
                })?),
                None => default_dir,
            };
        let defaults = UsageConfig::default();
        Ok(UsageConfig {
            dir,
            windows: self.usage_windows.unwrap_or(defaults.windows).max(1),
            ..defaults
        })
    }

    /// Where lock records are read, `~/` expanded under `home`; `default_dir` when the file names
    /// none.
    pub fn locks_config(
        &self,
        home: Option<&Path>,
        default_dir: PathBuf,
        sessions_dir: Option<PathBuf>,
    ) -> anyhow::Result<LocksConfig> {
        let dir = match &self.locks_dir {
            Some(d) => expand_home(d, home)
                .with_context(|| format!("{d} in the config is not an absolute or `~/` path"))?,
            None => default_dir,
        };
        Ok(LocksConfig {
            dir: Some(dir),
            sessions_dir,
            ..LocksConfig::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn default_paths_follow_xdg_then_home() {
        assert_eq!(
            state_dir_from(os("/x/state"), os("/home/u")),
            Some(PathBuf::from("/x/state/claude-hub"))
        );
        assert_eq!(
            state_dir_from(None, os("/home/u")),
            Some(PathBuf::from("/home/u/.local/state/claude-hub"))
        );
        assert_eq!(
            state_dir_from(os(""), os("/home/u")),
            Some(PathBuf::from("/home/u/.local/state/claude-hub"))
        );
        assert_eq!(
            config_path_from(os("/x/cfg"), None),
            Some(PathBuf::from("/x/cfg/claude-hub/config.toml"))
        );
        assert_eq!(
            config_path_from(None, os("/home/u")),
            Some(PathBuf::from("/home/u/.config/claude-hub/config.toml"))
        );
        assert_eq!(state_dir_from(None, None), None);
    }

    #[test]
    fn the_config_file_parses_and_a_missing_one_is_empty() {
        let cfg = FileConfig::parse(
            "listen = \"0.0.0.0:5000\"\nmachine = \"box\"\naddresses = [\"192.168.1.5\", \"box.ts.net:47810\"]\nstate_dir = \"/s\"\n",
        )
        .unwrap();
        assert_eq!(cfg.listen, Some("0.0.0.0:5000".parse().unwrap()));
        assert_eq!(cfg.machine.as_deref(), Some("box"));
        assert_eq!(cfg.addresses, ["192.168.1.5", "box.ts.net:47810"]);
        assert_eq!(cfg.state_dir, Some(PathBuf::from("/s")));

        assert_eq!(FileConfig::parse("").unwrap(), FileConfig::default());
        let start = FileConfig::parse("").unwrap().start_config(None).unwrap();
        assert!(start.roots.is_empty());
        assert_eq!(start.models, ["opus", "sonnet", "haiku"]);
        assert_eq!(
            (start.tmux_session.as_str(), start.tmux.as_str()),
            ("__ai_claude-hub__", "tmux")
        );
        assert!(FileConfig::parse("lisen = 1").is_err());

        let dir = tempfile::tempdir().unwrap();
        let missing = FileConfig::load(&dir.path().join("none.toml")).unwrap();
        assert_eq!(missing, FileConfig::default());
    }

    #[test]
    fn the_start_keys_parse_and_roots_must_be_absolute() {
        let cfg = FileConfig::parse(
            "roots = [\"~/repos\", \"/srv/work\"]\nmodels = [\"opus\", \"haiku\"]\ndefault_model = \"opus\"\ntmux_session = \"hub\"\ntmux_socket = \"~/t.sock\"\ntmux = \"/bin/tmux\"\nclaude = \"/bin/claude\"\nclaude_args = [\"--permission-mode\", \"bypassPermissions\"]\n",
        )
        .unwrap();
        let start = cfg.start_config(Some(Path::new("/home/u"))).unwrap();
        assert_eq!(
            start.roots,
            [PathBuf::from("/home/u/repos"), PathBuf::from("/srv/work")]
        );
        assert_eq!(start.models, ["opus", "haiku"]);
        assert_eq!(start.default_model.as_deref(), Some("opus"));
        assert_eq!(start.tmux_session, "hub");
        assert_eq!(start.tmux_socket, Some(PathBuf::from("/home/u/t.sock")));
        assert_eq!(
            (start.tmux.as_str(), start.claude.as_str()),
            ("/bin/tmux", "/bin/claude")
        );
        assert_eq!(
            start.claude_args,
            ["--permission-mode", "bypassPermissions"]
        );

        let relative = FileConfig::parse("roots = [\"repos\"]").unwrap();
        assert!(relative.start_config(Some(Path::new("/home/u"))).is_err());
        assert!(start.auto_trust);
        let off = FileConfig::parse("auto_trust = false").unwrap();
        assert!(!off.start_config(None).unwrap().auto_trust);
    }

    #[test]
    fn the_orchestrator_dir_is_the_key_or_under_home() {
        let home = Some(Path::new("/home/u"));
        let dir = |text: &str, home| {
            FileConfig::parse(text)
                .unwrap()
                .start_config(home)
                .map(|start| start.orchestrator_dir)
        };
        assert_eq!(
            dir("", home).unwrap(),
            Some(PathBuf::from("/home/u/.claude/orchestrator"))
        );
        assert_eq!(dir("", None).unwrap(), None);
        assert_eq!(dir("", Some(Path::new(""))).unwrap(), None);
        assert_eq!(
            dir("orchestrator_dir = \"~/o\"", home).unwrap(),
            Some(PathBuf::from("/home/u/o"))
        );
        assert_eq!(
            dir("orchestrator_dir = \"/srv/o\"", None).unwrap(),
            Some(PathBuf::from("/srv/o"))
        );
        assert!(dir("orchestrator_dir = \"o\"", home).is_err());
    }

    #[test]
    fn little_coder_is_on_only_when_its_program_is_named() {
        assert!(FileConfig::default().little_coder_config().is_none());
        let mode_alone = FileConfig::parse("little_coder_permission_mode = \"manual\"").unwrap();
        assert!(mode_alone.little_coder_config().is_none());
        let on = FileConfig::parse("little_coder = \"/bin/lc\"").unwrap();
        let config = on.little_coder_config().unwrap();
        assert_eq!(config.program, "/bin/lc");
        assert_eq!(config.args, ["--mode", "rpc"]);
        assert!(config.env.is_empty() && config.agent_dir.is_none());
        let with = "little_coder = \"lc\"\nlittle_coder_permission_mode = \"manual\"";
        let config = FileConfig::parse(with).unwrap().little_coder_config();
        assert_eq!(
            config.unwrap().env,
            [("LITTLE_CODER_PERMISSION_MODE".into(), "manual".into())]
        );
    }

    #[test]
    fn codex_is_on_only_when_its_program_is_named() {
        assert!(FileConfig::default().codex_config().is_none());
        let args_alone = FileConfig::parse("codex_args = [\"-c\", \"a=1\"]").unwrap();
        assert!(args_alone.codex_config().is_none());
        let on = FileConfig::parse("codex = \"/bin/codex\"").unwrap();
        let server = on.codex_config().unwrap();
        assert_eq!(server.program, "/bin/codex");
        assert_eq!(server.args, ["app-server"]);
        let with = FileConfig::parse("codex = \"codex\"\ncodex_args = [\"-c\", \"a=1\"]").unwrap();
        assert_eq!(
            with.codex_config().unwrap().args,
            ["app-server", "-c", "a=1"]
        );
    }

    #[test]
    fn the_usage_keys_parse_and_default_to_the_daemons_dir() {
        let home = Some(Path::new("/home/u"));
        let daemon = Some(PathBuf::from("/home/u/.local/state/claude-usage"));
        let none = FileConfig::default()
            .usage_config(home, daemon.clone())
            .unwrap();
        assert_eq!((none.dir, none.windows), (daemon.clone(), 4));
        let cfg = FileConfig::parse("usage_dir = \"~/u\"\nusage_windows = 2\n").unwrap();
        let usage = cfg.usage_config(home, daemon.clone()).unwrap();
        assert_eq!(
            (usage.dir, usage.windows),
            (Some(PathBuf::from("/home/u/u")), 2)
        );
        let relative = FileConfig::parse("usage_dir = \"u\"").unwrap();
        assert!(relative.usage_config(home, daemon).is_err());
    }

    #[test]
    fn the_locks_dir_defaults_and_expands_home() {
        let home = Some(Path::new("/home/u"));
        let default = PathBuf::from("/run/user/1/workflow-locks");
        let none = FileConfig::default()
            .locks_config(home, default.clone(), None)
            .unwrap();
        assert_eq!(none.dir, Some(default.clone()));
        let cfg = FileConfig::parse("locks_dir = \"~/l\"").unwrap();
        let locks = cfg.locks_config(home, default.clone(), None).unwrap();
        assert_eq!(locks.dir, Some(PathBuf::from("/home/u/l")));
        let relative = FileConfig::parse("locks_dir = \"l\"").unwrap();
        assert!(relative.locks_config(home, default, None).is_err());
    }

    #[test]
    fn write_atomic_sets_the_mode_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("a/b");
        ensure_private_dir(&state).unwrap();
        assert_eq!(
            std::fs::metadata(&state).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let file = state.join("f");
        write_atomic(&file, b"one", 0o600).unwrap();
        write_atomic(&file, b"two", 0o600).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read_dir(&state).unwrap().count(), 1);
    }
}
