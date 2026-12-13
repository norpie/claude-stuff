//! A prototype of the redesigned terminal client, on canned data. It reads nothing from the
//! machine and connects to no hub: `nix develop -c cargo run -p claude-tui --example redesign`.
//! With `-- --render <dir>` it writes text renders of its screens instead.
//! The design is `docs/tui-design.md`.

// Later steps use what the first leaves unused.
#![allow(dead_code)]

mod data;
mod keys;
mod overlays;
mod palette;
mod question;
mod render;
mod shell;
mod style;
mod views;

use tuidom_ui::App;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--render", dir] => return render::render_all(std::path::Path::new(dir)),
        ["--render-one", case, width, height, file] => {
            return render::render_one(
                case,
                width.parse()?,
                height.parse()?,
                std::path::Path::new(file),
            );
        }
        _ => {}
    }
    App::new(|| shell::root(data::demo()))
        .copy_on_select(true)
        .run()
        .await?;
    Ok(())
}
