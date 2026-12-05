//! The `/` menu over the prompt box: which of a session's commands match what has been typed.
//! Pure.

use claude_hub::protocol::SlashCommand;

/// The most matches shown.
pub const MENU_MAX: usize = 8;

/// What follows the `/` while the box holds only that and a name with no space, else None.
pub fn query_of(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (!rest.chars().any(char::is_whitespace)).then_some(rest)
}

/// How well `name` matches `query`, lower first: a prefix, the query at a word start (after `-`,
/// `:` or `_`), contained, its letters in order. None when it doesn't match.
fn name_rank(name: &str, query: &str) -> Option<u8> {
    let name = name.to_lowercase();
    let query = query.to_lowercase();
    if name.starts_with(&query) {
        return Some(0);
    }
    let at_word_start = name
        .match_indices(&query)
        .any(|(i, _)| name[..i].ends_with(['-', ':', '_']));
    if at_word_start {
        return Some(1);
    }
    if name.contains(&query) {
        return Some(2);
    }
    let mut letters = name.chars();
    if query.chars().all(|q| letters.any(|c| c == q)) {
        return Some(3);
    }
    None
}

/// The commands that match `query`, best first and in the list's order within a rank, then those
/// whose description contains it; at most [`MENU_MAX`].
pub fn rank<'a>(commands: &'a [SlashCommand], query: &str) -> Vec<&'a SlashCommand> {
    let mut hits: Vec<(u8, usize, &SlashCommand)> = Vec::new();
    for (i, c) in commands.iter().enumerate() {
        let rank = if query.is_empty() {
            Some(0)
        } else {
            name_rank(&c.name, query).or_else(|| {
                c.description
                    .to_lowercase()
                    .contains(&query.to_lowercase())
                    .then_some(4)
            })
        };
        if let Some(rank) = rank {
            hits.push((rank, i, c));
        }
    }
    hits.sort_by_key(|(rank, i, _)| (*rank, *i));
    hits.into_iter().take(MENU_MAX).map(|(_, _, c)| c).collect()
}

/// One menu line: `/<name>  <description>  skill|<plugin>`.
pub fn line(c: &SlashCommand) -> String {
    let tag = if c.skill {
        "skill"
    } else {
        c.plugin.as_deref().unwrap_or("")
    };
    format!("/{}  {}  {}", c.name, c.description, tag)
        .trim_end()
        .to_string()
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

    fn names(commands: &[SlashCommand], query: &str) -> Vec<String> {
        rank(commands, query)
            .into_iter()
            .map(|c| c.name.clone())
            .collect()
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

    #[test]
    fn matches_rank_by_prefix_then_word_start_then_contained_then_letters_then_description() {
        let list = [
            cmd("spin", ""),
            cmd("ping", ""),
            cmd("dataviz", "draws a chart with pin marks"),
            cmd("my-pinger", ""),
            cmd("p-i-n-g", ""),
            cmd("pine", ""),
        ];
        assert_eq!(
            names(&list, "pin"),
            ["ping", "pine", "my-pinger", "spin", "p-i-n-g", "dataviz"]
        );
        assert_eq!(names(&list, "zzz"), Vec::<String>::new());
    }

    #[test]
    fn ping_matches_pi_and_dataviz_does_not() {
        let list = [cmd("ping", "Pings"), cmd("dataviz", "")];
        assert_eq!(names(&list, "pi"), ["ping"]);
    }

    #[test]
    fn the_empty_query_lists_the_commands_in_order_and_the_list_is_cut_to_eight() {
        let list: Vec<SlashCommand> = (0..12).map(|i| cmd(&format!("c{i}"), "")).collect();
        let got = names(&list, "");
        assert_eq!(got.len(), MENU_MAX);
        assert_eq!(got[0], "c0");
        assert_eq!(got[7], "c7");
    }

    #[test]
    fn matching_ignores_case_and_ties_keep_the_lists_order() {
        let list = [cmd("Zeta-Sync", ""), cmd("sync", ""), cmd("syncer", "")];
        assert_eq!(names(&list, "SYNC"), ["sync", "syncer", "Zeta-Sync"]);
    }

    #[test]
    fn a_line_has_name_description_and_origin() {
        let mut c = cmd("ping", "Pings");
        assert_eq!(line(&c), "/ping  Pings");
        c.skill = true;
        assert_eq!(line(&c), "/ping  Pings  skill");
        c.skill = false;
        c.plugin = Some("diffs".into());
        assert_eq!(line(&c), "/ping  Pings  diffs");
    }
}
