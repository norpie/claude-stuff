//! A stub ntfy server for the hook and MCP tests.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;

pub const ID: &str = "abc123";

/// Answers every `POST /` like ntfy (or with `status`), and keeps each request's JSON body.
pub struct Stub {
    pub base: String,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Stub {
    pub fn start() -> Self {
        Self::answering("200 OK")
    }

    pub fn answering(status: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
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
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                        answer.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Self { base, requests }
    }

    pub fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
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
