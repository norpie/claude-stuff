//! Reading a repo with `git`, read-only: the log, a commit's files, the uncommitted changes and one
//! file's diff. Every run is a `git` process with a byte cap and a time limit; the parsers are pure
//! functions over its output. The echoed request fields of the replies are left blank for the caller.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::protocol::{
    GitCommit, GitCommitInfo, GitDiffRef, GitDiffSource, GitDiffText, GitFile, GitHead, GitLogPage,
    GitRefKind, GitRefLabel, GitStatusInfo, QueueProject,
};

pub const DEFAULT_LOG_LIMIT: u32 = 200;
pub const MAX_LOG_LIMIT: u32 = 500;
pub const MAX_FILES: usize = 1000;
pub const MAX_DIFF_LINES: usize = 2000;
pub const MAX_DIFF_BYTES: usize = 512 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(10);
const STDERR_CAP: usize = 64 * 1024;
const LOG_CAP: usize = 4 * 1024 * 1024;
const LIST_CAP: usize = 16 * 1024 * 1024;
const DIFF_CAP: usize = 4 * 1024 * 1024;
const MESSAGE_CAP: usize = 1024 * 1024;
const REFS_CAP: usize = 8 * 1024 * 1024;
const MAX_TIPS: usize = 1000;
const COUNT_FILE_MAX: u64 = 1024 * 1024;
const SNIFF_BYTES: usize = 8 * 1024;
const SHA1_EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const SHA256_EMPTY_TREE: &str = "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321";

const GLOBAL_OPTIONS: &[&str] = &[
    "--no-pager",
    "-c",
    "core.quotepath=off",
    "-c",
    "color.ui=never",
    "-c",
    "log.showSignature=false",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.relative=false",
];

/// Options every diff-like command takes.
const DIFF_OPTIONS: &[&str] = &[
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "-M",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s";
const SHOW_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%cn%x1f%ct%x1f%B";
const REF_FORMAT: &str =
    "--format=%(refname)%09%(objectname)%09%(*objectname)%09%(upstream)%09%(HEAD)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    BadRequest,
    NoGit,
    NoRepo,
    UnknownCommit,
    NotFound,
    Timeout,
    TooLarge,
    /// A run that failed otherwise; its stderr's first line.
    Failed(String),
}

impl GitError {
    pub fn as_str(&self) -> &'static str {
        match self {
            GitError::BadRequest => "bad_request",
            GitError::NoGit => "no_git",
            GitError::NoRepo => "no_repo",
            GitError::UnknownCommit => "unknown_commit",
            GitError::NotFound => "not_found",
            GitError::Timeout => "timeout",
            GitError::TooLarge => "too_large",
            GitError::Failed(_) => "git_failed",
        }
    }
}

#[derive(Debug)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Stdout went past the cap: the run was killed and `stdout` holds the first `cap` bytes.
    pub cut: bool,
    pub status: ExitStatus,
}

impl Output {
    fn first_stderr_line(&self) -> String {
        String::from_utf8_lossy(&self.stderr)
            .lines()
            .next()
            .unwrap_or("")
            .to_string()
    }
}

fn read_capped(mut from: impl Read, cap: usize, cut: &AtomicBool) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match from.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = cap - buf.len();
                if n > room {
                    buf.extend_from_slice(&chunk[..room]);
                    cut.store(true, Ordering::SeqCst);
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
        }
    }
    buf
}

/// Runs `git <args>` in `dir`. `Ok` whatever the exit status; a run past `cap` bytes of stdout is
/// killed and marked cut, one past the time limit is killed and is `Timeout`.
pub fn run(dir: &Path, args: &[&str], cap: usize) -> Result<Output, GitError> {
    let mut cmd = Command::new("git");
    cmd.args(GLOBAL_OPTIONS)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("LC_ALL", "C");
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound && dir.is_dir() {
            GitError::NoGit
        } else if !dir.is_dir() {
            GitError::NoRepo
        } else {
            GitError::Failed(e.to_string())
        }
    })?;
    let cut = Arc::new(AtomicBool::new(false));
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let out_cut = cut.clone();
    let out = thread::spawn(move || read_capped(stdout, cap, &out_cut));
    let err = thread::spawn(move || read_capped(stderr, STDERR_CAP, &AtomicBool::new(false)));
    let deadline = Instant::now() + TIME_LIMIT;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitError::Failed(e.to_string()));
            }
        }
        if cut.load(Ordering::SeqCst) {
            break None;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            break None;
        }
        thread::sleep(Duration::from_millis(2));
    };
    let status = match status {
        Some(s) => s,
        None => {
            let _ = child.kill();
            child.wait().map_err(|e| GitError::Failed(e.to_string()))?
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    if timed_out {
        return Err(GitError::Timeout);
    }
    Ok(Output {
        stdout,
        stderr,
        cut: cut.load(Ordering::SeqCst),
        status,
    })
}

/// Like [`run`], but a failed exit is `git_failed`.
fn run_ok(dir: &Path, args: &[&str], cap: usize) -> Result<Output, GitError> {
    let out = run(dir, args, cap)?;
    if out.cut || out.status.success() {
        return Ok(out);
    }
    let line = out.first_stderr_line();
    eprintln!("hub: git {}: {line}", args.first().copied().unwrap_or(""));
    Err(GitError::Failed(line))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn is_oid(s: &str) -> bool {
    (4..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_full_oid(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The work tree's top for a folder: `no_repo` when it isn't inside one or is gone.
pub fn top(cwd: &Path) -> Result<PathBuf, GitError> {
    if !cwd.is_dir() {
        return Err(GitError::NoRepo);
    }
    let out = run(cwd, &["rev-parse", "--show-toplevel"], 64 * 1024)?;
    if !out.status.success() {
        return Err(GitError::NoRepo);
    }
    let top = text(&out.stdout);
    let top = top.trim_end_matches('\n');
    if top.is_empty() {
        return Err(GitError::NoRepo);
    }
    Ok(PathBuf::from(top))
}

/// What a session in a folder says of its repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// The work tree's top; for a linked worktree, the main checkout's.
    pub root: Option<String>,
    /// `origin`'s url.
    pub remote: Option<String>,
    pub branch: Option<String>,
}

/// Runs git, blocking. Nothing is set outside a repository.
pub fn identity(folder: &Path) -> Identity {
    let Ok(top) = top(folder) else {
        return Identity::default();
    };
    let line = |args: &[&str]| {
        let out = run(folder, args, 64 * 1024).ok()?;
        let line = text(&out.stdout).trim_end_matches('\n').to_string();
        (out.status.success() && !line.is_empty()).then_some(line)
    };
    let common = line(&["rev-parse", "--path-format=absolute", "--git-common-dir"]);
    let main = common
        .as_deref()
        .map(Path::new)
        .filter(|c| c.file_name().is_some_and(|n| n == ".git"))
        .and_then(Path::parent);
    Identity {
        root: Some(main.unwrap_or(&top).display().to_string()),
        remote: line(&["config", "--get", "remote.origin.url"]),
        branch: line(&["symbolic-ref", "--short", "--quiet", "HEAD"]),
    }
}

/// The project of the folder a session started in, which may be gone since. `hello_root` is the
/// root the session's mod names: its spelling is kept when it is the same folder, so the ids of
/// items without a remote stay. Runs git, blocking.
pub fn project(machine: &str, start: &str, hello_root: Option<&str>) -> QueueProject {
    let found = Path::new(start)
        .ancestors()
        .find(|a| a.is_dir())
        .map(identity)
        .unwrap_or_default();
    let root = found.root.map(|root| {
        hello_root
            .filter(|h| {
                matches!(
                    (Path::new(h).canonicalize(), Path::new(&root).canonicalize()),
                    (Ok(a), Ok(b)) if a == b
                )
            })
            .map_or(root, str::to_string)
    });
    QueueProject::in_folder(machine, root.as_deref(), found.remote.as_deref(), start)
}

// ---- refs and the log ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefEntry {
    /// The full name: `refs/heads/main`.
    pub name: String,
    /// The commit (an annotated tag's, peeled).
    pub oid: String,
    pub upstream: String,
    pub current: bool,
}

/// `for-each-ref` with [`REF_FORMAT`]: name, object, peeled object, upstream and the HEAD mark, tab
/// separated, a line each.
pub fn parse_refs(bytes: &[u8]) -> Vec<RefEntry> {
    let mut out = Vec::new();
    for line in text(bytes).lines() {
        let mut f = line.split('\t');
        let (Some(name), Some(oid), Some(peeled), Some(upstream), Some(head)) =
            (f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        if name.is_empty() || oid.is_empty() {
            continue;
        }
        out.push(RefEntry {
            name: name.to_string(),
            oid: if peeled.is_empty() { oid } else { peeled }.to_string(),
            upstream: upstream.to_string(),
            current: head == "*",
        });
    }
    out
}

/// The labels each commit carries, and the tips of a first page.
struct Labels {
    by_oid: HashMap<String, Vec<GitRefLabel>>,
    branch: Option<String>,
    tips: Vec<String>,
}

fn labels(refs: &[RefEntry], head: Option<&str>) -> Labels {
    let remotes: HashMap<&str, &RefEntry> = refs
        .iter()
        .filter(|r| r.name.starts_with("refs/remotes/"))
        .map(|r| (r.name.as_str(), r))
        .collect();
    let mut by_oid: HashMap<String, Vec<(u8, GitRefLabel)>> = HashMap::new();
    let mut add = |oid: &str, rank: u8, label: GitRefLabel| {
        by_oid
            .entry(oid.to_string())
            .or_default()
            .push((rank, label));
    };
    let mut branch = None;
    let mut tips = Vec::new();
    if let Some(h) = head {
        tips.push(h.to_string());
    }
    let mut seen_remote = HashSet::new();
    for r in refs {
        if let Some(name) = r.name.strip_prefix("refs/heads/") {
            if r.current {
                branch = Some(name.to_string());
            }
            add(
                &r.oid,
                if r.current { 0 } else { 1 },
                GitRefLabel {
                    name: name.to_string(),
                    kind: GitRefKind::Branch,
                    current: r.current,
                },
            );
            tips.push(r.oid.clone());
            if let Some(up) = remotes.get(r.upstream.as_str())
                && seen_remote.insert(up.name.clone())
            {
                add(
                    &up.oid,
                    2,
                    GitRefLabel {
                        name: up.name["refs/remotes/".len()..].to_string(),
                        kind: GitRefKind::Remote,
                        current: false,
                    },
                );
                tips.push(up.oid.clone());
            }
        } else if let Some(name) = r.name.strip_prefix("refs/tags/") {
            add(
                &r.oid,
                3,
                GitRefLabel {
                    name: name.to_string(),
                    kind: GitRefKind::Tag,
                    current: false,
                },
            );
        }
    }
    if let (Some(h), None) = (head, &branch) {
        add(
            h,
            0,
            GitRefLabel {
                name: "HEAD".into(),
                kind: GitRefKind::Head,
                current: false,
            },
        );
    }
    let mut seen = HashSet::new();
    tips.retain(|t| seen.insert(t.clone()));
    let by_oid = by_oid
        .into_iter()
        .map(|(oid, mut v)| {
            v.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
            (oid, v.into_iter().map(|(_, l)| l).collect())
        })
        .collect();
    Labels {
        by_oid,
        branch,
        tips,
    }
}

/// `log -z` with [`LOG_FORMAT`]: a NUL-ended record each, fields split by 0x1f. The refs are left
/// empty.
pub fn parse_log(bytes: &[u8]) -> Vec<GitCommit> {
    let mut out = Vec::new();
    for rec in bytes.split(|b| *b == 0) {
        let rec = text(rec);
        let rec = rec.trim_start_matches('\n');
        if rec.is_empty() {
            continue;
        }
        let mut f = rec.splitn(6, '\x1f');
        let (Some(oid), Some(parents), Some(author), Some(email), Some(at), Some(subject)) =
            (f.next(), f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        out.push(GitCommit {
            oid: oid.to_string(),
            parents: parents.split_whitespace().map(str::to_string).collect(),
            author: author.to_string(),
            email: email.to_string(),
            time_ms: at.parse::<u64>().unwrap_or(0).saturating_mul(1000),
            subject: subject.to_string(),
            refs: Vec::new(),
        });
    }
    out
}

fn head_oid(top: &Path) -> Result<Option<String>, GitError> {
    let out = run(top, &["rev-parse", "-q", "--verify", "HEAD^{commit}"], 4096)?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(Some(text(&out.stdout).trim().to_string()))
}

/// A page of the log. `tips` empty: a first page, from HEAD, every local branch and the remote
/// branch each tracks; the tips used come back in the page. Later pages send them back with `skip`.
pub fn log(top: &Path, tips: &[String], skip: u32, limit: u32) -> Result<GitLogPage, GitError> {
    let limit = limit.clamp(1, MAX_LOG_LIMIT);
    if tips.len() > MAX_TIPS || tips.iter().any(|t| !is_oid(t)) {
        return Err(GitError::BadRequest);
    }
    let refs = parse_refs(
        &run_ok(
            top,
            &[
                "for-each-ref",
                REF_FORMAT,
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ],
            REFS_CAP,
        )?
        .stdout,
    );
    let head = head_oid(top)?;
    let labels = labels(&refs, head.as_deref());
    let tips: Vec<String> = if tips.is_empty() {
        labels.tips.clone()
    } else {
        tips.to_vec()
    };
    let mut page = GitLogPage {
        session_id: String::new(),
        agent_id: None,
        skip,
        tips: tips.clone(),
        folder: Some(top.to_string_lossy().into_owned()),
        head: Some(GitHead {
            branch: labels.branch.clone(),
            oid: head,
        }),
        commits: Vec::new(),
        more: false,
        reason: None,
    };
    if tips.is_empty() {
        return Ok(page);
    }
    let n = (limit + 1).to_string();
    let skip_arg = format!("--skip={skip}");
    let mut args: Vec<&str> = vec!["log", "-z", "--date-order", "-n", &n, &skip_arg, LOG_FORMAT];
    args.extend(tips.iter().map(String::as_str));
    args.push("--");
    let out = run(top, &args, LOG_CAP)?;
    if out.cut {
        return Err(GitError::TooLarge);
    }
    if !out.status.success() {
        let line = out.first_stderr_line();
        if line.contains("bad object")
            || line.contains("unknown revision")
            || line.contains("not a valid object")
        {
            return Err(GitError::UnknownCommit);
        }
        eprintln!("hub: git log: {line}");
        return Err(GitError::Failed(line));
    }
    let mut commits = parse_log(&out.stdout);
    page.more = commits.len() > limit as usize;
    commits.truncate(limit as usize);
    for c in &mut commits {
        if let Some(l) = labels.by_oid.get(&c.oid) {
            c.refs = l.clone();
        }
    }
    page.commits = commits;
    Ok(page)
}

// ---- a commit ----

/// `show -s` with [`SHOW_FORMAT`]: the commit, the committer, their time and the whole message.
pub fn parse_show(bytes: &[u8]) -> Option<(GitCommit, String, u64, String)> {
    let all = text(bytes);
    let all = all.trim_end_matches('\0');
    let mut f = all.splitn(9, '\x1f');
    let (oid, parents, author, email, at, subject, committer, ct, message) = (
        f.next()?,
        f.next()?,
        f.next()?,
        f.next()?,
        f.next()?,
        f.next()?,
        f.next()?,
        f.next()?,
        f.next()?,
    );
    let commit = GitCommit {
        oid: oid.to_string(),
        parents: parents.split_whitespace().map(str::to_string).collect(),
        author: author.to_string(),
        email: email.to_string(),
        time_ms: at.parse::<u64>().unwrap_or(0).saturating_mul(1000),
        subject: subject.to_string(),
        refs: Vec::new(),
    };
    Some((
        commit,
        committer.to_string(),
        ct.parse::<u64>().unwrap_or(0).saturating_mul(1000),
        message.trim_end_matches('\n').to_string(),
    ))
}

/// `diff --name-status -z`: a status token (`M`, `R100`), then one path, or two (old, new) for a
/// rename or copy. Counts are left empty. `cut` drops a final entry that may be partial.
pub fn parse_name_status(bytes: &[u8], cut: bool) -> Vec<GitFile> {
    let tokens: Vec<String> = bytes.split(|b| *b == 0).map(text).collect::<Vec<_>>();
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let status = tokens[i].as_str();
        let Some(letter) = status.chars().next() else {
            i += 1;
            continue;
        };
        let two = matches!(letter, 'R' | 'C');
        let need = if two { 2 } else { 1 };
        if i + need >= tokens.len() {
            break;
        }
        let (old_path, path) = if two {
            (Some(tokens[i + 1].clone()), tokens[i + 2].clone())
        } else {
            (None, tokens[i + 1].clone())
        };
        out.push(GitFile {
            path,
            old_path,
            status: letter.to_string(),
            additions: None,
            deletions: None,
            binary: false,
        });
        i += 1 + need;
    }
    if cut {
        out.pop();
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumStat {
    pub path: String,
    pub old_path: Option<String>,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    pub binary: bool,
}

/// `diff --numstat -z`: `<added>\t<deleted>\t<path>` NUL, or for a rename `<a>\t<d>\t` NUL old NUL
/// new NUL. A binary file's counts are `-`.
pub fn parse_numstat(bytes: &[u8]) -> Vec<NumStat> {
    let tokens: Vec<String> = bytes.split(|b| *b == 0).map(text).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let mut f = t.splitn(3, '\t');
        let (Some(a), Some(d), Some(path)) = (f.next(), f.next(), f.next()) else {
            i += 1;
            continue;
        };
        let (old_path, path, step) = if path.is_empty() {
            if i + 2 >= tokens.len() {
                break;
            }
            (Some(tokens[i + 1].clone()), tokens[i + 2].clone(), 3)
        } else {
            (None, path.to_string(), 1)
        };
        let binary = a == "-" && d == "-";
        out.push(NumStat {
            path,
            old_path,
            additions: a.parse().ok(),
            deletions: d.parse().ok(),
            binary,
        });
        i += step;
    }
    out
}

fn join_counts(files: &mut [GitFile], stats: &[NumStat]) {
    let by_path: HashMap<&str, &NumStat> = stats.iter().map(|s| (s.path.as_str(), s)).collect();
    for f in files {
        if let Some(s) = by_path.get(f.path.as_str()) {
            f.additions = s.additions;
            f.deletions = s.deletions;
            f.binary = s.binary;
        }
    }
}

fn resolve_commit(top: &Path, oid: &str) -> Result<String, GitError> {
    if !is_oid(oid) {
        return Err(GitError::BadRequest);
    }
    let spec = format!("{oid}^{{commit}}");
    let out = run(top, &["rev-parse", "-q", "--verify", &spec], 4096)?;
    let full = text(&out.stdout).trim().to_string();
    if !out.status.success() || !is_full_oid(&full) {
        return Err(GitError::UnknownCommit);
    }
    Ok(full)
}

/// What a commit is diffed against: its first parent, or the empty tree.
fn base_of(top: &Path, full: &str) -> Result<String, GitError> {
    let spec = format!("{full}^@");
    let out = run_ok(top, &["rev-parse", &spec], 64 * 1024)?;
    if let Some(p) = text(&out.stdout).lines().next()
        && !p.is_empty()
    {
        return Ok(p.to_string());
    }
    let fmt = run_ok(top, &["rev-parse", "--show-object-format"], 4096)?;
    Ok(if text(&fmt.stdout).trim() == "sha256" {
        SHA256_EMPTY_TREE
    } else {
        SHA1_EMPTY_TREE
    }
    .to_string())
}

fn diff_args<'a>(head: &[&'a str], tail: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec!["diff"];
    v.extend_from_slice(DIFF_OPTIONS);
    v.extend_from_slice(head);
    v.extend_from_slice(tail);
    v
}

/// A commit's message and its files against its first parent.
pub fn commit(top: &Path, oid: &str) -> Result<GitCommitInfo, GitError> {
    let full = resolve_commit(top, oid)?;
    let shown = run_ok(top, &["show", "-s", "-z", SHOW_FORMAT, &full], MESSAGE_CAP)?;
    if shown.cut {
        return Err(GitError::TooLarge);
    }
    let (c, committer, committer_time_ms, message) =
        parse_show(&shown.stdout).ok_or_else(|| GitError::Failed("unreadable commit".into()))?;
    let base = base_of(top, &full)?;
    let names = run_ok(
        top,
        &diff_args(&["--name-status", "-z"], &[&base, &full, "--"]),
        LIST_CAP,
    )?;
    let nums = run_ok(
        top,
        &diff_args(&["--numstat", "-z"], &[&base, &full, "--"]),
        LIST_CAP,
    )?;
    let mut files = parse_name_status(&names.stdout, names.cut);
    join_counts(&mut files, &parse_numstat(&nums.stdout));
    let files_cut = names.cut || files.len() > MAX_FILES;
    files.truncate(MAX_FILES);
    Ok(GitCommitInfo {
        session_id: String::new(),
        agent_id: None,
        oid: oid.to_string(),
        folder: Some(top.to_string_lossy().into_owned()),
        commit: Some(c),
        committer: Some(committer),
        committer_time_ms: Some(committer_time_ms),
        message,
        files,
        files_cut,
        reason: None,
    })
}

// ---- the working tree ----

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StatusV2 {
    pub oid: Option<String>,
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub staged: Vec<GitFile>,
    pub unstaged: Vec<GitFile>,
    pub untracked: Vec<String>,
}

fn file(path: &str, old: Option<&str>, status: char) -> GitFile {
    GitFile {
        path: path.to_string(),
        old_path: old.map(str::to_string),
        status: status.to_string(),
        additions: None,
        deletions: None,
        binary: false,
    }
}

/// `status --porcelain=v2 -z --branch`. A conflicted file goes under unstaged as `U`. `cut` drops a
/// final entry that may be partial.
pub fn parse_status_v2(bytes: &[u8], cut: bool) -> StatusV2 {
    let tokens: Vec<String> = bytes.split(|b| *b == 0).map(text).collect();
    let mut st = StatusV2::default();
    let mut end = tokens.len();
    if cut {
        end = end.saturating_sub(1);
    }
    let mut i = 0;
    while i < end {
        let t = tokens[i].as_str();
        i += 1;
        if let Some(h) = t.strip_prefix("# ") {
            let mut f = h.splitn(2, ' ');
            match (f.next(), f.next()) {
                (Some("branch.oid"), Some(v)) => {
                    st.oid = (v != "(initial)").then(|| v.to_string());
                }
                (Some("branch.head"), Some(v)) => {
                    st.branch = (v != "(detached)").then(|| v.to_string());
                }
                (Some("branch.upstream"), Some(v)) => st.upstream = Some(v.to_string()),
                (Some("branch.ab"), Some(v)) => {
                    let mut p = v.split(' ');
                    st.ahead = p
                        .next()
                        .and_then(|a| a.trim_start_matches('+').parse().ok());
                    st.behind = p
                        .next()
                        .and_then(|b| b.trim_start_matches('-').parse().ok());
                }
                _ => {}
            }
        } else if let Some(rest) = t.strip_prefix("1 ") {
            let f: Vec<&str> = rest.splitn(8, ' ').collect();
            if f.len() == 8 {
                xy(&mut st, f[0], f[7], None);
            }
        } else if let Some(rest) = t.strip_prefix("2 ") {
            let f: Vec<&str> = rest.splitn(9, ' ').collect();
            let orig = tokens.get(i).map(String::as_str);
            i += 1;
            if f.len() == 9 {
                xy(&mut st, f[0], f[8], orig);
            }
        } else if let Some(rest) = t.strip_prefix("u ") {
            let f: Vec<&str> = rest.splitn(10, ' ').collect();
            if f.len() == 10 {
                st.unstaged.push(file(f[9], None, 'U'));
            }
        } else if let Some(p) = t.strip_prefix("? ") {
            st.untracked.push(p.to_string());
        }
    }
    st
}

fn xy(st: &mut StatusV2, code: &str, path: &str, orig: Option<&str>) {
    let mut c = code.chars();
    let (x, y) = (c.next().unwrap_or('.'), c.next().unwrap_or('.'));
    if x != '.' {
        st.staged.push(file(path, orig, x));
    }
    if y != '.' {
        st.unstaged.push(file(path, None, y));
    }
}

/// Lines of an untracked file: a plain file under 1 MB without a NUL in its first 8 KB. A binary
/// one is `binary`, anything else (a symlink, a folder, a big file) has no counts.
fn count_untracked(top: &Path, rel: &str) -> GitFile {
    let mut f = file(rel, None, 'A');
    let path = top.join(rel);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return f;
    };
    if !meta.is_file() || meta.len() > COUNT_FILE_MAX {
        return f;
    }
    let Ok(data) = std::fs::read(&path) else {
        return f;
    };
    if data[..data.len().min(SNIFF_BYTES)].contains(&0) {
        f.binary = true;
        return f;
    }
    let lines = data.iter().filter(|b| **b == b'\n').count()
        + usize::from(data.last().is_some_and(|b| *b != b'\n'));
    f.additions = Some(u32::try_from(lines).unwrap_or(u32::MAX));
    f
}

/// The branch, the upstream and the staged, unstaged and untracked files.
pub fn status(top: &Path) -> Result<GitStatusInfo, GitError> {
    let out = run_ok(
        top,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ],
        LIST_CAP,
    )?;
    let mut st = parse_status_v2(&out.stdout, out.cut);
    let mut files_cut = out.cut;
    let staged_nums = run_ok(
        top,
        &diff_args(&["--cached", "--numstat", "-z"], &["--"]),
        LIST_CAP,
    )?;
    let unstaged_nums = run_ok(top, &diff_args(&["--numstat", "-z"], &["--"]), LIST_CAP)?;
    files_cut |= staged_nums.cut || unstaged_nums.cut;
    join_counts(&mut st.staged, &parse_numstat(&staged_nums.stdout));
    join_counts(&mut st.unstaged, &parse_numstat(&unstaged_nums.stdout));
    for list in [&mut st.staged, &mut st.unstaged] {
        if list.len() > MAX_FILES {
            list.truncate(MAX_FILES);
            files_cut = true;
        }
    }
    if st.untracked.len() > MAX_FILES {
        st.untracked.truncate(MAX_FILES);
        files_cut = true;
    }
    let untracked = st
        .untracked
        .iter()
        .map(|p| count_untracked(top, p))
        .collect();
    Ok(GitStatusInfo {
        session_id: String::new(),
        agent_id: None,
        folder: Some(top.to_string_lossy().into_owned()),
        branch: st.branch,
        oid: st.oid,
        upstream: st.upstream,
        ahead: st.ahead,
        behind: st.behind,
        staged: st.staged,
        unstaged: st.unstaged,
        untracked,
        files_cut,
        reason: None,
    })
}

// ---- a file's diff ----

pub struct CutDiff {
    pub text: String,
    /// The diff's line count; 0 when the run was cut and it isn't known.
    pub lines: u32,
    pub cut: bool,
    pub binary: bool,
}

/// The unified diff from the first `@@` on, at most `max_lines` lines and `max_bytes` bytes (whole
/// lines). `run_cut`: `raw` is itself only the start of the diff.
pub fn cut_diff(raw: &[u8], run_cut: bool, max_lines: usize, max_bytes: usize) -> CutDiff {
    let raw = text(raw);
    let mut start = None;
    let mut pos = 0;
    for line in raw.split_inclusive('\n') {
        if line.starts_with("@@") {
            start = Some(pos);
            break;
        }
        pos += line.len();
    }
    let Some(start) = start else {
        let binary = raw.lines().any(|l| {
            (l.starts_with("Binary files ") && l.ends_with(" differ")) || l == "GIT binary patch"
        });
        return CutDiff {
            text: String::new(),
            lines: 0,
            cut: false,
            binary,
        };
    };
    let body = &raw[start..];
    let mut kept = 0;
    let mut lines = 0usize;
    let mut cut = run_cut;
    let mut closed = false;
    for line in body.split_inclusive('\n') {
        lines += 1;
        if !closed && (lines > max_lines || kept + line.len() > max_bytes) {
            closed = true;
            cut = true;
        }
        if !closed {
            kept += line.len();
        }
    }
    CutDiff {
        text: body[..kept].to_string(),
        lines: if run_cut {
            0
        } else {
            u32::try_from(lines).unwrap_or(u32::MAX)
        },
        cut,
        binary: false,
    }
}

fn check_path(p: &str) -> Result<(), GitError> {
    if p.is_empty()
        || p.starts_with('/')
        || p.contains('\0')
        || p.split('/').any(|c| c == ".." || c == ".")
    {
        return Err(GitError::BadRequest);
    }
    Ok(())
}

/// One file's diff. The echoed request is `req`, as given.
pub fn diff(top: &Path, req: &GitDiffRef) -> Result<GitDiffText, GitError> {
    check_path(&req.path)?;
    if let Some(old) = &req.old_path {
        check_path(old)?;
    }
    let mut paths: Vec<&str> = Vec::new();
    if let Some(old) = &req.old_path
        && *old != req.path
    {
        paths.push(old);
    }
    paths.push(&req.path);
    let out = match req.source {
        GitDiffSource::Commit => {
            let full = resolve_commit(top, req.oid.as_deref().ok_or(GitError::BadRequest)?)?;
            let base = base_of(top, &full)?;
            let mut tail = vec![base.as_str(), full.as_str(), "--"];
            tail.extend(&paths);
            run_ok(top, &diff_args(&[], &tail), DIFF_CAP)?
        }
        GitDiffSource::Staged => {
            let mut tail = vec!["--"];
            tail.extend(&paths);
            run_ok(top, &diff_args(&["--cached"], &tail), DIFF_CAP)?
        }
        GitDiffSource::Unstaged => {
            let mut tail = vec!["--"];
            tail.extend(&paths);
            run_ok(top, &diff_args(&[], &tail), DIFF_CAP)?
        }
        GitDiffSource::Untracked => {
            let listed = run_ok(
                top,
                &[
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                    "-z",
                    "--",
                    &req.path,
                ],
                64 * 1024,
            )?;
            let mut names = listed.stdout.split(|b| *b == 0).filter(|n| !n.is_empty());
            let found = names.next();
            if found != Some(req.path.as_bytes()) || names.next().is_some() {
                return Err(GitError::NotFound);
            }
            // Exit 1 is `--no-index`'s answer when the files differ.
            let out = run(
                top,
                &diff_args(&["--no-index"], &["--", "/dev/null", &req.path]),
                DIFF_CAP,
            )?;
            if !out.cut && !matches!(out.status.code(), Some(0 | 1)) {
                let line = out.first_stderr_line();
                eprintln!("hub: git diff: {line}");
                return Err(GitError::Failed(line));
            }
            out
        }
    };
    let cut = cut_diff(&out.stdout, out.cut, MAX_DIFF_LINES, MAX_DIFF_BYTES);
    Ok(GitDiffText {
        diff: req.clone(),
        folder: Some(top.to_string_lossy().into_owned()),
        text: cut.text,
        lines: cut.lines,
        cut: cut.cut,
        binary: cut.binary,
        reason: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Git rejects dates that look like small numbers.
    const EPOCH: u64 = 1_600_000_000;

    fn g(dir: &Path, args: &[&str]) -> String {
        g_at(dir, args, 0)
    }

    fn g_at(dir: &Path, args: &[&str], time: u64) -> String {
        let date = format!("{} +0000", time + EPOCH);
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@x")
            .env("GIT_COMMITTER_NAME", "Cy")
            .env("GIT_COMMITTER_EMAIL", "cy@x")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        g(d.path(), &["init", "-q", "-b", "main"]);
        d
    }

    /// Writes `file` and commits it at `time`; returns the commit.
    fn save(dir: &Path, file: &str, content: &str, msg: &str, time: u64) -> String {
        fs::write(dir.join(file), content).unwrap();
        g(dir, &["add", "-A"]);
        g_at(dir, &["commit", "-q", "-m", msg], time);
        g(dir, &["rev-parse", "HEAD"])
    }

    fn top_of(d: &tempfile::TempDir) -> PathBuf {
        top(d.path()).unwrap()
    }

    fn names(page: &GitLogPage) -> Vec<&str> {
        page.commits.iter().map(|c| c.subject.as_str()).collect()
    }

    fn labels_of(c: &GitCommit) -> Vec<(String, GitRefKind, bool)> {
        c.refs
            .iter()
            .map(|r| (r.name.clone(), r.kind, r.current))
            .collect()
    }

    // ---- parsers ----

    #[test]
    fn parse_log_reads_records_and_merges() {
        let raw = b"aaa\x1fbbb ccc\x1fAnn\x1fa@x\x1f100\x1fMerge it\0bbb\x1f\x1fBo\x1fb@x\x1f50\x1froot: a\x1fb\0";
        let got = parse_log(raw);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].parents, ["bbb", "ccc"]);
        assert_eq!(got[0].time_ms, 100_000);
        assert_eq!(got[1].parents, Vec::<String>::new());
        assert_eq!(got[1].subject, "root: a\x1fb");
    }

    #[test]
    fn parse_refs_peels_tags_and_marks_the_current_branch() {
        let raw = "refs/heads/main\tc1\t\trefs/remotes/origin/main\t*\n\
                   refs/tags/v1\tt1\tc0\t\t \n\
                   refs/remotes/origin/main\tc2\t\t\t \n";
        let got = parse_refs(raw.as_bytes());
        assert_eq!(got.len(), 3);
        assert!(got[0].current);
        assert_eq!(got[0].upstream, "refs/remotes/origin/main");
        assert_eq!(got[1].oid, "c0");
        assert!(!got[2].current);
    }

    #[test]
    fn parse_name_status_and_numstat_read_renames_and_binaries() {
        let ns = parse_name_status(
            b"A\0new.txt\0M\0m.txt\0R100\0old.txt\0moved.txt\0D\0gone\0",
            false,
        );
        let got: Vec<_> = ns
            .iter()
            .map(|f| (f.status.as_str(), f.old_path.as_deref(), f.path.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("A", None, "new.txt"),
                ("M", None, "m.txt"),
                ("R", Some("old.txt"), "moved.txt"),
                ("D", None, "gone")
            ]
        );
        let stats = parse_numstat(b"1\t0\tnew.txt\0-\t-\tbin.png\x003\t1\t\0old.txt\0moved.txt\0");
        assert_eq!(stats.len(), 3);
        assert!(stats[1].binary);
        assert_eq!(stats[1].additions, None);
        assert_eq!(stats[2].old_path.as_deref(), Some("old.txt"));
        assert_eq!(stats[2].path, "moved.txt");
        assert_eq!(stats[2].additions, Some(3));
        let cut = parse_name_status(b"A\0a\0A\0b\0A\0c", true);
        assert_eq!(cut.len(), 2);
    }

    #[test]
    fn parse_status_v2_reads_every_line_kind() {
        let raw = b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 M. N... 100644 100644 100644 h h staged.txt\0\
1 .M N... 100644 100644 100644 h h with space.txt\0\
1 MM N... 100644 100644 100644 h h both.txt\0\
2 R. N... 100644 100644 100644 h h R100 new.txt\0old.txt\0\
u UU N... 1 2 3 4 h1 h2 h3 conflict.txt\0\
? un tracked.txt\0";
        let st = parse_status_v2(raw, false);
        assert_eq!(st.oid.as_deref(), Some("abc"));
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!((st.ahead, st.behind), (Some(2), Some(1)));
        let staged: Vec<_> = st.staged.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(staged, ["staged.txt", "both.txt", "new.txt"]);
        assert_eq!(st.staged[2].old_path.as_deref(), Some("old.txt"));
        assert_eq!(st.staged[2].status, "R");
        let unstaged: Vec<_> = st
            .unstaged
            .iter()
            .map(|f| (f.path.as_str(), f.status.as_str()))
            .collect();
        assert_eq!(
            unstaged,
            [
                ("with space.txt", "M"),
                ("both.txt", "M"),
                ("conflict.txt", "U")
            ]
        );
        assert_eq!(st.untracked, ["un tracked.txt"]);
        let detached =
            parse_status_v2(b"# branch.oid (initial)\0# branch.head (detached)\0", false);
        assert_eq!((detached.oid, detached.branch), (None, None));
    }

    #[test]
    fn cut_diff_drops_headers_cuts_lines_and_spots_binaries() {
        let mut raw = String::from(
            "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n",
        );
        for i in 0..2999 {
            raw.push_str(&format!("+l{i}\n"));
        }
        let got = cut_diff(raw.as_bytes(), false, 2000, MAX_DIFF_BYTES);
        assert!(got.cut);
        assert_eq!(got.lines, 3000);
        assert_eq!(got.text.lines().count(), 2000);
        assert!(got.text.starts_with("@@ -1,3"));
        let small = cut_diff(
            b"diff --git a/f b/f\n@@ -1 +1 @@\n-a\n+b\n",
            false,
            2000,
            1000,
        );
        assert!(!small.cut);
        assert_eq!(small.text, "@@ -1 +1 @@\n-a\n+b\n");
        assert_eq!(small.lines, 3);
        let bytes = cut_diff(b"@@ -1 +1 @@\n-aaaa\n+bbbb\n", false, 2000, 15);
        assert!(bytes.cut);
        assert_eq!(bytes.text, "@@ -1 +1 @@\n");
        let bin = cut_diff(
            b"diff --git a/x b/x\nBinary files a/x and b/x differ\n",
            false,
            10,
            100,
        );
        assert!(bin.binary);
        assert_eq!(bin.text, "");
        let empty = cut_diff(
            b"diff --git a/x b/x\nold mode 100644\nnew mode 100755\n",
            false,
            10,
            100,
        );
        assert!(!empty.binary && empty.text.is_empty());
    }

    // ---- against repos ----

    #[test]
    fn a_folder_outside_git_is_no_repo() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(top(d.path()), Err(GitError::NoRepo));
        assert_eq!(top(&d.path().join("gone")), Err(GitError::NoRepo));
        assert_eq!(GitError::NoRepo.as_str(), "no_repo");
        assert_eq!(GitError::Failed("x".into()).as_str(), "git_failed");
    }

    #[test]
    fn the_top_is_found_from_a_subfolder() {
        let d = repo();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        let t = top(&d.path().join("a/b")).unwrap();
        assert_eq!(t.canonicalize().unwrap(), d.path().canonicalize().unwrap());
    }

    #[test]
    fn an_empty_repo_has_an_empty_page() {
        let d = repo();
        let page = log(&top_of(&d), &[], 0, 200).unwrap();
        assert!(page.commits.is_empty() && !page.more && page.tips.is_empty());
        let head = page.head.unwrap();
        assert_eq!((head.branch, head.oid), (None, None));
        let st = status(&top_of(&d)).unwrap();
        assert_eq!(st.oid, None);
        assert_eq!(st.branch.as_deref(), Some("main"));
    }

    #[test]
    fn a_merge_has_two_parents_and_children_come_first() {
        let d = repo();
        let p = d.path();
        save(p, "a", "1\n", "base", 1_000);
        g(p, &["checkout", "-q", "-b", "feat"]);
        save(p, "f", "1\n", "feat work", 2_000);
        g(p, &["checkout", "-q", "main"]);
        save(p, "m", "1\n", "main work", 3_000);
        g_at(
            p,
            &["merge", "-q", "--no-ff", "feat", "-m", "merge feat"],
            4_000,
        );
        let page = log(&top_of(&d), &[], 0, 200).unwrap();
        assert_eq!(
            names(&page),
            ["merge feat", "main work", "feat work", "base"]
        );
        assert_eq!(page.commits[0].parents.len(), 2);
        let pos: HashMap<&str, usize> = page
            .commits
            .iter()
            .enumerate()
            .map(|(i, c)| (c.oid.as_str(), i))
            .collect();
        for (i, c) in page.commits.iter().enumerate() {
            for parent in &c.parents {
                assert!(pos[parent.as_str()] > i);
            }
        }
        assert_eq!(page.commits[0].author, "Ann");
        assert_eq!(page.commits[3].time_ms, (EPOCH + 1_000) * 1000);
        assert!(!page.more);
    }

    #[test]
    fn refs_label_branches_tags_and_the_tracked_remote_only() {
        let d = repo();
        let p = d.path();
        let c1 = save(p, "a", "1\n", "one", 1_000);
        g(p, &["branch", "side"]);
        g(p, &["tag", "v1"]);
        g(p, &["tag", "-a", "v2", "-m", "annotated"]);
        let c2 = save(p, "a", "2\n", "two", 2_000);
        g(p, &["update-ref", "refs/remotes/origin/main", &c1]);
        g(p, &["update-ref", "refs/remotes/origin/other", &c2]);
        g(p, &["remote", "add", "origin", "/nowhere"]);
        g(p, &["branch", "--set-upstream-to=origin/main", "main"]);
        let page = log(&top_of(&d), &[], 0, 200).unwrap();
        assert_eq!(page.head.as_ref().unwrap().branch.as_deref(), Some("main"));
        assert_eq!(
            labels_of(&page.commits[0]),
            [("main".to_string(), GitRefKind::Branch, true)]
        );
        let one = labels_of(&page.commits[1]);
        assert_eq!(
            one,
            [
                ("side".to_string(), GitRefKind::Branch, false),
                ("origin/main".to_string(), GitRefKind::Remote, false),
                ("v1".to_string(), GitRefKind::Tag, false),
                ("v2".to_string(), GitRefKind::Tag, false),
            ]
        );
        assert!(page.tips.contains(&c1) && page.tips.contains(&c2));
        assert!(
            page.commits
                .iter()
                .flat_map(|c| &c.refs)
                .all(|r| r.name != "origin/other")
        );
    }

    #[test]
    fn a_detached_head_is_labelled() {
        let d = repo();
        let p = d.path();
        let c1 = save(p, "a", "1\n", "one", 1_000);
        save(p, "a", "2\n", "two", 2_000);
        g(p, &["checkout", "-q", "--detach", &c1]);
        let page = log(&top_of(&d), &[], 0, 200).unwrap();
        let head = page.head.as_ref().unwrap();
        assert_eq!(
            (head.branch.as_deref(), head.oid.as_deref()),
            (None, Some(c1.as_str()))
        );
        let on_one = labels_of(&page.commits[1]);
        assert_eq!(on_one[0], ("HEAD".to_string(), GitRefKind::Head, false));
        assert_eq!(names(&page), ["two", "one"]);
    }

    #[test]
    fn pages_follow_the_first_pages_tips_even_after_a_new_commit() {
        let d = repo();
        let p = d.path();
        for i in 1..=5u64 {
            save(p, "a", &format!("{i}\n"), &format!("c{i}"), i * 1000);
        }
        let first = log(&top_of(&d), &[], 0, 2).unwrap();
        assert_eq!(names(&first), ["c5", "c4"]);
        assert!(first.more);
        save(p, "a", "6\n", "c6", 6_000);
        let second = log(&top_of(&d), &first.tips, 2, 2).unwrap();
        assert_eq!(names(&second), ["c3", "c2"]);
        assert!(second.more);
        let third = log(&top_of(&d), &first.tips, 4, 2).unwrap();
        assert_eq!(names(&third), ["c1"]);
        assert!(!third.more);
        let fresh = log(&top_of(&d), &[], 0, 2).unwrap();
        assert_eq!(names(&fresh), ["c6", "c5"]);
    }

    #[test]
    fn bad_and_vanished_tips_are_refused() {
        let d = repo();
        save(d.path(), "a", "1\n", "one", 1_000);
        let t = top_of(&d);
        assert_eq!(
            log(&t, &["--all".into()], 0, 10).unwrap_err(),
            GitError::BadRequest
        );
        let gone = "0123456789abcdef0123456789abcdef01234567".to_string();
        assert_eq!(
            log(&t, &[gone], 0, 10).unwrap_err(),
            GitError::UnknownCommit
        );
        assert_eq!(commit(&t, "zz").unwrap_err(), GitError::BadRequest);
        assert_eq!(commit(&t, "0123abcd").unwrap_err(), GitError::UnknownCommit);
    }

    #[test]
    fn a_commits_files_cover_add_modify_delete_rename_and_binary() {
        let d = repo();
        let p = d.path();
        fs::write(p.join("keep"), "a\nb\nc\n").unwrap();
        fs::write(p.join("gone"), "x\n").unwrap();
        fs::write(
            p.join("old name"),
            "same content\nsame content\nsame content\n",
        )
        .unwrap();
        let root = save(p, "r", "r\n", "root", 1_000);
        fs::write(p.join("keep"), "a\nB\nc\nd\n").unwrap();
        fs::remove_file(p.join("gone")).unwrap();
        g(p, &["mv", "old name", "new name"]);
        fs::write(p.join("added"), "1\n2\n").unwrap();
        fs::write(p.join("bin.dat"), b"\0\x01\x02\0").unwrap();
        let c2 = save(p, "r", "r\n", "second\n\nbody text", 2_000);
        let info = commit(&top_of(&d), &c2).unwrap();
        assert_eq!(info.message, "second\n\nbody text");
        assert_eq!(info.committer.as_deref(), Some("Cy"));
        assert_eq!(
            info.commit.as_ref().unwrap().parents,
            std::slice::from_ref(&root)
        );
        let by: HashMap<&str, &GitFile> = info.files.iter().map(|f| (f.path.as_str(), f)).collect();
        assert_eq!(by["added"].status, "A");
        assert_eq!(by["added"].additions, Some(2));
        assert_eq!(by["keep"].status, "M");
        assert_eq!(
            (by["keep"].additions, by["keep"].deletions),
            (Some(2), Some(1))
        );
        assert_eq!(by["gone"].status, "D");
        assert_eq!(by["gone"].deletions, Some(1));
        assert_eq!(by["new name"].status, "R");
        assert_eq!(by["new name"].old_path.as_deref(), Some("old name"));
        assert_eq!(by["new name"].additions, Some(0));
        assert!(by["bin.dat"].binary);
        assert_eq!(by["bin.dat"].additions, None);
        assert!(!info.files_cut);
        let short = commit(&top_of(&d), &c2[..8]).unwrap();
        assert_eq!(short.files.len(), info.files.len());
    }

    #[test]
    fn a_root_commits_files_are_against_the_empty_tree() {
        let d = repo();
        let root = save(d.path(), "a", "1\n2\n3\n", "root", 1_000);
        let info = commit(&top_of(&d), &root).unwrap();
        assert_eq!(info.files.len(), 1);
        assert_eq!(info.files[0].status, "A");
        assert_eq!(info.files[0].additions, Some(3));
        let text = diff(
            &top_of(&d),
            &GitDiffRef {
                session_id: String::new(),
                agent_id: None,
                source: GitDiffSource::Commit,
                oid: Some(root),
                path: "a".into(),
                old_path: None,
            },
        )
        .unwrap();
        assert_eq!(text.text, "@@ -0,0 +1,3 @@\n+1\n+2\n+3\n");
    }

    #[test]
    fn a_sha256_repos_root_commit_has_its_files() {
        let d = tempfile::tempdir().unwrap();
        g(
            d.path(),
            &["init", "-q", "-b", "main", "--object-format=sha256"],
        );
        let root = save(d.path(), "a", "1\n", "root", 1_000);
        assert_eq!(root.len(), 64);
        let info = commit(&top(d.path()).unwrap(), &root).unwrap();
        assert_eq!(info.files.len(), 1);
        assert_eq!(info.files[0].additions, Some(1));
    }

    fn dref(source: GitDiffSource, path: &str) -> GitDiffRef {
        GitDiffRef {
            session_id: String::new(),
            agent_id: None,
            source,
            oid: None,
            path: path.into(),
            old_path: None,
        }
    }

    #[test]
    fn the_working_tree_lists_staged_unstaged_both_untracked_and_renames() {
        let d = repo();
        let p = d.path();
        fs::write(p.join("s"), "1\n2\n").unwrap();
        fs::write(p.join("u"), "1\n2\n").unwrap();
        fs::write(p.join("b"), "1\n2\n").unwrap();
        fs::write(p.join("mv me"), "same\nsame\nsame\nsame\n").unwrap();
        save(p, "r", "r\n", "root", 1_000);
        fs::write(p.join("s"), "1\n2\n3\n").unwrap();
        g(p, &["add", "s"]);
        fs::write(p.join("u"), "1\n").unwrap();
        fs::write(p.join("b"), "1\n2\n3\n").unwrap();
        g(p, &["add", "b"]);
        fs::write(p.join("b"), "x\n").unwrap();
        g(p, &["mv", "mv me", "moved"]);
        fs::write(p.join("new.txt"), "a\nb\nc").unwrap();
        fs::write(p.join("blob"), b"ab\0cd").unwrap();
        let st = status(&top_of(&d)).unwrap();
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!(st.upstream, None);
        let staged: HashMap<&str, &GitFile> =
            st.staged.iter().map(|f| (f.path.as_str(), f)).collect();
        assert_eq!(staged["s"].additions, Some(1));
        assert_eq!(staged["b"].additions, Some(1));
        assert_eq!(staged["moved"].status, "R");
        assert_eq!(staged["moved"].old_path.as_deref(), Some("mv me"));
        let unstaged: HashMap<&str, &GitFile> =
            st.unstaged.iter().map(|f| (f.path.as_str(), f)).collect();
        assert_eq!(unstaged["u"].status, "M");
        assert_eq!(unstaged["u"].deletions, Some(1));
        assert_eq!(
            (unstaged["b"].additions, unstaged["b"].deletions),
            (Some(1), Some(3))
        );
        let un: HashMap<&str, &GitFile> =
            st.untracked.iter().map(|f| (f.path.as_str(), f)).collect();
        assert_eq!(un["new.txt"].additions, Some(3));
        assert!(un["blob"].binary);
        assert!(!st.files_cut);
    }

    #[test]
    fn upstream_and_ahead_behind_come_from_status() {
        let d = repo();
        let p = d.path();
        let c1 = save(p, "a", "1\n", "one", 1_000);
        g(p, &["update-ref", "refs/remotes/origin/main", &c1]);
        g(p, &["remote", "add", "origin", "/nowhere"]);
        g(p, &["branch", "--set-upstream-to=origin/main", "main"]);
        save(p, "a", "2\n", "two", 2_000);
        let st = status(&top_of(&d)).unwrap();
        assert_eq!(st.upstream.as_deref(), Some("origin/main"));
        assert_eq!((st.ahead, st.behind), (Some(1), Some(0)));
    }

    #[test]
    fn each_source_has_its_diff() {
        let d = repo();
        let p = d.path();
        save(p, "f", "1\n2\n3\n", "one", 1_000);
        let c2 = save(p, "f", "1\ntwo\n3\n", "two", 2_000);
        fs::write(p.join("f"), "1\ntwo\nthree\n").unwrap();
        g(p, &["add", "f"]);
        fs::write(p.join("f"), "1\ntwo\nthree\nfour\n").unwrap();
        fs::write(p.join("sub new"), "hello\n").unwrap();
        let t = top_of(&d);
        let mut req = dref(GitDiffSource::Commit, "f");
        req.oid = Some(c2);
        assert_eq!(
            diff(&t, &req).unwrap().text,
            "@@ -1,3 +1,3 @@\n 1\n-2\n+two\n 3\n"
        );
        let staged = diff(&t, &dref(GitDiffSource::Staged, "f")).unwrap();
        assert_eq!(staged.text, "@@ -1,3 +1,3 @@\n 1\n two\n-3\n+three\n");
        assert_eq!(staged.lines, 5);
        let unstaged = diff(&t, &dref(GitDiffSource::Unstaged, "f")).unwrap();
        assert_eq!(unstaged.text, "@@ -1,3 +1,4 @@\n 1\n two\n three\n+four\n");
        let new = diff(&t, &dref(GitDiffSource::Untracked, "sub new")).unwrap();
        assert_eq!(new.text, "@@ -0,0 +1 @@\n+hello\n");
        assert!(!new.cut && !new.binary);
    }

    #[test]
    fn a_rename_diff_takes_both_paths() {
        let d = repo();
        let p = d.path();
        fs::write(p.join("old"), "a\nb\nc\nd\n").unwrap();
        save(p, "r", "r\n", "root", 1_000);
        g(p, &["mv", "old", "new"]);
        fs::write(p.join("new"), "a\nb\nc\nD\n").unwrap();
        g(p, &["add", "-A"]);
        let mut req = dref(GitDiffSource::Staged, "new");
        req.old_path = Some("old".into());
        let got = diff(&top_of(&d), &req).unwrap();
        assert_eq!(got.text, "@@ -1,4 +1,4 @@\n a\n b\n c\n-d\n+D\n");
    }

    #[test]
    fn a_long_diff_is_cut_at_2000_lines() {
        let d = repo();
        let p = d.path();
        save(p, "f", "x\n", "one", 1_000);
        let big: String = (0..2500).map(|i| format!("line {i}\n")).collect();
        fs::write(p.join("f"), &big).unwrap();
        let got = diff(&top_of(&d), &dref(GitDiffSource::Unstaged, "f")).unwrap();
        assert!(got.cut);
        assert_eq!(got.text.lines().count(), 2000);
        assert_eq!(got.lines, 2502);
    }

    #[test]
    fn a_binary_diff_has_no_text() {
        let d = repo();
        let p = d.path();
        save(p, "b", "x", "one", 1_000);
        fs::write(p.join("b"), b"\0\0\0one").unwrap();
        fs::write(p.join("nb"), b"\0\0").unwrap();
        let t = top_of(&d);
        let got = diff(&t, &dref(GitDiffSource::Unstaged, "b")).unwrap();
        assert!(got.binary && got.text.is_empty());
        let untracked = diff(&t, &dref(GitDiffSource::Untracked, "nb")).unwrap();
        assert!(untracked.binary && untracked.text.is_empty());
    }

    #[test]
    fn odd_paths_and_tracked_files_as_untracked_are_refused() {
        let d = repo();
        save(d.path(), "tracked", "1\n", "one", 1_000);
        fs::write(d.path().join("loose"), "x\n").unwrap();
        let t = top_of(&d);
        for bad in ["", "/etc/passwd", "../x", "a/../b", "./a", "a/."] {
            assert_eq!(
                diff(&t, &dref(GitDiffSource::Unstaged, bad)).unwrap_err(),
                GitError::BadRequest,
                "{bad:?}"
            );
        }
        let mut with_old = dref(GitDiffSource::Staged, "ok");
        with_old.old_path = Some("../x".into());
        assert_eq!(diff(&t, &with_old).unwrap_err(), GitError::BadRequest);
        assert_eq!(
            diff(&t, &dref(GitDiffSource::Commit, "tracked")).unwrap_err(),
            GitError::BadRequest
        );
        assert_eq!(
            diff(&t, &dref(GitDiffSource::Untracked, "tracked")).unwrap_err(),
            GitError::NotFound
        );
        assert_eq!(
            diff(&t, &dref(GitDiffSource::Untracked, "nothing")).unwrap_err(),
            GitError::NotFound
        );
        assert!(diff(&t, &dref(GitDiffSource::Untracked, "loose")).is_ok());
    }

    #[test]
    fn a_worktree_is_read_as_its_own_branch() {
        let d = repo();
        let p = d.path();
        save(p, "a", "1\n", "one", 1_000);
        let wt = tempfile::tempdir().unwrap();
        let wpath = wt.path().join("w");
        g(
            p,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "wbranch",
                wpath.to_str().unwrap(),
            ],
        );
        save(&wpath, "w", "1\n", "on the worktree", 2_000);
        fs::write(wpath.join("dirty"), "x\n").unwrap();
        let wt_top = top(&wpath).unwrap();
        assert_eq!(
            wt_top.canonicalize().unwrap(),
            wpath.canonicalize().unwrap()
        );
        let page = log(&wt_top, &[], 0, 200).unwrap();
        assert_eq!(
            page.head.as_ref().unwrap().branch.as_deref(),
            Some("wbranch")
        );
        assert_eq!(names(&page), ["on the worktree", "one"]);
        assert!(
            page.commits[0]
                .refs
                .iter()
                .any(|r| r.name == "wbranch" && r.current)
        );
        let main_page = log(&top_of(&d), &[], 0, 200).unwrap();
        assert_eq!(
            main_page.head.as_ref().unwrap().branch.as_deref(),
            Some("main")
        );
        assert!(
            main_page.commits[0]
                .refs
                .iter()
                .any(|r| r.name == "wbranch" && !r.current)
        );
        let st = status(&wt_top).unwrap();
        assert_eq!(st.branch.as_deref(), Some("wbranch"));
        assert_eq!(st.untracked[0].path, "dirty");
        assert!(status(&top_of(&d)).unwrap().untracked.is_empty());
    }

    #[test]
    fn a_run_past_the_cap_is_cut_and_a_missing_folder_is_no_repo() {
        let d = repo();
        save(d.path(), "a", "1\n", "one", 1_000);
        let out = run(d.path(), &["log", "--format=%H%n%H%n%H%n%H"], 10).unwrap();
        assert!(out.cut);
        assert_eq!(out.stdout.len(), 10);
        assert_eq!(
            run(&d.path().join("nope"), &["status"], 10).unwrap_err(),
            GitError::NoRepo
        );
    }

    #[test]
    fn a_linked_worktree_is_named_by_its_main_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().canonicalize().unwrap().join("main");
        fs::create_dir_all(main.join("sub")).unwrap();
        g(&main, &["init", "-q", "-b", "trunk"]);
        g(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
        g(&main, &["remote", "add", "origin", "git@host:a/b.git"]);
        g(&main, &["worktree", "add", "-q", "-b", "side", "../linked"]);
        let here = identity(&main.join("sub"));
        assert_eq!(here.root.as_deref(), main.to_str());
        assert_eq!(here.branch.as_deref(), Some("trunk"));
        assert_eq!(here.remote.as_deref(), Some("git@host:a/b.git"));
        let linked = identity(&main.join("../linked"));
        assert_eq!(linked.root.as_deref(), main.to_str());
        assert_eq!(linked.branch.as_deref(), Some("side"));
        assert_eq!(identity(dir.path()), Identity::default());
    }
}
