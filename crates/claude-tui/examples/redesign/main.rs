//! A prototype of the redesigned terminal client, on canned data. It reads nothing from the
//! machine and connects to no hub: `nix develop -c cargo run -p claude-tui --example redesign`.
//! The design is `docs/tui-design.md`.

// Later steps use what the first leaves unused.
#![allow(dead_code)]

mod data;
mod keys;
mod overlays;
mod palette;
mod question;
mod shell;
mod style;
mod views;

use tuidom_ui::App;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    App::new(|| shell::root(data::demo()))
        .copy_on_select(true)
        .run()
        .await?;
    Ok(())
}
