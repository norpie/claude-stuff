use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use std::time::Duration;

use claude_usage::api::{self, Credentials, Snapshot};
use claude_usage::{daemon, mcp, shared, store, waybar};
use jiff::tz::TimeZone;

#[derive(Parser)]
#[command(about = "Records Claude plan usage and predicts when each limit runs out")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch the current limits once and print them.
    Snapshot {
        /// Print the parsed snapshot as JSON.
        #[arg(long)]
        json: bool,
        /// Credentials file to read the OAuth token from.
        #[arg(long)]
        credentials: Option<PathBuf>,
        #[arg(long, default_value = api::DEFAULT_BASE_URL)]
        base_url: String,
    },
    /// Poll the usage endpoint, record every reading and keep state.json current.
    Daemon {
        /// Directory for usage.db and state.json [default: $XDG_STATE_HOME/claude-usage, or
        /// ~/.local/state/claude-usage].
        #[arg(long)]
        state_dir: Option<PathBuf>,
        /// Seconds between polls.
        #[arg(long, default_value_t = daemon::DEFAULT_INTERVAL.as_secs())]
        interval: u64,
        /// Credentials file to read the OAuth token from; re-read before each poll.
        #[arg(long)]
        credentials: Option<PathBuf>,
        #[arg(long, default_value = api::DEFAULT_BASE_URL)]
        base_url: String,
        /// Claude Code's JSONL logs, ingested on every poll [default: $CLAUDE_CONFIG_DIR/projects,
        /// or ~/.claude/projects].
        #[arg(long)]
        projects_dir: Option<PathBuf>,
        /// A directory synced between machines: this host's buckets and readings are written to
        /// <dir>/<host>/ and the other hosts' are read from their folders. Without it the daemon
        /// works from this machine alone.
        #[arg(long)]
        shared_dir: Option<PathBuf>,
        /// This machine's folder name in the shared dir [default: the hostname].
        #[arg(long)]
        host: Option<String>,
    },
    /// Print one line of waybar custom-module JSON from the daemon's state.json.
    Waybar {
        /// Directory with state.json [default: as for `daemon`].
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Serve usage to Claude Code sessions as an MCP server over stdio, from the daemon's
    /// state.json and usage.db and from the JSONL logs (read only; the usage endpoint is never
    /// called).
    Mcp {
        /// Directory with state.json and usage.db [default: as for `daemon`].
        #[arg(long)]
        state_dir: Option<PathBuf>,
        /// Claude Code's JSONL logs, for counting the active agents [default: as for `daemon`].
        #[arg(long)]
        projects_dir: Option<PathBuf>,
    },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Snapshot {
            json,
            credentials,
            base_url,
        } => snapshot(json, credentials, &base_url),
        Command::Daemon {
            state_dir,
            interval,
            credentials,
            base_url,
            projects_dir,
            shared_dir,
            host,
        } => {
            anyhow::ensure!(interval > 0, "--interval must be at least 1 second");
            let shared = match shared_dir.filter(|d| !d.as_os_str().is_empty()) {
                Some(dir) => {
                    let host = match host {
                        Some(h) => h,
                        None => shared::hostname()?,
                    };
                    shared::check_host(&host)?;
                    Some((dir, host))
                }
                None => None,
            };
            daemon::run(daemon::Config {
                state_dir: state_dir
                    .or_else(store::default_state_dir)
                    .context("no state dir: neither XDG_STATE_HOME nor HOME is set")?,
                credentials_path: credentials_path(credentials)?,
                base_url,
                interval: Duration::from_secs(interval),
                projects_dir: projects_dir
                    .or_else(daemon::default_projects_dir)
                    .context("no projects dir: neither CLAUDE_CONFIG_DIR nor HOME is set")?,
                shared,
            })
        }
        Command::Waybar { state_dir } => {
            let state = state_dir
                .or_else(store::default_state_dir)
                .ok_or_else(|| "no state dir: neither XDG_STATE_HOME nor HOME is set".to_string())
                .and_then(|dir| waybar::read(&dir.join("state.json")));
            let output = waybar::render(
                state.as_ref().map_err(String::as_str),
                jiff::Timestamp::now(),
                &TimeZone::system(),
            );
            println!("{}", serde_json::to_string(&output)?);
            Ok(())
        }
        Command::Mcp {
            state_dir,
            projects_dir,
        } => {
            let dir = state_dir
                .or_else(store::default_state_dir)
                .context("no state dir: neither XDG_STATE_HOME nor HOME is set")?;
            let mut usage = mcp::Usage::new(dir);
            if let Some(projects) = projects_dir.or_else(daemon::default_projects_dir) {
                usage = usage.with_projects(projects);
            }
            mcp::serve(usage)
        }
    }
}

fn credentials_path(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    given
        .or_else(api::default_credentials_path)
        .context("no credentials path: HOME is not set")
}

fn snapshot(json: bool, credentials: Option<PathBuf>, base_url: &str) -> anyhow::Result<()> {
    let credentials = Credentials::read(&credentials_path(credentials)?)?;
    let snapshot = api::fetch(base_url, &credentials)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&snapshot)?);
    } else {
        print_snapshot(&snapshot);
    }
    Ok(())
}

fn local(t: jiff::Timestamp) -> String {
    t.to_zoned(TimeZone::system())
        .strftime("%a %Y-%m-%d %H:%M %Z")
        .to_string()
}

fn print_snapshot(s: &Snapshot) {
    println!("fetched {}", local(s.fetched_at));
    if s.limits.is_empty() {
        println!("no limits in the response");
    }
    let width = s.limits.iter().map(|l| l.label.len()).max().unwrap_or(0);
    for l in &s.limits {
        let resets = l
            .resets_at
            .map(|t| format!("resets {}", local(t)))
            .unwrap_or_else(|| "no reset time".into());
        let severity = l
            .severity
            .clone()
            .map(|s| format!(" [{}]", String::from(s)))
            .unwrap_or_default();
        let active = if l.active { " active" } else { "" };
        println!(
            "{:width$}  {:>6}  {resets}{severity}{active}",
            l.label,
            waybar::pct(l.percent)
        );
    }
    if let Some(b) = &s.breakdown {
        let since = b
            .window_started_at
            .map(|t| format!(" since {}", local(t)))
            .unwrap_or_default();
        println!("breakdown{since}:");
        for r in &b.rows {
            let name = r.display_name.as_deref().unwrap_or(&r.key);
            let pct = |v: Option<f64>| v.map(waybar::pct).unwrap_or_else(|| "-".into());
            println!(
                "  {name:12} {:>6} of usage, {:>6} of limit",
                pct(r.percent),
                pct(r.percent_of_limit)
            );
        }
    }
}
