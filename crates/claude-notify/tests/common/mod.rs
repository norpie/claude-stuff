//! A stub ntfy server for the hook and MCP tests.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

pub const ID: &str = "abc123";

/// A `GET` the stub answered: the path with its query, and the `Authorization` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Get {
    pub path: String,
    pub auth: Option<String>,
}

/// Answers every `POST /` like ntfy (or with `status`), and keeps each request's JSON body.
/// `GET /<topics>/json?...` returns the replies added with [`Stub::reply`] on those topics.
pub struct Stub {
    pub base: String,
    requests: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<Vec<Value>>>,
    gets: Arc<Mutex<Vec<Get>>>,
}

impl Stub {
    pub fn start() -> Self {
        Self::answering("200 OK")
    }

    pub fn answering(status: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let replies: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let gets = Arc::new(Mutex::new(Vec::new()));
        let (seen, stored, got) = (
            Arc::clone(&requests),
            Arc::clone(&replies),
            Arc::clone(&gets),
        );
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap_or(0);
                let mut length = 0;
                let mut auth = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if lower.starts_with("authorization:") {
                        auth = Some(line["authorization:".len()..].trim().to_owned());
                    }
                }
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_owned();
                let path = parts.next().unwrap_or("").to_owned();
                let (code, answer) = if method == "GET" {
                    got.lock().unwrap().push(Get {
                        path: path.clone(),
                        auth,
                    });
                    let topics: Vec<&str> = path
                        .trim_start_matches('/')
                        .split('/')
                        .next()
                        .unwrap_or("")
                        .split(',')
                        .collect();
                    let lines: String = stored
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|m| topics.contains(&m["topic"].as_str().unwrap_or("")))
                        .map(|m| format!("{m}\n"))
                        .collect();
                    if status.starts_with('2') {
                        (status, lines)
                    } else {
                        (status, "nope".to_owned())
                    }
                } else {
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let topic = request["topic"].as_str().unwrap_or("").to_owned();
                    seen.lock().unwrap().push(request);
                    let answer = if status.starts_with('2') {
                        format!(
                            r#"{{"id":"{ID}","time":1796048010,"event":"message","topic":"{topic}"}}"#
                        )
                    } else {
                        "nope".to_owned()
                    };
                    (status, answer)
                };
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                        answer.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Self {
            base,
            requests,
            replies,
            gets,
        }
    }

    pub fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }

    /// A message on `topic`, as the phone's button publishes it.
    pub fn reply(&self, topic: &str, message: &str) {
        let mut replies = self.replies.lock().unwrap();
        let n = replies.len();
        replies.push(json!({
            "id": format!("r{n}"),
            "time": 1796048020,
            "event": "message",
            "topic": topic,
            "message": message,
        }));
    }

    pub fn gets(&self) -> Vec<Get> {
        self.gets.lock().unwrap().clone()
    }
}

/// Writes `config.toml` in `dir` for `server`, with `extra` lines appended.
pub fn write_config(dir: &Path, server: &str, extra: &str) -> PathBuf {
    let path = dir.join("config.toml");
    std::fs::write(
        &path,
        format!("server = \"{server}\"\ntopic = \"test\"\n{extra}\n"),
    )
    .unwrap();
    path
}

/// A server nothing listens on.
pub const DOWN: &str = "http://127.0.0.1:9";
