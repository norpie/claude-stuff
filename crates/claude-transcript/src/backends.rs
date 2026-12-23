//! What a client says and offers for a session by the backend that runs it. Claude's screens and
//! words stay as they are; the rest goes by what the hub sends.

use claude_hub::protocol::{LimitInfo, StartOptions};

use crate::transcript::Item;

/// The backend a session without a name for one has.
pub const CLAUDE: &str = "claude";

/// The backend's id when it isn't Claude.
pub fn other(backend: Option<&str>) -> Option<&str> {
    backend.filter(|b| *b != CLAUDE)
}

/// The name the hub gives the backend; its id while the hub hasn't said.
pub fn name(options: Option<&StartOptions>, id: &str) -> String {
    options
        .and_then(|o| o.backends.iter().find(|b| b.id == id))
        .map_or_else(|| id.to_string(), |b| b.name.clone())
}

/// What a start on one backend may ask.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offer {
    pub models: Vec<String>,
    pub default_model: Option<String>,
    pub agents: bool,
}

/// What a start on `backend` (None: Claude) may ask. A hub that lists no backends has Claude
/// alone, and offers nothing for another.
pub fn offer(options: &StartOptions, backend: Option<&str>) -> Offer {
    let id = backend.unwrap_or(CLAUDE);
    match options.backends.iter().find(|b| b.id == id) {
        Some(b) => Offer {
            models: b.models.clone(),
            default_model: b.default_model.clone(),
            agents: b.agents,
        },
        None if id == CLAUDE => Offer {
            models: options.models.clone(),
            default_model: options.default_model.clone(),
            agents: true,
        },
        None => Offer::default(),
    }
}

/// `5h 12% · weekly 3%`.
pub fn limits_line(limits: &[LimitInfo]) -> String {
    let parts: Vec<String> = limits
        .iter()
        .map(|l| format!("{} {:.0}%", l.label, l.percent))
        .collect();
    parts.join(" · ")
}

/// Why a start failed, for the reasons that come from backends.
pub fn start_why(reason: &str) -> Option<&'static str> {
    match reason {
        "unknown_backend" => Some("The hub doesn't offer that backend."),
        "launch_failed" => Some("The session couldn't be started."),
        _ => None,
    }
}

/// Why a session ended, for the ends that only a backend's session has.
pub fn end_why(reason: &str) -> Option<&'static str> {
    match reason {
        "hub_stopped" => Some("the hub stopped"),
        "closed" => Some("closed by its backend"),
        _ => None,
    }
}

/// Why the session of the backend called `name` refused a command, where the words for Claude's
/// don't hold.
pub fn command_why(reason: &str, name: &str) -> Option<String> {
    match reason {
        "unsupported" => Some(format!("{name} can't do that")),
        "unknown_model" => Some(format!("{name} doesn't list that model")),
        "unknown_command" => Some(format!("{name} has no such command")),
        _ => None,
    }
}

/// Rewords the refused commands among a conversation's items for the backend called `name`.
pub fn reword(items: &mut [Item], name: &str) {
    for item in items {
        if let Item::Command {
            reason: Some(reason),
            ..
        } = item
            && let Some(words) = command_why(reason, name)
        {
            *reason = words;
        }
    }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::BackendOptions;

    use super::*;

    fn options(backends: Vec<BackendOptions>) -> StartOptions {
        StartOptions {
            roots: vec!["/r".into()],
            models: vec!["opus".into()],
            default_model: Some("opus".into()),
            backends,
        }
    }

    fn codex() -> BackendOptions {
        BackendOptions {
            id: "codex".into(),
            name: "Codex".into(),
            models: vec!["gpt".into()],
            default_model: None,
            agents: false,
        }
    }

    #[test]
    fn a_backend_offers_what_the_hub_says_for_it() {
        let alone = options(Vec::new());
        let claude = Offer {
            models: vec!["opus".into()],
            default_model: Some("opus".into()),
            agents: true,
        };
        assert_eq!(offer(&alone, None), claude);
        assert_eq!(offer(&alone, Some("codex")), Offer::default());
        let both = options(vec![codex()]);
        assert_eq!(offer(&both, None), claude);
        assert_eq!(offer(&both, Some("codex")).models, ["gpt"]);
        assert_eq!(name(Some(&both), "codex"), "Codex");
        assert_eq!(name(Some(&alone), "codex"), "codex");
        assert_eq!(name(None, "codex"), "codex");
        assert_eq!(other(Some("claude")), None);
        assert_eq!(other(Some("codex")), Some("codex"));
    }

    #[test]
    fn limits_and_reasons_are_worded() {
        let limit = |label: &str, percent| LimitInfo {
            label: label.into(),
            percent,
            resets_ms: None,
        };
        assert_eq!(
            limits_line(&[limit("5h", 12.4), limit("weekly", 3.0)]),
            "5h 12% · weekly 3%"
        );
        assert_eq!(limits_line(&[]), "");
        for reason in ["unknown_backend", "launch_failed"] {
            assert!(start_why(reason).is_some(), "{reason}");
        }
        for reason in ["hub_stopped", "closed"] {
            assert!(end_why(reason).is_some(), "{reason}");
        }
        assert_eq!(end_why("exit"), None);
        assert_eq!(
            command_why("unsupported", "Codex").as_deref(),
            Some("Codex can't do that")
        );
        assert_eq!(command_why("no_result", "Codex"), None);
    }
}
