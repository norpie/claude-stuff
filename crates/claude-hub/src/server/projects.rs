//! Known projects and past sessions, over every backend's, and reading Claude's from the
//! transcripts under Claude Code's projects folder.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use futures_util::future::join_all;
use serde_json::Value;

use super::Shared;
use super::backend::{Past, claude};
use super::start::StartConfig;
use crate::history;
use crate::protocol::{KnownProject, PastSession, ProjectList, ProjectSessions};

/// A session's `cwd` is looked for in this much of its file; a file with none by then is left out.
const HEAD_CAP: u64 = 1 << 20;
/// Longest title taken from a first prompt, in characters.
const TITLE_MAX: usize = 120;
/// How long a backend beside Claude has to list its past sessions. The first read of many
/// transcripts can take longer than this.
const PAST_WAIT: Duration = Duration::from_secs(10);
/// Past sessions in one reply.
const SESSIONS_MAX: usize = 50;

/// What was read of each transcript so far, by (len, mtime): a file that hasn't changed isn't
/// opened, one that grew is read on from where it was.
#[derive(Debug, Default)]
pub struct Cache {
    files: HashMap<PathBuf, FileInfo>,
}

#[derive(Debug, Default)]
struct FileInfo {
    len: u64,
    mtime_ms: u64,
    /// Bytes read, up to the end of the last whole line.
    offset: u64,
    cwd: Option<String>,
    prompt: Option<String>,
    custom: Option<String>,
    ai: Option<String>,
}

impl FileInfo {
    fn read_line(&mut self, line: &[u8]) {
        let has = |needle: &[u8]| line.windows(needle.len()).any(|w| w == needle);
        let wants_cwd = self.cwd.is_none() && has(b"\"cwd\"");
        let wants_title = has(b"-title\"");
        let wants_prompt = self.prompt.is_none() && has(b"\"user\"");
        if !(wants_cwd || wants_title || wants_prompt) {
            return;
        }
        let Ok(row) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if wants_cwd {
            self.cwd = row.get("cwd").and_then(Value::as_str).map(String::from);
        }
        let text = |key: &str| row.get(key).and_then(Value::as_str).map(String::from);
        match row.get("type").and_then(Value::as_str) {
            Some("custom-title") => self.custom = text("customTitle").or(self.custom.take()),
            Some("ai-title") => self.ai = text("aiTitle").or(self.ai.take()),
            Some("user") if wants_prompt => self.prompt = prompt_title(&row),
            _ => {}
        }
    }

    fn update(&mut self, path: &Path, len: u64, mtime_ms: u64) -> io::Result<()> {
        if len < self.offset {
            *self = FileInfo::default();
        }
        self.len = len;
        self.mtime_ms = mtime_ms;
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::with_capacity(1 << 16, file);
        let mut line = Vec::new();
        loop {
            if self.cwd.is_none() && self.offset >= HEAD_CAP {
                break;
            }
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 || line.last() != Some(&b'\n') {
                break;
            }
            self.offset += line.len() as u64;
            self.read_line(&line);
        }
        Ok(())
    }
}

/// The first line of a real user prompt's text (at most [`TITLE_MAX`] characters); `None` for a
/// meta row, a tool result or an empty text.
fn prompt_title(row: &Value) -> Option<String> {
    if row.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let content = row.get("message")?.get("content")?;
    let text = match content {
        Value::String(s) => s.as_str(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .find_map(|b| b.get("text").and_then(Value::as_str))?,
        _ => return None,
    };
    let typed = history::typed_command(text);
    let line = typed
        .as_deref()
        .or_else(|| text.lines().map(str::trim).find(|l| !l.is_empty()))?;
    Some(line.chars().take(TITLE_MAX).collect())
}

impl Cache {
    /// Every top-level transcript under `dir` (`<dir>/<project>/<id>.jsonl`; subagent files in
    /// the per-session folders are skipped) that has a `cwd` and a user prompt. Reads the files
    /// that are new or changed: call it on a blocking thread.
    pub fn scan(&mut self, dir: &Path) -> Vec<Past> {
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        let projects = std::fs::read_dir(dir).into_iter().flatten().flatten();
        for project in projects {
            if !project.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            for file in std::fs::read_dir(project.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = file.path();
                let Some(id) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".jsonl"))
                    .filter(|id| history::is_plain_id(id))
                    .map(String::from)
                else {
                    continue;
                };
                let Some(meta) = file.metadata().ok().filter(|m| m.is_file()) else {
                    continue;
                };
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let info = self.files.entry(path.clone()).or_default();
                if (info.len != meta.len() || info.mtime_ms != mtime_ms || info.offset == 0)
                    && let Err(e) = info.update(&path, meta.len(), mtime_ms)
                {
                    eprintln!("can't read {}: {e}", path.display());
                }
                seen.insert(path);
                let (Some(cwd), Some(prompt)) = (&info.cwd, &info.prompt) else {
                    continue;
                };
                found.push(Past {
                    session_id: id,
                    cwd: cwd.clone(),
                    title: info
                        .custom
                        .clone()
                        .or_else(|| info.ai.clone())
                        .unwrap_or_else(|| prompt.clone()),
                    last_ms: mtime_ms,
                });
            }
        }
        self.files.retain(|p, _| seen.contains(p));
        found
    }
}

/// The `cwd` of the first row that has one, within [`HEAD_CAP`].
pub fn read_cwd(path: &Path) -> Option<String> {
    let mut info = FileInfo::default();
    let len = std::fs::metadata(path).ok()?.len();
    info.update(path, len, 0).ok()?;
    info.cwd
}

/// A folder under a root: the root's index in `roots` and the `/`-separated path below it.
type Place = (usize, String);

/// Where `cwd` is under one of the canonical `roots`; `None` outside them, when it is gone, or
/// when a component of the path below the root is hidden.
fn place(roots: &[PathBuf], cwd: &Path) -> Option<Place> {
    let canonical = cwd.canonicalize().ok()?;
    roots.iter().enumerate().find_map(|(i, root)| {
        let rest = canonical.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = rest.components().map(|c| c.as_os_str().to_str()).collect();
        let parts = parts?;
        if parts.iter().any(|p| p.starts_with('.')) {
            return None;
        }
        Some((i, parts.join("/")))
    })
}

fn canonical_roots(cfg: &StartConfig) -> Vec<PathBuf> {
    cfg.roots
        .iter()
        .map(|r| r.canonicalize().unwrap_or_else(|_| r.clone()))
        .collect()
}

/// The sessions on the board that haven't ended: (session id, cwd).
fn board(sh: &Shared) -> Vec<(String, String)> {
    sh.state()
        .live_sessions()
        .map(|(id, cwd)| (id.to_string(), cwd.to_string()))
        .collect()
}

/// Every backend's past sessions, with the backend each is of.
async fn past(sh: &Shared) -> Vec<(&'static str, Past)> {
    let asked = sh.backends.iter().map(|backend| async move {
        let past = match backend.id() == claude::ID {
            true => backend.past().await,
            false => tokio::time::timeout(PAST_WAIT, backend.past())
                .await
                .unwrap_or_else(|_| Err("no answer".to_string())),
        };
        match past {
            Ok(past) => past.into_iter().map(|p| (backend.id(), p)).collect(),
            Err(e) => {
                eprintln!("can't list {}'s past sessions: {e}", backend.name());
                Vec::new()
            }
        }
    });
    join_all(asked).await.concat()
}

/// Answers `ClientMsg::Projects`; `None` when the grouping died.
pub(super) async fn list(sh: Arc<Shared>) -> Option<ProjectList> {
    if sh.start.roots.is_empty() {
        return Some(ProjectList {
            projects: Vec::new(),
            reason: Some("off".to_string()),
        });
    }
    let found = past(&sh).await;
    tokio::task::spawn_blocking(move || group(&sh, found))
        .await
        .ok()
}

/// Runs on a blocking thread: the past sessions by the folder under a root they ran in.
fn group(sh: &Shared, found: Vec<(&'static str, Past)>) -> ProjectList {
    let cfg = &sh.start;
    let roots = canonical_roots(cfg);
    let mut places: HashMap<String, Option<Place>> = HashMap::new();
    let mut place_of = |cwd: &str| {
        places
            .entry(cwd.to_string())
            .or_insert_with(|| place(&roots, Path::new(cwd)))
            .clone()
    };
    let mut groups: HashMap<Place, KnownProject> = HashMap::new();
    for (_, f) in found {
        let Some(at) = place_of(&f.cwd) else { continue };
        let entry = groups.entry(at.clone()).or_insert_with(|| {
            let name =
                at.1.rsplit('/')
                    .next()
                    .filter(|n| !n.is_empty())
                    .or_else(|| roots[at.0].file_name().and_then(|n| n.to_str()))
                    .unwrap_or("/")
                    .to_string();
            KnownProject {
                root: cfg.roots[at.0].display().to_string(),
                path: at.1.clone(),
                name,
                sessions: 0,
                last_ms: 0,
                live: 0,
            }
        });
        entry.sessions += 1;
        entry.last_ms = entry.last_ms.max(f.last_ms);
    }
    for (_, cwd) in board(sh) {
        if let Some(entry) = place_of(&cwd).and_then(|at| groups.get_mut(&at)) {
            entry.live += 1;
        }
    }
    let mut projects: Vec<KnownProject> = groups.into_values().collect();
    projects.sort_by(|a, b| {
        b.last_ms
            .cmp(&a.last_ms)
            .then_with(|| (&a.root, &a.path).cmp(&(&b.root, &b.path)))
    });
    ProjectList {
        projects,
        reason: None,
    }
}

/// Answers `ClientMsg::ProjectSessions`; `None` when a read of the disk died.
pub(super) async fn sessions(
    sh: Arc<Shared>,
    root: String,
    path: String,
) -> Option<ProjectSessions> {
    let mut out = ProjectSessions {
        root,
        path,
        sessions: Vec::new(),
        reason: None,
    };
    let cfg = sh.start.clone();
    let (root, path) = (out.root.clone(), out.path.clone());
    let folder = tokio::task::spawn_blocking(move || cfg.folder(&root, &path))
        .await
        .ok()?;
    let folder = match folder {
        Ok((folder, _)) => folder,
        Err(reason) => {
            out.reason = Some(reason.to_string());
            return Some(out);
        }
    };
    let found = past(&sh).await;
    tokio::task::spawn_blocking(move || in_folder(&sh, &folder, found, out))
        .await
        .ok()
}

/// Runs on a blocking thread: the past sessions that ran in `folder`, newest first.
fn in_folder(
    sh: &Shared,
    folder: &Path,
    mut here: Vec<(&'static str, Past)>,
    mut out: ProjectSessions,
) -> ProjectSessions {
    let live: HashSet<String> = board(sh).into_iter().map(|(id, _)| id).collect();
    let mut canonical: HashMap<String, bool> = HashMap::new();
    here.retain(|(_, f)| {
        *canonical
            .entry(f.cwd.clone())
            .or_insert_with(|| Path::new(&f.cwd).canonicalize().is_ok_and(|c| c == folder))
    });
    here.sort_by(|(_, a), (_, b)| {
        b.last_ms
            .cmp(&a.last_ms)
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    out.sessions = here
        .into_iter()
        .take(SESSIONS_MAX)
        .map(|(backend, f)| PastSession {
            backend: (backend != claude::ID).then(|| backend.to_string()),
            live: live.contains(&f.session_id),
            session_id: f.session_id,
            title: f.title,
            last_ms: f.last_ms,
        })
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn append(path: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    fn user(text: &str) -> String {
        format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{text:?}}}}}\n")
    }

    /// `<dir>/-proj/<id>.jsonl` with two meta rows, a row with the cwd and `rest`.
    fn session(dir: &Path, id: &str, cwd: &str, rest: &str) -> PathBuf {
        let folder = dir.join("-proj");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{id}.jsonl"));
        append(
            &path,
            &format!(
                "{{\"type\":\"mode\",\"mode\":\"normal\"}}\n{{\"type\":\"permission-mode\"}}\n{{\"type\":\"attachment\",\"cwd\":{cwd:?}}}\n{rest}"
            ),
        );
        path
    }

    #[test]
    fn a_session_needs_a_cwd_and_a_user_prompt() {
        let dir = tempfile::tempdir().unwrap();
        session(
            dir.path(),
            "with",
            "/work/a",
            &user("Fix the build\nplease"),
        );
        session(dir.path(), "none", "/work/a", "");
        session(
            dir.path(),
            "meta",
            "/work/a",
            "{\"type\":\"user\",\"isMeta\":true,\"message\":{\"content\":\"caveat\"}}\n{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"content\":\"x\"}]}}\n",
        );
        append(&dir.path().join("-proj/nocwd.jsonl"), &user("hello"));
        let found = Cache::default().scan(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].session_id, "with");
        assert_eq!(found[0].cwd, "/work/a");
        assert_eq!(found[0].title, "Fix the build");
    }

    #[test]
    fn a_command_record_is_titled_with_its_typed_line() {
        let dir = tempfile::tempdir().unwrap();
        session(
            dir.path(),
            "cmd",
            "/w",
            "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"<command-message>ping</command-message>\\n<command-name>/ping</command-name>\\n<command-args>a b</command-args>\\n\"},{\"type\":\"text\",\"text\":\"body\"}]}}\n",
        );
        session(
            dir.path(),
            "local",
            "/w",
            &user(
                "<command-name>/reload-skills</command-name>\n<command-message>reload-skills</command-message>\n<command-args></command-args>",
            ),
        );
        let mut found = Cache::default().scan(dir.path());
        found.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        assert_eq!(found[0].title, "/ping a b");
        assert_eq!(found[1].title, "/reload-skills");
    }

    #[test]
    fn a_block_prompt_gives_its_text_and_long_ones_are_cut() {
        let dir = tempfile::tempdir().unwrap();
        let long = "x".repeat(300);
        session(
            dir.path(),
            "blocks",
            "/w",
            "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"image\"},{\"type\":\"text\",\"text\":\"Look\"}]}}\n",
        );
        session(dir.path(), "long", "/w", &user(&long));
        let mut found = Cache::default().scan(dir.path());
        found.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        assert_eq!(found[0].title, "Look");
        assert_eq!(found[1].title.chars().count(), TITLE_MAX);
    }

    #[test]
    fn a_custom_title_wins_and_the_cache_picks_up_an_append() {
        let dir = tempfile::tempdir().unwrap();
        let path = session(dir.path(), "s", "/w", &user("First"));
        let mut cache = Cache::default();
        assert_eq!(cache.scan(dir.path())[0].title, "First");
        append(&path, "{\"type\":\"ai-title\",\"aiTitle\":\"Ai\"}\n");
        assert_eq!(cache.scan(dir.path())[0].title, "Ai");
        append(
            &path,
            "{\"type\":\"custom-title\",\"customTitle\":\"Mine\"}\n{\"type\":\"ai-title\",\"aiTitle\":\"Later\"}\n",
        );
        assert_eq!(cache.scan(dir.path())[0].title, "Mine");
        append(&path, "{\"type\":\"custom-title\",\"customTi");
        assert_eq!(cache.scan(dir.path())[0].title, "Mine");
        append(&path, "tle\":\"Newer\"}\n");
        assert_eq!(cache.scan(dir.path())[0].title, "Newer");
    }

    #[test]
    fn subagent_files_and_other_files_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        session(dir.path(), "main", "/w", &user("Hi"));
        let sub = dir.path().join("-proj/main/subagents");
        std::fs::create_dir_all(&sub).unwrap();
        append(&sub.join("agent-1.jsonl"), &user("sub"));
        append(&dir.path().join("-proj/notes.txt"), "x");
        append(&dir.path().join("top.jsonl"), &user("loose"));
        assert_eq!(Cache::default().scan(dir.path()).len(), 1);
    }

    #[test]
    fn places_are_under_a_root_and_not_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("root");
        for sub in ["a/b", ".hidden/x", "a/.git/y"] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
        }
        std::fs::create_dir_all(dir.path().join("outside")).unwrap();
        let roots = [root.clone()];
        assert_eq!(place(&roots, &root.join("a/b")), Some((0, "a/b".into())));
        assert_eq!(place(&roots, &root), Some((0, String::new())));
        assert_eq!(place(&roots, &root.join(".hidden/x")), None);
        assert_eq!(place(&roots, &root.join("a/.git/y")), None);
        assert_eq!(place(&roots, &dir.path().join("outside")), None);
        assert_eq!(place(&roots, &root.join("gone")), None);
    }
}
