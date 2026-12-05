use std::path::PathBuf;

use clap::{Parser, Subcommand};
use claude_tui::{hubs, ui};
use tuidom_ui::App;

/// A terminal view of Claude Code sessions across paired hubs.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Directory holding the paired hubs' credentials.
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Pair with a hub from the payload `claude-hub pair` prints.
    Pair {
        payload: String,
        /// The name the hub lists this device under.
        #[arg(long)]
        name: Option<String>,
    },
    /// List the paired hubs.
    Hubs,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let dir = cli.dir.unwrap_or_else(hubs::default_dir);
    match cli.command {
        Some(Command::Pair { payload, name }) => {
            let _lock = hubs::lock_dir(&dir)?;
            let name = name.unwrap_or_else(hubs::default_device_name);
            let client = hubs::pair(&dir, &payload, &name).await?;
            println!("paired as {name} with {}", client.credentials().machine);
        }
        Some(Command::Hubs) => {
            let (credentials, errors) = hubs::load_credentials(&dir);
            for c in &credentials {
                println!("{}  {}  {}", c.machine, c.hub_id, c.addresses.join(", "));
            }
            for error in errors {
                eprintln!("{error}");
            }
            if credentials.is_empty() {
                println!("no hub paired");
            }
        }
        None => {
            let _lock = hubs::lock_dir(&dir)?;
            let (_, errors) = hubs::load_credentials(&dir);
            for error in errors {
                eprintln!("{error}");
            }
            App::new(move || ui::root(dir)).run().await?;
        }
    }
    Ok(())
}
