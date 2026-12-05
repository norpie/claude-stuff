//! The `/` menu over the prompt box: what the box's text asks for and how a command is listed.
//! Pure.

use claude_hub::protocol::SlashCommand;
use tuidom_components::MenuItem;

/// What follows the `/` while the box holds only that and a name with no space, else None.
pub fn query_of(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (!rest.chars().any(char::is_whitespace)).then_some(rest)
}

/// The menu row for a command: its name with the `/`, then its description and origin.
pub fn item(c: &SlashCommand) -> MenuItem {
    let tag = if c.skill {
        "skill"
    } else {
        c.plugin.as_deref().unwrap_or("")
    };
    let description = c.description.lines().next().unwrap_or("");
    MenuItem::new(format!("/{}", c.name))
        .hint(format!("{description}  {tag}").trim_end().to_string())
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

    #[test]
    fn only_the_first_line_of_a_description_is_listed() {
        let row = item(&cmd(
            "claude-api",
            "Build apps\nTRIGGER when: code imports sdk",
        ));
        assert_eq!(row.hint, "Build apps");
    }

    #[test]
    fn an_item_has_the_slash_name_description_and_origin() {
        let mut c = cmd("ping", "Pings");
        let row = item(&c);
        assert_eq!((row.label.as_str(), row.hint.as_str()), ("/ping", "Pings"));
        c.skill = true;
        assert_eq!(item(&c).hint, "Pings  skill");
        c.skill = false;
        c.plugin = Some("diffs".into());
        assert_eq!(item(&c).hint, "Pings  diffs");
    }
}
