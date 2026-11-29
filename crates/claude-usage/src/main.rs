use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use claude_usage::api::{self, Credentials, Snapshot};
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
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Snapshot {
            json,
            credentials,
            base_url,
        } => snapshot(json, credentials, &base_url),
    }
}

fn snapshot(json: bool, credentials: Option<PathBuf>, base_url: &str) -> anyhow::Result<()> {
    let path = credentials
        .or_else(api::default_credentials_path)
        .context("no credentials path: HOME is not set")?;
    let credentials = Credentials::read(&path)?;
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
            "{:width$}  {:>3}%  {resets}{severity}{active}",
            l.label, l.percent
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
            let pct = |v: Option<f64>| v.map(|v| format!("{v}%")).unwrap_or_else(|| "-".into());
            println!(
                "  {name:12} {:>5} of usage, {:>5} of limit",
                pct(r.percent),
                pct(r.percent_of_limit)
            );
        }
    }
}
