//! The OAuth usage endpoint: reading the Claude Code token, fetching, and parsing the limits.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const USAGE_PATH: &str = "/api/oauth/usage";
const BETA_HEADER: &str = "oauth-2025-04-20";
const TIMEOUT: Duration = Duration::from_secs(20);

/// The OAuth access token from Claude Code's credentials file. Never refreshed or written back.
#[derive(Clone)]
pub struct Credentials {
    access_token: String,
    pub expires_at: Timestamp,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("access_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl Credentials {
    pub fn new(access_token: String, expires_at: Timestamp) -> Self {
        Self {
            access_token,
            expires_at,
        }
    }

    pub fn is_expired(&self, now: Timestamp) -> bool {
        now >= self.expires_at
    }

    /// Parses the contents of `.credentials.json`.
    pub fn parse(json: &str) -> Result<Self, ApiError> {
        #[derive(Deserialize)]
        struct File {
            #[serde(rename = "claudeAiOauth")]
            oauth: Option<OAuth>,
        }
        #[derive(Deserialize)]
        struct OAuth {
            #[serde(rename = "accessToken")]
            access_token: Option<String>,
            #[serde(rename = "expiresAt")]
            expires_at: Option<i64>,
        }

        let file: File = serde_json::from_str(json)
            .map_err(|e| ApiError::Credentials(format!("not valid JSON: {e}")))?;
        let oauth = file
            .oauth
            .ok_or_else(|| ApiError::Credentials("no claudeAiOauth entry".into()))?;
        let access_token = oauth
            .access_token
            .filter(|t| !t.is_empty())
            .ok_or_else(|| ApiError::Credentials("no accessToken".into()))?;
        let expires_ms = oauth
            .expires_at
            .ok_or_else(|| ApiError::Credentials("no expiresAt".into()))?;
        let expires_at = Timestamp::from_millisecond(expires_ms)
            .map_err(|e| ApiError::Credentials(format!("expiresAt out of range: {e}")))?;
        Ok(Self::new(access_token, expires_at))
    }

    pub fn read(path: &Path) -> Result<Self, ApiError> {
        let json = std::fs::read_to_string(path)
            .map_err(|e| ApiError::Credentials(format!("reading {}: {e}", path.display())))?;
        Self::parse(&json)
    }
}

/// `$CLAUDE_CONFIG_DIR/.credentials.json`, or `~/.claude/.credentials.json` when that isn't set.
pub fn default_credentials_path() -> Option<PathBuf> {
    let dir = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".claude"),
    };
    Some(dir.join(".credentials.json"))
}

#[derive(Debug)]
pub enum ApiError {
    /// The token's `expiresAt` has passed, or the server answered 401. The caller shows the last
    /// reading as stale until Claude Code refreshes the token.
    TokenExpired {
        expires_at: Option<Timestamp>,
    },
    /// The credentials file is missing or doesn't hold a token.
    Credentials(String),
    /// 429; `retry_after` comes from the `Retry-After` header when it holds seconds.
    RateLimited {
        retry_after: Option<Duration>,
    },
    /// Any other non-success status.
    Status {
        status: u16,
        body: String,
    },
    Transport(String),
    Parse(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TokenExpired {
                expires_at: Some(t),
            } => write!(f, "OAuth token expired at {t}"),
            Self::TokenExpired { expires_at: None } => {
                write!(f, "OAuth token rejected by the server (401)")
            }
            Self::Credentials(msg) => write!(f, "credentials: {msg}"),
            Self::RateLimited {
                retry_after: Some(d),
            } => write!(f, "rate limited, retry after {}s", d.as_secs()),
            Self::RateLimited { retry_after: None } => write!(f, "rate limited"),
            Self::Status { status, body } => write!(f, "HTTP {status}: {body}"),
            Self::Transport(msg) => write!(f, "request failed: {msg}"),
            Self::Parse(msg) => write!(f, "unexpected response: {msg}"),
        }
    }
}

impl std::error::Error for ApiError {}

/// One reading of the usage endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub fetched_at: Timestamp,
    pub limits: Vec<Limit>,
    pub breakdown: Option<Breakdown>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub kind: LimitKind,
    pub group: Option<String>,
    pub label: String,
    /// The model a scoped limit applies to, by display name.
    pub model: Option<String>,
    pub percent: f64,
    pub resets_at: Option<Timestamp>,
    /// Absent for limits built from the `five_hour`/`seven_day` fallback.
    pub severity: Option<Severity>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum LimitKind {
    Session,
    WeeklyAll,
    WeeklyScoped,
    Other(String),
}

impl From<String> for LimitKind {
    fn from(s: String) -> Self {
        match s.as_str() {
            // The session kind hasn't been seen live yet (the Max plan here has no five-hour window);
            // both names are guesses, backed by the group fallback in `limit_kind`.
            "session" | "five_hour" => Self::Session,
            "weekly_all" => Self::WeeklyAll,
            "weekly_scoped" => Self::WeeklyScoped,
            _ => Self::Other(s),
        }
    }
}

impl From<LimitKind> for String {
    fn from(k: LimitKind) -> Self {
        match k {
            LimitKind::Session => "session".into(),
            LimitKind::WeeklyAll => "weekly_all".into(),
            LimitKind::WeeklyScoped => "weekly_scoped".into(),
            LimitKind::Other(s) => s,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Severity {
    Normal,
    Warning,
    Critical,
    Other(String),
}

impl From<String> for Severity {
    fn from(s: String) -> Self {
        match s.as_str() {
            "normal" => Self::Normal,
            "warning" => Self::Warning,
            "critical" => Self::Critical,
            _ => Self::Other(s),
        }
    }
}

impl From<Severity> for String {
    fn from(s: Severity) -> Self {
        match s {
            Severity::Normal => "normal".into(),
            Severity::Warning => "warning".into(),
            Severity::Critical => "critical".into(),
            Severity::Other(s) => s,
        }
    }
}

/// `seven_day_breakdown`: the weekly usage split by surface (Claude Code, chat, cowork, other).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Breakdown {
    pub as_of: Option<Timestamp>,
    pub window_started_at: Option<Timestamp>,
    pub rows: Vec<BreakdownRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakdownRow {
    pub key: String,
    pub display_name: Option<String>,
    /// Share of this week's usage that came from this surface.
    pub percent: Option<f64>,
    /// This surface's usage as a percent of the weekly limit.
    pub percent_of_limit: Option<f64>,
}

impl Breakdown {
    pub fn row(&self, key: &str) -> Option<&BreakdownRow> {
        self.rows.iter().find(|r| r.key == key)
    }
}

/// One entry of `weekly_scoped_shares`: a scoped limit's usage as a percent of the weekly limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopedShare {
    pub kind: LimitKind,
    /// The scoped limit's model, by display name.
    pub model: Option<String>,
    /// The scoped model's usage this week, as a percent of the weekly limit.
    pub used_percent_of_weekly: Option<f64>,
    /// The scoped limit's size, as a percent of the weekly limit.
    pub allowance_percent_of_weekly: Option<f64>,
}

/// A parsed response: the snapshot and the scoped shares, which the store doesn't keep yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub snapshot: Snapshot,
    pub scoped_shares: Vec<ScopedShare>,
}

#[derive(Deserialize)]
struct RawResponse {
    five_hour: Option<RawWindow>,
    seven_day: Option<RawWindow>,
    limits: Option<Vec<RawLimit>>,
    seven_day_breakdown: Option<Breakdown>,
    weekly_scoped_shares: Option<Vec<RawShare>>,
}

#[derive(Deserialize)]
struct RawShare {
    /// Index into the response's `limits`.
    limit_index: Option<usize>,
    used_percent_of_weekly: Option<f64>,
    allowance_percent_of_weekly: Option<f64>,
}

#[derive(Deserialize)]
struct RawWindow {
    utilization: Option<f64>,
    resets_at: Option<Timestamp>,
}

#[derive(Deserialize)]
struct RawLimit {
    kind: LimitKind,
    group: Option<String>,
    percent: Option<f64>,
    severity: Option<Severity>,
    resets_at: Option<Timestamp>,
    scope: Option<RawScope>,
    #[serde(default)]
    is_active: Option<bool>,
}

#[derive(Deserialize)]
struct RawScope {
    model: Option<RawModel>,
}

#[derive(Deserialize)]
struct RawModel {
    display_name: Option<String>,
}

fn label(kind: &LimitKind, model: Option<&str>) -> String {
    match (kind, model) {
        (LimitKind::Session, _) => "Session (5h)".into(),
        (LimitKind::WeeklyAll, _) => "Weekly, all models".into(),
        (LimitKind::WeeklyScoped, Some(m)) => format!("Weekly, {m}"),
        (LimitKind::WeeklyScoped, None) => "Weekly, scoped".into(),
        (LimitKind::Other(k), Some(m)) => format!("{k} ({m})"),
        (LimitKind::Other(k), None) => k.clone(),
    }
}

/// Parses a usage response body. Uses `limits` when it has entries, and `five_hour`/`seven_day`
/// otherwise.
pub fn parse_snapshot(body: &str, fetched_at: Timestamp) -> Result<Snapshot, ApiError> {
    parse_response(body, fetched_at).map(|r| r.snapshot)
}

/// [`parse_snapshot`] with the `weekly_scoped_shares`.
pub fn parse_response(body: &str, fetched_at: Timestamp) -> Result<Response, ApiError> {
    let raw: RawResponse =
        serde_json::from_str(body).map_err(|e| ApiError::Parse(e.to_string()))?;

    let raw_limits: Vec<(LimitKind, Option<String>, RawLimit)> = raw
        .limits
        .unwrap_or_default()
        .into_iter()
        .map(|mut l| {
            let model = l
                .scope
                .take()
                .and_then(|s| s.model)
                .and_then(|m| m.display_name);
            (limit_kind(l.kind.clone(), l.group.as_deref()), model, l)
        })
        .collect();

    let scoped_shares = raw
        .weekly_scoped_shares
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| {
            let (kind, model, _) = raw_limits.get(s.limit_index?)?;
            Some(ScopedShare {
                kind: kind.clone(),
                model: model.clone(),
                used_percent_of_weekly: s.used_percent_of_weekly,
                allowance_percent_of_weekly: s.allowance_percent_of_weekly,
            })
        })
        .collect();

    let mut limits: Vec<Limit> = raw_limits
        .into_iter()
        .filter_map(|(kind, model, l)| {
            Some(Limit {
                label: label(&kind, model.as_deref()),
                kind,
                group: l.group,
                model,
                percent: l.percent?,
                resets_at: l.resets_at,
                severity: l.severity,
                active: l.is_active.unwrap_or(false),
            })
        })
        .collect();

    if limits.is_empty() {
        let windows = [
            (LimitKind::Session, "session", raw.five_hour),
            (LimitKind::WeeklyAll, "weekly", raw.seven_day),
        ];
        for (kind, group, window) in windows {
            let Some(RawWindow {
                utilization: Some(percent),
                resets_at,
            }) = window
            else {
                continue;
            };
            limits.push(Limit {
                label: label(&kind, None),
                kind,
                group: Some(group.into()),
                model: None,
                percent,
                resets_at,
                severity: None,
                active: false,
            });
        }
    }

    Ok(Response {
        snapshot: Snapshot {
            fetched_at,
            limits,
            breakdown: raw.seven_day_breakdown,
        },
        scoped_shares,
    })
}

/// The session limit's kind hasn't been seen live, so, as hamed-elfayome/Claude-Usage-Tracker does,
/// an unknown kind in a group other than `weekly` is taken as the session limit.
fn limit_kind(kind: LimitKind, group: Option<&str>) -> LimitKind {
    match (kind, group) {
        (LimitKind::Other(_), Some(g)) if g != "weekly" => LimitKind::Session,
        (kind, _) => kind,
    }
}

/// Fetches the usage from `base_url` (normally [`DEFAULT_BASE_URL`]). An expired token is reported
/// without a request.
pub fn fetch(base_url: &str, credentials: &Credentials) -> Result<Snapshot, ApiError> {
    fetch_response(base_url, credentials).map(|r| r.snapshot)
}

/// [`fetch`] with the `weekly_scoped_shares`.
pub fn fetch_response(base_url: &str, credentials: &Credentials) -> Result<Response, ApiError> {
    if credentials.is_expired(Timestamp::now()) {
        return Err(ApiError::TokenExpired {
            expires_at: Some(credentials.expires_at),
        });
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .build()
        .into();
    let url = format!("{}{USAGE_PATH}", base_url.trim_end_matches('/'));
    let mut response = agent
        .get(&url)
        .header(
            "Authorization",
            &format!("Bearer {}", credentials.access_token),
        )
        .header("anthropic-beta", BETA_HEADER)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| ApiError::Transport(e.to_string()))?;
    let fetched_at = Timestamp::now();

    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| ApiError::Transport(e.to_string()))?;

    match status {
        200..=299 => parse_response(&body, fetched_at),
        401 => Err(ApiError::TokenExpired { expires_at: None }),
        429 => Err(ApiError::RateLimited { retry_after }),
        _ => Err(ApiError::Status {
            status,
            body: body.chars().take(500).collect(),
        }),
    }
}
