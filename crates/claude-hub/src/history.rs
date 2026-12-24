//! Older rows of a conversation, read from the session's transcript files on demand: the file is
//! read backwards from the end, or from a row a page already found, so a page costs about its own
//! size however long the file is.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::protocol::{Block, ResultImage, Role, Row};

/// The door of every row a page holds: the transcript doesn't record the live one.
pub const DOOR: &str = "history";
pub const DEFAULT_LIMIT: usize = 100;
pub const MAX_LIMIT: usize = 500;
/// The mod's limits (`plugins/hub/hooks/register.ts`), in UTF-16 units as JavaScript counts.
const TEXT_MAX: usize = 8000;
const INPUT_STRING_MAX: usize = 2000;
const INPUT_DEPTH_MAX: usize = 8;
const CHUNK: u64 = 256 * 1024;
const ANCHOR_FILES_MAX: usize = 64;
const ANCHORS_PER_FILE_MAX: usize = 20_000;

#[derive(Debug)]
pub enum HistoryError {
    /// `before` is in no row of the file.
    UnknownRow,
    Io(io::Error),
}

impl From<io::Error> for HistoryError {
    fn from(e: io::Error) -> Self {
        HistoryError::Io(e)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Oldest first.
    pub rows: Vec<Row>,
    pub start: bool,
}

/// A main transcript's subagent file: `<dir>/<stem>/subagents/agent-<id>.jsonl`.
pub fn agent_path(main: &Path, agent_id: &str) -> Option<PathBuf> {
    if !is_plain_id(agent_id) {
        return None;
    }
    let stem = main.file_stem()?;
    Some(
        main.with_file_name(stem)
            .join("subagents")
            .join(format!("agent-{agent_id}.jsonl")),
    )
}

/// Ids that are safe as a file name part.
pub fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A session's transcript under `projects` (`~/.claude/projects`): `<projects>/<any>/<id>.jsonl`.
pub fn find_transcript(projects: &Path, session_id: &str) -> Option<PathBuf> {
    if !is_plain_id(session_id) {
        return None;
    }
    let name = format!("{session_id}.jsonl");
    std::fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|dir| dir.path().join(&name))
        .find(|p| p.is_file())
}

/// Where each row a page returned starts in its file, so the next page reads on from there.
#[derive(Debug, Default)]
pub struct Anchors {
    files: HashMap<PathBuf, FileAnchors>,
}

#[derive(Debug)]
struct FileAnchors {
    dev: u64,
    ino: u64,
    offsets: HashMap<String, u64>,
}

impl Anchors {
    fn get(&self, path: &Path, meta: &std::fs::Metadata, uuid: &str) -> Option<u64> {
        let f = self.files.get(path)?;
        if f.dev != meta.dev() || f.ino != meta.ino() {
            return None;
        }
        f.offsets.get(uuid).copied()
    }

    fn put(&mut self, path: &Path, meta: &std::fs::Metadata, found: &[(String, u64)]) {
        if !self.files.contains_key(path) && self.files.len() >= ANCHOR_FILES_MAX {
            self.files.clear();
        }
        let f = self
            .files
            .entry(path.to_path_buf())
            .or_insert_with(|| FileAnchors {
                dev: meta.dev(),
                ino: meta.ino(),
                offsets: HashMap::new(),
            });
        if f.dev != meta.dev() || f.ino != meta.ino() || f.offsets.len() >= ANCHORS_PER_FILE_MAX {
            f.dev = meta.dev();
            f.ino = meta.ino();
            f.offsets.clear();
        }
        f.offsets.extend(found.iter().cloned());
    }

    /// Up to `limit` rows before the row `before` (the newest without it), from the file at `path`.
    /// `agent_id` is the conversation's: its rows carry it, and the main file's rows of an agent
    /// are left out.
    pub fn page(
        &mut self,
        path: &Path,
        agent_id: Option<&str>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, HistoryError> {
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        let len = meta.len();
        let end = match before {
            None => len,
            Some(uuid) => {
                let cached = self
                    .get(path, &meta, uuid)
                    .filter(|&at| line_has_uuid(&mut file, at, uuid).unwrap_or(false));
                match cached {
                    Some(at) => at,
                    None => find_row(&mut file, len, uuid)?.ok_or(HistoryError::UnknownRow)?,
                }
            }
        };
        let mut lines = Backward::new(&mut file, end, before.is_none());
        let mut found: Vec<(Row, u64)> = Vec::new();
        let mut start = true;
        while let Some((at, line)) = lines.next_line()? {
            let Some(row) = row_from_line(&line, agent_id) else {
                continue;
            };
            if found.len() == limit {
                start = false;
                break;
            }
            found.push((row, at));
        }
        found.reverse();
        let mut offsets: Vec<(String, u64)> =
            found.iter().map(|(r, at)| (r.uuid.clone(), *at)).collect();
        if let Some(uuid) = before {
            offsets.push((uuid.to_string(), end));
        }
        self.put(path, &meta, &offsets);
        Ok(Page {
            rows: found.into_iter().map(|(r, _)| r).collect(),
            start,
        })
    }
}

/// For each row of `sent`, the folded prompts filed right after it in the main conversation, oldest
/// first. The mod reads its rows back without them; those filed after a row it didn't send are left
/// out.
pub fn folded_after(path: &Path, sent: &HashSet<&str>) -> io::Result<HashMap<String, Vec<Row>>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut lines = Backward::new(&mut file, len, true);
    let mut after = HashMap::new();
    let mut held = Vec::new();
    let (mut met, mut passed) = (0, 0);
    while met < sent.len() && passed < MAX_LIMIT {
        let Some((_, line)) = lines.next_line()? else {
            break;
        };
        let Some(row) = row_from_line(&line, None) else {
            continue;
        };
        if is_attachment(&line) {
            held.push(row);
            continue;
        }
        passed += 1;
        if sent.contains(row.uuid.as_str()) {
            met += 1;
            if !held.is_empty() {
                held.reverse();
                after.insert(row.uuid, std::mem::take(&mut held));
            }
        } else if matches!(row.role, Role::User | Role::Assistant)
            && !row.is_meta
            && row.name.is_none()
        {
            held.clear();
        }
    }
    Ok(after)
}

fn is_attachment(line: &[u8]) -> bool {
    #[derive(serde::Deserialize)]
    struct Head {
        r#type: String,
    }
    serde_json::from_slice::<Head>(line).is_ok_and(|h| h.r#type == "attachment")
}

/// Reads a file's lines from `end` backwards, each with its starting offset.
struct Backward<'a> {
    file: &'a mut File,
    /// Where `buf` starts in the file.
    pos: u64,
    buf: Vec<u8>,
    /// The bytes after the last newline are a line still being written.
    skip_partial: bool,
}

impl<'a> Backward<'a> {
    fn new(file: &'a mut File, end: u64, skip_partial: bool) -> Self {
        Backward {
            file,
            pos: end,
            buf: Vec::new(),
            skip_partial,
        }
    }

    fn next_line(&mut self) -> io::Result<Option<(u64, Vec<u8>)>> {
        loop {
            if let Some(i) = self.buf.iter().rposition(|&b| b == b'\n') {
                let line = self.buf.split_off(i + 1);
                self.buf.truncate(i);
                let partial = std::mem::take(&mut self.skip_partial);
                if line.is_empty() || partial {
                    continue;
                }
                return Ok(Some((self.pos + i as u64 + 1, line)));
            }
            if self.pos == 0 {
                let partial = std::mem::take(&mut self.skip_partial);
                if self.buf.is_empty() || partial {
                    self.buf.clear();
                    return Ok(None);
                }
                return Ok(Some((0, std::mem::take(&mut self.buf))));
            }
            let from = self.pos.saturating_sub(CHUNK);
            let mut chunk = vec![0; (self.pos - from) as usize];
            self.file.seek(SeekFrom::Start(from))?;
            self.file.read_exact(&mut chunk)?;
            chunk.append(&mut self.buf);
            self.buf = chunk;
            self.pos = from;
        }
    }
}

/// The largest file a `SendUserFile` image may be.
pub const TOOL_IMAGE_MAX: u64 = 10 * 1024 * 1024;

/// An image of the tool call `tool_use_id`, from the transcript at `transcript`: the `index`th image
/// of the call's `tool_result` (a `Read`), or the file the `index`th entry of a `SendUserFile`
/// call's `input.files` names, read from disk. `Err` is `not_found`, `not_image`, `too_big` or
/// `read_failed`.
pub fn tool_image(
    transcript: &Path,
    tool_use_id: &str,
    index: usize,
) -> Result<(String, Vec<u8>), &'static str> {
    let mut file = File::open(transcript).map_err(|_| "read_failed")?;
    let len = file.metadata().map_err(|_| "read_failed")?.len();
    let needle = format!("\"{tool_use_id}\"");
    let mut lines = Backward::new(&mut file, len, false);
    while let Some((_, line)) = lines.next_line().map_err(|_| "read_failed")? {
        if !std::str::from_utf8(&line).is_ok_and(|s| s.contains(&needle)) {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let Some(Value::Array(blocks)) = value.pointer("/message/content") else {
            continue;
        };
        for b in blocks {
            let id = |key: &str| b.get(key).and_then(Value::as_str) == Some(tool_use_id);
            match b.get("type").and_then(Value::as_str) {
                Some("tool_result") if id("tool_use_id") => {
                    let images = b
                        .get("content")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|c| c.get("type").and_then(Value::as_str) == Some("image"))
                        .filter(|c| {
                            c.pointer("/source/type").and_then(Value::as_str) == Some("base64")
                        })
                        .collect::<Vec<_>>();
                    if images.is_empty() {
                        continue;
                    }
                    let image = images.get(index).ok_or("not_found")?;
                    let data = image
                        .pointer("/source/data")
                        .and_then(Value::as_str)
                        .and_then(crate::server::images::decode_base64)
                        .ok_or("not_image")?;
                    let media_type = js_string(image.pointer("/source/media_type"));
                    return Ok((media_type, data));
                }
                Some("tool_use")
                    if id("id")
                        && b.get("name").and_then(Value::as_str) == Some("SendUserFile") =>
                {
                    let path = b
                        .pointer("/input/files")
                        .and_then(Value::as_array)
                        .and_then(|files| files.get(index))
                        .and_then(Value::as_str)
                        .ok_or("not_found")?;
                    return read_image_file(Path::new(path));
                }
                _ => {}
            }
        }
    }
    Err("not_found")
}

fn read_image_file(path: &Path) -> Result<(String, Vec<u8>), &'static str> {
    let file = File::open(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => "not_found",
        _ => "read_failed",
    })?;
    let meta = file.metadata().map_err(|_| "read_failed")?;
    if !meta.is_file() {
        return Err("not_image");
    }
    if meta.len() > TOOL_IMAGE_MAX {
        return Err("too_big");
    }
    let mut bytes = Vec::new();
    file.take(TOOL_IMAGE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "read_failed")?;
    if bytes.len() as u64 > TOOL_IMAGE_MAX {
        return Err("too_big");
    }
    let media_type = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ => return Err("not_image"),
    };
    Ok((media_type.to_string(), bytes))
}

fn uuid_needle(uuid: &str) -> String {
    format!("\"uuid\":\"{uuid}\"")
}

/// The offset of the row line whose `uuid` is this one, searching from the end.
fn find_row(file: &mut File, len: u64, uuid: &str) -> io::Result<Option<u64>> {
    let needle = uuid_needle(uuid);
    let mut lines = Backward::new(file, len, false);
    while let Some((at, line)) = lines.next_line()? {
        let hit = std::str::from_utf8(&line).is_ok_and(|s| s.contains(&needle));
        if hit && top_level_uuid(&line).as_deref() == Some(uuid) {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

/// Whether the line starting at `at` is the row with this `uuid`.
fn line_has_uuid(file: &mut File, at: u64, uuid: &str) -> io::Result<bool> {
    file.seek(SeekFrom::Start(at))?;
    let mut line = Vec::new();
    let mut chunk = vec![0; CHUNK as usize];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if let Some(i) = chunk[..n].iter().position(|&b| b == b'\n') {
            line.extend_from_slice(&chunk[..i]);
            break;
        }
        line.extend_from_slice(&chunk[..n]);
    }
    Ok(top_level_uuid(&line).as_deref() == Some(uuid))
}

fn top_level_uuid(line: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Head {
        uuid: Option<String>,
    }
    serde_json::from_slice::<Head>(line).ok()?.uuid
}

/// One transcript line as the row the mod sends for it live, or `None` when it isn't a row of this
/// conversation. Mirrors `convertAppended` in `plugins/hub/hooks/register.ts`; a folded prompt is only
/// taken for the main conversation, as the mod sends no row for an agent's.
pub fn row_from_line(line: &[u8], agent_id: Option<&str>) -> Option<Row> {
    if !line.windows(7).any(|w| w == b"\"uuid\":") {
        return None;
    }
    let v: Value = serde_json::from_slice(line).ok()?;
    let o = v.as_object()?;
    let kind = o.get("type")?.as_str()?;
    if !matches!(kind, "user" | "assistant" | "system" | "attachment") {
        return None;
    }
    let uuid = o.get("uuid")?.as_str()?.to_string();
    let line_agent = o.get("agentId").and_then(Value::as_str);
    match agent_id {
        None if line_agent.is_some() || o.get("isSidechain") == Some(&Value::Bool(true)) => {
            return None;
        }
        Some(want) if line_agent.is_some_and(|a| a != want) => return None,
        _ => {}
    }
    let at_ms = o
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map_or(0, |t| t.as_millisecond().max(0) as u64);
    if kind == "attachment" {
        if agent_id.is_some() {
            return None;
        }
        return Some(Row {
            uuid,
            agent_id: None,
            at_ms,
            role: Role::User,
            door: DOOR.to_string(),
            is_meta: false,
            name: None,
            blocks: vec![text_block(&folded_prompt(o.get("attachment")?)?)],
        });
    }
    let message = o.get("message").and_then(Value::as_object);
    let (role, name, content) = match message {
        Some(m) => (
            m.get("role").and_then(Value::as_str),
            m.get("name").and_then(Value::as_str).map(String::from),
            m.get("content"),
        ),
        None => {
            let subtype = o.get("subtype").and_then(Value::as_str);
            // A local command's notice goes to the model as a user message, so the mod sees it with
            // that role (2.1.332); the other notices have none.
            let role = (subtype == Some("local_command")).then_some("user");
            (role, subtype.map(String::from), o.get("content"))
        }
    };
    let role = match role {
        Some("user") => Role::User,
        Some("assistant") => Role::Assistant,
        _ => Role::System,
    };
    let blocks = match content {
        Some(Value::String(text)) if kind == "user" => {
            vec![text_block(
                &typed_command(text).unwrap_or_else(|| unframed(text).to_string()),
            )]
        }
        Some(Value::String(text)) => vec![text_block(text)],
        Some(Value::Array(blocks)) if kind == "user" && command_record(blocks).is_some() => {
            vec![text_block(&command_record(blocks).unwrap_or_default())]
        }
        Some(Value::Array(blocks)) => blocks
            .iter()
            // The frame comes off before the text is cut, which would take its end.
            .map(|b| match b.get("text").and_then(Value::as_str) {
                Some(text) if kind == "user" && b.get("type") == Some(&"text".into()) => {
                    text_block(unframed(text))
                }
                _ => convert_block(b),
            })
            .collect(),
        _ => Vec::new(),
    };
    Some(Row {
        uuid,
        agent_id: agent_id.map(String::from),
        at_ms,
        role,
        door: DOOR.to_string(),
        is_meta: truthy(o.get("isMeta")),
        name,
        blocks,
    })
}

/// How a peer orchestrator's message begins, as the hub writes it.
const PEER_TAG: &str = "<peer-orchestrator-message ";

/// A peer orchestrator's message without the frame Claude Code puts around a prompt a plugin submits
/// (2.1.337); any other text as it is. Mirrors `unframed` in `plugins/hub/hooks/register.ts`.
fn unframed(text: &str) -> &str {
    [
        "The hub plugin sent a message:\n",
        "The hub plugin sent a message while you were working:\n",
    ]
    .iter()
    .find_map(|head| text.strip_prefix(head))
    .filter(|rest| rest.starts_with(PEER_TAG))
    .and_then(|rest| rest.rsplit_once("\n\nThis is how Claude Code surfaces"))
    .map_or(text, |(held, _)| held)
}

/// The text of a `queued_command` attachment that the mod sends as a row: a prompt, a task's notice or
/// another session's or machine's message folded into a running turn.
fn folded_prompt(attachment: &Value) -> Option<String> {
    if attachment.get("type")?.as_str()? != "queued_command" {
        return None;
    }
    let origin = attachment.get("origin");
    let text = result_text(attachment.get("prompt"));
    let text = unframed(&text);
    let shown = match origin.and_then(|o| o.get("kind")).and_then(Value::as_str) {
        Some("task-notification" | "peer") => true,
        Some("plugin") => {
            let plugin = origin?;
            plugin.get("asUser") == Some(&Value::Bool(true))
                || (plugin.get("name").and_then(Value::as_str) == Some("hub")
                    && text.starts_with(PEER_TAG))
        }
        Some("human") => !truthy(attachment.get("isMeta")),
        _ => origin.is_none() && !truthy(attachment.get("isMeta")),
    };
    (shown && !text.is_empty()).then(|| text.to_string())
}

/// The typed line of a command a plugin ran: its row has the record in a first text block and the
/// command's expanded body in the next.
pub(crate) fn command_record(blocks: &[Value]) -> Option<String> {
    let first = blocks.first()?;
    if first.get("type").and_then(Value::as_str) != Some("text") {
        return None;
    }
    typed_command(first.get("text")?.as_str()?)
}

/// A slash command the user typed that the model sees (`/compact`) is filed as its
/// `<command-name>` record, but reaches `session.append` as the typed line.
pub(crate) fn typed_command(text: &str) -> Option<String> {
    // Each tag in turn, with only whitespace between them: returns the tag's text and the rest.
    fn tag<'a>(s: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
        let rest = s.trim_start().strip_prefix(&format!("<{name}>"))?;
        let close = format!("</{name}>");
        let end = rest.find(&close)?;
        Some((&rest[..end], &rest[end + close.len()..]))
    }
    // The name first (a command the user typed) or the message first (one a plugin ran); the
    // arguments may be left out.
    let (name, rest) = match tag(text, "command-name") {
        Some((name, rest)) => (name, tag(rest, "command-message")?.1),
        None => tag(tag(text, "command-message")?.1, "command-name")?,
    };
    let (args, rest) = tag(rest, "command-args").unwrap_or(("", rest));
    if !rest.trim().is_empty() || !name.starts_with('/') {
        return None;
    }
    let args = args.trim();
    Some(if args.is_empty() {
        name.to_string()
    } else {
        format!("{name} {args}")
    })
}

/// JavaScript's `!!value`.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// JavaScript's `String(value)` for the values a transcript holds; `undefined` when absent.
fn js_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => "[object Object]".to_string(),
        Some(other) => other.to_string(),
    }
}

/// JavaScript's `String(value ?? '')`.
fn js_string_or_empty(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        other => js_string(other),
    }
}

/// The first `max` UTF-16 units of `text`, as JavaScript's `slice` cuts it (a surrogate pair the
/// cut would split is left out whole).
fn cut(text: &str, max: usize) -> (String, bool) {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return (text[..i].to_string(), true);
        }
    }
    (text.to_string(), false)
}

fn text_block(text: &str) -> Block {
    let (text, truncated) = cut(text, TEXT_MAX);
    Block::Text { text, truncated }
}

fn cut_strings(v: &Value, depth: usize) -> Value {
    match v {
        Value::String(s) => Value::String(cut(s, INPUT_STRING_MAX).0),
        _ if depth > INPUT_DEPTH_MAX => v.clone(),
        Value::Array(items) => {
            Value::Array(items.iter().map(|i| cut_strings(i, depth + 1)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, i)| (k.clone(), cut_strings(i, depth + 1)))
                .collect::<Map<_, _>>(),
        ),
        _ => v.clone(),
    }
}

fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| {
                let text = if b.get("type").and_then(Value::as_str) == Some("text") {
                    js_string(b.get("text"))
                } else {
                    String::new()
                };
                (!text.is_empty()).then_some(text)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn result_images(content: Option<&Value>) -> Vec<ResultImage> {
    let Some(Value::Array(blocks)) = content else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
        .filter_map(|b| {
            let source = b.get("source")?;
            if source.get("type").and_then(Value::as_str) != Some("base64") {
                return None;
            }
            let data = source.get("data")?.as_str()?;
            let len = data.trim_end().len() as u64;
            let padding = data
                .trim_end()
                .bytes()
                .rev()
                .take_while(|c| *c == b'=')
                .count() as u64;
            Some(ResultImage {
                media_type: js_string(source.get("media_type")),
                bytes: (len / 4 * 3).saturating_sub(padding),
            })
        })
        .collect()
}

/// Whether a thinking block is Claude Code's summary of the work between tool calls: its signature
/// says which kind it is, in field 2.1.8 (2.1.332). The mod's `isNarration` is the same check.
fn is_narration(signature: &str) -> bool {
    let Some(bytes) = crate::server::images::decode_base64(signature) else {
        return false;
    };
    [2, 1, 8]
        .iter()
        .try_fold(bytes.as_slice(), |message, &n| proto_field(message, n))
        == Some(b"narration")
}

/// The length-delimited field `want` of a protobuf message.
fn proto_field(mut message: &[u8], want: u64) -> Option<&[u8]> {
    while !message.is_empty() {
        let tag = varint(&mut message)?;
        match tag & 7 {
            0 => {
                varint(&mut message)?;
            }
            1 => message = message.get(8..)?,
            2 => {
                let len = usize::try_from(varint(&mut message)?).ok()?;
                let (field, rest) = message.split_at_checked(len)?;
                if tag >> 3 == want {
                    return Some(field);
                }
                message = rest;
            }
            5 => message = message.get(4..)?,
            _ => return None,
        }
    }
    None
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        n |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(n);
        }
    }
    None
}

fn convert_block(b: &Value) -> Block {
    let kind = b.get("type").and_then(Value::as_str);
    match kind {
        Some("text") => text_block(&js_string_or_empty(b.get("text"))),
        Some("thinking") => {
            let text = js_string_or_empty(b.get("thinking"));
            let signature = b.get("signature").and_then(Value::as_str);
            Block::Thinking {
                summary: (!text.trim().is_empty() && signature.is_some_and(is_narration))
                    .then(|| cut(text.trim(), TEXT_MAX).0),
            }
        }
        Some("redacted_thinking") => Block::Thinking { summary: None },
        Some("tool_use") => Block::ToolUse {
            id: js_string(b.get("id")),
            name: js_string(b.get("name")),
            input: b.get("input").map_or(Value::Null, |i| cut_strings(i, 0)),
        },
        Some("tool_result") => {
            let (text, truncated) = cut(&result_text(b.get("content")), TEXT_MAX);
            Block::ToolResult {
                tool_use_id: js_string(b.get("tool_use_id")),
                is_error: truthy(b.get("is_error")),
                text,
                truncated,
                images: result_images(b.get("content")),
            }
        }
        _ => Block::Other {
            kind: match b.get("type") {
                None | Some(Value::Null) => "unknown".to_string(),
                other => js_string(other),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    const SESSION: &str = "b974c87d-cfc5-4df4-988b-4dca0231eef1";
    const AGENT: &str = "aaa1a3a1a0bd75893";

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history")
    }

    /// The rows the mod sent live in the session the fixture was cut from, `queue` ones left out.
    fn live_rows(agent: Option<&str>) -> Vec<Row> {
        let text = std::fs::read_to_string(fixtures().join("live-rows.json")).unwrap();
        let rows: Vec<Row> = serde_json::from_str(&text).unwrap();
        rows.into_iter()
            .filter(|r| r.door != "queue" && r.agent_id.as_deref() == agent)
            .collect()
    }

    /// Equal but for `door` and `at_ms`, and the page's `at_ms` at most a second before the live one.
    fn same_rows(page: &[Row], live: &[Row]) {
        same_rows_at_any_time(page, live);
        for (p, l) in page.iter().zip(live) {
            assert!(l.at_ms >= p.at_ms && l.at_ms - p.at_ms < 1000, "{}", p.uuid);
        }
    }

    /// Equal but for `door` and `at_ms`: a folded line has the time its prompt was typed.
    fn same_rows_at_any_time(page: &[Row], live: &[Row]) {
        let strip = |rows: &[Row]| -> Vec<Row> {
            rows.iter()
                .map(|r| Row {
                    door: String::new(),
                    at_ms: 0,
                    ..r.clone()
                })
                .collect()
        };
        assert_eq!(strip(page), strip(live));
        assert!(page.iter().all(|p| p.door == DOOR));
    }

    /// The rows the mod sent live in the turn with folded prompts, `queue` ones left out.
    fn midturn_rows() -> Vec<Row> {
        let text = std::fs::read_to_string(fixtures().join("midturn-live.json")).unwrap();
        let rows: Vec<Row> = serde_json::from_str(&text).unwrap();
        rows.into_iter().filter(|r| r.door != "queue").collect()
    }

    fn midturn_file() -> PathBuf {
        fixtures().join("midturn.jsonl")
    }

    #[test]
    fn a_page_holds_the_folded_prompts_the_mod_sent_live() {
        let page = Anchors::default()
            .page(&midturn_file(), None, None, 100)
            .unwrap();
        assert!(page.start);
        same_rows_at_any_time(&page.rows, &midturn_rows());
    }

    #[test]
    fn paging_back_over_folded_prompts_gives_every_row_once() {
        let live = midturn_rows();
        for cached in [true, false] {
            let mut anchors = Anchors::default();
            let mut rows: Vec<Row> = Vec::new();
            let mut before: Option<String> = None;
            loop {
                if !cached {
                    anchors = Anchors::default();
                }
                let page = anchors
                    .page(&midturn_file(), None, before.as_deref(), 2)
                    .unwrap();
                assert!(page.rows.len() == 2 || page.start);
                rows.splice(0..0, page.rows);
                if page.start {
                    break;
                }
                before = Some(rows[0].uuid.clone());
            }
            same_rows_at_any_time(&rows, &live);
        }
    }

    #[test]
    fn a_page_before_a_folded_row_starts_just_before_it() {
        let live = midturn_rows();
        let folded: Vec<usize> = (0..live.len())
            .filter(|&i| live[i].door == "delivery")
            .collect();
        assert!(!folded.is_empty());
        for i in folded {
            let page = Anchors::default()
                .page(&midturn_file(), None, Some(&live[i].uuid), 3)
                .unwrap();
            same_rows_at_any_time(&page.rows, &live[i - 3..i]);
        }
    }

    /// The uuids of the file's user and assistant lines, and under each the folded rows that follow
    /// it.
    fn midturn_places() -> (Vec<String>, HashMap<String, Vec<Row>>) {
        let text = std::fs::read_to_string(midturn_file()).unwrap();
        let mut sent = Vec::new();
        let mut after: HashMap<String, Vec<Row>> = HashMap::new();
        for line in text.lines() {
            let kind = serde_json::from_str::<Value>(line).unwrap()["type"].clone();
            if kind == "user" || kind == "assistant" {
                sent.push(row_from_line(line.as_bytes(), None).unwrap().uuid);
            } else if kind == "attachment"
                && let Some(row) = row_from_line(line.as_bytes(), None)
            {
                let before = sent.last().unwrap().clone();
                after.entry(before).or_default().push(row);
            }
        }
        assert_eq!(after.values().map(Vec::len).sum::<usize>(), 5);
        (sent, after)
    }

    fn after_of(path: &Path, sent: &[String]) -> HashMap<String, Vec<Row>> {
        folded_after(path, &sent.iter().map(String::as_str).collect()).unwrap()
    }

    #[test]
    fn folded_rows_come_after_the_row_before_them() {
        let (mut sent, after) = midturn_places();
        assert_eq!(after_of(&midturn_file(), &sent), after);
        sent.pop();
        assert_eq!(after_of(&midturn_file(), &sent), after);
    }

    #[test]
    fn prompts_after_a_row_that_was_not_sent_are_left_out() {
        let (mut sent, mut after) = midturn_places();
        let key = sent
            .iter()
            .find(|u| after.contains_key(*u))
            .unwrap()
            .clone();
        sent.retain(|u| *u != key);
        after.remove(&key);
        assert_eq!(after_of(&midturn_file(), &sent), after);
    }

    #[test]
    fn a_meta_line_before_a_folded_prompt_does_not_matter() {
        let (sent, after) = midturn_places();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let mut file = File::create(&path).unwrap();
        let mut meta = user_line(json!("caveat"));
        meta["isMeta"] = json!(true);
        for line in std::fs::read_to_string(midturn_file()).unwrap().lines() {
            if serde_json::from_str::<Value>(line).unwrap()["type"] == "attachment" {
                writeln!(file, "{meta}").unwrap();
            }
            writeln!(file, "{line}").unwrap();
        }
        assert_eq!(after_of(&path, &sent), after);
    }

    #[test]
    fn a_half_written_line_and_an_unknown_uuid_leave_the_rest() {
        let (mut sent, mut after) = midturn_places();
        let text = std::fs::read_to_string(midturn_file()).unwrap();
        let at = |row: &Row| text.find(&uuid_needle(&row.uuid)).unwrap();
        let last = after.values().flatten().map(at).max().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        // The file ends inside the last folded line.
        std::fs::write(&path, &text[..last + 20]).unwrap();
        sent.push("u-none".to_string());
        after
            .values_mut()
            .find(|rows| rows.iter().any(|r| at(r) == last))
            .unwrap()
            .pop();
        assert_eq!(after_of(&path, &sent), after);
    }

    fn folded(origin: Option<Value>, prompt: Value) -> Value {
        let mut attachment = json!({"type": "queued_command", "prompt": prompt});
        if let Some(origin) = origin {
            attachment["origin"] = origin;
        }
        json!({"type": "attachment", "uuid": "x", "timestamp": "2026-12-03T19:17:05.875Z",
               "attachment": attachment})
    }

    #[test]
    fn which_folded_lines_are_rows() {
        let row = |v: &Value, agent: Option<&str>| row_from_line(v.to_string().as_bytes(), agent);
        let texts = |v: &Value| row(v, None).map(|r| r.blocks);
        let image = json!({"type": "image",
                           "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}});
        let pasted = json!([{"type": "text", "text": "look"}, image]);
        let human = Some(json!({"kind": "human"}));
        assert_eq!(
            texts(&folded(human.clone(), pasted)),
            Some(vec![text_block("look")])
        );
        assert_eq!(
            texts(&folded(None, json!("hi"))),
            Some(vec![text_block("hi")])
        );

        for origin in [
            json!({"kind": "coordinator"}),
            json!({"kind": "plugin", "name": "hub"}),
        ] {
            assert!(row(&folded(Some(origin), json!("hi")), None).is_none());
        }
        let mut meta = folded(human.clone(), json!("hi"));
        meta["attachment"]["isMeta"] = json!(true);
        assert!(row(&meta, None).is_none());
        assert!(row(&folded(human, json!([])), None).is_none());

        let mut notice = folded(Some(json!({"kind": "task-notification"})), json!("done"));
        assert!(row(&notice, None).is_some());
        notice["agentId"] = json!("a");
        notice["isSidechain"] = json!(true);
        assert!(row(&notice, Some("a")).is_none());
        assert!(row(&notice, None).is_none());
    }

    const PEER: &str = "<peer-orchestrator-message from=\"mars\">\nhi\n\
                        </peer-orchestrator-message>\nThis is from the orchestrator on mars.";

    fn framed(plugin: &str, held: &str, folded: bool) -> String {
        let while_working = if folded {
            " while you were working"
        } else {
            ""
        };
        format!(
            "The {plugin} plugin sent a message{while_working}:\n{held}\n\n\
             This is how Claude Code surfaces a prompt a plugin submits."
        )
    }

    fn blocks_of(line: &Value) -> Option<Vec<Block>> {
        row_from_line(line.to_string().as_bytes(), None).map(|r| r.blocks)
    }

    fn user_line(content: Value) -> Value {
        json!({"type": "user", "uuid": "p", "message": {"role": "user", "content": content}})
    }

    #[test]
    fn a_peers_message_that_started_a_turn_loses_the_frame() {
        let text = framed("hub", PEER, false);
        let held = Some(vec![text_block(PEER)]);
        assert_eq!(blocks_of(&user_line(json!(text))), held);
        assert_eq!(
            blocks_of(&user_line(json!([{"type": "text", "text": text}]))),
            held
        );
    }

    #[test]
    fn a_folded_peers_message_is_a_row() {
        let hub = Some(json!({"kind": "plugin", "name": "hub"}));
        for prompt in [PEER.to_string(), framed("hub", PEER, true)] {
            assert_eq!(
                blocks_of(&folded(hub.clone(), json!(prompt))),
                Some(vec![text_block(PEER)])
            );
        }
        let other = Some(json!({"kind": "plugin", "name": "other"}));
        assert_eq!(blocks_of(&folded(other, json!(PEER))), None);
    }

    #[test]
    fn another_plugins_message_stays_as_it_is() {
        for text in [
            framed("other", PEER, false),
            framed("hub", "[game] Joined.", false),
        ] {
            assert_eq!(
                blocks_of(&user_line(json!(text.clone()))),
                Some(vec![text_block(&text)])
            );
        }
    }

    fn main_file() -> PathBuf {
        fixtures().join(format!("{SESSION}.jsonl"))
    }

    #[test]
    fn pages_hold_the_rows_the_mod_sent_live() {
        let mut anchors = Anchors::default();
        let page = anchors.page(&main_file(), None, None, 100).unwrap();
        assert!(page.start);
        same_rows(&page.rows, &live_rows(None));

        let path = agent_path(&main_file(), AGENT).unwrap();
        let page = anchors.page(&path, Some(AGENT), None, 100).unwrap();
        assert!(page.start);
        assert_eq!(page.rows.len(), 5);
        same_rows(&page.rows, &live_rows(Some(AGENT)));
    }

    #[test]
    fn paging_back_two_at_a_time_gives_every_row_once() {
        let live = live_rows(None);
        for cached in [true, false] {
            let mut anchors = Anchors::default();
            let mut rows: Vec<Row> = Vec::new();
            let mut before: Option<String> = None;
            loop {
                if !cached {
                    anchors = Anchors::default();
                }
                let page = anchors
                    .page(&main_file(), None, before.as_deref(), 2)
                    .unwrap();
                assert!(page.rows.len() == 2 || page.start);
                rows.splice(0..0, page.rows);
                if page.start {
                    break;
                }
                before = Some(rows[0].uuid.clone());
            }
            same_rows(&rows, &live);
        }
    }

    #[test]
    fn a_page_before_a_live_row_starts_just_before_it() {
        let live = live_rows(None);
        let page_before = |i: usize| {
            Anchors::default()
                .page(&main_file(), None, Some(&live[i].uuid), 4)
                .unwrap()
        };
        let page = page_before(10);
        assert!(!page.start);
        same_rows(&page.rows, &live[6..10]);
        let page = page_before(1);
        assert!(page.start);
        same_rows(&page.rows, &live[..1]);
        let page = page_before(0);
        assert!(page.start && page.rows.is_empty());
    }

    #[test]
    fn an_unknown_row_or_file_is_an_error() {
        let mut anchors = Anchors::default();
        assert!(matches!(
            anchors.page(&main_file(), None, Some("no-such-row"), 5),
            Err(HistoryError::UnknownRow)
        ));
        // A subagent's row is not the main conversation's.
        let agent_row = live_rows(Some(AGENT))[0].uuid.clone();
        assert!(matches!(
            anchors.page(&main_file(), None, Some(&agent_row), 5),
            Err(HistoryError::UnknownRow)
        ));
        assert!(matches!(
            anchors.page(&main_file().with_file_name("missing.jsonl"), None, None, 5),
            Err(HistoryError::Io(_))
        ));
    }

    fn line(uuid: &str, text: &str) -> String {
        json!({"type": "user", "uuid": uuid, "timestamp": "2026-12-03T19:17:05.875Z",
               "message": {"role": "user", "content": text}})
        .to_string()
            + "\n"
    }

    fn append(path: &Path, text: &str) {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    fn uuids(page: &Page) -> Vec<&str> {
        page.rows.iter().map(|r| r.uuid.as_str()).collect()
    }

    #[test]
    fn lines_across_chunks_a_partial_last_line_and_a_growing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let big = "x".repeat(100_000);
        for i in 0..20 {
            append(&path, &line(&format!("u{i}"), &big));
        }
        append(&path, "{\"type\":\"user\",\"uuid\":\"partial\"");
        let mut anchors = Anchors::default();
        let page = anchors.page(&path, None, None, 3).unwrap();
        assert_eq!(uuids(&page), ["u17", "u18", "u19"]);
        assert!(!page.start);
        let Block::Text { text, truncated } = &page.rows[0].blocks[0] else {
            panic!("not text");
        };
        assert_eq!((text.len(), *truncated), (TEXT_MAX, true));
        assert_eq!(page.rows[0].at_ms, 1_796_325_425_875);

        // The file grows while a client pages back; the anchor still holds.
        append(
            &path,
            ",\"message\":{\"role\":\"user\",\"content\":\"late\"}}\n",
        );
        append(&path, &line("u21", "after"));
        let page = anchors.page(&path, None, Some("u17"), 16).unwrap();
        assert_eq!(page.rows.first().unwrap().uuid, "u1");
        assert_eq!(page.rows.last().unwrap().uuid, "u16");
        assert!(!page.start);
        let page = anchors.page(&path, None, Some("u1"), 16).unwrap();
        assert_eq!(uuids(&page), ["u0"]);
        assert!(page.start);
        let page = anchors.page(&path, None, None, 2).unwrap();
        assert_eq!(uuids(&page), ["partial", "u21"]);
    }

    #[test]
    fn a_stale_anchor_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        for i in 0..6 {
            append(&path, &line(&format!("u{i}"), "a"));
        }
        let mut anchors = Anchors::default();
        anchors.page(&path, None, None, 2).unwrap();
        // Rewritten in place, the rows at other offsets.
        let mut text = line("new", "a much longer first line than before");
        for i in 0..6 {
            text += &line(&format!("u{i}"), "a");
        }
        std::fs::write(&path, text).unwrap();
        let page = anchors.page(&path, None, Some("u4"), 2).unwrap();
        assert_eq!(uuids(&page), ["u2", "u3"]);
    }

    #[test]
    fn only_narration_thinking_keeps_its_text() {
        // Field 1 (a varint), then field 2 holding field 1 with the kind in its field 8.
        let signature = |kind: &str| {
            let len = u8::try_from(kind.len()).unwrap();
            let mut bytes = vec![8, 4, 0x12, len + 6, 0x0a, len + 4, 8, 20, 0x42, len];
            bytes.extend(kind.bytes());
            crate::server::images::encode_base64(&bytes)
        };
        let block = |thinking: &str, signature: &str| {
            convert_block(
                &json!({"type": "thinking", "thinking": thinking, "signature": signature}),
            )
        };
        let summary = |text: &str| Block::Thinking {
            summary: Some(text.into()),
        };
        let none = Block::Thinking { summary: None };
        let narration = signature("narration");
        assert_eq!(block("It builds.\n\n", &narration), summary("It builds."));
        assert_eq!(block("", &narration), none);
        assert_eq!(block("Hm.", &signature("reasoning")), none);
        assert_eq!(block("Hm.", &narration[..8]), none);
        assert_eq!(block("Hm.", "not base64!"), none);
        assert_eq!(block("Hm.", ""), none);
    }

    #[test]
    fn rows_are_made_as_the_mod_makes_them() {
        let line = json!({
            "type": "assistant", "uuid": "a1", "timestamp": "2026-12-03T19:17:05Z",
            "message": {"role": "assistant", "content": [
                {"type": "text", "text": "é😀".repeat(3000)},
                {"type": "redacted_thinking", "data": "x"},
                {"type": "tool_use", "id": "t1", "name": "Write",
                 "input": {"content": "y".repeat(2500), "n": 3,
                           "deep": [[[[[[[[[["z".repeat(2500)]]]]]]]]]]}},
                {"type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": [
                    {"type": "text", "text": "one"}, {"type": "image"},
                    {"type": "text", "text": ""}, {"type": "text", "text": "two"}]},
                {"type": "image", "source": {}},
                {"text": "no type"}
            ]}
        });
        let row = row_from_line(line.to_string().as_bytes(), None).unwrap();
        assert_eq!(row.role, Role::Assistant);
        assert_eq!((row.is_meta, row.name.as_deref()), (false, None));
        let Block::Text { text, truncated } = &row.blocks[0] else {
            panic!("not text");
        };
        // 3 UTF-16 units a repeat: 2666 whole ones and the "é" of the next.
        assert!(*truncated);
        assert_eq!(text.encode_utf16().count(), 7999);
        assert_eq!(row.blocks[1], Block::Thinking { summary: None });
        let Block::ToolUse { input, .. } = &row.blocks[2] else {
            panic!("not a tool use");
        };
        assert_eq!(input["content"].as_str().unwrap().len(), 2000);
        assert_eq!(input["n"], 3);
        // Past the mod's depth limit strings stay whole.
        let deep = &input["deep"][0][0][0][0][0][0][0][0][0][0];
        assert_eq!(deep.as_str().unwrap().len(), 2500);
        assert_eq!(
            row.blocks[3],
            Block::ToolResult {
                tool_use_id: "t1".into(),
                is_error: true,
                text: "one\ntwo".into(),
                truncated: false,
                images: vec![]
            }
        );
        assert_eq!(
            row.blocks[4],
            Block::Other {
                kind: "image".into()
            }
        );
        assert_eq!(
            row.blocks[5],
            Block::Other {
                kind: "unknown".into()
            }
        );

        let notice = json!({"type": "system", "subtype": "informational", "uuid": "s1",
                            "content": "hub: reloaded", "isMeta": false});
        let row = row_from_line(notice.to_string().as_bytes(), None).unwrap();
        assert_eq!(
            (row.role, row.name.as_deref()),
            (Role::System, Some("informational"))
        );
        assert_eq!(
            row.blocks,
            [Block::Text {
                text: "hub: reloaded".into(),
                truncated: false
            }]
        );
        let local = json!({"type": "system", "subtype": "local_command", "uuid": "s2",
                           "content": "<local-command-stdout>ok</local-command-stdout>"});
        let row = row_from_line(local.to_string().as_bytes(), None).unwrap();
        assert_eq!(
            (row.role, row.name.as_deref()),
            (Role::User, Some("local_command"))
        );

        let typed = |args: &str| {
            let content = format!(
                "<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args>{args}</command-args>"
            );
            let line = json!({"type": "user", "uuid": "c1",
                              "message": {"role": "user", "content": content}});
            match &row_from_line(line.to_string().as_bytes(), None)
                .unwrap()
                .blocks[0]
            {
                Block::Text { text, .. } => text.clone(),
                other => panic!("not text: {other:?}"),
            }
        };
        assert_eq!(typed(""), "/compact");
        assert_eq!(typed("keep it very short"), "/compact keep it very short");
        assert_eq!(
            typed("x</command-args> and more"),
            "<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args>x</command-args> and more</command-args>"
        );

        let plugin_run = json!({"type": "user", "uuid": "c2", "message": {"role": "user", "content":
            "<command-message>ping</command-message>\n<command-name>/ping</command-name>\n<command-args>viaRun</command-args>"}});
        let row = row_from_line(plugin_run.to_string().as_bytes(), None).unwrap();
        assert!(matches!(&row.blocks[0], Block::Text { text, .. } if text == "/ping viaRun"));
        let no_args = json!({"type": "user", "uuid": "c3", "message": {"role": "user", "content":
            "<command-message>ping</command-message>\n<command-name>/ping</command-name>"}});
        let row = row_from_line(no_args.to_string().as_bytes(), None).unwrap();
        assert!(matches!(&row.blocks[0], Block::Text { text, .. } if text == "/ping"));

        let array = json!({"type": "user", "uuid": "c4", "message": {"role": "user", "content": [
            {"type": "text", "text": "<command-message>ping</command-message>\n<command-name>/ping</command-name>\n<command-args>viaHub</command-args>\n"},
            {"type": "text", "text": "Reply with only the word PONG-CMD and the arguments: viaHub\n"}]}});
        let row = row_from_line(array.to_string().as_bytes(), None).unwrap();
        assert_eq!(row.blocks.len(), 1);
        assert!(matches!(&row.blocks[0], Block::Text { text, .. } if text == "/ping viaHub"));
        let plain = json!({"type": "user", "uuid": "c5", "message": {"role": "user", "content": [
            {"type": "text", "text": "hello"}, {"type": "text", "text": "there"}]}});
        let row = row_from_line(plain.to_string().as_bytes(), None).unwrap();
        assert_eq!(row.blocks.len(), 2);

        let meta = json!({"type": "user", "uuid": "m1", "isMeta": true,
                          "message": {"role": "user", "content": []}});
        assert!(
            row_from_line(meta.to_string().as_bytes(), None)
                .unwrap()
                .is_meta
        );
    }

    #[test]
    fn lines_that_are_no_row_of_the_conversation() {
        let row = |v: &Value, agent: Option<&str>| row_from_line(v.to_string().as_bytes(), agent);
        assert!(row(&json!({"type": "attachment", "uuid": "x"}), None).is_none());
        assert!(
            row(
                &json!({"type": "queue-operation", "operation": "enqueue"}),
                None
            )
            .is_none()
        );
        assert!(row(&json!({"type": "user", "message": {"role": "user"}}), None).is_none());
        let sidechain = json!({"type": "user", "uuid": "x", "isSidechain": true,
                               "message": {"role": "user", "content": "hi"}});
        assert!(row(&sidechain, None).is_none());
        let other_agent = json!({"type": "user", "uuid": "x", "agentId": "b",
                                 "message": {"role": "user", "content": "hi"}});
        assert!(row(&other_agent, None).is_none());
        assert!(row(&other_agent, Some("a")).is_none());
        assert_eq!(
            row(&other_agent, Some("b")).unwrap().agent_id.as_deref(),
            Some("b")
        );
        assert!(row_from_line(b"not json \"uuid\":", None).is_none());
    }

    #[test]
    fn files_are_found_by_plain_ids_only() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("-tmp-x");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("s-1.jsonl"), "").unwrap();
        assert_eq!(
            find_transcript(dir.path(), "s-1"),
            Some(project.join("s-1.jsonl"))
        );
        assert_eq!(find_transcript(dir.path(), "s-2"), None);
        assert_eq!(find_transcript(dir.path(), "../-tmp-x/s-1"), None);
        assert_eq!(
            agent_path(&project.join("s-1.jsonl"), "a1"),
            Some(project.join("s-1/subagents/agent-a1.jsonl"))
        );
        assert_eq!(agent_path(&project.join("s-1.jsonl"), "../a"), None);
        assert!(!is_plain_id("") && !is_plain_id("a/b") && is_plain_id("a_B-9"));
    }

    #[test]
    fn tool_result_images_are_counted_not_carried() {
        // 3 bytes -> "AAAA" with no padding, 2 bytes -> "AAA=", 1 byte -> "AA=="
        let line = json!({
            "type": "user", "uuid": "u1", "timestamp": "2026-12-04T10:00:00Z",
            "message": {"role": "user", "content": [{
                "type": "tool_result", "tool_use_id": "t1",
                "content": [
                    {"type": "text", "text": "see"},
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAAAAA="}},
                    {"type": "image", "source": {"type": "url", "url": "x"}}
                ]
            }]}
        });
        let row = row_from_line(line.to_string().as_bytes(), None).unwrap();
        let Block::ToolResult { text, images, .. } = &row.blocks[0] else {
            panic!("not a tool result");
        };
        assert_eq!(text, "see");
        assert_eq!(
            images,
            &vec![ResultImage {
                media_type: "image/png".into(),
                bytes: 5
            }]
        );
    }

    #[test]
    fn tool_images_come_from_a_result_or_a_delivered_file() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let text = dir.path().join("b.png");
        std::fs::write(&text, b"not an image").unwrap();
        let big = dir.path().join("c.png");
        File::create(&big)
            .unwrap()
            .set_len(TOOL_IMAGE_MAX + 1)
            .unwrap();
        let lines = [
            json!({"type": "assistant", "message": {"content": [
                {"type": "tool_use", "id": "toolu_send", "name": "SendUserFile",
                 "input": {"files": [png, text, big, dir.path().join("none.png")]}},
                {"type": "tool_use", "id": "toolu_read", "name": "Read", "input": {}}]}}),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "toolu_send", "content": "1 file delivered"}]}}),
            // "aGk=" is "hi"; the same image sits again outside message.content.
            json!({"type": "user", "toolUseResult": {"file": {"base64": "aGk="}},
                   "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_read",
                "content": [{"type": "text", "text": "x"},
                            {"type": "image", "source": {"type": "base64",
                             "media_type": "image/png", "data": "aGk="}}]}]}}),
        ];
        let path = dir.path().join("t.jsonl");
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, text).unwrap();

        assert_eq!(
            tool_image(&path, "toolu_read", 0),
            Ok(("image/png".to_string(), b"hi".to_vec()))
        );
        assert_eq!(tool_image(&path, "toolu_read", 1), Err("not_found"));
        let (media_type, bytes) = tool_image(&path, "toolu_send", 0).unwrap();
        assert_eq!((media_type.as_str(), bytes.len()), ("image/png", 12));
        assert_eq!(tool_image(&path, "toolu_send", 1), Err("not_image"));
        assert_eq!(tool_image(&path, "toolu_send", 2), Err("too_big"));
        assert_eq!(tool_image(&path, "toolu_send", 3), Err("not_found"));
        assert_eq!(tool_image(&path, "toolu_send", 4), Err("not_found"));
        assert_eq!(tool_image(&path, "toolu_none", 0), Err("not_found"));
        assert_eq!(
            tool_image(&dir.path().join("gone.jsonl"), "toolu_read", 0),
            Err("read_failed")
        );
    }
}
