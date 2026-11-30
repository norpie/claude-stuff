//! Publishing to an ntfy server with its JSON form (https://docs.ntfy.sh/publish/).

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const TIMEOUT: Duration = Duration::from_secs(15);

/// An ntfy access token. Its `Debug` output is redacted so it can't reach a log by accident.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    pub fn new(token: String) -> Self {
        Self(token)
    }

    /// The `Authorization` header's value, for a request someone else sends (a button).
    pub fn bearer(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub title: Option<String>,
    pub body: String,
    /// 1 (min) to 5 (max); ntfy treats a missing one as 3.
    pub priority: Option<u8>,
    pub tags: Vec<String>,
    pub click: Option<String>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Action {
    /// Opens a URL on the phone.
    View {
        label: String,
        url: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        clear: bool,
    },
    /// The phone sends an HTTP request itself, without opening anything.
    Http {
        label: String,
        url: String,
        /// ntfy's default is POST.
        #[serde(skip_serializing_if = "Option::is_none")]
        method: Option<String>,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        headers: BTreeMap<String, String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        clear: bool,
    },
}

#[derive(Serialize)]
struct Request<'a> {
    topic: &'a str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<u8>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    tags: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    click: Option<&'a str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    actions: &'a [Action],
}

/// What the server answered for a published message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    pub id: String,
    /// Unix seconds.
    pub time: i64,
    pub topic: String,
}

#[derive(Debug)]
pub enum NtfyError {
    InvalidPriority(u8),
    Unauthorized { status: u16 },
    Status { status: u16, body: String },
    Transport(String),
    Parse(String),
}

impl fmt::Display for NtfyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPriority(p) => write!(f, "priority {p} is outside 1-5"),
            Self::Unauthorized { status } => {
                write!(
                    f,
                    "ntfy refused access to the topic (HTTP {status}); check `token_file` and \
                     the token's permissions"
                )
            }
            Self::Status { status, body } => write!(f, "ntfy answered HTTP {status}: {body}"),
            Self::Transport(msg) => write!(f, "publishing failed: {msg}"),
            Self::Parse(msg) => write!(f, "unexpected answer from ntfy: {msg}"),
        }
    }
}

impl std::error::Error for NtfyError {}

/// Publishes `message` to `topic` on `server` (the server's base URL, as in the config).
pub fn publish(
    server: &str,
    topic: &str,
    token: Option<&Token>,
    message: &Message,
) -> Result<Published, NtfyError> {
    publish_with_timeout(server, topic, token, message, TIMEOUT)
}

/// [`publish`], giving up after `timeout`.
pub fn publish_with_timeout(
    server: &str,
    topic: &str,
    token: Option<&Token>,
    message: &Message,
    timeout: Duration,
) -> Result<Published, NtfyError> {
    if let Some(p) = message.priority
        && !(1..=5).contains(&p)
    {
        return Err(NtfyError::InvalidPriority(p));
    }
    let request = Request {
        topic,
        message: &message.body,
        title: message.title.as_deref(),
        priority: message.priority,
        tags: &message.tags,
        click: message.click.as_deref(),
        actions: &message.actions,
    };

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build()
        .into();
    let url = format!("{}/", server.trim_end_matches('/'));
    let mut builder = agent.post(&url);
    if let Some(Token(token)) = token {
        builder = builder.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = builder
        .send_json(&request)
        .map_err(|e| NtfyError::Transport(e.to_string()))?;

    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| NtfyError::Transport(e.to_string()))?;
    match status {
        200..=299 => serde_json::from_str(&body).map_err(|e| NtfyError::Parse(e.to_string())),
        401 | 403 => Err(NtfyError::Unauthorized { status }),
        _ => Err(NtfyError::Status {
            status,
            body: body.trim().chars().take(500).collect(),
        }),
    }
}

/// A message read back from a topic.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Received {
    pub id: String,
    /// Unix seconds.
    pub time: i64,
    pub topic: String,
    #[serde(default)]
    pub message: String,
}

/// The messages cached on `topics` since `since` (Unix seconds), without waiting for new ones.
pub fn poll(
    server: &str,
    topics: &[&str],
    token: Option<&Token>,
    since: i64,
    timeout: Duration,
) -> Result<Vec<Received>, NtfyError> {
    if topics.is_empty() {
        return Ok(Vec::new());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build()
        .into();
    let url = format!(
        "{}/{}/json?poll=1&since={since}",
        server.trim_end_matches('/'),
        topics.join(",")
    );
    let mut builder = agent.get(&url);
    if let Some(Token(token)) = token {
        builder = builder.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = builder
        .call()
        .map_err(|e| NtfyError::Transport(e.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| NtfyError::Transport(e.to_string()))?;
    match status {
        200..=299 => {}
        401 | 403 => return Err(NtfyError::Unauthorized { status }),
        _ => {
            return Err(NtfyError::Status {
                status,
                body: body.trim().chars().take(500).collect(),
            });
        }
    }
    let mut out = Vec::new();
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let event: serde_json::Value =
            serde_json::from_str(line).map_err(|e| NtfyError::Parse(e.to_string()))?;
        if event["event"] == "message" {
            out.push(serde_json::from_value(event).map_err(|e| NtfyError::Parse(e.to_string()))?);
        }
    }
    Ok(out)
}
