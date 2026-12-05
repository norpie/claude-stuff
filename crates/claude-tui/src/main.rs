use std::path::PathBuf;

use clap::Parser;

/// A terminal view of Claude Code sessions across paired hubs.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Directory holding the paired hubs' credentials.
    #[arg(long)]
    dir: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let _cli = Cli::parse();
    Ok(())
}
