//! The session files in pi's agent directory: `sessions/<folder>/<time>_<id>.jsonl`. Everything
//! here blocks. Lines that don't parse, a half-written last one among them, are skipped.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use claude_hub::protocol::Row;
use serde::Deserialize;

use crate::convert::{entry_rows, joined_texts, time_ms};
use crate::wire::{Content, Entry, EntryKind, Header, Message, Part};

const DOOR: &str = "history";
const TITLE_MAX: usize = 200;

/// `$PI_CODING_AGENT_DIR`, else `~/.pi/agent`.
pub fn agent_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
    match std::env::var("PI_CODING_AGENT_DIR") {
        Ok(dir) if dir == "~" => home,
        Ok(dir) if !dir.is_empty() => match dir.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(dir),
        },
        _ => home.join(".pi/agent"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastSession {
    pub id: String,
    /// The session's name, else its first prompt's first line, else empty.
    pub title: String,
    pub cwd: String,
    /// `provider/id`.
    pub model: Option<String>,
    pub created_ms: u64,
    /// When the file was last written.
    pub updated_ms: u64,
    pub path: PathBuf,
}

/// Rows of a history, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub rows: Vec<Row>,
    /// No row comes before the first of these.
    pub start: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub media_type: String,
    /// Base64.
    pub data: String,
}

#[derive(Debug)]
pub enum HistoryError {
    Io(io::Error),
    /// The row asked about, or the leaf, isn't in the history.
    UnknownRow(String),
}

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "reading the session file: {e}"),
            Self::UnknownRow(id) => write!(f, "no row {id} in the history"),
        }
    }
}

impl std::error::Error for HistoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::UnknownRow(_) => None,
        }
    }
}

impl From<io::Error> for HistoryError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// What the tree of a session needs of an entry.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(default)]
    parent_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SessionFiles {
    agent_dir: PathBuf,
}

impl SessionFiles {
    pub fn new(agent_dir: impl Into<PathBuf>) -> Self {
        Self {
            agent_dir: agent_dir.into(),
        }
    }

    /// The newest modified first. With a `cwd`, only the sessions of that directory.
    pub fn list(&self, cwd: Option<&Path>, limit: usize) -> io::Result<Vec<PastSession>> {
        // Without a trailing `/`, as pi names the folder.
        let cwd: Option<PathBuf> = cwd.map(|c| c.components().collect());
        let folders = match &cwd {
            Some(cwd) => vec![self.sessions_dir().join(folder_name(cwd))],
            None => self.folders()?,
        };
        let mut files = Vec::new();
        for folder in folders {
            for path in session_paths(&folder)? {
                let Ok(modified) = fs::metadata(&path).and_then(|m| m.modified()) else {
                    continue;
                };
                files.push((modified, path));
            }
        }
        files.sort_by(|a, b| b.cmp(a));

        let mut sessions = Vec::new();
        for (modified, path) in files {
            if sessions.len() >= limit {
                break;
            }
            let Ok(header) = header(&path) else {
                continue;
            };
            if cwd.as_ref().is_some_and(|c| Path::new(&header.cwd) != c) {
                continue;
            }
            let Ok((title, model)) = title_and_model(&path) else {
                continue;
            };
            sessions.push(PastSession {
                id: header.id,
                title,
                cwd: header.cwd,
                model,
                created_ms: time_ms(&header.timestamp),
                updated_ms: unix_ms(modified),
                path,
            });
        }
        Ok(sessions)
    }

    /// The file of the session `id`.
    pub fn find(&self, id: &str) -> Option<PathBuf> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if id.is_empty() || !id.chars().all(plain) {
            return None;
        }
        let end = format!("_{id}.jsonl");
        self.folders()
            .ok()?
            .iter()
            .filter_map(|folder| session_paths(folder).ok())
            .flatten()
            .find(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(&end))
                    && header(path).is_ok_and(|h| h.id == id)
            })
    }

    fn sessions_dir(&self) -> PathBuf {
        self.agent_dir.join("sessions")
    }

    fn folders(&self) -> io::Result<Vec<PathBuf>> {
        let mut folders = entries_of(&self.sessions_dir())?;
        folders.retain(|p| p.is_dir());
        Ok(folders)
    }
}

/// The rows of the branch that ends at `leaf`, by default the file's last entry: at most `limit`
/// of them, ending just before the row `before`.
pub fn history(
    path: &Path,
    leaf: Option<&str>,
    before: Option<&str>,
    limit: usize,
) -> Result<Page, HistoryError> {
    let bytes = fs::read(path)?;
    let mut lines = HashMap::new();
    let mut last = None;
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(link) = serde_json::from_slice::<Link>(line) else {
            continue;
        };
        if link.kind == "session" {
            continue;
        }
        last = Some(link.id.clone());
        lines.insert(link.id, (link.parent_id, line));
    }

    let mut next = match leaf {
        Some(leaf) if !lines.contains_key(leaf) => {
            return Err(HistoryError::UnknownRow(leaf.to_string()));
        }
        Some(leaf) => Some(leaf.to_string()),
        None => last,
    };
    let unknown = || HistoryError::UnknownRow(before.unwrap_or_default().to_string());
    // The entry holding `before`, until the walk reaches it.
    let mut wanted = before.map(|row| row.split_once('/').map_or(row, |(entry, _)| entry));

    // Newest first, one more than asked to learn whether this is the start.
    let mut rows: Vec<Row> = Vec::new();
    let mut visited = HashSet::new();
    while let Some(id) = next.take() {
        if rows.len() > limit || !visited.insert(id.clone()) {
            break;
        }
        let Some((parent, line)) = lines.get(&id) else {
            break;
        };
        next.clone_from(parent);
        if wanted.is_some_and(|w| w != id) {
            continue;
        }
        let mut found = serde_json::from_slice::<Entry>(line)
            .map(|entry| entry_rows(&entry, DOOR))
            .unwrap_or_default();
        if wanted.take().is_some() {
            let at = found
                .iter()
                .position(|r| Some(r.uuid.as_str()) == before)
                .ok_or_else(unknown)?;
            found.truncate(at);
        }
        rows.extend(found.into_iter().rev());
    }
    if wanted.is_some() {
        return Err(unknown());
    }

    let start = rows.len() <= limit;
    rows.truncate(limit);
    rows.reverse();
    Ok(Page { rows, start })
}

/// The `index`th image of the result of the call `call_id`.
pub fn tool_image(path: &Path, call_id: &str, index: usize) -> io::Result<Option<Image>> {
    for line in BufReader::new(File::open(path)?).split(b'\n') {
        let line = line?;
        if !contains(&line, call_id) {
            continue;
        }
        let Ok(Entry {
            kind:
                EntryKind::Message {
                    message:
                        Message::ToolResult {
                            tool_call_id,
                            content: Content::Parts(parts),
                            ..
                        },
                },
            ..
        }) = serde_json::from_slice(&line)
        else {
            continue;
        };
        if tool_call_id != call_id {
            continue;
        }
        return Ok(parts
            .into_iter()
            .filter_map(|part| match part {
                Part::Image { data, mime_type } => Some(Image {
                    media_type: mime_type,
                    data,
                }),
                _ => None,
            })
            .nth(index));
    }
    Ok(None)
}

fn folder_name(cwd: &Path) -> String {
    let cwd = cwd.to_string_lossy();
    let cwd = cwd.strip_prefix(['/', '\\']).unwrap_or(&cwd);
    format!("--{}--", cwd.replace(['/', '\\', ':'], "-"))
}

/// The paths in `dir`; none when it doesn't exist.
fn entries_of(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    entries.map(|e| e.map(|e| e.path())).collect()
}

fn session_paths(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = entries_of(folder)?;
    paths.retain(|p| p.extension().is_some_and(|e| e == "jsonl"));
    Ok(paths)
}

fn header(path: &Path) -> io::Result<Header> {
    let mut line = Vec::new();
    BufReader::new(File::open(path)?).read_until(b'\n', &mut line)?;
    serde_json::from_slice::<Header>(&line)
        .ok()
        .filter(|h| h.kind == "session")
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn title_and_model(path: &Path) -> io::Result<(String, Option<String>)> {
    let mut name = None;
    let mut prompt = None;
    let mut model = None;
    for line in BufReader::new(File::open(path)?).split(b'\n') {
        let line = line?;
        let may_matter = contains(&line, "\"session_info\"")
            || contains(&line, "\"model_change\"")
            || (prompt.is_none() && contains(&line, "\"user\""));
        if !may_matter {
            continue;
        }
        let Ok(entry) = serde_json::from_slice::<Entry>(&line) else {
            continue;
        };
        match entry.kind {
            EntryKind::SessionInfo { name: new } => name = new.filter(|n| !n.trim().is_empty()),
            EntryKind::ModelChange { provider, model_id } => {
                model = Some(format!("{provider}/{model_id}"));
            }
            EntryKind::Message {
                message: Message::User { content },
            } if prompt.is_none() => {
                let text = joined_texts(&content);
                prompt = text
                    .trim()
                    .lines()
                    .next()
                    .map(|l| l.chars().take(TITLE_MAX).collect::<String>());
            }
            _ => {}
        }
    }
    Ok((name.or(prompt).unwrap_or_default(), model))
}

fn contains(line: &[u8], needle: &str) -> bool {
    // As text, for its substring search; a line that isn't UTF-8 doesn't parse either.
    std::str::from_utf8(line).is_ok_and(|line| line.contains(needle))
}

fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
