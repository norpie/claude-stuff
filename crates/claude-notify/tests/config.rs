use std::path::Path;

use claude_notify::config::{Config, DEFAULT_LONG_TURN_SECS, DEFAULT_TOPIC, Hooks};

#[test]
fn all_fields() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("token"), "tk_secret\n").unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        r#"
server = "https://jupiter.example.ts.net/"
topic = "alerts"
token_file = "token"
phone = "cepheus"
"#,
    )
    .unwrap();

    let c = Config::load(&path).unwrap();
    assert_eq!(c.server, "https://jupiter.example.ts.net/");
    assert_eq!(c.topic, "alerts");
    assert!(c.token.is_some());
    assert_eq!(c.phone.as_deref(), Some("cepheus"));
}

#[test]
fn app_links_name_the_session() {
    let path = Path::new("c.toml");
    let on = Config::parse("server = \"https://n\"", path).unwrap();
    assert_eq!(
        on.app_link(Some("85665504-90db-478f")).as_deref(),
        Some("claude-app://session/85665504-90db-478f")
    );
    assert_eq!(on.app_link(None), None);
    assert_eq!(on.app_link(Some("../x")), None);
    assert_eq!(on.app_link(Some(" ")), None);
    let off = Config::parse("server = \"https://n\"\napp_links = false", path).unwrap();
    assert_eq!(off.app_link(Some("s1")), None);
}

#[test]
fn optional_fields_default() {
    let c = Config::parse(
        r#"server = "http://127.0.0.1:2586""#,
        Path::new("/x/config.toml"),
    )
    .unwrap();
    assert_eq!(c.topic, DEFAULT_TOPIC);
    assert!(c.token.is_none());
    assert!(c.phone.is_none());
}

#[test]
fn token_is_redacted_in_debug() {
    let dir = tempfile::tempdir().unwrap();
    let token = dir.path().join("token");
    std::fs::write(&token, "tk_secret").unwrap();
    let text = format!(
        "server = \"http://localhost\"\ntoken_file = {:?}",
        token.display().to_string()
    );
    let c = Config::parse(&text, Path::new("/elsewhere/config.toml")).unwrap();
    let debug = format!("{c:?}");
    assert!(!debug.contains("tk_secret"), "{debug}");
}

fn parse_err(text: &str) -> String {
    format!(
        "{:#}",
        Config::parse(text, Path::new("/x/config.toml")).unwrap_err()
    )
}

#[test]
fn missing_server_is_named() {
    let e = parse_err(r#"topic = "claude""#);
    assert!(
        e.contains("/x/config.toml") && e.contains("`server`"),
        "{e}"
    );
}

#[test]
fn server_needs_a_scheme() {
    let e = parse_err(r#"server = "jupiter:2586""#);
    assert!(e.contains("http://"), "{e}");
}

#[test]
fn unknown_field_is_an_error() {
    let e = parse_err("server = \"http://localhost\"\ntopc = \"claude\"");
    assert!(e.contains("topc"), "{e}");
}

#[test]
fn hook_settings_default_off_with_a_two_minute_threshold() {
    let c = Config::parse(
        r#"server = "http://localhost""#,
        Path::new("/x/config.toml"),
    )
    .unwrap();
    assert_eq!(c.long_turn_secs, DEFAULT_LONG_TURN_SECS);
    assert_eq!(DEFAULT_LONG_TURN_SECS, 120);
    assert_eq!(
        c.hooks,
        Hooks {
            notification: false,
            stop: false
        }
    );
}

#[test]
fn hook_settings_can_be_set() {
    let c = Config::parse(
        "server = \"http://localhost\"\nlong_turn_secs = 300\n[hooks]\nstop = true",
        Path::new("/x/config.toml"),
    )
    .unwrap();
    assert_eq!(c.long_turn_secs, 300);
    assert!(!c.hooks.notification && c.hooks.stop);
}

#[test]
fn unknown_hook_key_is_an_error() {
    let e = parse_err("server = \"http://localhost\"\n[hooks]\nnotifications = false");
    assert!(e.contains("notifications"), "{e}");
}

#[test]
fn missing_token_file_is_named() {
    let e = parse_err("server = \"http://localhost\"\ntoken_file = \"nope\"");
    assert!(e.contains("token_file") && e.contains("/x/nope"), "{e}");
}

#[test]
fn missing_config_file_is_named() {
    let e = format!(
        "{:#}",
        Config::load(Path::new("/nonexistent/claude-notify.toml")).unwrap_err()
    );
    assert!(e.contains("/nonexistent/claude-notify.toml"), "{e}");
}
