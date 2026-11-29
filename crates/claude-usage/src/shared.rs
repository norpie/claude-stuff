//! Buckets and readings shared between machines through a synced directory (syncthing).
//!
//! Each host appends its own new buckets and readings to `<dir>/<host>/buckets-<YYYY-MM>.jsonl`
//! and `readings-<YYYY-MM>.jsonl`, one JSON object per line, and reads the other hosts' folders
//! into its store. A bucket line is the increase in one model's tokens in one minute, filed by
//! the month of that minute, with the project when it is known; a reading line is a [`Snapshot`],
//! filed by the month it was fetched.
//! Only a file's own host writes it, so the sync never sees two writers on one file.
//!
//! A synced file arrives whole (syncthing renames it into place) but may end in a partial line,
//! so the reader stops at the last newline and carries on from there next time. A file that got
//! shorter is read again from its start: its host's buckets for that month are replaced, and
//! readings are deduplicated by fetch time anyway.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::api::Snapshot;
use crate::jsonl::{Bucket, Counts, ProjectBucket};
use crate::store::Store;

const BUCKETS: &str = "buckets";
const READINGS: &str = "readings";

/// The machine's hostname, from the kernel or `/etc/hostname`.
pub fn hostname() -> anyhow::Result<String> {
    for path in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(name) = fs::read_to_string(path) {
            let name = name.trim();
            if !name.is_empty() {
                return Ok(name.to_string());
            }
        }
    }
    bail!("no hostname in /proc/sys/kernel/hostname or /etc/hostname; pass --host")
}

/// A host name has to be usable as one folder name that the importer doesn't pass over.
pub fn check_host(host: &str) -> anyhow::Result<()> {
    if host.is_empty() || host.starts_with('.') || host.contains('/') || host.contains('\0') {
        bail!(
            "{host:?} can't be a host name: it must be a plain folder name not starting with '.'"
        );
    }
    Ok(())
}

pub fn buckets_file(minute: Timestamp) -> String {
    file_name(BUCKETS, minute)
}

pub fn readings_file(fetched_at: Timestamp) -> String {
    file_name(READINGS, fetched_at)
}

fn file_name(kind: &str, t: Timestamp) -> String {
    format!("{kind}-{}.jsonl", t.strftime("%Y-%m"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Buckets,
    Readings,
}

/// The kind of a shared file and the minutes its month spans, `[start, end)`; `None` for any other
/// name (syncthing's temporary and conflict files among them).
fn parse_file_name(name: &str) -> Option<(Kind, Timestamp, Timestamp)> {
    let (kind, rest) = if let Some(rest) = name.strip_prefix("buckets-") {
        (Kind::Buckets, rest)
    } else {
        (Kind::Readings, name.strip_prefix("readings-")?)
    };
    let month = rest.strip_suffix(".jsonl")?;
    let (y, m) = month.split_once('-')?;
    if y.len() != 4 || m.len() != 2 {
        return None;
    }
    let start = Date::new(y.parse().ok()?, m.parse().ok()?, 1).ok()?;
    let end = start.checked_add(1.month()).ok()?;
    let at = |d: Date| d.to_zoned(TimeZone::UTC).ok().map(|z| z.timestamp());
    Some((kind, at(start)?, at(end)?))
}

#[derive(Serialize, Deserialize)]
struct BucketLine {
    minute: Timestamp,
    model: String,
    /// Left out when not known; lines from before projects were recorded have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    input: u64,
    output: u64,
    cache_write_5m: u64,
    cache_write_1h: u64,
    cache_read: u64,
}

/// A bucket line without a project.
pub fn bucket_line(b: &Bucket) -> anyhow::Result<String> {
    project_bucket_line(&ProjectBucket {
        minute: b.minute,
        model: b.model.clone(),
        project: None,
        counts: b.counts,
    })
}

pub fn project_bucket_line(b: &ProjectBucket) -> anyhow::Result<String> {
    let c = &b.counts;
    Ok(serde_json::to_string(&BucketLine {
        minute: b.minute,
        model: b.model.clone(),
        project: b.project.clone(),
        input: c.input,
        output: c.output,
        cache_write_5m: c.cache_write_5m,
        cache_write_1h: c.cache_write_1h,
        cache_read: c.cache_read,
    })?)
}

fn parse_bucket(line: &str) -> Option<ProjectBucket> {
    let l: BucketLine = serde_json::from_str(line).ok()?;
    Some(ProjectBucket {
        minute: l.minute,
        model: l.model,
        project: l.project.filter(|p| !p.is_empty()),
        counts: Counts {
            input: l.input,
            output: l.output,
            cache_write_5m: l.cache_write_5m,
            cache_write_1h: l.cache_write_1h,
            cache_read: l.cache_read,
        },
    })
}

pub fn reading_line(s: &Snapshot) -> anyhow::Result<String> {
    Ok(serde_json::to_string(s)?)
}

/// What one [`Shared::import`] read from the other hosts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// Host folders found besides this host's.
    pub hosts: usize,
    /// Files read past their last offset.
    pub files_read: usize,
    pub bucket_lines: usize,
    /// Readings stored; ones within a second of a stored reading are left out.
    pub readings: usize,
    /// Complete lines that didn't parse, or whose time is outside the file's month; passed over.
    pub malformed_lines: usize,
}

/// One host's view of the shared dir.
#[derive(Debug, Clone)]
pub struct Shared {
    dir: PathBuf,
    host: String,
}

impl Shared {
    pub fn new(dir: PathBuf, host: String) -> anyhow::Result<Self> {
        check_host(&host)?;
        Ok(Self { dir, host })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    fn own_dir(&self) -> PathBuf {
        self.dir.join(&self.host)
    }

    /// Exports, flushes and imports, in that order, once the shared dir exists; returns `None`
    /// while it doesn't. The store's outbox has to be on, so nothing stored meanwhile is missed.
    pub fn sync(&self, store: &mut Store) -> anyhow::Result<Option<(usize, Import)>> {
        if !self.dir.is_dir() {
            return Ok(None);
        }
        let mut written = self.export_history(store)?;
        written += self.flush(store)?;
        Ok(Some((written, self.import(store)?)))
    }

    /// Writes this host's whole local history into its folder, once per database: each month's
    /// file is written to a temporary file and renamed over the old one, so running it again after
    /// a crash rewrites the same content. Returns the lines written.
    pub fn export_history(&self, store: &mut Store) -> anyhow::Result<usize> {
        if store.exported(&self.host)? {
            return Ok(0);
        }
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        let mut lines = 0;
        for b in store.local_project_buckets()? {
            push_line(
                files.entry(buckets_file(b.minute)).or_default(),
                &project_bucket_line(&b)?,
            );
            lines += 1;
        }
        for s in store.local_snapshots()? {
            push_line(
                files.entry(readings_file(s.fetched_at)).or_default(),
                &reading_line(&s)?,
            );
            lines += 1;
        }
        let own = self.own_dir();
        fs::create_dir_all(&own).with_context(|| format!("creating {}", own.display()))?;
        for (name, text) in &files {
            let tmp = own.join(format!(".{name}.tmp"));
            let mut file =
                File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, own.join(name))
                .with_context(|| format!("renaming {}", tmp.display()))?;
        }
        File::open(&own)?.sync_all()?;
        store.mark_exported(&self.host)?;
        Ok(lines)
    }

    /// Appends the store's queued lines to their files, each file's lines with one write and an
    /// fsync, and drops them from the queue. Returns the lines written.
    ///
    /// Each line carries its queue id as `seq`, so after a crash between the append and the
    /// removal from the queue, a file already ending in exactly these lines is left alone.
    pub fn flush(&self, store: &mut Store) -> anyhow::Result<usize> {
        let queued = store.outbox()?;
        if queued.is_empty() {
            return Ok(0);
        }
        let mut files: BTreeMap<&str, (Vec<i64>, String)> = BTreeMap::new();
        for q in &queued {
            let (ids, text) = files.entry(&q.file).or_default();
            ids.push(q.id);
            push_line(text, &with_seq(&q.line, q.id));
        }
        let own = self.own_dir();
        fs::create_dir_all(&own).with_context(|| format!("creating {}", own.display()))?;
        let mut written = 0;
        for (name, (ids, text)) in files {
            let path = own.join(name);
            if !ends_with(&path, text.as_bytes())? {
                let mut file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .with_context(|| format!("opening {}", path.display()))?;
                file.write_all(text.as_bytes())
                    .with_context(|| format!("appending to {}", path.display()))?;
                file.sync_data()?;
                written += ids.len();
            }
            store.remove_outbox(&ids)?;
        }
        Ok(written)
    }

    /// Reads what the other hosts' files gained since the last call into the store.
    pub fn import(&self, store: &mut Store) -> anyhow::Result<Import> {
        let mut report = Import::default();
        let entries =
            fs::read_dir(&self.dir).with_context(|| format!("reading {}", self.dir.display()))?;
        let mut hosts: Vec<(String, PathBuf)> = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name == self.host || check_host(&name).is_err() || !entry.file_type()?.is_dir() {
                continue;
            }
            hosts.push((name, entry.path()));
        }
        hosts.sort();
        report.hosts = hosts.len();
        for (host, path) in hosts {
            let mut files: Vec<(String, Kind, Timestamp, Timestamp)> = Vec::new();
            for entry in
                fs::read_dir(&path).with_context(|| format!("reading {}", path.display()))?
            {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if let Some((kind, start, end)) = parse_file_name(&name)
                    && entry.file_type()?.is_file()
                {
                    files.push((name, kind, start, end));
                }
            }
            files.sort();
            for (name, kind, start, end) in files {
                self.import_file(
                    store,
                    &host,
                    &path.join(&name),
                    &name,
                    kind,
                    (start, end),
                    &mut report,
                )?;
            }
        }
        Ok(report)
    }

    #[allow(clippy::too_many_arguments)]
    fn import_file(
        &self,
        store: &mut Store,
        host: &str,
        path: &Path,
        name: &str,
        kind: Kind,
        month: (Timestamp, Timestamp),
        report: &mut Import,
    ) -> anyhow::Result<()> {
        let key = format!("{host}/{name}");
        let offset = store.shared_offset(&key)?.unwrap_or(0);
        let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let len = file.metadata()?.len();
        if len == offset {
            return Ok(());
        }
        let start = if len < offset { 0 } else { offset };
        file.seek(SeekFrom::Start(start))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .with_context(|| format!("reading {}", path.display()))?;
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else {
            return Ok(());
        };
        let complete = &buf[..=end];
        let next = start + end as u64 + 1;
        report.files_read += 1;

        let lines = complete
            .split(|&b| b == b'\n')
            .filter(|l| !l.iter().all(u8::is_ascii_whitespace));
        let in_month = |t: Timestamp| t >= month.0 && t < month.1;
        match kind {
            Kind::Buckets => {
                let mut buckets = Vec::new();
                for line in lines {
                    match std::str::from_utf8(line).ok().and_then(parse_bucket) {
                        Some(b) if in_month(b.minute) => buckets.push(b),
                        _ => report.malformed_lines += 1,
                    }
                }
                report.bucket_lines += buckets.len();
                let replace = (start == 0).then_some(month);
                store.import_buckets(host, replace, &buckets, &key, next)?;
            }
            Kind::Readings => {
                let mut snapshots = Vec::new();
                for line in lines {
                    match serde_json::from_slice::<Snapshot>(line) {
                        Ok(s) if in_month(s.fetched_at) => snapshots.push(s),
                        _ => report.malformed_lines += 1,
                    }
                }
                report.readings += store.import_readings(host, &snapshots, &key, next)?;
            }
        }
        Ok(())
    }
}

fn push_line(text: &mut String, line: &str) {
    text.push_str(line);
    text.push('\n');
}

/// `line`, a JSON object, with `"seq":<id>` as its first field.
fn with_seq(line: &str, id: i64) -> String {
    match line.strip_prefix('{') {
        Some("}") => format!("{{\"seq\":{id}}}"),
        Some(rest) => format!("{{\"seq\":{id},{rest}"),
        None => line.to_string(),
    }
}

fn ends_with(path: &Path, tail: &[u8]) -> anyhow::Result<bool> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).with_context(|| format!("opening {}", path.display())),
    };
    let len = file.metadata()?.len();
    let n = tail.len() as u64;
    if len < n {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(len - n))?;
    let mut buf = vec![0; tail.len()];
    file.read_exact(&mut buf)?;
    Ok(buf == tail)
}
