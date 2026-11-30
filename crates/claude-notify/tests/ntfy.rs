use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use claude_notify::ntfy::{Action, Message, NtfyError, Token, publish};
use serde_json::{Value, json};

struct Request {
    head: String,
    body: Value,
}

/// Serves one request with `response`, and returns the request's head and JSON body.
fn serve_once(response: String) -> (String, thread::JoinHandle<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
            head.push_str(&line);
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        stream.write_all(response.as_bytes()).unwrap();
        Request {
            head,
            body: serde_json::from_slice(&body).unwrap(),
        }
    });
    (base, handle)
}

fn http(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

const OK: &str = r#"{"id":"abc123","time":1764500000,"expires":1764543200,"event":"message","topic":"claude","message":"hi"}"#;

#[test]
fn posts_json_with_bearer_token() {
    let (base, server) = serve_once(http("200 OK", OK));
    let message = Message {
        title: Some("Build done".into()),
        body: "jupiter: claude finished".into(),
        priority: Some(4),
        tags: vec!["white_check_mark".into()],
        click: Some("https://example.com/x".into()),
        actions: vec![Action::Http {
            label: "Yes".into(),
            url: "https://ntfy.example/claude-reply-1".into(),
            method: None,
            headers: BTreeMap::from([("Authorization".into(), "Bearer t".into())]),
            body: Some("yes".into()),
            clear: true,
        }],
    };
    let published = publish(
        &format!("{base}/"),
        "claude",
        Some(&Token::new("tk_test".into())),
        &message,
    )
    .unwrap();
    assert_eq!(published.id, "abc123");
    assert_eq!(published.topic, "claude");

    let req = server.join().unwrap();
    let head = req.head.to_ascii_lowercase();
    assert!(head.starts_with("post / "), "{head}");
    assert!(head.contains("authorization: bearer tk_test\r\n"), "{head}");
    assert_eq!(
        req.body,
        json!({
            "topic": "claude",
            "message": "jupiter: claude finished",
            "title": "Build done",
            "priority": 4,
            "tags": ["white_check_mark"],
            "click": "https://example.com/x",
            "actions": [{
                "action": "http",
                "label": "Yes",
                "url": "https://ntfy.example/claude-reply-1",
                "headers": {"Authorization": "Bearer t"},
                "body": "yes",
                "clear": true
            }]
        })
    );
}

#[test]
fn minimal_message_without_token() {
    let (base, server) = serve_once(http("200 OK", OK));
    let message = Message {
        body: "hi".into(),
        ..Message::default()
    };
    publish(&base, "claude", None, &message).unwrap();

    let req = server.join().unwrap();
    assert!(!req.head.to_ascii_lowercase().contains("authorization"));
    assert_eq!(req.body, json!({"topic": "claude", "message": "hi"}));
}

#[test]
fn view_action_serialises() {
    let action = Action::View {
        label: "Open".into(),
        url: "https://example.com".into(),
        clear: false,
    };
    assert_eq!(
        serde_json::to_value(action).unwrap(),
        json!({"action": "view", "label": "Open", "url": "https://example.com"})
    );
}

#[test]
fn rejected_token_is_unauthorized() {
    let (base, server) = serve_once(http(
        "403 Forbidden",
        r#"{"code":40301,"http":403,"error":"forbidden"}"#,
    ));
    let message = Message {
        body: "hi".into(),
        ..Message::default()
    };
    let err = publish(
        &base,
        "claude",
        Some(&Token::new("tk_bad".into())),
        &message,
    )
    .unwrap_err();
    assert!(matches!(err, NtfyError::Unauthorized { status: 403 }));
    assert!(!err.to_string().contains("tk_bad"));
    server.join().unwrap();
}

#[test]
fn other_status_carries_the_body() {
    let (base, server) = serve_once(http(
        "429 Too Many Requests",
        r#"{"error":"limit reached"}"#,
    ));
    let message = Message {
        body: "hi".into(),
        ..Message::default()
    };
    let err = publish(&base, "claude", None, &message).unwrap_err();
    match err {
        NtfyError::Status { status, body } => {
            assert_eq!(status, 429);
            assert!(body.contains("limit reached"));
        }
        other => panic!("{other:?}"),
    }
    server.join().unwrap();
}

#[test]
fn priority_out_of_range_is_refused_before_sending() {
    let message = Message {
        body: "hi".into(),
        priority: Some(6),
        ..Message::default()
    };
    let err = publish("http://127.0.0.1:9", "claude", None, &message).unwrap_err();
    assert!(matches!(err, NtfyError::InvalidPriority(6)));
}

#[test]
fn unreachable_server_is_a_transport_error() {
    let message = Message {
        body: "hi".into(),
        ..Message::default()
    };
    let err = publish("http://127.0.0.1:9", "claude", None, &message).unwrap_err();
    assert!(matches!(err, NtfyError::Transport(_)), "{err:?}");
}
