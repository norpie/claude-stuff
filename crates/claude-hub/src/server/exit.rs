//! Ending a session that claude holds at its exit dialog. With background work running, the mod's
//! `/exit` stops at "Background work is running" until someone picks a choice in the pane, so the
//! hub picks "Exit and stop tasks" for an end a client asked for.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::protocol::CommandStatus;
use crate::state::COMMAND_RESULT_MS;

use super::backend::claude::{CURSOR, REDRAW, Tmux};
use super::{Shared, short};

/// In claude 2.1.332's exit dialog, its title and choices in order; the cursor starts on the first.
const EXIT_DIALOG: &str = "Background work is running";
const CHOICES: [&str; 3] = ["Exit and stop tasks", "Move to background and exit", "Stay"];
/// How often the pane is looked at while the end is unsettled.
const WATCH_EVERY: Duration = Duration::from_secs(1);
/// Rounds of answering the dialog before the hub leaves it to the user.
const TRIES: u32 = 3;

/// The choice under the exit dialog's cursor, by its place in [`CHOICES`], when the pane shows the
/// dialog; `None` when it doesn't, or the cursor can't be told.
pub(super) fn exit_dialog(pane: &str) -> Option<usize> {
    let lines: Vec<&str> = pane.lines().collect();
    let title = lines.iter().rposition(|l| l.contains(EXIT_DIALOG))?;
    let below = &lines[title + 1..];
    let mut on = CHOICES.iter().enumerate().filter(|(_, choice)| {
        below
            .iter()
            .any(|l| l.contains(*choice) && l.trim_start().starts_with(CURSOR))
    });
    let (cursor, _) = on.next()?;
    if on.next().is_some() || !below.iter().any(|l| l.contains(CHOICES[0])) {
        return None;
    }
    Some(cursor)
}

/// The session's tmux pane and its server's socket; `None` when it isn't in tmux.
pub(super) fn pane_of(sh: &Shared, session_id: &str) -> Option<(String, Option<PathBuf>)> {
    let state = sh.state();
    let info = state.session_info(session_id)?;
    let socket = info
        .tmux
        .as_deref()
        .and_then(|t| t.split(',').next())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    Some((info.tmux_pane.clone()?, socket))
}

/// Watches the pane of a session whose mod took a client's end, and answers the exit dialog
/// there with "Exit and stop tasks", while the end is unsettled. A session not in tmux is left be.
pub(super) async fn answer(sh: Arc<Shared>, session_id: String, command_id: String) {
    let Some((pane, socket)) = pane_of(&sh, &session_id) else {
        return;
    };
    let tmux = Tmux {
        cfg: &sh.start,
        socket: socket.as_deref(),
    };
    let deadline = tokio::time::Instant::now() + Duration::from_millis(COMMAND_RESULT_MS);
    let mut tries = 0;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(WATCH_EVERY).await;
        let open = {
            let state = sh.state();
            state
                .session_info(&session_id)
                .is_some_and(|i| i.ended.is_none())
                && state.command_status(&session_id, &command_id) == Some(CommandStatus::Delivered)
        };
        if !open {
            return;
        }
        let Ok(screen) = tmux.run(&["capture-pane", "-p", "-t", &pane]).await else {
            return;
        };
        let Some(cursor) = exit_dialog(&screen) else {
            continue;
        };
        if tries >= TRIES {
            eprintln!(
                "stop {command_id}: left the exit dialog of {} in {pane} to the user",
                short(&session_id)
            );
            return;
        }
        tries += 1;
        if confirm(&tmux, &pane, cursor).await {
            eprintln!(
                "stop {command_id}: answered the exit dialog of {} in {pane}",
                short(&session_id)
            );
        }
    }
}

/// Moves the cursor up to "Exit and stop tasks" and confirms; true once Enter went with the cursor
/// there. Never sends Enter with it anywhere else: "Stay" would keep the session.
async fn confirm(tmux: &Tmux<'_>, pane: &str, mut cursor: usize) -> bool {
    if cursor > 0 {
        for _ in 0..cursor {
            if tmux.key(pane, "Up").await.is_err() {
                return false;
            }
        }
        tokio::time::sleep(REDRAW).await;
        let Ok(screen) = tmux.run(&["capture-pane", "-p", "-t", pane]).await else {
            return false;
        };
        match exit_dialog(&screen) {
            Some(now) => cursor = now,
            None => return false,
        }
    }
    cursor == 0 && tmux.key(pane, "Enter").await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pane as claude 2.1.332 showed it, from the line under the last reply.
    fn pane(marks: [&str; 3]) -> String {
        format!(
            "● started\n\
             ✻ Crunched for 2s · done 12:52 AM · 1 shell still running\n\
             ────────────────────────────────\n  \
             Background work is running\n  \
             The following will stop when you exit:\n  \
             shell · Sleep for 300 seconds in background\n  \
             {}1. Exit and stop tasks\n  \
             {}2. Move to background and exit\n  \
             {}3. Stay\n  \
             Enter to confirm · Esc to cancel\n",
            marks[0], marks[1], marks[2]
        )
    }

    #[test]
    fn the_exit_dialogs_cursor_is_read_from_the_pane() {
        assert_eq!(exit_dialog(&pane(["❯ ", "  ", "  "])), Some(0));
        assert_eq!(exit_dialog(&pane(["  ", "❯ ", "  "])), Some(1));
        assert_eq!(exit_dialog(&pane(["  ", "  ", "❯ "])), Some(2));
        assert_eq!(exit_dialog(&pane(["  ", "  ", "  "])), None);
        assert_eq!(exit_dialog(&pane(["❯ ", "  ", "❯ "])), None);
    }

    #[test]
    fn a_pane_without_the_dialog_has_no_cursor() {
        assert_eq!(exit_dialog("❯ /exit\n──────\n❯ "), None);
        // Words of the dialog in the transcript above the prompt aren't the dialog.
        assert_eq!(
            exit_dialog("❯ Exit and stop tasks\n● Background work is running\n──────\n❯ "),
            None
        );
    }
}
