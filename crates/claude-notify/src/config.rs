//! `config.toml`: the ntfy server, topic, access token and the phone's Tailscale name.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;

use crate::ntfy::Token;

pub const DEFAULT_TOPIC: &str = "claude";
pub const DEFAULT_LONG_TURN_SECS: u64 = 120;
pub const DEFAULT_REPLY_TOPIC_PREFIX: &str = "claude-reply-";

#[derive(Debug, Clone)]
pub struct Config {
    pub server: String,
    pub topic: String,
    /// Reads the reply topics as well as publishing.
    pub token: Option<Token>,
    /// What a question's buttons carry: it only needs to publish to the reply topics.
    pub reply_token: Option<Token>,
    /// A question's answer comes back on this prefix followed by the question's id.
    pub reply_topic_prefix: String,
    /// The phone's Tailscale host name, matched against a peer's `HostName` or the first label of its
    /// `DNSName`, ignoring case.
    pub phone: Option<String>,
    /// A turn that ran at least this long sends "turn finished" when it ends.
    pub long_turn_secs: u64,
    /// Notifications about a session open it in the phone app (`claude-app://session/<id>`).
    pub app_links: bool,
    pub hooks: Hooks,
}

/// Which hook events send anything (`[hooks]`). Both are off unless set: the phone only gets what
/// Claude chooses to send through the MCP tools.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hooks {
    /// Needs a `Notification` hook running `claude-notify hook`, which `install` doesn't add.
    pub notification: bool,
    pub stop: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    server: Option<String>,
    topic: Option<String>,
    token_file: Option<PathBuf>,
    reply_token_file: Option<PathBuf>,
    reply_topic_prefix: Option<String>,
    phone: Option<String>,
    long_turn_secs: Option<u64>,
    app_links: Option<bool>,
    #[serde(default)]
    hooks: Hooks,
}

impl Config {
    /// The link that opens `session` in the phone app, the notification's click. None when links
    /// are off or the id isn't a plain one (Claude Code's are UUIDs).
    pub fn app_link(&self, session: Option<&str>) -> Option<String> {
        let session = session?.trim();
        let plain = !session.is_empty()
            && session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        (self.app_links && plain).then(|| format!("claude-app://session/{session}"))
    }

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
        let token = load_token(file.token_file, path, "token_file")?;
        let reply_token = load_token(file.reply_token_file, path, "reply_token_file")?;
        let reply_topic_prefix = match file.reply_topic_prefix {
            Some(p) if p.trim().is_empty() => {
                bail!("config {}: `reply_topic_prefix` is empty", path.display())
            }
            Some(p) => p.trim().to_owned(),
            None => DEFAULT_REPLY_TOPIC_PREFIX.to_owned(),
        };
        let phone = file
            .phone
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty());

        Ok(Self {
            server,
            topic,
            token,
            reply_token,
            reply_topic_prefix,
            phone,
            long_turn_secs: file.long_turn_secs.unwrap_or(DEFAULT_LONG_TURN_SECS),
            app_links: file.app_links.unwrap_or(true),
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

/// Reads the token `key` names; a relative path is resolved against the config's directory.
fn load_token(file: Option<PathBuf>, config: &Path, key: &str) -> anyhow::Result<Option<Token>> {
    let Some(file) = file else {
        return Ok(None);
    };
    let file = match config.parent() {
        Some(dir) if file.is_relative() => dir.join(file),
        _ => file,
    };
    read_token(&file)
        .map(Some)
        .with_context(|| format!("config {}: `{key}`", config.display()))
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
