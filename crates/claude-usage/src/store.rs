//! The SQLite store: every reading of the usage endpoint, kept for the predictor, and the JSONL
//! token buckets with the [`Ingester`]'s state, so the token history outlasts Claude Code's cleanup
//! of the logs and an ingest carries on where it stopped after a restart.
//!
//! Timestamps are integer microseconds UTC, the precision the API sends. The schema version is
//! SQLite's `user_version`; each entry of [`MIGRATIONS`] moves it up by one.
//!
//! Snapshots and buckets carry the host they came from: `''` for this machine, the host's name for
//! rows imported from the shared dir (see [`crate::shared`]). Readers get every host's rows, with
//! buckets summed over hosts.
//!
//! Buckets also carry their project (`''` when it isn't known). Migration 5 added it; this host's
//! older buckets get theirs from [`Store::recount_projects`], which counts the logs still on disk
//! again and keeps what came from logs that are gone as project unknown.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde::Serialize;

use crate::api::{Breakdown, BreakdownRow, Limit, LimitKind, ScopedShare, Severity, Snapshot};
use crate::jsonl::{Batch, Bucket, Counts, FileState, Ingester, ProjectBucket, Seen};
use crate::shared;

const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE snapshots (
    id INTEGER PRIMARY KEY,
    fetched_at INTEGER NOT NULL,
    has_breakdown INTEGER NOT NULL,
    breakdown_as_of INTEGER,
    breakdown_window_started_at INTEGER
);
CREATE INDEX snapshots_fetched_at ON snapshots (fetched_at);

CREATE TABLE limit_readings (
    snapshot_id INTEGER NOT NULL REFERENCES snapshots (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL,
    grp TEXT,
    label TEXT NOT NULL,
    model TEXT,
    percent REAL NOT NULL,
    resets_at INTEGER,
    severity TEXT,
    active INTEGER NOT NULL,
    PRIMARY KEY (snapshot_id, position)
);
CREATE INDEX limit_readings_kind_model ON limit_readings (kind, model);

CREATE TABLE breakdown_rows (
    snapshot_id INTEGER NOT NULL REFERENCES snapshots (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    key TEXT NOT NULL,
    display_name TEXT,
    percent REAL,
    percent_of_limit REAL,
    PRIMARY KEY (snapshot_id, position)
);
"#,
    r#"
CREATE TABLE token_buckets (
    minute INTEGER NOT NULL,
    model TEXT NOT NULL,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    PRIMARY KEY (minute, model)
) WITHOUT ROWID;

CREATE TABLE ingest_files (
    path BLOB PRIMARY KEY,
    read_offset INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE ingest_seen (
    key TEXT NOT NULL,
    model TEXT NOT NULL,
    minute INTEGER NOT NULL,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    PRIMARY KEY (key, model)
) WITHOUT ROWID;
"#,
    r#"
CREATE TABLE scoped_shares (
    snapshot_id INTEGER NOT NULL REFERENCES snapshots (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL,
    model TEXT,
    used_percent REAL,
    allowance_percent REAL,
    PRIMARY KEY (snapshot_id, position)
);
"#,
    r#"
ALTER TABLE snapshots ADD COLUMN host TEXT NOT NULL DEFAULT '';

CREATE TABLE token_buckets_by_host (
    host TEXT NOT NULL,
    minute INTEGER NOT NULL,
    model TEXT NOT NULL,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    PRIMARY KEY (host, minute, model)
) WITHOUT ROWID;
INSERT INTO token_buckets_by_host
    SELECT '', minute, model, input, output, cache_write_5m, cache_write_1h, cache_read
    FROM token_buckets;
DROP TABLE token_buckets;
ALTER TABLE token_buckets_by_host RENAME TO token_buckets;
CREATE INDEX token_buckets_minute ON token_buckets (minute);

CREATE TABLE shared_files (
    path TEXT PRIMARY KEY,
    read_offset INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE shared_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    file TEXT NOT NULL,
    line TEXT NOT NULL
);

CREATE TABLE shared_exported (
    host TEXT PRIMARY KEY
) WITHOUT ROWID;
"#,
    r#"
CREATE TABLE token_buckets_by_project (
    host TEXT NOT NULL,
    minute INTEGER NOT NULL,
    model TEXT NOT NULL,
    project TEXT NOT NULL,
    input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    cache_write_5m INTEGER NOT NULL,
    cache_write_1h INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    PRIMARY KEY (host, minute, model, project)
) WITHOUT ROWID;
INSERT INTO token_buckets_by_project
    SELECT host, minute, model, '', input, output, cache_write_5m, cache_write_1h, cache_read
    FROM token_buckets;
DROP TABLE token_buckets;
ALTER TABLE token_buckets_by_project RENAME TO token_buckets;
CREATE INDEX token_buckets_minute ON token_buckets (minute);

CREATE TABLE pending_tasks (
    name TEXT PRIMARY KEY
) WITHOUT ROWID;
INSERT INTO pending_tasks
    SELECT 'recount_projects' WHERE EXISTS (SELECT 1 FROM token_buckets WHERE host = '');
"#,
];

/// The project column's value for tokens whose project isn't known.
const NO_PROJECT: &str = "";

pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub const DB_FILE: &str = "usage.db";

/// `$XDG_STATE_HOME/claude-usage`, or `~/.local/state/claude-usage` when that isn't set or isn't
/// absolute.
pub fn default_state_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_STATE_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".local/state"),
    };
    Some(base.join("claude-usage"))
}

/// One limit as read at one time.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub fetched_at: Timestamp,
    pub limit: Limit,
}

pub struct Store {
    conn: Connection,
    /// Whether new local buckets and snapshots are queued in `shared_outbox` for export.
    outbox: bool,
    /// Whether `token_buckets` has the project column: false only for a schema-4 database opened
    /// read-only.
    projects: bool,
}

/// What [`Store::recount_projects`] did to this host's buckets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Recount {
    /// This host's bucket rows before (one per minute and model) and after (per project too).
    pub rows_before: usize,
    pub rows_after: usize,
    /// Tokens that got a project, and those kept as project unknown: from lines without `cwd`, or
    /// from logs that are gone.
    pub tokens_with_project: u64,
    pub tokens_unknown: u64,
    /// Minutes and models where the recount found more of some kind than was stored; expected to
    /// be none. Their stored totals are kept, so the totals never change.
    pub over: usize,
}

/// A line queued for this host's folder in the shared dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxLine {
    pub id: i64,
    /// The file name within the host's folder.
    pub file: String,
    /// The line, without its newline.
    pub line: String,
}

impl Store {
    /// Opens or creates the database at `path` and brings its schema up to date.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::open_at_version(path, SCHEMA_VERSION)
    }

    /// [`Store::open`] that migrates no further than `version`, for testing upgrades.
    #[doc(hidden)]
    pub fn open_at_version(path: &Path, version: u32) -> anyhow::Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn, version)
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        Self::init(Connection::open_in_memory()?, SCHEMA_VERSION)
    }

    /// Opens the database at `path` for reading only, as the daemon left it: nothing is migrated
    /// or written. Schema 4 (before projects) is read with every bucket's project unknown.
    pub fn open_read_only(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {} read-only", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let mut store = Self {
            conn,
            outbox: false,
            projects: true,
        };
        let version = store.schema_version()?;
        if !(4..=SCHEMA_VERSION).contains(&version) {
            bail!(
                "{} has schema version {version}; this build reads 4 to {SCHEMA_VERSION}",
                path.display()
            );
        }
        store.projects = version >= 5;
        Ok(store)
    }

    fn init(conn: Connection, version: u32) -> anyhow::Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mut store = Self {
            conn,
            outbox: false,
            projects: version >= 5,
        };
        store.migrate(version)?;
        Ok(store)
    }

    pub fn schema_version(&self) -> anyhow::Result<u32> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    fn migrate(&mut self, target: u32) -> anyhow::Result<()> {
        let current = self.schema_version()?;
        if current > SCHEMA_VERSION {
            bail!("database schema version {current} is newer than this build's {SCHEMA_VERSION}");
        }
        for (i, sql) in MIGRATIONS
            .iter()
            .enumerate()
            .take(target as usize)
            .skip(current as usize)
        {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("migration {}", i + 1))?;
            tx.pragma_update(None, "user_version", i as u32 + 1)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Records a snapshot from this machine and returns its row id; queues it for export when the
    /// outbox is on.
    pub fn insert(&mut self, s: &Snapshot) -> anyhow::Result<i64> {
        let tx = self.conn.transaction()?;
        let id = insert_snapshot(&tx, s, None)?;
        if self.outbox {
            queue(
                &tx,
                &shared::readings_file(s.fetched_at),
                &shared::reading_line(s)?,
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Queues new local buckets and snapshots for export from now on.
    pub fn set_outbox(&mut self, on: bool) {
        self.outbox = on;
    }

    /// Whether this host's local history was written to the shared dir; see
    /// [`Store::mark_exported`].
    pub fn exported(&self, host: &str) -> anyhow::Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM shared_exported WHERE host = ?1",
                [host],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Records that `host`'s whole local history is in the shared dir, so the queued lines (which
    /// it includes) are dropped.
    pub fn mark_exported(&mut self, host: &str) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO shared_exported (host) VALUES (?1)",
            [host],
        )?;
        tx.execute("DELETE FROM shared_outbox", [])?;
        tx.commit()?;
        Ok(())
    }

    /// The queued export lines, oldest first.
    pub fn outbox(&self) -> anyhow::Result<Vec<OutboxLine>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, file, line FROM shared_outbox ORDER BY id")?;
        stmt.query_map([], |r| {
            Ok(OutboxLine {
                id: r.get(0)?,
                file: r.get(1)?,
                line: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }

    pub fn remove_outbox(&mut self, ids: &[i64]) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare("DELETE FROM shared_outbox WHERE id = ?1")?;
            for id in ids {
                stmt.execute([id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// This machine's buckets summed over projects, sorted by minute and model.
    pub fn local_buckets(&self) -> anyhow::Result<Vec<Bucket>> {
        let mut stmt = self.conn.prepare(
            "SELECT minute, model, SUM(input), SUM(output), SUM(cache_write_5m),
                    SUM(cache_write_1h), SUM(cache_read)
             FROM token_buckets WHERE host = '' GROUP BY minute, model ORDER BY minute, model",
        )?;
        let rows = stmt.query_map([], bucket_from_row)?;
        rows.map(|row| row?).collect()
    }

    /// This machine's buckets, sorted by minute, model and project.
    pub fn local_project_buckets(&self) -> anyhow::Result<Vec<ProjectBucket>> {
        let mut stmt = self.conn.prepare(
            "SELECT minute, model, project, input, output, cache_write_5m, cache_write_1h,
                    cache_read
             FROM token_buckets WHERE host = '' ORDER BY minute, model, project",
        )?;
        let rows = stmt.query_map([], project_bucket_from_row)?;
        rows.map(|row| row?).collect()
    }

    /// Every host's buckets with minutes in `[from, to)`, summed over hosts, sorted by minute,
    /// model and project.
    pub fn project_buckets(
        &self,
        from: Timestamp,
        to: Timestamp,
    ) -> anyhow::Result<Vec<ProjectBucket>> {
        let project = if self.projects { "project" } else { "''" };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT minute, model, {project} AS p, SUM(input), SUM(output), SUM(cache_write_5m),
                    SUM(cache_write_1h), SUM(cache_read)
             FROM token_buckets WHERE minute >= ?1 AND minute < ?2
             GROUP BY minute, model, p ORDER BY minute, model, p"
        ))?;
        let rows = stmt.query_map([us(from), us(to)], project_bucket_from_row)?;
        rows.map(|row| row?).collect()
    }

    /// Gives this host's buckets from before migration 5 their projects, once: the logs `ingester`
    /// (the saved state) read are counted again per project ([`Ingester::recount`]), and per
    /// minute and model whatever the recount doesn't find, from lines without `cwd` or from logs
    /// that are gone, stays as project unknown. Totals per minute and model don't change, the
    /// ingest state is kept, and nothing is queued for export: the other hosts have these tokens
    /// already. Returns `None` when there was nothing to do.
    pub fn recount_projects(&mut self, ingester: &Ingester) -> anyhow::Result<Option<Recount>> {
        let pending: Option<String> = self
            .conn
            .query_row(
                "SELECT name FROM pending_tasks WHERE name = 'recount_projects'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if pending.is_none() {
            return Ok(None);
        }
        let batch = ingester.recount()?;
        let before = self.local_project_buckets()?;
        let mut stored: BTreeMap<(Timestamp, String), Counts> = BTreeMap::new();
        for b in &before {
            stored
                .entry((b.minute, b.model.clone()))
                .or_default()
                .add(&b.counts);
        }
        let mut found: BTreeMap<(Timestamp, String), Vec<&ProjectBucket>> = BTreeMap::new();
        for b in &batch.project_buckets {
            found
                .entry((b.minute, b.model.clone()))
                .or_default()
                .push(b);
        }

        let mut report = Recount {
            rows_before: before.len(),
            ..Recount::default()
        };
        let mut after: Vec<ProjectBucket> = Vec::new();
        for ((minute, model), total) in &stored {
            let parts = found.remove(&(*minute, model.clone())).unwrap_or_default();
            let mut sum = Counts::default();
            for p in &parts {
                sum.add(&p.counts);
            }
            if !sum.fits_in(total) {
                report.over += 1;
                after.push(ProjectBucket {
                    minute: *minute,
                    model: model.clone(),
                    project: None,
                    counts: *total,
                });
                report.tokens_unknown += total.total();
                continue;
            }
            let mut unknown = total.minus(&sum);
            for p in parts {
                if p.project.is_none() {
                    unknown.add(&p.counts);
                } else {
                    report.tokens_with_project += p.counts.total();
                    after.push(p.clone());
                }
            }
            if !unknown.is_zero() {
                report.tokens_unknown += unknown.total();
                after.push(ProjectBucket {
                    minute: *minute,
                    model: model.clone(),
                    project: None,
                    counts: unknown,
                });
            }
        }
        // Tokens the recount found in minutes with nothing stored.
        report.over += found.len();
        report.rows_after = after.len();

        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM token_buckets WHERE host = ''", [])?;
        add_buckets(&tx, "", &after)?;
        tx.execute(
            "DELETE FROM pending_tasks WHERE name = 'recount_projects'",
            [],
        )?;
        tx.commit()?;
        Ok(Some(report))
    }

    /// This machine's snapshots, oldest first.
    pub fn local_snapshots(&self) -> anyhow::Result<Vec<Snapshot>> {
        self.snapshots_of(Timestamp::MIN, Timestamp::MAX, true)
    }

    /// How far the shared file at `path` (relative to the shared dir) has been imported.
    pub fn shared_offset(&self, path: &str) -> anyhow::Result<Option<u64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT read_offset FROM shared_files WHERE path = ?1",
                [path],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .map(|o| o as u64))
    }

    /// Adds `buckets` (deltas) to `host`'s, and records `path` as read up to `offset`, in one
    /// transaction. With `replace`, `host`'s buckets in that range of minutes are dropped first:
    /// the file is being read again from its start.
    pub fn import_buckets(
        &mut self,
        host: &str,
        replace: Option<(Timestamp, Timestamp)>,
        buckets: &[ProjectBucket],
        path: &str,
        offset: u64,
    ) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        if let Some((from, to)) = replace {
            tx.execute(
                "DELETE FROM token_buckets WHERE host = ?1 AND minute >= ?2 AND minute < ?3",
                params![host, us(from), us(to)],
            )?;
        }
        add_buckets(&tx, host, buckets)?;
        set_offset(&tx, path, offset)?;
        tx.commit()?;
        Ok(())
    }

    /// Stores `host`'s snapshots that no stored snapshot (from any host) was fetched within a
    /// second of, and records `path` as read up to `offset`. Returns how many were stored.
    pub fn import_readings(
        &mut self,
        host: &str,
        snapshots: &[Snapshot],
        path: &str,
        offset: u64,
    ) -> anyhow::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut stored = 0;
        for s in snapshots {
            let t = us(s.fetched_at);
            let near: Option<i64> = tx
                .query_row(
                    "SELECT id FROM snapshots WHERE fetched_at > ?1 AND fetched_at < ?2 LIMIT 1",
                    params![t - 1_000_000, t + 1_000_000],
                    |r| r.get(0),
                )
                .optional()?;
            if near.is_none() {
                insert_snapshot(&tx, s, Some(host))?;
                stored += 1;
            }
        }
        set_offset(&tx, path, offset)?;
        tx.commit()?;
        Ok(stored)
    }

    /// The fetch time and host (`''` for this machine) of the newest snapshot.
    pub fn latest_fetch(&self) -> anyhow::Result<Option<(Timestamp, String)>> {
        let row = self
            .conn
            .query_row(
                "SELECT fetched_at, host FROM snapshots ORDER BY fetched_at DESC, id DESC LIMIT 1",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        row.map(|(t, host)| Ok((ts(t)?, host))).transpose()
    }

    /// The fetch time of the newest snapshot from each other host, by host name.
    pub fn peer_fetches(&self) -> anyhow::Result<Vec<(String, Timestamp)>> {
        let mut stmt = self.conn.prepare(
            "SELECT host, MAX(fetched_at) FROM snapshots WHERE host != '' GROUP BY host ORDER BY host",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(|(h, t)| Ok((h, ts(t)?))).collect()
    }
}

fn queue(tx: &rusqlite::Transaction, file: &str, line: &str) -> anyhow::Result<()> {
    tx.execute(
        "INSERT INTO shared_outbox (file, line) VALUES (?1, ?2)",
        [file, line],
    )?;
    Ok(())
}

fn set_offset(tx: &rusqlite::Transaction, path: &str, offset: u64) -> anyhow::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO shared_files (path, read_offset) VALUES (?1, ?2)",
        params![path, offset as i64],
    )?;
    Ok(())
}

fn add_buckets(
    tx: &rusqlite::Transaction,
    host: &str,
    buckets: &[ProjectBucket],
) -> anyhow::Result<()> {
    let mut stmt = tx.prepare(
        "INSERT INTO token_buckets (host, minute, model, project, input, output, cache_write_5m,
             cache_write_1h, cache_read)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (host, minute, model, project) DO UPDATE SET
             input = input + excluded.input,
             output = output + excluded.output,
             cache_write_5m = cache_write_5m + excluded.cache_write_5m,
             cache_write_1h = cache_write_1h + excluded.cache_write_1h,
             cache_read = cache_read + excluded.cache_read",
    )?;
    for b in buckets {
        let c = &b.counts;
        stmt.execute(params![
            host,
            us(b.minute),
            b.model,
            b.project.as_deref().unwrap_or(NO_PROJECT),
            c.input,
            c.output,
            c.cache_write_5m,
            c.cache_write_1h,
            c.cache_read,
        ])?;
    }
    Ok(())
}

fn project_bucket_from_row(r: &Row) -> rusqlite::Result<anyhow::Result<ProjectBucket>> {
    let minute: i64 = r.get(0)?;
    let model: String = r.get(1)?;
    let project: String = r.get(2)?;
    let counts = counts_from_row(r, 3)?;
    Ok(ts(minute).map(|minute| ProjectBucket {
        minute,
        model,
        project: (project != NO_PROJECT).then_some(project),
        counts,
    }))
}

fn bucket_from_row(r: &Row) -> rusqlite::Result<anyhow::Result<Bucket>> {
    let minute: i64 = r.get(0)?;
    let model: String = r.get(1)?;
    let counts = counts_from_row(r, 2)?;
    Ok(ts(minute).map(|minute| Bucket {
        minute,
        model,
        counts,
    }))
}

/// Inserts `s` with its limits, breakdown and shares; `host` is `None` for this machine.
fn insert_snapshot(
    tx: &rusqlite::Transaction,
    s: &Snapshot,
    host: Option<&str>,
) -> anyhow::Result<i64> {
    let b = s.breakdown.as_ref();
    let (fetched_at, as_of, started) = (
        us(s.fetched_at),
        b.and_then(|b| b.as_of).map(us),
        b.and_then(|b| b.window_started_at).map(us),
    );
    // A local row leaves `host` to its default, so this also runs on the part-way migrated
    // databases the upgrade tests make.
    match host {
        None => tx.execute(
            "INSERT INTO snapshots (fetched_at, has_breakdown, breakdown_as_of,
                     breakdown_window_started_at)
                 VALUES (?1, ?2, ?3, ?4)",
            params![fetched_at, b.is_some(), as_of, started],
        )?,
        Some(h) => tx.execute(
            "INSERT INTO snapshots (fetched_at, has_breakdown, breakdown_as_of,
                     breakdown_window_started_at, host)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            params![fetched_at, b.is_some(), as_of, started, h],
        )?,
    };
    let id = tx.last_insert_rowid();
    for (i, l) in s.limits.iter().enumerate() {
        tx.execute(
            "INSERT INTO limit_readings (snapshot_id, position, kind, grp, label, model,
                     percent, resets_at, severity, active)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                i,
                String::from(l.kind.clone()),
                l.group,
                l.label,
                l.model,
                l.percent,
                l.resets_at.map(us),
                l.severity.clone().map(String::from),
                l.active,
            ],
        )?;
    }
    for (i, r) in b
        .map(|b| b.rows.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        tx.execute(
            "INSERT INTO breakdown_rows (snapshot_id, position, key, display_name, percent,
                     percent_of_limit)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, i, r.key, r.display_name, r.percent, r.percent_of_limit],
        )?;
    }
    for (i, sh) in s.scoped_shares.iter().enumerate() {
        tx.execute(
            "INSERT INTO scoped_shares (snapshot_id, position, kind, model, used_percent,
                     allowance_percent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id,
                i,
                String::from(sh.kind.clone()),
                sh.model,
                sh.used_percent_of_weekly,
                sh.allowance_percent_of_weekly,
            ],
        )?;
    }
    Ok(id)
}

impl Store {
    /// The most recently fetched snapshot, with its limits and breakdown.
    pub fn latest(&self) -> anyhow::Result<Option<Snapshot>> {
        let head = self
            .conn
            .query_row(
                "SELECT id, fetched_at, has_breakdown, breakdown_as_of, breakdown_window_started_at
                 FROM snapshots ORDER BY fetched_at DESC, id DESC LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, bool>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, fetched_at, has_breakdown, as_of, window_started_at)) = head else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT kind, grp, label, model, percent, resets_at, severity, active
             FROM limit_readings WHERE snapshot_id = ?1 ORDER BY position",
        )?;
        let limits = stmt
            .query_map([id], limit_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let breakdown = if has_breakdown {
            let mut stmt = self.conn.prepare(
                "SELECT key, display_name, percent, percent_of_limit
                 FROM breakdown_rows WHERE snapshot_id = ?1 ORDER BY position",
            )?;
            let rows = stmt
                .query_map([id], |r| {
                    Ok(BreakdownRow {
                        key: r.get(0)?,
                        display_name: r.get(1)?,
                        percent: r.get(2)?,
                        percent_of_limit: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Some(Breakdown {
                as_of: as_of.map(ts).transpose()?,
                window_started_at: window_started_at.map(ts).transpose()?,
                rows,
            })
        } else {
            None
        };

        let mut stmt = self.conn.prepare(
            "SELECT kind, model, used_percent, allowance_percent
             FROM scoped_shares WHERE snapshot_id = ?1 ORDER BY position",
        )?;
        let scoped_shares = stmt
            .query_map([id], share_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Some(Snapshot {
            fetched_at: ts(fetched_at)?,
            limits,
            breakdown,
            scoped_shares,
        }))
    }

    /// The readings of one limit (by kind and model) fetched between `from` and `to`, both
    /// inclusive, oldest first.
    pub fn readings(
        &self,
        kind: &LimitKind,
        model: Option<&str>,
        from: Timestamp,
        to: Timestamp,
    ) -> anyhow::Result<Vec<Reading>> {
        let mut stmt = self.conn.prepare(
            "SELECT l.kind, l.grp, l.label, l.model, l.percent, l.resets_at, l.severity, l.active,
                    s.fetched_at
             FROM limit_readings l JOIN snapshots s ON s.id = l.snapshot_id
             WHERE l.kind = ?1 AND l.model IS ?2 AND s.fetched_at BETWEEN ?3 AND ?4
             ORDER BY s.fetched_at, s.id",
        )?;
        let rows = stmt.query_map(
            params![String::from(kind.clone()), model, us(from), us(to)],
            |r| Ok((limit_from_row(r)?, r.get::<_, i64>(8)?)),
        )?;
        rows.map(|row| {
            let (limit, fetched_at) = row?;
            Ok(Reading {
                fetched_at: ts(fetched_at)?,
                limit,
            })
        })
        .collect()
    }

    /// The snapshots fetched between `from` and `to`, both inclusive, oldest first, with their
    /// limits and breakdowns.
    pub fn snapshots(&self, from: Timestamp, to: Timestamp) -> anyhow::Result<Vec<Snapshot>> {
        self.snapshots_of(from, to, false)
    }

    fn snapshots_of(
        &self,
        from: Timestamp,
        to: Timestamp,
        local_only: bool,
    ) -> anyhow::Result<Vec<Snapshot>> {
        let range = params![us(from), us(to)];
        // The heads pick the snapshots; the queries below may also read other hosts' rows in the
        // range, which go unused.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, fetched_at, has_breakdown, breakdown_as_of, breakdown_window_started_at
             FROM snapshots WHERE fetched_at BETWEEN ?1 AND ?2 {}
             ORDER BY fetched_at, id",
            if local_only { "AND host = ''" } else { "" }
        ))?;
        let heads = stmt
            .query_map(range, |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut limits: HashMap<i64, Vec<Limit>> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT l.kind, l.grp, l.label, l.model, l.percent, l.resets_at, l.severity, l.active,
                    l.snapshot_id
             FROM limit_readings l JOIN snapshots s ON s.id = l.snapshot_id
             WHERE s.fetched_at BETWEEN ?1 AND ?2 ORDER BY l.snapshot_id, l.position",
        )?;
        for row in stmt.query_map(range, |r| Ok((r.get::<_, i64>(8)?, limit_from_row(r)?)))? {
            let (id, limit) = row?;
            limits.entry(id).or_default().push(limit);
        }

        let mut rows: HashMap<i64, Vec<BreakdownRow>> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT b.key, b.display_name, b.percent, b.percent_of_limit, b.snapshot_id
             FROM breakdown_rows b JOIN snapshots s ON s.id = b.snapshot_id
             WHERE s.fetched_at BETWEEN ?1 AND ?2 ORDER BY b.snapshot_id, b.position",
        )?;
        for row in stmt.query_map(range, |r| {
            Ok((
                r.get::<_, i64>(4)?,
                BreakdownRow {
                    key: r.get(0)?,
                    display_name: r.get(1)?,
                    percent: r.get(2)?,
                    percent_of_limit: r.get(3)?,
                },
            ))
        })? {
            let (id, row) = row?;
            rows.entry(id).or_default().push(row);
        }

        let mut shares: HashMap<i64, Vec<ScopedShare>> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT h.kind, h.model, h.used_percent, h.allowance_percent, h.snapshot_id
             FROM scoped_shares h JOIN snapshots s ON s.id = h.snapshot_id
             WHERE s.fetched_at BETWEEN ?1 AND ?2 ORDER BY h.snapshot_id, h.position",
        )?;
        for row in stmt.query_map(range, |r| Ok((r.get::<_, i64>(4)?, share_from_row(r)?)))? {
            let (id, share) = row?;
            shares.entry(id).or_default().push(share);
        }

        heads
            .into_iter()
            .map(
                |(id, fetched_at, has_breakdown, as_of, window_started_at)| {
                    let breakdown = if has_breakdown {
                        Some(Breakdown {
                            as_of: as_of.map(ts).transpose()?,
                            window_started_at: window_started_at.map(ts).transpose()?,
                            rows: rows.remove(&id).unwrap_or_default(),
                        })
                    } else {
                        None
                    };
                    Ok(Snapshot {
                        fetched_at: ts(fetched_at)?,
                        limits: limits.remove(&id).unwrap_or_default(),
                        breakdown,
                        scoped_shares: shares.remove(&id).unwrap_or_default(),
                    })
                },
            )
            .collect()
    }

    /// The ingester as last saved by [`Store::ingest`]; empty in a new database.
    pub fn load_ingester(&self) -> anyhow::Result<Ingester> {
        let mut ingester = Ingester::new();
        let mut stmt = self
            .conn
            .prepare("SELECT path, read_offset FROM ingest_files")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?)))? {
            let (path, offset) = row?;
            ingester.files.insert(
                PathBuf::from(OsStr::from_bytes(&path)),
                FileState {
                    offset: offset as u64,
                },
            );
        }

        let mut stmt = self.conn.prepare(
            "SELECT key, model, minute, input, output, cache_write_5m, cache_write_1h, cache_read
             FROM ingest_seen",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                counts_from_row(r, 3)?,
            ))
        })?;
        for row in rows {
            let (key, model, minute, counts) = row?;
            let minute = ts(minute)?;
            ingester
                .seen
                .entry(key)
                .or_insert_with(|| Seen {
                    minute,
                    counts: BTreeMap::new(),
                })
                .counts
                .insert(model, counts);
        }
        Ok(ingester)
    }

    /// Runs `ingester` over `root` and saves the new buckets with the ingester's state in one
    /// transaction. On any error the ingester is reloaded from the database, since it may have
    /// counted responses whose buckets were not saved.
    pub fn ingest(&mut self, ingester: &mut Ingester, root: &Path) -> anyhow::Result<Batch> {
        let result = ingester
            .ingest(root)
            .and_then(|batch| self.save_ingest(ingester, &batch).map(|()| batch));
        if result.is_err() {
            *ingester = self.load_ingester()?;
        }
        result
    }

    fn save_ingest(&mut self, ingester: &Ingester, batch: &Batch) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        {
            add_buckets(&tx, "", &batch.project_buckets)?;
            if self.outbox {
                for b in &batch.project_buckets {
                    queue(
                        &tx,
                        &shared::buckets_file(b.minute),
                        &shared::project_bucket_line(b)?,
                    )?;
                }
            }

            // A response whose counts grew added to the bucket of its minute, so only responses
            // in the batch's minutes can have changed.
            let minutes: HashSet<Timestamp> = batch.buckets.iter().map(|b| b.minute).collect();
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO ingest_seen (key, model, minute, input, output,
                     cache_write_5m, cache_write_1h, cache_read)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (key, seen) in &ingester.seen {
                if !minutes.contains(&seen.minute) {
                    continue;
                }
                for (model, c) in &seen.counts {
                    stmt.execute(params![
                        key,
                        model,
                        us(seen.minute),
                        c.input,
                        c.output,
                        c.cache_write_5m,
                        c.cache_write_1h,
                        c.cache_read,
                    ])?;
                }
            }

            tx.execute("DELETE FROM ingest_files", [])?;
            let mut stmt =
                tx.prepare("INSERT INTO ingest_files (path, read_offset) VALUES (?1, ?2)")?;
            for (path, state) in &ingester.files {
                stmt.execute(params![path.as_os_str().as_bytes(), state.offset])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The stored token buckets from `from` on, summed over hosts, sorted by minute and model.
    pub fn buckets(&self, from: Timestamp) -> anyhow::Result<Vec<Bucket>> {
        let mut stmt = self.conn.prepare(
            "SELECT minute, model, SUM(input), SUM(output), SUM(cache_write_5m),
                    SUM(cache_write_1h), SUM(cache_read)
             FROM token_buckets WHERE minute >= ?1 GROUP BY minute, model ORDER BY minute, model",
        )?;
        let rows = stmt.query_map([us(from)], bucket_from_row)?;
        rows.map(|row| row?).collect()
    }

    /// The first and last minute with stored tokens.
    pub fn bucket_span(&self) -> anyhow::Result<Option<(Timestamp, Timestamp)>> {
        let (first, last): (Option<i64>, Option<i64>) = self.conn.query_row(
            "SELECT MIN(minute), MAX(minute) FROM token_buckets",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        match (first, last) {
            (Some(f), Some(l)) => Ok(Some((ts(f)?, ts(l)?))),
            _ => Ok(None),
        }
    }
}

fn counts_from_row(r: &Row, first: usize) -> rusqlite::Result<Counts> {
    Ok(Counts {
        input: r.get(first)?,
        output: r.get(first + 1)?,
        cache_write_5m: r.get(first + 2)?,
        cache_write_1h: r.get(first + 3)?,
        cache_read: r.get(first + 4)?,
    })
}

fn limit_from_row(r: &Row) -> rusqlite::Result<Limit> {
    let resets_at: Option<i64> = r.get(5)?;
    Ok(Limit {
        kind: LimitKind::from(r.get::<_, String>(0)?),
        group: r.get(1)?,
        label: r.get(2)?,
        model: r.get(3)?,
        percent: r.get(4)?,
        resets_at: resets_at
            .map(|v| {
                Timestamp::from_microsecond(v).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        5,
                        rusqlite::types::Type::Integer,
                        Box::new(e),
                    )
                })
            })
            .transpose()?,
        severity: r.get::<_, Option<String>>(6)?.map(Severity::from),
        active: r.get(7)?,
    })
}

fn share_from_row(r: &Row) -> rusqlite::Result<ScopedShare> {
    Ok(ScopedShare {
        kind: LimitKind::from(r.get::<_, String>(0)?),
        model: r.get(1)?,
        used_percent_of_weekly: r.get(2)?,
        allowance_percent_of_weekly: r.get(3)?,
    })
}

fn us(t: Timestamp) -> i64 {
    t.as_microsecond()
}

fn ts(v: i64) -> anyhow::Result<Timestamp> {
    Timestamp::from_microsecond(v).with_context(|| format!("timestamp {v} µs out of range"))
}
