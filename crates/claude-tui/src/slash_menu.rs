//! The `/` menu over the prompt box: what the box's text asks for and how a command is listed.
//! Pure.

use claude_hub::protocol::SlashCommand;
use tuidom_components::MenuItem;

/// What follows the `/` while the box holds only that and a name with no space, else None.
pub fn query_of(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (!rest.chars().any(char::is_whitespace)).then_some(rest)
}

/// The hint for a command: its description's first line, then its origin.
fn hint(c: &SlashCommand) -> String {
    let tag = if c.skill {
        "skill"
    } else {
        c.plugin.as_deref().unwrap_or("")
    };
    let description = c.description.lines().next().unwrap_or("").trim_end();
    if tag.is_empty() {
        description.to_string()
    } else {
        format!("{description}  {tag}")
    }
}

/// The commands this client answers itself, with its model menu.
fn picker_commands() -> [SlashCommand; 2] {
    [
        ("model", "Switch this session's model"),
        ("effort", "Switch this session's effort"),
    ]
    .map(|(name, description)| SlashCommand {
        name: name.into(),
        description: description.into(),
        source: "builtin".into(),
        plugin: None,
        skill: false,
    })
}

/// `commands` headed by `/model` and `/effort`, which replace any of the same name.
pub fn with_pickers(mut commands: Vec<SlashCommand>) -> Vec<SlashCommand> {
    let own = picker_commands();
    commands.retain(|c| own.iter().all(|o| o.name != c.name));
    own.into_iter().chain(commands).collect()
}

/// The menu rows for `commands`: `/name` with its hint. The list lays the hints out and cuts them
/// to the screen.
pub fn items_for(commands: &[SlashCommand]) -> Vec<MenuItem> {
    commands
        .iter()
        .map(|c| MenuItem::new(format!("/{}", c.name)).hint(hint(c)))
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

    fn hints(commands: &[SlashCommand]) -> Vec<String> {
        items_for(commands)
            .into_iter()
            .map(|row| row.hint)
            .collect()
    }

    #[test]
    fn only_the_first_line_of_a_description_is_listed() {
        let c = cmd("claude-api", "Build apps\nTRIGGER when: code imports sdk");
        assert_eq!(hints(&[c])[0], "Build apps");
    }

    #[test]
    fn a_hint_has_the_description_then_the_origin() {
        let mut c = cmd("ping", "Pings");
        assert_eq!(hints(&[c.clone()])[0], "Pings");
        c.skill = true;
        assert_eq!(hints(&[c.clone()])[0], "Pings  skill");
        c.skill = false;
        c.plugin = Some("diffs".into());
        assert_eq!(hints(&[c])[0], "Pings  diffs");
    }

    #[test]
    fn the_pickers_come_first_and_once() {
        let listed = vec![cmd("ping", "Pings"), cmd("model", "Another")];
        let names: Vec<String> = with_pickers(listed).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["model", "effort", "ping"]);
    }

    #[test]
    fn a_label_is_the_slash_and_the_name() {
        let rows = items_for(&[cmd("ping", "Pings")]);
        assert_eq!(rows[0].label, "/ping");
    }
}
