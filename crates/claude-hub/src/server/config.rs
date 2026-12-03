//! The config file, the default paths and the small file helpers for the state directory.

use std::ffi::OsString;
use std::io::Write as _;
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Deserialize;

/// `config.toml`; every key is optional and a flag overrides it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileConfig {
    pub listen: Option<SocketAddr>,
    pub machine: Option<String>,
    /// What clients should try, in order: `host`, `host:port` or an IP address.
    pub addresses: Vec<String>,
    pub state_dir: Option<PathBuf>,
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
        assert!(FileConfig::parse("lisen = 1").is_err());

        let dir = tempfile::tempdir().unwrap();
        let missing = FileConfig::load(&dir.path().join("none.toml")).unwrap();
        assert_eq!(missing, FileConfig::default());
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
