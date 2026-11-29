use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Records Claude plan usage and predicts when each limit runs out")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch the current limits once and print them.
    Snapshot,
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Snapshot => anyhow::bail!("not implemented yet"),
    }
}
