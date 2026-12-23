//! Switching a session's model and effort for that session alone. The mod can only open claude's
//! `/model` picker, so the hub moves through it in the pane and picks with `s`.
//!
//! Enter on a model's row saves it as the user's default for new sessions, so Enter goes only to a
//! closed "More models" row and to the confirm's "Yes" line.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::protocol::{CommandStatus, EFFORTS, model_label};

use super::start::{CURSOR, REDRAW, Tmux};
use super::{Shared, exit, now_ms, short};

/// The picker's title, in claude 2.1.337, as are the other words below.
const PICKER_TITLE: &str = "Select model";
const CONFIRM_TITLES: [&str; 2] = ["Switch model?", "Change effort level?"];
const YES: &str = "Yes, switch to";
const MORE: &str = "More models";
/// How often the pane is looked at while the switch is unsettled.
const WATCH_EVERY: Duration = Duration::from_millis(500);
/// Times the hub drives a picker for one command.
const DRIVES: u32 = 3;
/// Rows walked before the model is given up on.
const WALK: u32 = 60;
/// Presses of Left or Right before the level is given up on.
const EFFORT_PRESSES: u32 = 5;

/// The row under the picker's cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Row {
    Model(String),
    /// The row that folds the older models away.
    More {
        open: bool,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Picker {
    pub row: Row,
    /// The level shown; `None` when the row's model takes none.
    pub effort: Option<String>,
}

/// The lines under the last title among `titles`, when a footer closes them.
fn dialog<'a>(pane: &'a str, titles: &[&str]) -> Option<Vec<&'a str>> {
    let lines: Vec<&str> = pane.lines().collect();
    let title = lines.iter().rposition(|l| titles.contains(&l.trim()))?;
    let below = lines[title + 1..].to_vec();
    // A narrow pane wraps the footer after "Esc to".
    below
        .iter()
        .any(|l| l.contains("Esc to cancel") || l.trim_end().ends_with("Esc to"))
        .then_some(below)
}

/// The picker as the pane shows it, or `None` without one.
pub(super) fn picker(pane: &str) -> Option<Picker> {
    let lines = dialog(pane, &[PICKER_TITLE])?;
    let cursor = lines.iter().find_map(|l| l.trim().strip_prefix(CURSOR))?;
    let row = if cursor.contains(MORE) {
        let open = cursor.contains('▾') || lines.iter().any(|l| l.contains("to collapse"));
        Row::More { open }
    } else {
        model_row(cursor).map_or(Row::Other, Row::Model)
    };
    let effort = lines
        .iter()
        .filter(|l| l.contains("to adjust"))
        .find_map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            let at = words.iter().position(|w| *w == "effort")?;
            Some(words.get(at.checked_sub(1)?)?.to_lowercase())
        });
    Some(Picker { row, effort })
}

/// The label of a numbered row, from after its cursor: the number, the tick and the description
/// are dropped.
fn model_row(row: &str) -> Option<String> {
    let (number, rest) = row.trim_start().split_once('.')?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest = rest.trim_start();
    let end = [rest.find("  "), rest.find('✔')]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(rest.len());
    let label = rest[..end].trim_end();
    (!label.is_empty()).then(|| label.to_string())
}

/// Under the confirm of a switch, whether the cursor is on its "Yes" line.
pub(super) fn confirm(pane: &str) -> Option<bool> {
    let lines = dialog(pane, &CONFIRM_TITLES)?;
    lines.iter().find(|l| l.contains(YES))?;
    Some(
        lines
            .iter()
            .any(|l| l.trim_start().starts_with(CURSOR) && l.contains(YES)),
    )
}

/// What a `set_model` asks for.
struct Wanted {
    /// The model's label in the picker.
    model: Option<String>,
    effort: Option<String>,
}

/// Why a drive of the picker stopped short of `s`.
enum Stop {
    /// The switch can't be made, for this reason.
    Refuse(&'static str),
    /// The picker is gone or tmux failed: the mod says what became of the command.
    Lost,
}

/// The session's pane.
struct Pane<'a> {
    tmux: Tmux<'a>,
    pane: String,
}

impl Pane<'_> {
    async fn capture(&self) -> Result<String, Stop> {
        self.tmux
            .run(&["capture-pane", "-p", "-t", &self.pane])
            .await
            .map_err(|_| Stop::Lost)
    }

    /// Sends a key, then reads the redrawn picker.
    async fn press(&self, key: &str) -> Result<Picker, Stop> {
        self.tmux
            .key(&self.pane, key)
            .await
            .map_err(|_| Stop::Lost)?;
        tokio::time::sleep(REDRAW).await;
        picker(&self.capture().await?).ok_or(Stop::Lost)
    }

    /// Moves the picker to what is wanted; it is left there for `s`.
    async fn choose(&self, mut now: Picker, wanted: &Wanted) -> Result<Picker, Stop> {
        if let Some(model) = &wanted.model {
            now = self.walk(now, model).await?;
        }
        if let Some(effort) = &wanted.effort {
            now = self.adjust(now, effort).await?;
        }
        Ok(now)
    }

    /// Down a row at a time to the model's, opening "More models" on the way.
    async fn walk(&self, mut now: Picker, model: &str) -> Result<Picker, Stop> {
        let start = now.row.clone();
        let mut opened = false;
        for _ in 0..WALK {
            if matches!(&now.row, Row::Model(label) if label == model) {
                return Ok(now);
            }
            if !opened && now.row == (Row::More { open: false }) {
                opened = true;
                now = self.press("Enter").await?;
                continue;
            }
            now = self.press("Down").await?;
            // The wanted row would have returned above, so coming round means it isn't there.
            if now.row == start {
                break;
            }
        }
        Err(Stop::Refuse("unknown_model"))
    }

    /// Left or Right until the level asked shows.
    async fn adjust(&self, mut now: Picker, effort: &str) -> Result<Picker, Stop> {
        let place = |level: &str| EFFORTS.iter().position(|e| *e == level);
        let wanted = place(effort).ok_or(Stop::Refuse("no_effort"))?;
        for press in 0..=EFFORT_PRESSES {
            let shown = now
                .effort
                .as_deref()
                .and_then(place)
                .ok_or(Stop::Refuse("no_effort"))?;
            if shown == wanted {
                return Ok(now);
            }
            if press < EFFORT_PRESSES {
                now = self
                    .press(if shown < wanted { "Right" } else { "Left" })
                    .await?;
            }
        }
        Err(Stop::Refuse("no_effort"))
    }
}

/// Watches the pane of a session whose mod took a client's `set_model`, and picks what it asks in
/// the picker there, while the command is unsettled.
pub(super) async fn switch(
    sh: Arc<Shared>,
    session_id: String,
    command_id: String,
    model: Option<String>,
    effort: Option<String>,
) {
    let Some((pane, socket)) = exit::pane_of(&sh, &session_id) else {
        return;
    };
    let pane = Pane {
        tmux: Tmux {
            cfg: &sh.start,
            socket: socket.as_deref().map(Path::new),
        },
        pane,
    };
    let wanted = Wanted {
        model: model.as_deref().map(model_label),
        effort,
    };
    let mut drives = 0;
    // The effort the picker showed when `s` was pressed.
    let mut picked: Option<Option<String>> = None;
    loop {
        tokio::time::sleep(WATCH_EVERY).await;
        let (status, look) = {
            let state = sh.state();
            let info = state.session_info(&session_id);
            let status = state.command_status(&session_id, &command_id);
            let look = info.is_some_and(|i| i.ended.is_none() && !i.busy)
                && state.is_current_switch(&session_id, &command_id);
            (status, look)
        };
        if !matches!(
            status,
            Some(CommandStatus::Delivered | CommandStatus::Queued)
        ) {
            if status == Some(CommandStatus::Done)
                && let Some(effort) = picked
            {
                let mut state = sh.state();
                let out = state.set_effort(&session_id, effort);
                sh.publish(out);
            }
            return;
        }
        if !look {
            continue;
        }
        let Ok(screen) = pane.capture().await else {
            continue;
        };
        if let Some(on_yes) = confirm(&screen) {
            // A confirm before the hub's `s` is the user's own.
            if on_yes && picked.is_some() && pane.tmux.key(&pane.pane, "Enter").await.is_ok() {
                tokio::time::sleep(REDRAW).await;
            }
            continue;
        }
        let Some(shown) = picker(&screen) else {
            continue;
        };
        if drives >= DRIVES {
            continue;
        }
        drives += 1;
        picked = None;
        match pane.choose(shown, &wanted).await {
            Ok(chosen) => {
                if pane.tmux.key(&pane.pane, "s").await.is_ok() {
                    eprintln!(
                        "set_model {command_id}: picked in {} of {}",
                        pane.pane,
                        short(&session_id)
                    );
                    picked = Some(chosen.effort);
                    tokio::time::sleep(REDRAW).await;
                }
            }
            Err(Stop::Refuse(reason)) => {
                eprintln!(
                    "set_model {command_id}: {reason} in {} of {}",
                    pane.pane,
                    short(&session_id)
                );
                // Before Escape: the mod reports `done` once the picker closes.
                {
                    let mut state = sh.state();
                    state.refuse_command(&session_id, &command_id, reason, now_ms());
                    sh.publish_commands(&mut state);
                }
                let _ = pane.tmux.key(&pane.pane, "Escape").await;
                return;
            }
            Err(Stop::Lost) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: &str = "\
● ready
────────────────────────────────
  Select model
  Your pick is the default for new sessions. For other models, use --model.

    1.  Default (recommended)  Opus 5.5 · Best for everyday, complex tasks
    2.  Opus 5.5               For complex work and everyday tasks
    3.  Opus 5.6               For complex work and everyday tasks
    4.  Fable 5.2              For your toughest challenges
  ❯ 5.  Sonnet 5.5 ✔           Most efficient for simpler tasks
    6.  Sonnet 5.6             Most efficient for simpler tasks
    7.  Haiku 5.5              Fastest for quick answers
    ▸   More models

  ◐ Medium effort (default) ←/→ to adjust

  ↑/↓ to navigate · s to use this session only · Enter to save · Esc to cancel
";

    const NARROW: &str = "\
  Select model
  Your pick is the default for new sessions. For other
  models, use --model.
    ↑ 4 more
    5.  Sonnet 5.5             Most efficient for simpler
                               tasks
  ❯ 6.  Sonnet 5.6 ✔           Most efficient for simpler
                               tasks
    ↓ 2 more


  ○ Low effort ←/→ to adjust

  s to use this session only · Enter to save · Esc to
  cancel
";

    const CONFIRM: &str = "\
  Switch model?
  Your next response will be slower and use more tokens

  This conversation is cached for the current model. Switching to Sonnet 5.5 means the full history gets re-read.

  ❯ 1. Yes, switch to Sonnet 5.5
    2. No, go back

  Enter to confirm · Esc to cancel
";

    fn read(row: Row, effort: Option<&str>) -> Option<Picker> {
        Some(Picker {
            row,
            effort: effort.map(str::to_string),
        })
    }

    fn model(label: &str) -> Row {
        Row::Model(label.to_string())
    }

    #[test]
    fn the_pickers_row_and_effort_are_read_wide_and_narrow() {
        assert_eq!(picker(WIDE), read(model("Sonnet 5.5"), Some("medium")));
        assert_eq!(picker(NARROW), read(model("Sonnet 5.6"), Some("low")));
        let max = WIDE.replace("◐ Medium effort (default)", "◈ Max effort");
        assert_eq!(picker(&max), read(model("Sonnet 5.5"), Some("max")));
        let xhigh = WIDE.replace("◐ Medium effort (default)", "◉ xHigh effort");
        assert_eq!(picker(&xhigh), read(model("Sonnet 5.5"), Some("xhigh")));
        let default = WIDE.replace("  ❯ 5.", "    5.").replace("    1.", "  ❯ 1.");
        assert_eq!(
            picker(&default),
            read(model("Default (recommended)"), Some("medium"))
        );
    }

    /// The pickers on the "More models" row: no effort line, its own footer.
    #[test]
    fn the_more_row_is_read_collapsed_and_expanded() {
        let off = WIDE
            .replace("  ❯ 5.", "    5.")
            .replace("  ◐ Medium effort (default) ←/→ to adjust\n", "");
        let collapsed = off.replace("    ▸   More", "  ❯ ▸   More").replace(
            "↑/↓ to navigate · s to use this session only · Enter to save · Esc to cancel",
            "Enter to expand · Esc to cancel",
        );
        assert_eq!(picker(&collapsed), read(Row::More { open: false }, None));
        let expanded = off
            .replace("    ▸   More models", "  ❯ ▾   More models")
            .replace(
                "↑/↓ to navigate · s to use this session only · Enter to save · Esc to cancel",
                "Enter to collapse · Esc to cancel",
            );
        assert_eq!(picker(&expanded), read(Row::More { open: true }, None));
    }

    #[test]
    fn a_model_without_effort_has_none() {
        let none = WIDE.replace("  ◐ Medium effort (default) ←/→ to adjust\n", "");
        assert_eq!(picker(&none), read(model("Sonnet 5.5"), None));
    }

    #[test]
    fn a_pane_without_the_picker_has_none() {
        assert_eq!(picker("❯ /model\n──────\n❯ "), None);
        assert_eq!(picker("● Select model\n──────\n❯ "), None);
        assert_eq!(picker(CONFIRM), None);
    }

    #[test]
    fn both_confirms_say_whether_the_cursor_is_on_yes() {
        assert_eq!(confirm(CONFIRM), Some(true));
        let effort = CONFIRM.replace("Switch model?", "Change effort level?");
        assert_eq!(confirm(&effort), Some(true));
        let no = CONFIRM
            .replace("  ❯ 1.", "    1.")
            .replace("    2.", "  ❯ 2.");
        assert_eq!(confirm(&no), Some(false));
        assert_eq!(confirm(WIDE), None);
        assert_eq!(confirm("● Switch model?\n❯ Yes, switch to x\n"), None);
    }
}
