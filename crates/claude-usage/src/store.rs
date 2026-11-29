//! The SQLite store: every reading of the usage endpoint, kept for the predictor, and the JSONL
//! token buckets with the [`Ingester`]'s state, so the token history outlasts Claude Code's cleanup
//! of the logs and an ingest carries on where it stopped after a restart.
//!
//! Timestamps are integer microseconds UTC, the precision the API sends. The schema version is
//! SQLite's `user_version`; each entry of [`MIGRATIONS`] moves it up by one.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::api::{Breakdown, BreakdownRow, Limit, LimitKind, ScopedShare, Severity, Snapshot};
use crate::jsonl::{Batch, Bucket, Counts, FileState, Ingester, Seen};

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
];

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

    fn init(conn: Connection, version: u32) -> anyhow::Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mut store = Self { conn };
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

    /// Records a snapshot and returns its row id.
    pub fn insert(&mut self, s: &Snapshot) -> anyhow::Result<i64> {
        let tx = self.conn.transaction()?;
        let b = s.breakdown.as_ref();
        tx.execute(
            "INSERT INTO snapshots (fetched_at, has_breakdown, breakdown_as_of,
                 breakdown_window_started_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                us(s.fetched_at),
                b.is_some(),
                b.and_then(|b| b.as_of).map(us),
                b.and_then(|b| b.window_started_at).map(us),
            ],
        )?;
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
        tx.commit()?;
        Ok(id)
    }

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
        let range = params![us(from), us(to)];
        let mut stmt = self.conn.prepare(
            "SELECT id, fetched_at, has_breakdown, breakdown_as_of, breakdown_window_started_at
             FROM snapshots WHERE fetched_at BETWEEN ?1 AND ?2 ORDER BY fetched_at, id",
        )?;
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
            let mut stmt = tx.prepare(
                "INSERT INTO token_buckets (minute, model, input, output, cache_write_5m,
                     cache_write_1h, cache_read)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (minute, model) DO UPDATE SET
                     input = input + excluded.input,
                     output = output + excluded.output,
                     cache_write_5m = cache_write_5m + excluded.cache_write_5m,
                     cache_write_1h = cache_write_1h + excluded.cache_write_1h,
                     cache_read = cache_read + excluded.cache_read",
            )?;
            for b in &batch.buckets {
                let c = &b.counts;
                stmt.execute(params![
                    us(b.minute),
                    b.model,
                    c.input,
                    c.output,
                    c.cache_write_5m,
                    c.cache_write_1h,
                    c.cache_read,
                ])?;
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

    /// The stored token buckets from `from` on, sorted by minute and model.
    pub fn buckets(&self, from: Timestamp) -> anyhow::Result<Vec<Bucket>> {
        let mut stmt = self.conn.prepare(
            "SELECT minute, model, input, output, cache_write_5m, cache_write_1h, cache_read
             FROM token_buckets WHERE minute >= ?1 ORDER BY minute, model",
        )?;
        let rows = stmt.query_map([us(from)], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                counts_from_row(r, 2)?,
            ))
        })?;
        rows.map(|row| {
            let (minute, model, counts) = row?;
            Ok(Bucket {
                minute: ts(minute)?,
                model,
                counts,
            })
        })
        .collect()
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
