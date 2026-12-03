use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, anyhow};
use clap::{Parser, Subcommand};
use claude_hub::server::config::{FileConfig, default_config_path, default_state_dir};
use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_LISTEN, DEFAULT_PAIR_TTL, DEFAULT_POLL_HOLD,
    DEFAULT_REFUSE_DELAY, default_machine, default_socket, serve,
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
        /// TCP address clients connect to over TLS (default 0.0.0.0:47810).
        #[arg(long)]
        listen: Option<SocketAddr>,
        /// Where the hub keeps its id, certificate and client list (default
        /// `$XDG_STATE_HOME/claude-hub`).
        #[arg(long)]
        state_dir: Option<PathBuf>,
        /// An address to put in the pairing payload, `host` or `host:port`; repeat for several, in
        /// order. Without any, LAN and Tailscale addresses are detected.
        #[arg(long = "address")]
        addresses: Vec<String>,
        /// Config file (default `$XDG_CONFIG_HOME/claude-hub/config.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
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
            state_dir,
            addresses,
            config,
            machine,
        } => {
            let file = match config.or_else(default_config_path) {
                Some(path) => FileConfig::load(&path)?,
                None => FileConfig::default(),
            };
            let state_dir = state_dir
                .or(file.state_dir)
                .or_else(default_state_dir)
                .ok_or_else(|| anyhow!("HOME is not set: pass --state-dir"))?;
            let listen = match listen.or(file.listen) {
                Some(listen) => listen,
                None => DEFAULT_LISTEN.parse()?,
            };
            let addresses = if addresses.is_empty() {
                file.addresses
            } else {
                addresses
            };
            let socket = mod_socket
                .or_else(default_socket)
                .ok_or_else(|| anyhow!("XDG_RUNTIME_DIR is not set: pass --mod-socket"))?;
            let handle = serve(Config {
                socket,
                listen,
                machine: machine.or(file.machine).unwrap_or_else(default_machine),
                poll_hold: DEFAULT_POLL_HOLD,
                state_dir,
                addresses,
                pair_ttl: DEFAULT_PAIR_TTL,
                refuse_delay: DEFAULT_REFUSE_DELAY,
                first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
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
