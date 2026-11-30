use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use serde::Serialize;

use claude_notify::config::{self, Config};
use claude_notify::ntfy::{self, Message, Published};
use claude_notify::reachability::{self, Reachability};

#[derive(Parser)]
#[command(
    about = "Sends notifications to the phone through ntfy",
    after_help = "Config: $XDG_CONFIG_HOME/claude-notify/config.toml, with `server` (the ntfy base \
                  URL), `topic` (default \"claude\"), `token_file` (optional, a file holding the \
                  access token) and `phone` (optional, the phone's Tailscale host name)."
)]
struct Cli {
    /// Config file [default: $XDG_CONFIG_HOME/claude-notify/config.toml].
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Publish a message, then print whether the phone is reachable.
    Send {
        #[arg(long)]
        title: Option<String>,
        /// 1 (min) to 5 (max).
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=5))]
        priority: Option<u8>,
        /// An ntfy tag or emoji short code; repeat for more.
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// URL to open when the notification is tapped.
        #[arg(long)]
        click: Option<String>,
        #[arg(long)]
        json: bool,
        body: String,
    },
    /// Print whether the phone is reachable over Tailscale.
    Reachable {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Serialize)]
struct ReachableOutput<'a> {
    phone: Option<&'a str>,
    reachability: &'a Reachability,
}

#[derive(Serialize)]
struct SendOutput<'a> {
    published: &'a Published,
    phone: Option<&'a str>,
    reachability: &'a Reachability,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let path = match cli.config {
        Some(p) => p,
        None => config::default_path()
            .context("neither XDG_CONFIG_HOME nor HOME is set; pass --config")?,
    };
    let config = Config::load(&path)?;
    let phone = config.phone.as_deref();

    match cli.command {
        Cmd::Send {
            title,
            priority,
            tags,
            click,
            json,
            body,
        } => {
            let message = Message {
                title,
                body,
                priority,
                tags,
                click,
                actions: Vec::new(),
            };
            let published = ntfy::publish(
                &config.server,
                &config.topic,
                config.token.as_ref(),
                &message,
            )?;
            let reachability = reachability::check(phone);
            if json {
                let out = SendOutput {
                    published: &published,
                    phone,
                    reachability: &reachability,
                };
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("sent {} to {}", published.id, published.topic);
                print_reachability(phone, &reachability);
            }
        }
        Cmd::Reachable { json } => {
            let reachability = reachability::check(phone);
            if json {
                let out = ReachableOutput {
                    phone,
                    reachability: &reachability,
                };
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                print_reachability(phone, &reachability);
            }
        }
    }
    Ok(())
}

fn print_reachability(phone: Option<&str>, reachability: &Reachability) {
    match phone {
        Some(name) => println!("phone {name}: {reachability}"),
        None => println!("phone: {reachability}"),
    }
}
