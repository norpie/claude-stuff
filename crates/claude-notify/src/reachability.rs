//! Whether the phone is reachable, from its peer entry in `tailscale status --json`.
//!
//! This says whether the phone's Tailscale is connected, not whether the ntfy app is running.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Reachability {
    Online,
    /// `last_seen` is absent when Tailscale reports none.
    Offline {
        last_seen: Option<Timestamp>,
    },
    Unknown {
        reason: String,
    },
}

impl Reachability {
    fn unknown(reason: impl Into<String>) -> Self {
        Self::Unknown {
            reason: reason.into(),
        }
    }
}

impl fmt::Display for Reachability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Online => f.write_str("online"),
            Self::Offline { last_seen: None } => f.write_str("offline"),
            Self::Offline { last_seen: Some(t) } => {
                let local = t.to_zoned(TimeZone::system());
                write!(
                    f,
                    "offline, last seen {} ({} ago)",
                    local.strftime("%Y-%m-%d %H:%M"),
                    ago(Timestamp::now().duration_since(*t))
                )
            }
            Self::Unknown { reason } => write!(f, "unknown ({reason})"),
        }
    }
}

fn ago(d: jiff::SignedDuration) -> String {
    let minutes = d.as_secs().max(0) / 60;
    match minutes {
        0..60 => format!("{minutes}m"),
        60..2880 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

#[derive(Deserialize)]
struct Status {
    #[serde(rename = "BackendState")]
    backend_state: Option<String>,
    #[serde(rename = "Peer")]
    peer: Option<HashMap<String, Peer>>,
}

#[derive(Deserialize)]
struct Peer {
    #[serde(rename = "HostName", default)]
    host_name: String,
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "Online", default)]
    online: bool,
    #[serde(rename = "LastSeen")]
    last_seen: Option<String>,
}

impl Peer {
    fn is(&self, phone: &str) -> bool {
        self.host_name.eq_ignore_ascii_case(phone)
            || self
                .dns_name
                .split('.')
                .next()
                .is_some_and(|label| label.eq_ignore_ascii_case(phone))
    }

    /// Tailscale writes the zero time (year 1) when it has no last-seen time.
    fn last_seen(&self) -> Option<Timestamp> {
        let t: Timestamp = self.last_seen.as_deref()?.parse().ok()?;
        (t > Timestamp::UNIX_EPOCH).then_some(t)
    }
}

/// Reads the phone's state from the output of `tailscale status --json`.
pub fn from_status_json(json: &str, phone: &str) -> Reachability {
    let status: Status = match serde_json::from_str(json) {
        Ok(s) => s,
        Err(e) => return Reachability::unknown(format!("tailscale status not understood: {e}")),
    };
    if let Some(state) = status.backend_state.as_deref()
        && state != "Running"
    {
        return Reachability::unknown(format!("tailscale is {state}"));
    }
    let peers = status.peer.unwrap_or_default();
    let mut matches: Vec<&Peer> = peers.values().filter(|p| p.is(phone)).collect();
    // Should two peers share the name (a reinstalled phone), the online or most recently seen one counts.
    matches.sort_by_key(|p| (p.online, p.last_seen()));
    match matches.last() {
        None => Reachability::unknown(format!("no tailscale peer named {phone}")),
        Some(p) if p.online => Reachability::Online,
        Some(p) => Reachability::Offline {
            last_seen: p.last_seen(),
        },
    }
}

/// Runs `tailscale status --json` and reads the phone's state from it.
pub fn check(phone: Option<&str>) -> Reachability {
    let Some(phone) = phone else {
        return Reachability::unknown("no phone configured");
    };
    match run_tailscale_status() {
        Ok(json) => from_status_json(&json, phone),
        Err(reason) => Reachability::Unknown { reason },
    }
}

fn run_tailscale_status() -> Result<String, String> {
    let mut child = Command::new("tailscale")
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("running tailscale: {e}"))?;

    // Read on a thread: the output can be larger than the pipe buffer, and the child blocks until it
    // is drained.
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        stdout.read_to_string(&mut out).map(|_| out)
    });

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "tailscale status took longer than {}s",
                    TIMEOUT.as_secs()
                ));
            }
            Err(e) => return Err(format!("waiting for tailscale: {e}")),
        }
    };
    let out = reader
        .join()
        .map_err(|_| "reading tailscale output failed".to_owned())?
        .map_err(|e| format!("reading tailscale output: {e}"))?;
    if !status.success() {
        return Err(format!("tailscale status failed ({status})"));
    }
    Ok(out)
}
