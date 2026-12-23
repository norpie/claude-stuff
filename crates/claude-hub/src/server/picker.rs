//! Switching a session's model and effort for that session alone. The mod can only open claude's
//! `/model` picker, so the hub moves through it in the pane and picks with `s`.
//!
//! Enter on a model's row saves it as the user's default for new sessions, so Enter goes only to a
//! closed "More models" row and to the confirm's "Yes" line.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::protocol::{CommandStatus, EFFORTS, model_label};

use super::backend::claude::{CURSOR, REDRAW, Tmux};
use super::{Shared, exit, now_ms, short};

/// The picker's title, in claude 2.1.337, as are the other words below.
const PICKER_TITLE: &str = "Select model";
const CONFIRM_TITLES: [&str; 2] = ["Switch model?", "Change effort level?"];
const YES: &str = "Yes, switch to";
const MORE: &str = "More models";
/// The line claude draws above a dialog's title.
const RULE: &str = "▔▔▔";
/// How often the pane is looked at while the switch is unsettled.
const WATCH_EVERY: Duration = Duration::from_millis(500);
/// Times the hub drives a picker for one command.
const DRIVES: u32 = 3;
/// Rows walked before the model is given up on.
const WALK: u32 = 60;
/// Presses of Left or Right before the level is given up on.
const EFFORT_PRESSES: u32 = 5;
/// How often the pane is read after a key, and for how long, until it shows the key's effect.
const CHANGE_POLL: Duration = Duration::from_millis(100);
const CHANGE_WAIT: Duration = Duration::from_secs(3);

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

/// The lines under the last title among `titles`, when a rule opens them or a footer closes them.
fn dialog<'a>(pane: &'a str, titles: &[&str]) -> Option<Vec<&'a str>> {
    let lines: Vec<&str> = pane.lines().collect();
    let title = lines.iter().rposition(|l| titles.contains(&l.trim()))?;
    let below = lines[title + 1..].to_vec();
    // A low pane cuts the footer off, and a narrow one wraps it after "Esc to".
    let ruled = title > 0 && lines[title - 1].starts_with(RULE);
    let closed = below
        .iter()
        .any(|l| l.contains("Esc to cancel") || l.trim_end().ends_with("Esc to"));
    (ruled || closed).then_some(below)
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
#[derive(Debug)]
enum Stop {
    /// The switch can't be made, for this reason.
    Refuse(&'static str),
    /// The picker is gone or tmux failed: the mod says what became of the command.
    Lost,
}

/// The pane a picker is in.
trait Terminal {
    async fn key(&self, key: &str) -> Result<(), Stop>;
    async fn capture(&self) -> Result<String, Stop>;
}

/// The session's pane.
struct Pane<'a> {
    tmux: Tmux<'a>,
    pane: String,
}

impl Terminal for Pane<'_> {
    async fn key(&self, key: &str) -> Result<(), Stop> {
        self.tmux.key(&self.pane, key).await.map_err(|_| Stop::Lost)
    }

    async fn capture(&self) -> Result<String, Stop> {
        self.tmux
            .run(&["capture-pane", "-p", "-t", &self.pane])
            .await
            .map_err(|_| Stop::Lost)
    }
}

/// Sends a key, then reads the picker until `changed` says it was redrawn; `None` when it still
/// reads as before after [`CHANGE_WAIT`]. A read too early would be taken for the key's result.
async fn press(
    pane: &impl Terminal,
    key: &str,
    changed: impl Fn(&Picker) -> bool,
) -> Result<Option<Picker>, Stop> {
    pane.key(key).await?;
    let deadline = tokio::time::Instant::now() + CHANGE_WAIT;
    loop {
        tokio::time::sleep(CHANGE_POLL).await;
        let now = picker(&pane.capture().await?);
        let late = tokio::time::Instant::now() >= deadline;
        match now {
            Some(now) if changed(&now) => return Ok(Some(now)),
            Some(_) if late => return Ok(None),
            None if late => return Err(Stop::Lost),
            _ => {}
        }
    }
}

/// Moves the picker to what is wanted and leaves it there for `s`, checked once more.
async fn choose(pane: &impl Terminal, mut now: Picker, wanted: &Wanted) -> Result<Picker, Stop> {
    if let Some(model) = &wanted.model {
        now = walk(pane, now, model).await?;
    }
    if let Some(effort) = &wanted.effort {
        now = adjust(pane, now, effort).await?;
    }
    tokio::time::sleep(REDRAW).await;
    if picker(&pane.capture().await?).as_ref() != Some(&now) {
        return Err(Stop::Lost);
    }
    Ok(now)
}

/// Down a row at a time to the model's, opening "More models" on the way.
async fn walk(pane: &impl Terminal, mut now: Picker, model: &str) -> Result<Picker, Stop> {
    let start = now.row.clone();
    let mut opened = false;
    for _ in 0..WALK {
        if matches!(&now.row, Row::Model(label) if label == model) {
            return Ok(now);
        }
        let row = now.row.clone();
        let moved = |next: &Picker| next.row != row;
        if !opened && row == (Row::More { open: false }) {
            opened = true;
            if let Some(next) = press(pane, "Enter", moved).await? {
                now = next;
            }
            continue;
        }
        now = press(pane, "Down", moved)
            .await?
            .ok_or(Stop::Refuse("unknown_model"))?;
        // The wanted row would have returned above, so coming round means it isn't there.
        if now.row == start {
            break;
        }
    }
    Err(Stop::Refuse("unknown_model"))
}

/// Left or Right until the level asked shows.
async fn adjust(pane: &impl Terminal, mut now: Picker, effort: &str) -> Result<Picker, Stop> {
    let place = |level: &str| EFFORTS.iter().position(|e| *e == level);
    let wanted = place(effort).ok_or(Stop::Refuse("no_effort"))?;
    for presses in 0..=EFFORT_PRESSES {
        let shown = now
            .effort
            .as_deref()
            .and_then(place)
            .ok_or(Stop::Refuse("no_effort"))?;
        if shown == wanted {
            return Ok(now);
        }
        if presses < EFFORT_PRESSES {
            let key = if shown < wanted { "Right" } else { "Left" };
            let before = now.effort.clone();
            now = press(pane, key, |next| next.effort != before)
                .await?
                .ok_or(Stop::Refuse("no_effort"))?;
        }
    }
    Err(Stop::Refuse("no_effort"))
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
            if on_yes && picked.is_some() && pane.key("Enter").await.is_ok() {
                tokio::time::sleep(REDRAW).await;
            }
            continue;
        }
        let Some(shown) = picker(&screen) else {
            continue;
        };
        drives += 1;
        picked = None;
        let chosen = if drives > DRIVES {
            Err(Stop::Refuse("not_switched"))
        } else {
            choose(&pane, shown, &wanted).await
        };
        match chosen {
            Ok(chosen) => {
                if pane.key("s").await.is_ok() {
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
                let _ = pane.key("Escape").await;
                return;
            }
            Err(Stop::Lost) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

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
    fn a_picker_whose_footer_is_cut_off_is_read() {
        let cut = "\
  ⎿  Set model to Opus 4.7 for this session only with low
     effort
▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Select model
  Your pick is the default for new sessions. For other
  models, use --model.

  ❯ 1.  Default (recommended)  Opus 5.5
    2.  Opus 5.5               For complex work and
                               everyday tasks
    ↓ 14 more



  Best for everyday, complex tasks

  ○ Low effort ←/→ to adjust
";
        assert_eq!(
            picker(cut),
            read(model("Default (recommended)"), Some("low"))
        );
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

    const TOP: [&str; 4] = ["Opus 5.5", "Opus 5.6", "Sonnet 5.5", "Sonnet 5.6"];
    const OLDER: [&str; 2] = ["Sonnet 5", "Opus 5"];

    /// A picker that takes keys as claude's does: the models, "More models", the older ones.
    struct Fake {
        /// Captures after a key that still show the screen from before it.
        lag: u32,
        state: Mutex<Drawn>,
    }

    struct Drawn {
        at: usize,
        open: bool,
        effort: usize,
        stale: u32,
        before: String,
        keys: Vec<String>,
    }

    impl Fake {
        fn new(at: usize, lag: u32) -> Fake {
            Fake {
                lag,
                state: Mutex::new(Drawn {
                    at,
                    open: false,
                    effort: 1,
                    stale: 0,
                    before: String::new(),
                    keys: Vec::new(),
                }),
            }
        }

        fn screen(drawn: &Drawn) -> String {
            let mark = |row: usize| if drawn.at == row { "❯" } else { " " };
            let numbered = |row: usize, n: usize, label: &str| {
                format!("  {} {n}.  {label}      Words about it\n", mark(row))
            };
            let mut out = String::from("  Select model\n\n");
            for (i, label) in TOP.iter().enumerate() {
                out += &numbered(i, i + 1, label);
            }
            let fold = if drawn.open { "▾" } else { "▸" };
            out += &format!("  {} {fold}   More models\n", mark(TOP.len()));
            if drawn.open {
                for (i, label) in OLDER.iter().enumerate() {
                    out += &numbered(TOP.len() + 1 + i, TOP.len() + 1 + i, label);
                }
            }
            if drawn.at != TOP.len() {
                out += &format!("\n  ● {} effort ←/→ to adjust\n", EFFORTS[drawn.effort]);
            }
            out + "\n  Enter to save · Esc to cancel\n"
        }

        fn keys(&self) -> Vec<String> {
            self.state.lock().unwrap().keys.clone()
        }
    }

    impl Terminal for Fake {
        async fn key(&self, key: &str) -> Result<(), Stop> {
            let mut drawn = self.state.lock().unwrap();
            drawn.before = Fake::screen(&drawn);
            drawn.stale = self.lag;
            drawn.keys.push(key.to_string());
            let rows = TOP.len() + 1 + if drawn.open { OLDER.len() } else { 0 };
            match key {
                "Down" => drawn.at = (drawn.at + 1) % rows,
                "Left" => drawn.effort = drawn.effort.saturating_sub(1),
                // The fake's models go no higher than `high`.
                "Right" => drawn.effort = (drawn.effort + 1).min(2),
                "Enter" => {
                    assert_eq!(drawn.at, TOP.len(), "Enter on a model row");
                    drawn.open = !drawn.open;
                }
                other => panic!("unexpected key {other}"),
            }
            Ok(())
        }

        async fn capture(&self) -> Result<String, Stop> {
            let mut drawn = self.state.lock().unwrap();
            if drawn.stale > 0 {
                drawn.stale -= 1;
                return Ok(drawn.before.clone());
            }
            Ok(Fake::screen(&drawn))
        }
    }

    async fn drive(fake: &Fake, model: Option<&str>, effort: Option<&str>) -> Result<Picker, Stop> {
        let shown = picker(&fake.capture().await.unwrap()).unwrap();
        let wanted = Wanted {
            model: model.map(str::to_string),
            effort: effort.map(str::to_string),
        };
        choose(fake, shown, &wanted).await
    }

    fn on(found: Result<Picker, Stop>) -> Row {
        found.map(|p| p.row).expect("the drive stopped short")
    }

    #[tokio::test(start_paused = true)]
    async fn the_walk_finds_rows_below_above_and_under_more() {
        for (from, wanted) in [(0, "Sonnet 5.5"), (3, "Opus 5.6"), (2, "Opus 5")] {
            let fake = Fake::new(from, 0);
            assert_eq!(on(drive(&fake, Some(wanted), None).await), model(wanted));
        }
        let fake = Fake::new(1, 0);
        assert!(matches!(
            drive(&fake, Some("Opus 4.6"), None).await,
            Err(Stop::Refuse("unknown_model"))
        ));
        assert_eq!(fake.keys().iter().filter(|k| *k == "Enter").count(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_redraw_is_waited_for() {
        let fake = Fake::new(0, 8);
        let found = drive(&fake, Some("Sonnet 5"), Some("high")).await;
        assert_eq!(found.ok(), read(model("Sonnet 5"), Some("high")));
        // One key for each row and level passed: none was sent on a stale read.
        assert_eq!(
            fake.keys(),
            ["Down", "Down", "Down", "Down", "Enter", "Down", "Right"]
        );

        let stuck = Fake::new(0, 100);
        assert!(matches!(
            drive(&stuck, Some("Opus 5.6"), None).await,
            Err(Stop::Refuse("unknown_model"))
        ));
        assert_eq!(stuck.keys(), ["Down"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_effort_moves_both_ways_and_stops_where_the_model_does() {
        for level in ["low", "high"] {
            let fake = Fake::new(2, 0);
            let found = drive(&fake, None, Some(level)).await;
            assert_eq!(found.ok(), read(model("Sonnet 5.5"), Some(level)));
        }
        let fake = Fake::new(2, 0);
        assert!(matches!(
            drive(&fake, None, Some("max")).await,
            Err(Stop::Refuse("no_effort"))
        ));
        assert_eq!(fake.keys(), ["Right", "Right"]);
    }
}
