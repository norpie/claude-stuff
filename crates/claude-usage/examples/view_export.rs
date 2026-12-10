//! Prints the usage window's data ([`claude_usage::view`]) as JSON, for working on the window's
//! design outside the app: `view_export [state dir] [windows] [--refit]`.
//!
//! `--refit` recomputes the state's forecasts, factors, resets and elsewhere series from the
//! store (for a `state.json` written by an older daemon). It opens the store read-write, so point
//! it at a copy of the state dir, never the live one.

use std::path::PathBuf;

use claude_usage::daemon::{self, STATE_FILE};
use claude_usage::predict::LIMIT_CACHE_READ;
use claude_usage::store::{DB_FILE, Store, default_state_dir};
use claude_usage::view;
use jiff::Timestamp;

fn main() -> anyhow::Result<()> {
    let mut refit = false;
    let mut args = Vec::new();
    for a in std::env::args().skip(1) {
        if a == "--refit" {
            refit = true;
        } else {
            args.push(a);
        }
    }
    let mut args = args.into_iter();
    let dir = match args.next() {
        Some(d) => PathBuf::from(d),
        None => default_state_dir().ok_or_else(|| anyhow::anyhow!("no state dir"))?,
    };
    let windows = args.next().map(|w| w.parse()).transpose()?.unwrap_or(4);
    let now = Timestamp::now();
    let v = if refit {
        let mut state = daemon::read_state(&dir.join(STATE_FILE))?;
        let store = Store::open(&dir.join(DB_FILE))?;
        if let Some(latest) = state.snapshot.clone() {
            let mut warnings = Vec::new();
            let fresh = daemon::forecast_from_store(&store, &latest, now, &mut warnings);
            for w in &warnings {
                eprintln!("{w}");
            }
            state.forecasts = fresh.forecasts;
            state.factors = fresh.factors;
            state.cache_read_weight = Some(LIMIT_CACHE_READ);
            state.resets = fresh.resets;
            state.elsewhere = fresh.elsewhere;
        }
        view::build(state, &store, windows, now)?
    } else {
        view::load(&dir, windows, now)?
    };
    println!("{}", serde_json::to_string(&v)?);
    Ok(())
}
