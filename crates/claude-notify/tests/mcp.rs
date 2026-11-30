mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use claude_notify::mcp::{Notifier, NotifyParams, NotifyServer, describe};
use claude_notify::origin::Origin;
use claude_notify::reachability::Reachability;
use common::{DOWN, ID, Stub, write_config};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

fn notifier(config: PathBuf, reach: Reachability) -> Notifier {
    Notifier::new(config, Origin::new("jupiter", "claude"))
        .with_check(move |_| reach.clone())
        .with_time_zone(TimeZone::UTC)
}

fn text(r: &CallToolResult) -> String {
    let v = serde_json::to_value(r).unwrap();
    v["content"][0]["text"].as_str().unwrap().to_owned()
}

fn params(title: &str, body: &str) -> NotifyParams {
    NotifyParams {
        title: title.into(),
        body: body.into(),
        priority: None,
        tags: None,
    }
}

#[tokio::test]
async fn notify_publishes_with_host_and_project_and_reports_the_phone() {
    let dir = tempfile::tempdir().unwrap();
    let stub = Stub::start();
    let config = write_config(dir.path(), &stub.base, "phone = \"cepheus\"");
    let server = NotifyServer::new(notifier(config, Reachability::Online));

    let mut p = params("Build done", "all 182 tests pass");
    p.priority = Some(4);
    p.tags = Some(vec!["white_check_mark".into()]);
    let r = server.notify(Parameters(p)).await.unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    assert_eq!(text(&r), format!("sent (id {ID}); phone online"));
    assert_eq!(
        stub.requests(),
        [json!({
            "topic": "test",
            "title": "jupiter · claude: Build done",
            "message": "all 182 tests pass",
            "priority": 4,
            "tags": ["white_check_mark"],
        })]
    );
}

#[tokio::test]
async fn notify_says_when_the_phone_is_offline() {
    let dir = tempfile::tempdir().unwrap();
    let stub = Stub::start();
    let config = write_config(dir.path(), &stub.base, "");
    let last_seen: Timestamp = "2026-11-20T22:31:41Z".parse().unwrap();
    let server = NotifyServer::new(notifier(
        config,
        Reachability::Offline {
            last_seen: Some(last_seen),
        },
    ));
    let r = server.notify(Parameters(params("x", "y"))).await.unwrap();
    let t = text(&r);
    assert!(
        t.starts_with(&format!(
            "sent (id {ID}); phone offline since 2026-11-20 22:31;"
        )),
        "{t}"
    );
    assert!(t.contains("when the phone reconnects"), "{t}");
}

#[tokio::test]
async fn a_failed_publish_is_a_tool_error_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let config = write_config(dir.path(), DOWN, "");
    let server = NotifyServer::new(notifier(config, Reachability::Online));
    let r = server.notify(Parameters(params("x", "y"))).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(
        text(&r).starts_with("not sent: publishing failed"),
        "{}",
        text(&r)
    );

    let stub = Stub::answering("403 Forbidden");
    let config = write_config(dir.path(), &stub.base, "");
    let server = NotifyServer::new(notifier(config, Reachability::Online));
    let r = server.notify(Parameters(params("x", "y"))).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("HTTP 403"), "{}", text(&r));
}

#[tokio::test]
async fn a_bad_priority_is_a_tool_error() {
    let dir = tempfile::tempdir().unwrap();
    let stub = Stub::start();
    let config = write_config(dir.path(), &stub.base, "");
    let server = NotifyServer::new(notifier(config, Reachability::Online));
    let mut p = params("x", "y");
    p.priority = Some(9);
    let r = server.notify(Parameters(p)).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(stub.requests().is_empty());
}

#[tokio::test]
async fn a_missing_config_is_a_tool_error_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    let server = NotifyServer::new(notifier(dir.path().join("nope.toml"), Reachability::Online));
    let r = server.reachable().await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("nope.toml"), "{}", text(&r));
}

#[tokio::test]
async fn reachable_reports_the_phone_alone() {
    let dir = tempfile::tempdir().unwrap();
    let stub = Stub::start();
    let config = write_config(dir.path(), &stub.base, "");
    let server = NotifyServer::new(notifier(
        config,
        Reachability::Unknown {
            reason: "no phone configured".into(),
        },
    ));
    let r = server.reachable().await.unwrap();
    assert_eq!(text(&r), "phone reachability unknown (no phone configured)");
    assert!(stub.requests().is_empty());
}

#[test]
fn describe_gives_the_time_alone_when_last_seen_today() {
    let now: Timestamp = "2026-11-30T15:00:00Z".parse().unwrap();
    let seen: Timestamp = "2026-11-30T14:02:00Z".parse().unwrap();
    let d = describe(
        &Reachability::Offline {
            last_seen: Some(seen),
        },
        now,
        &TimeZone::UTC,
    );
    assert!(d.starts_with("phone offline since 14:02; "), "{d}");
    let d = describe(
        &Reachability::Offline { last_seen: None },
        now,
        &TimeZone::UTC,
    );
    assert!(d.starts_with("phone offline; "), "{d}");
}

#[test]
fn the_binary_serves_notify_and_reachable_over_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let stub = Stub::start();
    let config = write_config(dir.path(), &stub.base, "");
    let repo = dir.path().join("myrepo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-notify"))
        .arg("--config")
        .arg(&config)
        .arg("mcp")
        .arg("--state-dir")
        .arg(dir.path().join("state"))
        .current_dir(&repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |msg: &str, reply: bool| -> Value {
        stdin.write_all(msg.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
        if !reply {
            return Value::Null;
        }
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
    };

    let init = ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        true,
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "claude-notify");
    ask(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        false,
    );

    let list = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, true);
    let tools = list["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["answer", "ask", "notify", "reachable"]);
    let notify = tools.iter().find(|t| t["name"] == "notify").unwrap();
    let required = notify["inputSchema"]["required"].as_array().unwrap();
    assert!(required.contains(&json!("title")) && required.contains(&json!("body")));

    let call = ask(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"notify","arguments":{"title":"hello","body":"from the test"}}}"#,
        true,
    );
    assert_ne!(call["result"]["isError"], true, "{call}");
    let reply = call["result"]["content"][0]["text"].as_str().unwrap();
    // No `phone` in the config, so the real check says so without running tailscale.
    assert_eq!(
        reply,
        format!("sent (id {ID}); phone reachability unknown (no phone configured)")
    );
    let sent = stub.requests();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]["title"]
            .as_str()
            .unwrap()
            .ends_with(" · myrepo: hello"),
        "{}",
        sent[0]["title"]
    );

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success(), "{status}");
}
