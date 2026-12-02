//! Prints the usage window's data ([`claude_usage::view`]) as JSON, for working on the window's
//! design outside the app: `view_export [state dir] [windows]`.

use std::path::PathBuf;

use claude_usage::store::default_state_dir;
use claude_usage::view;
use jiff::Timestamp;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = match args.next() {
        Some(d) => PathBuf::from(d),
        None => default_state_dir().ok_or_else(|| anyhow::anyhow!("no state dir"))?,
    };
    let windows = args.next().map(|w| w.parse()).transpose()?.unwrap_or(4);
    let v = view::load(&dir, windows, Timestamp::now())?;
    println!("{}", serde_json::to_string(&v)?);
    Ok(())
}
