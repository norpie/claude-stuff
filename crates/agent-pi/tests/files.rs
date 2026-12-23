use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use agent_pi::files::{HistoryError, Image, Page, SessionFiles, history, tool_image};
use claude_hub::protocol::{Block, Row};
use serde_json::{Value, json};
use tempfile::TempDir;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn header(id: &str, cwd: &str) -> Value {
    json!({"type": "session", "version": 3, "id": id,
           "timestamp": "1970-01-01T00:00:01.000Z", "cwd": cwd})
}

fn user(id: &str, parent: Option<&str>, content: &str) -> Value {
    json!({"type": "message", "id": id, "parentId": parent,
           "timestamp": "1970-01-01T00:00:02.000Z",
           "message": {"role": "user", "content": [{"type": "text", "text": content}]}})
}

fn write(path: &Path, lines: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(path, text).unwrap();
}

fn texts(rows: &[Row]) -> Vec<&str> {
    rows.iter()
        .map(|r| match &r.blocks[0] {
            Block::Text { text, .. } => text.as_str(),
            other => panic!("no text: {other:?}"),
        })
        .collect()
}

fn ids(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.uuid.as_str()).collect()
}

#[test]
fn pages_join_to_the_whole_history() {
    let path = fixture("session-stop.jsonl");
    let whole = history(&path, None, None, 1000).unwrap();
    assert!(whole.start);
    assert_eq!(whole.rows.len(), 15);
    assert!(whole.rows.iter().all(|r| r.door == "history"));
    assert_eq!(history(&path, None, None, 15).unwrap(), whole);

    let mut rows: Vec<Row> = Vec::new();
    let mut before = None;
    loop {
        let page = history(&path, None, before.as_deref(), 2).unwrap();
        before = page.rows.first().map(|r| r.uuid.clone());
        rows.splice(0..0, page.rows);
        assert_eq!(page.start, rows.len() == whole.rows.len());
        if page.start {
            break;
        }
    }
    assert_eq!(rows, whole.rows);
}

#[test]
fn a_page_may_end_inside_an_entry() {
    let path = fixture("session-stop.jsonl");
    let page = history(&path, None, Some("f331b0cc/end"), 2).unwrap();
    assert_eq!(ids(&page.rows), ["69e3afad", "f331b0cc"]);
    assert!(!page.start);

    let first = history(&path, None, Some("83ffcbb9"), 2).unwrap();
    assert_eq!(
        first,
        Page {
            rows: Vec::new(),
            start: true
        }
    );
}

#[test]
fn an_unknown_row_or_leaf() {
    let path = fixture("session-stop.jsonl");
    for before in ["nothing", "83ffcbb9/end", "8aa40dd7"] {
        let error = history(&path, None, Some(before), 2).unwrap_err();
        assert!(
            matches!(&error, HistoryError::UnknownRow(row) if row == before),
            "{error}"
        );
    }
    let error = history(&path, Some("nothing"), None, 2).unwrap_err();
    assert!(matches!(error, HistoryError::UnknownRow(_)), "{error}");
}

#[test]
fn only_the_leafs_branch_is_given() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("s.jsonl");
    write(
        &path,
        &[
            header("s", "/w"),
            user("a", None, "root"),
            user("b", Some("a"), "first try"),
            user("c", Some("a"), "second try"),
        ],
    );
    let page = history(&path, None, None, 10).unwrap();
    assert_eq!(texts(&page.rows), ["root", "second try"]);
    let page = history(&path, Some("b"), None, 10).unwrap();
    assert_eq!(texts(&page.rows), ["root", "first try"]);
    // A row of the other branch.
    assert!(history(&path, None, Some("b"), 10).is_err());
}

#[test]
fn bad_half_written_and_looping_lines() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("s.jsonl");
    let text = format!(
        "{}\n{}\nnot json\n{}\n{{\"type\":\"message\",\"id\":\"c\",\"parentId\":\"b\",\"mess",
        header("s", "/w"),
        user("a", Some("b"), "one"),
        user("b", Some("a"), "two"),
    );
    fs::write(&path, text).unwrap();
    let page = history(&path, None, None, 10).unwrap();
    assert_eq!(texts(&page.rows), ["one", "two"]);
    assert!(page.start);
}

/// A session file in `folder`, last written `age` seconds into the epoch.
fn session(agent_dir: &Path, folder: &str, id: &str, age: u64, lines: &[Value]) -> PathBuf {
    let path = agent_dir
        .join("sessions")
        .join(folder)
        .join(format!("2026-01-01T00-00-00-000Z_{id}.jsonl"));
    write(&path, lines);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(age))
        .unwrap();
    path
}

#[test]
fn sessions_are_listed_and_found() {
    let dir = TempDir::new().unwrap();
    let agent = dir.path();
    let named = session(
        agent,
        "--w-a-b--",
        "named",
        100,
        &[
            header("named", "/w/a-b"),
            json!({"type": "model_change", "id": "m", "parentId": null,
                   "provider": "p", "modelId": "old"}),
            user("u", Some("m"), "the prompt"),
            json!({"type": "session_info", "id": "i", "parentId": "u", "name": "first name"}),
            json!({"type": "model_change", "id": "n", "parentId": "i",
                   "provider": "p", "modelId": "/models/new.gguf"}),
            json!({"type": "session_info", "id": "j", "parentId": "n", "name": "the name"}),
        ],
    );
    let long = format!("{}\nsecond line", "x".repeat(300));
    session(
        agent,
        "--w-a-b--",
        "prompted",
        200,
        &[
            header("prompted", "/w/a-b"),
            user("u", None, &long),
            user("v", Some("u"), "a later prompt"),
        ],
    );
    // `/w/a/b` has the same folder name.
    session(
        agent,
        "--w-a-b--",
        "other",
        300,
        &[header("other", "/w/a/b")],
    );
    session(
        agent,
        "--x--",
        "elsewhere",
        50,
        &[header("elsewhere", "/x")],
    );

    let files = SessionFiles::new(agent);
    let all = files.list(None, 10).unwrap();
    let found: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(found, ["other", "prompted", "named", "elsewhere"]);
    assert_eq!(files.list(None, 2).unwrap(), all[..2]);

    let here = files.list(Some(Path::new("/w/a-b/")), 10).unwrap();
    assert_eq!(here, all[1..3]);
    assert_eq!(files.list(Some(Path::new("/w/a-b")), 1).unwrap(), all[1..2]);
    assert!(files.list(Some(Path::new("/none")), 10).unwrap().is_empty());

    assert_eq!(here[0].title, "x".repeat(200));
    assert_eq!(here[0].model, None);
    let session = &here[1];
    assert_eq!(session.title, "the name");
    assert_eq!(session.cwd, "/w/a-b");
    assert_eq!(session.model.as_deref(), Some("p//models/new.gguf"));
    assert_eq!(session.created_ms, 1000);
    assert_eq!(session.updated_ms, 100_000);
    assert_eq!(session.path, named);
    assert_eq!(all[0].title, "");

    assert_eq!(files.find("named"), Some(named));
    assert_eq!(files.find("nam"), None);
    assert_eq!(files.find("../named"), None);
    assert_eq!(files.find(""), None);
}

#[test]
fn a_recorded_file_is_listed_and_a_missing_directory_is_empty() {
    let dir = TempDir::new().unwrap();
    let files = SessionFiles::new(dir.path());
    assert!(files.list(None, 10).unwrap().is_empty());
    assert_eq!(files.find("a"), None);

    let id = "01a2a0c1-3e1b-726b-9505-2a8a700f9783";
    let folder = dir.path().join("sessions/--work--");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(
        fixture("session-stop.jsonl"),
        folder.join(format!("2026-12-23T02-35-48-635Z_{id}.jsonl")),
    )
    .unwrap();
    let listed = files.list(Some(Path::new("/work")), 10).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(
        listed[0].title,
        "Run `sleep 30; echo late > late.txt` with bash."
    );
    assert!(
        listed[0]
            .model
            .as_deref()
            .unwrap()
            .starts_with("llamacpp//models/")
    );
}

#[test]
fn a_results_image() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("s.jsonl");
    write(
        &path,
        &[
            header("s", "/w"),
            json!({"type": "message", "id": "a", "parentId": null, "message": {
                "role": "toolResult", "toolCallId": "call", "content": [
                    {"type": "text", "text": "two"},
                    {"type": "image", "data": "b25l", "mimeType": "image/png"},
                    {"type": "image", "data": "dHdv", "mimeType": "image/jpeg"},
                ],
            }}),
        ],
    );
    assert_eq!(
        tool_image(&path, "call", 1).unwrap(),
        Some(Image {
            media_type: "image/jpeg".into(),
            data: "dHdv".into(),
        })
    );
    assert_eq!(tool_image(&path, "call", 2).unwrap(), None);
    assert_eq!(tool_image(&path, "cal", 0).unwrap(), None);
}
