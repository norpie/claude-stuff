//! The `/` menu over the prompt box: what the box's text asks for and how a command is listed.
//! Pure.

use claude_hub::protocol::SlashCommand;
use tuidom_components::MenuItem;
use tuidom_components::fuzzy::rank;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// What follows the `/` while the box holds only that and a name with no space, else None.
pub fn query_of(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (!rest.chars().any(char::is_whitespace)).then_some(rest)
}

/// Rows the list shows before it scrolls and takes a column for its scrollbar. `Suggestions`'
/// own default.
const MAX_ROWS: usize = 8;
/// Cells a list takes around a row's text: the row's lead and padding.
const FRAME: usize = 2;
/// Cells between the widest label and the hints.
const GAP: usize = 2;
/// Hints narrower than this are left out rather than drawn as stubs.
const LEAST_HINT: usize = 8;

/// `text` cut to `width` cells, with `…` as its last cell when something went.
fn cut(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// The hint for a command: its description's first line, then its origin, cut to `width` cells
/// and padded to them so every hint starts in the same column.
fn hint(c: &SlashCommand, width: usize) -> String {
    let tag = if c.skill {
        "skill"
    } else {
        c.plugin.as_deref().unwrap_or("")
    };
    let tag = if tag.is_empty() {
        String::new()
    } else {
        format!("  {tag}")
    };
    let description = c.description.lines().next().unwrap_or("").trim_end();
    let room = width.saturating_sub(tag.width());
    let mut text = format!("{}{tag}", cut(description, room));
    let pad = width.saturating_sub(text.width());
    text.push_str(&" ".repeat(pad));
    text
}

/// The menu rows for `commands` over a box `box_width` cells wide, typing `query`. The hints are
/// all one width, chosen so the list is as wide as the box: its frame, the widest label of the
/// rows `query` leaves, and a gap come off the box's width. A box with no room for them gets rows
/// without hints.
pub fn items_for(commands: &[SlashCommand], query: &str, box_width: usize) -> Vec<MenuItem> {
    let labels: Vec<String> = commands.iter().map(|c| format!("/{}", c.name)).collect();
    let shown = rank(query, labels.iter().map(String::as_str));
    let widest = shown.iter().map(|&i| labels[i].width()).max().unwrap_or(0);
    let scrollbar = usize::from(shown.len() > MAX_ROWS);
    let room = box_width.saturating_sub(FRAME + scrollbar + widest + GAP);
    commands
        .iter()
        .zip(labels)
        .map(|(c, label)| {
            let row = MenuItem::new(label);
            if room >= LEAST_HINT {
                row.hint(hint(c, room))
            } else {
                row
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(name: &str, description: &str) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: description.into(),
            source: String::new(),
            plugin: None,
            skill: false,
        }
    }

    #[test]
    fn the_query_is_what_follows_the_slash_while_there_is_no_space() {
        assert_eq!(query_of("/"), Some(""));
        assert_eq!(query_of("/pi"), Some("pi"));
        assert_eq!(query_of("/ping now"), None);
        assert_eq!(query_of("/ping\n"), None);
        assert_eq!(query_of("hello"), None);
        assert_eq!(query_of(""), None);
    }

    fn hints(commands: &[SlashCommand], query: &str, width: usize) -> Vec<String> {
        items_for(commands, query, width)
            .into_iter()
            .map(|row| row.hint)
            .collect()
    }

    #[test]
    fn only_the_first_line_of_a_description_is_listed() {
        let c = cmd("claude-api", "Build apps\nTRIGGER when: code imports sdk");
        assert_eq!(hints(&[c], "/", 40)[0].trim_end(), "Build apps");
    }

    #[test]
    fn a_hint_has_the_description_then_the_origin() {
        let mut c = cmd("ping", "Pings");
        assert_eq!(hints(&[c.clone()], "/", 40)[0].trim_end(), "Pings");
        c.skill = true;
        assert_eq!(hints(&[c.clone()], "/", 40)[0].trim_end(), "Pings  skill");
        c.skill = false;
        c.plugin = Some("diffs".into());
        assert_eq!(hints(&[c], "/", 40)[0].trim_end(), "Pings  diffs");
    }

    #[test]
    fn every_hint_is_one_width_and_the_list_is_as_wide_as_the_box() {
        let mut long = cmd("claude-api", &"x".repeat(300));
        long.skill = true;
        let commands = [cmd("ping", "Pings"), long, cmd("dash", "a \u{2014} b")];
        let rows = items_for(&commands, "/", 60);
        let widest = rows.iter().map(|r| r.label.width()).max().unwrap();
        for row in &rows {
            assert_eq!(widest + GAP + row.hint.width() + FRAME, 60, "{row:?}");
        }
        assert!(rows[1].hint.contains("…  skill"), "{:?}", rows[1].hint);
    }

    #[test]
    fn the_widest_label_is_of_the_rows_the_query_leaves() {
        let commands = [cmd("ping", "Pings"), cmd("claude-api", "Build")];
        let rows = items_for(&commands, "/pin", 60);
        assert_eq!(rows[0].hint.width(), 60 - FRAME - "/ping".width() - GAP);
    }

    #[test]
    fn a_scrollbar_takes_a_cell_from_the_hints() {
        let commands: Vec<SlashCommand> = (0..9).map(|i| cmd(&format!("c{i}"), "d")).collect();
        let rows = items_for(&commands, "/", 40);
        assert_eq!(rows[0].hint.width(), 40 - FRAME - 1 - 3 - GAP);
    }

    #[test]
    fn a_box_with_no_room_gets_no_hints() {
        let commands = [cmd("ping", "Pings")];
        assert_eq!(hints(&commands, "/", 14), [""]);
        assert_eq!(hints(&commands, "/", 0), [""]);
    }
}
