//! Reads Claude Code's JSONL logs under `~/.claude/projects/` into per-minute token buckets.
//!
//! [`Ingester`] holds the incremental state: a read offset per file and, per response, the counts
//! already counted. Each [`Ingester::ingest`] reads only what was appended since the last call and
//! returns the increase in tokens, so the state has to be kept (it serializes with serde) for the
//! counts to stay deduplicated across calls.
//!
//! Each line's tokens are also filed under its project, from the line's `cwd` (see [`project_of`]).

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::Context;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Token counts for one model, by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub input: u64,
    pub output: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub cache_read: u64,
}

impl Counts {
    pub fn is_zero(&self) -> bool {
        *self == Counts::default()
    }

    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write_5m + self.cache_write_1h + self.cache_read
    }

    pub fn add(&mut self, other: &Counts) {
        self.input += other.input;
        self.output += other.output;
        self.cache_write_5m += other.cache_write_5m;
        self.cache_write_1h += other.cache_write_1h;
        self.cache_read += other.cache_read;
    }

    fn max(&self, other: &Counts) -> Counts {
        Counts {
            input: self.input.max(other.input),
            output: self.output.max(other.output),
            cache_write_5m: self.cache_write_5m.max(other.cache_write_5m),
            cache_write_1h: self.cache_write_1h.max(other.cache_write_1h),
            cache_read: self.cache_read.max(other.cache_read),
        }
    }

    /// Whether every field is at most `other`'s.
    pub fn fits_in(&self, other: &Counts) -> bool {
        self.max(other) == *other
    }

    /// `self - other` per field; callers pass `other <= self` field by field.
    pub fn minus(&self, other: &Counts) -> Counts {
        Counts {
            input: self.input - other.input,
            output: self.output - other.output,
            cache_write_5m: self.cache_write_5m - other.cache_write_5m,
            cache_write_1h: self.cache_write_1h - other.cache_write_1h,
            cache_read: self.cache_read - other.cache_read,
        }
    }
}

/// Tokens used by one model in one UTC minute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bucket {
    /// Start of the minute.
    pub minute: Timestamp,
    pub model: String,
    pub counts: Counts,
}

/// Tokens used by one model in one UTC minute for one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBucket {
    /// Start of the minute.
    pub minute: Timestamp,
    pub model: String,
    /// `None` when the lines had no `cwd`, or for history from before projects were recorded.
    pub project: Option<String>,
    pub counts: Counts,
}

/// What one [`Ingester::ingest`] call found.
#[derive(Debug, Default)]
pub struct Batch {
    /// New tokens since the previous call, one bucket per minute and model, sorted.
    pub buckets: Vec<Bucket>,
    /// The same tokens per project: one bucket per minute, model and project, sorted.
    pub project_buckets: Vec<ProjectBucket>,
    /// Complete lines that weren't valid JSON. They are passed over for good.
    pub malformed_lines: usize,
    pub files_read: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    /// Bytes consumed so far; always just after a newline.
    pub offset: u64,
}

/// What has been counted for one response (one `message.id` and `requestId` pair).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Seen {
    pub minute: Timestamp,
    pub counts: BTreeMap<String, Counts>,
}

/// Incremental reader of a projects tree. Serialize it to keep the dedup state between runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ingester {
    pub files: BTreeMap<PathBuf, FileState>,
    /// Keyed by `"<message.id> <requestId>"`.
    pub seen: HashMap<String, Seen>,
    #[serde(skip)]
    projects: Projects,
}

type Pending = BTreeMap<(Timestamp, String, Option<String>), Counts>;

impl Ingester {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads every `*.jsonl` under `root` (recursively, so subagent transcripts are included) from
    /// where the last call stopped. A last line without its newline is left for the next call.
    pub fn ingest(&mut self, root: &Path) -> anyhow::Result<Batch> {
        let mut paths = Vec::new();
        for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
            let entry = entry.with_context(|| format!("walking {}", root.display()))?;
            let path = entry.path();
            if entry.file_type().is_file() && path.extension().is_some_and(|e| e == "jsonl") {
                paths.push(path.to_path_buf());
            }
        }
        // Files Claude Code has cleaned up; their responses stay in `seen`.
        self.files.retain(|p, _| paths.binary_search(p).is_ok());

        let mut batch = Batch::default();
        let mut pending = Pending::new();
        for path in paths {
            match self.read_file(&path, None, &mut pending, &mut batch) {
                Ok(()) => {}
                // Deleted between the walk and the open.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    self.files.remove(&path);
                }
                Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
            }
        }
        batch.fill(pending);
        Ok(batch)
    }

    /// Counts again, per project, what this ingester has counted from the files it still knows:
    /// each file up to its offset, each response in the minute it was first counted in. Leaves
    /// `self` as it is. Per minute and model the result is at most what was counted; the rest came
    /// from files that are gone.
    pub fn recount(&self) -> anyhow::Result<Batch> {
        let seen = self
            .seen
            .iter()
            .map(|(key, s)| {
                let seen = Seen {
                    minute: s.minute,
                    counts: BTreeMap::new(),
                };
                (key.clone(), seen)
            })
            .collect();
        let mut fresh = Ingester {
            files: BTreeMap::new(),
            seen,
            projects: self.projects.clone(),
        };
        let mut batch = Batch::default();
        let mut pending = Pending::new();
        for (path, state) in &self.files {
            match fresh.read_file(path, Some(state.offset), &mut pending, &mut batch) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
            }
        }
        batch.fill(pending);
        Ok(batch)
    }

    /// Reads `path` from its offset to its end, or to no further than `limit`.
    fn read_file(
        &mut self,
        path: &Path,
        limit: Option<u64>,
        pending: &mut Pending,
        batch: &mut Batch,
    ) -> io::Result<()> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let len = limit.map_or(len, |l| l.min(len));
        let state = self.files.entry(path.to_path_buf()).or_default();
        if len < state.offset {
            // Truncated or replaced: read it again; dedup keeps the counts right.
            state.offset = 0;
        }
        if len == state.offset {
            return Ok(());
        }
        let mut offset = state.offset;
        file.seek(SeekFrom::Start(offset))?;
        batch.files_read += 1;

        let mut reader = BufReader::with_capacity(1 << 16, file.take(len - offset));
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = reader.read_until(b'\n', &mut line)?;
            if n == 0 || line.last() != Some(&b'\n') {
                break;
            }
            offset += n as u64;
            match parse_line(&line) {
                Ok(Some(response)) => self.count(response, pending),
                Ok(None) => {}
                Err(_) => batch.malformed_lines += 1,
            }
        }
        self.files.insert(path.to_path_buf(), FileState { offset });
        Ok(())
    }

    fn count(&mut self, response: Response, pending: &mut Pending) {
        let project = response
            .cwd
            .as_deref()
            .and_then(|cwd| self.projects.get(cwd));
        let seen = self
            .seen
            .entry(response.key)
            .or_insert_with(|| Seen::new(response.minute));
        let minute = seen.minute;
        for (model, delta) in seen.absorb(response.counts) {
            pending
                .entry((minute, model, project.clone()))
                .or_default()
                .add(&delta);
        }
    }
}

/// One assistant response as a transcript line reports it. A response streams as several lines
/// that repeat its counts, so lines with the same `key` are one response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// `"<message.id> <requestId>"`.
    pub key: String,
    /// The line's timestamp.
    pub at: Timestamp,
    /// The minute of `at`.
    pub minute: Timestamp,
    /// Tokens per model, from `iterations` when there are some, else the top level.
    pub counts: BTreeMap<String, Counts>,
    pub cwd: Option<String>,
}

/// The response a line reports; `None` for lines that aren't assistant responses with usage
/// (and for `<synthetic>` ones), `Err` when the line isn't valid JSON.
pub fn parse_line(line: &[u8]) -> Result<Option<Response>, serde_json::Error> {
    Ok(response(serde_json::from_slice::<Line>(line)?))
}

fn response(line: Line) -> Option<Response> {
    if line.kind.as_deref() != Some("assistant") {
        return None;
    }
    let (timestamp, message) = (line.timestamp?, line.message?);
    let (id, model, usage) = (message.id?, message.model?, message.usage?);
    if model == "<synthetic>" {
        return None;
    }

    let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
    match usage.iterations.as_deref() {
        Some(iterations) if !iterations.is_empty() => {
            for it in iterations {
                let m = it.model.clone().unwrap_or_else(|| model.clone());
                counts.entry(m).or_default().add(&it.counts());
            }
        }
        _ => {
            counts.insert(model, usage.top.counts());
        }
    }
    Some(Response {
        key: format!("{id} {}", line.request_id.unwrap_or_default()),
        at: timestamp,
        minute: floor_minute(timestamp),
        counts,
        cwd: line.cwd,
    })
}

impl Seen {
    pub fn new(minute: Timestamp) -> Self {
        Self {
            minute,
            counts: BTreeMap::new(),
        }
    }

    /// Takes a line's counts for this response: per model the largest seen so far (a streamed
    /// response repeats and grows its counts). Returns what each model gained, leaving out
    /// models that gained nothing.
    pub fn absorb(&mut self, counts: BTreeMap<String, Counts>) -> Vec<(String, Counts)> {
        let mut gained = Vec::new();
        for (model, counts) in counts {
            let before = self.counts.get(&model).copied().unwrap_or_default();
            let after = before.max(&counts);
            let delta = after.minus(&before);
            if delta.is_zero() {
                continue;
            }
            self.counts.insert(model.clone(), after);
            gained.push((model, delta));
        }
        gained
    }
}

impl Batch {
    fn fill(&mut self, pending: Pending) {
        let mut buckets: BTreeMap<(Timestamp, String), Counts> = BTreeMap::new();
        for ((minute, model, _), counts) in &pending {
            buckets
                .entry((*minute, model.clone()))
                .or_default()
                .add(counts);
        }
        self.buckets = buckets
            .into_iter()
            .map(|((minute, model), counts)| Bucket {
                minute,
                model,
                counts,
            })
            .collect();
        self.project_buckets = pending
            .into_iter()
            .map(|((minute, model, project), counts)| ProjectBucket {
                minute,
                model,
                project,
                counts,
            })
            .collect();
    }
}

/// The project of a request made in `cwd`: the path with any `/.claude/worktrees/<name>` and what
/// is below it taken off, then its nearest ancestor (itself included) that holds a `.git` dir or
/// file, or that path itself when no ancestor does on this machine. `None` for a relative `cwd`.
pub fn project_of(cwd: &str) -> Option<String> {
    const WORKTREES: &str = "/.claude/worktrees/";
    if !cwd.starts_with('/') {
        return None;
    }
    let base = match cwd.find(WORKTREES) {
        Some(i) if cwd.len() > i + WORKTREES.len() => &cwd[..i],
        _ => cwd,
    };
    let base = match base.trim_end_matches('/') {
        "" => "/",
        b => b,
    };
    let repo = Path::new(base)
        .ancestors()
        .find(|dir| dir.join(".git").symlink_metadata().is_ok());
    Some(repo.map_or_else(|| base.to_string(), |d| d.to_string_lossy().into_owned()))
}

/// [`project_of`], cached per `cwd`.
#[derive(Clone, Debug, Default)]
struct Projects {
    cache: HashMap<String, Option<String>>,
}

impl Projects {
    fn get(&mut self, cwd: &str) -> Option<String> {
        if let Some(p) = self.cache.get(cwd) {
            return p.clone();
        }
        let p = project_of(cwd);
        self.cache.insert(cwd.to_string(), p.clone());
        p
    }
}

/// Sums buckets per model.
pub fn totals_by_model<'a>(
    buckets: impl IntoIterator<Item = &'a Bucket>,
) -> BTreeMap<String, Counts> {
    let mut totals: BTreeMap<String, Counts> = BTreeMap::new();
    for b in buckets {
        totals.entry(b.model.clone()).or_default().add(&b.counts);
    }
    totals
}

pub(crate) fn floor_minute(t: Timestamp) -> Timestamp {
    let s = t.as_second();
    Timestamp::from_second(s - s.rem_euclid(60)).expect("a minute start is in range")
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<Timestamp>,
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    cwd: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    #[serde(flatten)]
    top: RawCounts,
    iterations: Option<Vec<Iteration>>,
}

#[derive(Deserialize)]
struct Iteration {
    model: Option<String>,
    #[serde(flatten)]
    raw: RawCounts,
}

impl Iteration {
    fn counts(&self) -> Counts {
        self.raw.counts()
    }
}

#[derive(Deserialize, Default)]
struct RawCounts {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    cache_creation: Option<CacheCreation>,
}

#[derive(Deserialize)]
struct CacheCreation {
    #[serde(default)]
    ephemeral_5m_input_tokens: u64,
    #[serde(default)]
    ephemeral_1h_input_tokens: u64,
}

impl RawCounts {
    fn counts(&self) -> Counts {
        let (cache_write_5m, cache_write_1h) = match &self.cache_creation {
            Some(c) => (c.ephemeral_5m_input_tokens, c.ephemeral_1h_input_tokens),
            // Without the split, the API's default cache lifetime is 5 minutes.
            None => (self.cache_creation_input_tokens, 0),
        };
        Counts {
            input: self.input_tokens,
            output: self.output_tokens,
            cache_write_5m,
            cache_write_1h,
            cache_read: self.cache_read_input_tokens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_to_the_minute() {
        let t: Timestamp = "2026-11-10T19:18:59.999Z".parse().unwrap();
        assert_eq!(floor_minute(t).to_string(), "2026-11-10T19:18:00Z");
    }
}
