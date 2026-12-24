use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, anyhow, bail};
use clap::{Parser, Subcommand};
use claude_hub::pairing::Pairing;
use claude_hub::server::backend::Backend;
use claude_hub::server::backend::codex::Codex;
use claude_hub::server::backend::little_coder::LittleCoder;
use claude_hub::server::config::{FileConfig, default_config_path, default_state_dir};
use claude_hub::server::peers::PeersConfig;
use claude_hub::server::start::{default_user_agents, under_systemd};
use claude_hub::server::{
    Config, DEFAULT_FIRST_MESSAGE_TIMEOUT, DEFAULT_LISTEN, DEFAULT_PAIR_TTL, DEFAULT_POLL_HOLD,
    DEFAULT_REFUSE_DELAY, DEFAULT_TELL_AFTER, Options, ctl, default_machine, default_projects_dir,
    default_socket, now_ms, serve_with_peers,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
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
    /// Make a one-time pairing code and show it as a QR code and as text.
    Pair {
        /// The running hub's local socket (default `$XDG_RUNTIME_DIR/claude-hub/mod.sock`).
        #[arg(long)]
        mod_socket: Option<PathBuf>,
        /// Seconds the code stays valid (default: the hub's, 300).
        #[arg(long)]
        ttl: Option<u64>,
        /// The code is for another machine's hub, which can then exchange orchestrator messages
        /// with this one and nothing else.
        #[arg(long)]
        peer: bool,
    },
    /// List paired devices, or revoke one.
    Clients {
        #[arg(long)]
        mod_socket: Option<PathBuf>,
        #[command(subcommand)]
        action: Option<ClientsAction>,
    },
    /// The other machines whose orchestrators this one can reach.
    Peer {
        #[arg(long)]
        mod_socket: Option<PathBuf>,
        #[command(subcommand)]
        action: PeerCommand,
    },
    /// Print the board and then every event from a hub it is paired with.
    Watch {
        /// The payload `claude-hub pair` printed; pairs and saves the credentials.
        #[arg(long)]
        pair: Option<String>,
        /// Where the credentials are kept (default `$XDG_STATE_HOME/claude-hub/watch.json`).
        #[arg(long)]
        credentials: Option<PathBuf>,
        /// The device name when pairing (default `watch@<host>`).
        #[arg(long)]
        name: Option<String>,
        /// Print each message as received instead of formatted lines.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PeerCommand {
    /// Pair with another machine's hub, listed in `peers`, with what its `pair --peer` printed.
    Add { payload: String },
    /// Every peer and whether it is connected.
    List,
}

#[derive(Subcommand)]
enum ClientsAction {
    /// Remove a device and close its connections. Takes its id, a unique id prefix or its name.
    Revoke { device: String },
}

fn local_socket(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    given
        .or_else(default_socket)
        .ok_or_else(|| anyhow!("XDG_RUNTIME_DIR is not set: pass --mod-socket"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Pair {
            mod_socket,
            ttl,
            peer,
        } => {
            let reply = ctl::pair(&local_socket(mod_socket)?, ttl, peer).await?;
            let pairing = Pairing::parse(&reply.payload)?;
            // A hub from before peers ignores the flag and makes a client's code.
            if peer && !pairing.peer {
                bail!("the running hub doesn't know peers: restart it and try again");
            }
            println!("{}", ctl::qr_text(&reply.payload)?);
            println!("{}", reply.payload);
            println!("addresses:");
            for address in &pairing.addresses {
                println!("  {address}");
            }
            let left = reply.expires_ms.saturating_sub(now_ms()) / 1000;
            let expires = Timestamp::from_millisecond(reply.expires_ms as i64)?
                .to_zoned(TimeZone::system())
                .strftime("%H:%M:%S");
            println!("valid once, until {expires} ({left} s)");
            Ok(())
        }
        Command::Clients { mod_socket, action } => {
            let socket = local_socket(mod_socket)?;
            let rows = ctl::clients(&socket).await?;
            match action {
                None => {
                    for line in ctl::clients_table(&rows, &TimeZone::system()) {
                        println!("{line}");
                    }
                }
                Some(ClientsAction::Revoke { device }) => {
                    let row = ctl::find_client(&rows, &device)?;
                    if !ctl::revoke(&socket, &row.id).await? {
                        bail!("{} was already gone", row.name);
                    }
                    println!("revoked {} ({})", row.name, row.id);
                }
            }
            Ok(())
        }
        Command::Peer { mod_socket, action } => {
            let socket = local_socket(mod_socket)?;
            match action {
                PeerCommand::Add { payload } => {
                    println!("added {}", ctl::peer_add(&socket, &payload).await?);
                }
                PeerCommand::List => {
                    for line in ctl::peers_lines(&ctl::peers(&socket).await?) {
                        println!("{line}");
                    }
                }
            }
            Ok(())
        }
        Command::Watch {
            pair,
            credentials,
            name,
            json,
        } => {
            let credentials = credentials
                .or_else(|| default_state_dir().map(|d| d.join("watch.json")))
                .ok_or_else(|| anyhow!("HOME is not set: pass --credentials"))?;
            claude_hub::watch::run(claude_hub::watch::Options {
                pair,
                credentials,
                name: name.unwrap_or_else(|| format!("watch@{}", default_machine())),
                json,
            })
            .await
        }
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
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let mut start = file.start_config(home.as_deref())?;
            start.user_agents = default_user_agents();
            start.sessions_dir = claude_hub::server::locks::default_sessions_dir();
            start.server_scope = under_systemd();
            let mut backends: Vec<Arc<dyn Backend>> = Vec::new();
            if let Some(codex) = file.codex_config() {
                backends.push(Arc::new(Codex::new(codex)));
            }
            if let Some(config) = file.little_coder_config() {
                backends.push(Arc::new(LittleCoder::new(config)));
            }
            let usage =
                file.usage_config(home.as_deref(), claude_usage::store::default_state_dir())?;
            let locks = file.locks_config(
                home.as_deref(),
                claude_hub::server::locks::default_dir(),
                claude_hub::server::locks::default_sessions_dir(),
            )?;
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
            let socket = local_socket(mod_socket)?;
            let handle = serve_with_peers(
                Config {
                    socket,
                    listen,
                    machine: machine.or(file.machine).unwrap_or_else(default_machine),
                    poll_hold: DEFAULT_POLL_HOLD,
                    state_dir,
                    addresses,
                    pair_ttl: DEFAULT_PAIR_TTL,
                    refuse_delay: DEFAULT_REFUSE_DELAY,
                    first_message_timeout: DEFAULT_FIRST_MESSAGE_TIMEOUT,
                    tell_after: DEFAULT_TELL_AFTER,
                },
                Options {
                    projects_dir: default_projects_dir(),
                    start,
                    usage,
                    locks,
                    images_dir: None,
                    backends,
                },
                PeersConfig {
                    names: file.peers,
                    ..PeersConfig::default()
                },
            )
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
