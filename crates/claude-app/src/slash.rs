//! Typed command lines (`/compact keep notes`) and how the transcript words them.

/// The command and arguments of a typed command line: trimmed text starting with `/`, a name of
/// lowercase letters, digits, `:`, `_` and `-` (starting with a letter) that ends at whitespace or
/// the end of the text. `/home/x` and `/ x` aren't commands.
pub fn parse(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim().strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (name, args) = rest.split_at(end);
    let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, ':' | '_' | '-'));
    valid.then(|| (name, args.trim()))
}

/// The typed line for a command and its arguments.
pub fn line(name: &str, args: &str) -> String {
    if args.is_empty() {
        format!("/{name}")
    } else {
        format!("/{name} {args}")
    }
}

/// The event text for a command.
pub fn describe(name: &str, args: &str) -> String {
    let with = |plain: &str, joined: &str| {
        if args.is_empty() {
            plain.to_string()
        } else {
            format!("{joined} {args}")
        }
    };
    let plain = match name {
        "model" => return with("Changed the model", "Changed the model to"),
        "resume" => return with("Resumed a session", "Resumed"),
        "rename" => return with("Renamed the session", "Renamed the session to"),
        "compact" => "Requested compaction",
        "clear" => "Cleared the conversation",
        "context" => "Showed the context",
        "cost" | "usage" => "Showed the usage",
        "status" => "Showed the status",
        "help" => "Showed the help",
        "init" => "Requested a CLAUDE.md",
        "review" => "Requested a review",
        "security-review" => "Requested a security review",
        "memory" => "Opened the memory files",
        "config" => "Opened the settings",
        "agents" => "Opened the agents",
        "mcp" => "Opened the MCP servers",
        "hooks" => "Opened the hooks",
        "permissions" => "Opened the permissions",
        "plugin" => "Opened the plugins",
        "reload-plugins" => "Reloaded the plugins",
        "reload-skills" => "Reloaded the skills",
        "export" => "Exported the conversation",
        "rewind" => "Rewound the conversation",
        "add-dir" => "Added a directory",
        "output-style" => "Changed the output style",
        "todos" => "Showed the todos",
        "doctor" => "Ran the checks",
        "exit" | "quit" => "Ended the session",
        "login" => "Logged in",
        "logout" => "Logged out",
        _ => {
            let ran = format!("Ran /{name}");
            return if args.is_empty() {
                ran
            } else {
                format!("{ran}: {args}")
            };
        }
    };
    if args.is_empty() {
        plain.to_string()
    } else {
        format!("{plain}: {args}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_command_lines_only() {
        assert_eq!(parse("/compact"), Some(("compact", "")));
        assert_eq!(
            parse("  /compact  keep notes\n"),
            Some(("compact", "keep notes"))
        );
        assert_eq!(
            parse("/plugin:run-it x\ny"),
            Some(("plugin:run-it", "x\ny"))
        );
        assert_eq!(parse("/a1_b"), Some(("a1_b", "")));
        for no in [
            "/home/x",
            "/ x",
            "/Tmp",
            "/",
            "compact",
            "/1a",
            "/a.b",
            "go /compact",
        ] {
            assert_eq!(parse(no), None, "{no}");
        }
    }

    #[test]
    fn describes_commands() {
        assert_eq!(describe("compact", ""), "Requested compaction");
        assert_eq!(
            describe("compact", "keep notes"),
            "Requested compaction: keep notes"
        );
        assert_eq!(describe("model", ""), "Changed the model");
        assert_eq!(describe("model", "opus"), "Changed the model to opus");
        assert_eq!(describe("resume", "abc"), "Resumed abc");
        assert_eq!(describe("rename", "demo"), "Renamed the session to demo");
        assert_eq!(describe("cost", ""), "Showed the usage");
        assert_eq!(describe("quit", ""), "Ended the session");
        assert_eq!(describe("frobnicate", ""), "Ran /frobnicate");
        assert_eq!(describe("frobnicate", "a b"), "Ran /frobnicate: a b");
        assert_eq!(line("x", ""), "/x");
        assert_eq!(line("x", "a b"), "/x a b");
    }
}
