use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, anyhow};
use clap::{Parser, Subcommand};
use claude_hub::server::{
    Config, DEFAULT_LISTEN, DEFAULT_POLL_HOLD, default_machine, default_socket, serve,
};
use tokio::signal::unix::{SignalKind, signal};

#[derive(Parser)]
#[command(
    version,
    about = "Collects Claude Code sessions and serves them to clients"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the hub.
    Serve {
        /// Unix socket the mod talks to (default `$XDG_RUNTIME_DIR/claude-hub/mod.sock`).
        #[arg(long)]
        mod_socket: Option<PathBuf>,
        /// TCP address clients connect to.
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: SocketAddr,
        /// Machine name shown to clients (default: the host name).
        #[arg(long)]
        machine: Option<String>,
    },
    /// Print the board and then every event from a running hub.
    Watch {
        #[arg(long, default_value = "ws://127.0.0.1:47810/ws")]
        url: String,
        /// Print each message as received instead of formatted lines.
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Watch { url, json } => claude_hub::watch::run(&url, json).await,
        Command::Serve {
            mod_socket,
            listen,
            machine,
        } => {
            let socket = mod_socket
                .or_else(default_socket)
                .ok_or_else(|| anyhow!("XDG_RUNTIME_DIR is not set: pass --mod-socket"))?;
            let handle = serve(Config {
                socket,
                listen,
                machine: machine.unwrap_or_else(default_machine),
                poll_hold: DEFAULT_POLL_HOLD,
            })
            .await?;
            let mut term = signal(SignalKind::terminate()).context("can't watch SIGTERM")?;
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            handle.stop().await;
            Ok(())
        }
    }
}
