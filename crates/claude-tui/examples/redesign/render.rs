//! Text renders of the prototype: `--render <dir>` runs every case at both sizes, each in a
//! child process (the prototype's statics allow one instance per process), and writes the
//! screens as files.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, bail};
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

use crate::{data, shell};

/// Each case's keys, in order. A single character is that key; `text:` types the rest; `ctrl:x`
/// is control-x; the others are named keys.
pub const CASES: &[(&str, &[&str])] = &[
    ("home", &["]", "]"]),
    ("home-running", &[]),
    ("card-single", &["a", "a"]),
    ("card-multi", &["a", "1", "1", "3"]),
    ("card-other", &["a", "4", "text:my own"]),
    ("card-submit", &["a", "1", "1", "3", "Enter"]),
    ("palette", &["ctrl:p"]),
    ("palette-query", &["ctrl:p", "text:lo"]),
    ("drawer-questions", &["A"]),
    ("drawer-review", &["R", "Down", "Enter"]),
    ("drawer-notifications", &["N"]),
    ("start-hub", &["n"]),
    ("start-folders", &["n", "Enter"]),
    ("start-form", &["n", "Enter", "Enter"]),
    ("confirm-end", &["E"]),
    ("git-log", &["L"]),
    ("git-diff", &["L", "Enter", "Enter"]),
    ("usage", &["U"]),
    ("projects", &["P"]),
    ("hubs", &["H"]),
    ("locks", &["K"]),
    ("keys", &["?"]),
];

/// Width and height of the two sizes.
const SIZES: [(u16, u16); 2] = [(80, 30), (160, 40)];

fn press(h: &mut Harness, token: &str) -> anyhow::Result<()> {
    if let Some(text) = token.strip_prefix("text:") {
        for c in text.chars() {
            h.press(KeyCode::Char(c));
        }
        return Ok(());
    }
    if let Some(c) = token.strip_prefix("ctrl:") {
        let c = c.chars().next().context("empty ctrl key")?;
        h.press_with(KeyCode::Char(c), KeyModifiers::CONTROL);
        return Ok(());
    }
    let code = match token {
        "Enter" => KeyCode::Enter,
        "Esc" => KeyCode::Esc,
        "Tab" => KeyCode::Tab,
        "Down" => KeyCode::Down,
        "Up" => KeyCode::Up,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        t if t.chars().count() == 1 => KeyCode::Char(t.chars().next().unwrap_or(' ')),
        t => bail!("unknown key {t}"),
    };
    h.press(code);
    Ok(())
}

/// Runs one case in this process and writes its screen to `file`.
pub fn render_one(case: &str, width: u16, height: u16, file: &Path) -> anyhow::Result<()> {
    let keys = CASES
        .iter()
        .find(|(name, _)| *name == case)
        .map(|(_, keys)| *keys)
        .with_context(|| format!("no case {case}"))?;
    let mut h = Harness::new(width, height, || shell::root(data::demo()));
    h.advance(Duration::from_millis(400));
    for token in keys {
        press(&mut h, token)?;
    }
    h.advance(Duration::from_millis(400));
    h.advance(Duration::from_millis(400));
    let screen = h.screen();
    let mut lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    std::fs::write(file, lines.join("\n") + "\n").with_context(|| format!("writing {file:?}"))
}

/// Runs every case at both sizes, each in a child process, into `dir`.
pub fn render_all(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {dir:?}"))?;
    let exe = std::env::current_exe().context("finding this program")?;
    for (n, (case, _)) in CASES.iter().enumerate() {
        for (width, height) in SIZES {
            let file: PathBuf = dir.join(format!("{:02}-{case}-{width}.txt", n + 1));
            let status = Command::new(&exe)
                .arg("--render-one")
                .arg(case)
                .arg(width.to_string())
                .arg(height.to_string())
                .arg(&file)
                .status()
                .context("starting a render")?;
            if !status.success() {
                bail!("the render of {case} at {width} failed: {status}");
            }
        }
    }
    println!("{} files in {}", CASES.len() * SIZES.len(), dir.display());
    Ok(())
}
