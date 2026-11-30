//! `config.toml`: the ntfy server, topic, access token and the phone's Tailscale name.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;

use crate::ntfy::Token;

pub const DEFAULT_TOPIC: &str = "claude";
pub const DEFAULT_LONG_TURN_SECS: u64 = 120;

#[derive(Debug, Clone)]
pub struct Config {
    pub server: String,
    pub topic: String,
    pub token: Option<Token>,
    /// The phone's Tailscale host name, matched against a peer's `HostName` or the first label of its
    /// `DNSName`, ignoring case.
    pub phone: Option<String>,
    /// A turn that ran at least this long sends "turn finished" when it ends.
    pub long_turn_secs: u64,
    pub hooks: Hooks,
}

/// Which hook events send anything (`[hooks]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hooks {
    pub notification: bool,
    pub stop: bool,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            notification: true,
            stop: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    server: Option<String>,
    topic: Option<String>,
    token_file: Option<PathBuf>,
    phone: Option<String>,
    long_turn_secs: Option<u64>,
    #[serde(default)]
    hooks: Hooks,
}

impl Config {
    /// Parses the file's contents. `path` names the file in errors, and a relative `token_file` is
    /// resolved against its directory.
    pub fn parse(text: &str, path: &Path) -> anyhow::Result<Self> {
        let file: File =
            toml::from_str(text).with_context(|| format!("config {}", path.display()))?;

        let server = match file.server.map(|s| s.trim().to_owned()) {
            Some(s) if !s.is_empty() => s,
            _ => bail!("config {}: `server` is not set", path.display()),
        };
        if !server.starts_with("http://") && !server.starts_with("https://") {
            bail!(
                "config {}: `server` must start with http:// or https://, got {server:?}",
                path.display()
            );
        }
        let topic = match file.topic {
            Some(t) if t.trim().is_empty() => {
                bail!("config {}: `topic` is empty", path.display())
            }
            Some(t) => t.trim().to_owned(),
            None => DEFAULT_TOPIC.to_owned(),
        };
        let token = match file.token_file {
            Some(token_file) => {
                let token_file = match path.parent() {
                    Some(dir) if token_file.is_relative() => dir.join(token_file),
                    _ => token_file,
                };
                Some(
                    read_token(&token_file)
                        .with_context(|| format!("config {}: `token_file`", path.display()))?,
                )
            }
            None => None,
        };
        let phone = file
            .phone
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty());

        Ok(Self {
            server,
            topic,
            token,
            phone,
            long_turn_secs: file.long_turn_secs.unwrap_or(DEFAULT_LONG_TURN_SECS),
            hooks: file.hooks,
        })
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "reading config {} (see `claude-notify --help`)",
                path.display()
            )
        })?;
        Self::parse(&text, path)
    }
}

fn read_token(path: &Path) -> anyhow::Result<Token> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let token = text.trim();
    if token.is_empty() {
        bail!("{} is empty", path.display());
    }
    Ok(Token::new(token.to_owned()))
}

/// `$XDG_CONFIG_HOME/claude-notify/config.toml`, or `~/.config/claude-notify/config.toml`.
pub fn default_path() -> Option<PathBuf> {
    let dir = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(dir.join("claude-notify").join("config.toml"))
}
