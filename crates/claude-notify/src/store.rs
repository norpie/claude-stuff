//! Questions asked on the phone and their answers, in SQLite under the state dir.
//!
//! The MCP server creates the store, adds questions and records the answers it reads from ntfy; the
//! hooks only read it and mark what they have passed on. Times are Unix seconds.

use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

pub const FILE: &str = "questions.db";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS questions (
    id TEXT PRIMARY KEY,
    session TEXT,
    process TEXT,
    project TEXT NOT NULL,
    question TEXT NOT NULL,
    options TEXT NOT NULL,
    reply_topic TEXT NOT NULL,
    asked_at INTEGER NOT NULL,
    timeout_secs INTEGER NOT NULL,
    answer TEXT,
    answered_at INTEGER,
    delivered_at INTEGER,
    held_at INTEGER
);
CREATE INDEX IF NOT EXISTS questions_undelivered ON questions (delivered_at);
";

const COLUMNS: &str = "id, session, process, project, question, options, reply_topic, asked_at, \
                       timeout_secs, answer, answered_at, delivered_at, held_at";

/// A question for this hook: its session, or its server under the same Claude Code process.
const THIS_SESSION: &str = "(session = ?1 OR process IN (SELECT value FROM json_each(?2)))";

/// A question and what has happened to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    /// The Claude Code session that asked; `None` when the MCP server wasn't told, in which case
    /// only `answer` returns it.
    pub session: Option<String>,
    /// The Claude Code process the MCP server ran under, as [`crate::process::key`].
    pub process: Option<String>,
    pub project: String,
    pub question: String,
    pub options: Vec<String>,
    /// The ntfy topic the phone's buttons publish the chosen option to.
    pub reply_topic: String,
    pub asked_at: i64,
    pub timeout_secs: i64,
    pub answer: Option<String>,
    pub answered_at: Option<i64>,
    /// When the answer or the timeout was passed to Claude.
    pub delivered_at: Option<i64>,
    /// When a Stop hook held the turn open for this question.
    pub held_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Open,
    Answered(String),
    TimedOut,
}

impl Question {
    pub fn deadline(&self) -> i64 {
        self.asked_at + self.timeout_secs
    }

    pub fn status(&self, now: Timestamp) -> Status {
        match &self.answer {
            Some(a) => Status::Answered(a.clone()),
            None if now.as_second() >= self.deadline() => Status::TimedOut,
            None => Status::Open,
        }
    }

    /// What Claude is told once the question is settled, or `None` while it is open.
    pub fn settled_text(&self, now: Timestamp) -> Option<String> {
        match self.status(now) {
            Status::Answered(a) => Some(format!(
                "The user answered your question {} ({:?}) on the phone: {a:?}.",
                self.id, self.question
            )),
            Status::TimedOut => Some(format!(
                "Your question {} ({:?}) timed out after {} without an answer; go on with your \
                 default.",
                self.id,
                self.question,
                fmt_secs(self.timeout_secs)
            )),
            Status::Open => None,
        }
    }

    /// `q1 ("Deploy now?", options "yes", "no"; asked 3m ago, times out in 27m)`.
    pub fn open_text(&self, now: Timestamp) -> String {
        let options = self
            .options
            .iter()
            .map(|o| format!("{o:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{} ({:?}, options {options}; asked {} ago, times out in {})",
            self.id,
            self.question,
            fmt_secs(now.as_second() - self.asked_at),
            fmt_secs(self.deadline() - now.as_second())
        )
    }
}

/// `45s`, `4m`, `1h 05m`: rounded down, for durations Claude reads.
pub fn fmt_secs(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens the store in `state_dir`, creating it (and the directory) when missing.
    pub fn open(state_dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(state_dir)
            .with_context(|| format!("creating {}", state_dir.display()))?;
        let path = state_dir.join(FILE);
        let conn =
            Connection::open(&path).with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Opens the store for a hook: `None` when no question was ever asked on this machine, and a
    /// short wait on a lock, since a hook holds up the session.
    pub fn open_existing(state_dir: &Path) -> anyhow::Result<Option<Self>> {
        let path = state_dir.join(FILE);
        if !path.exists() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(1))?;
        // Also `None` for a file without the table: one created, but not yet set up, by
        // another process.
        let has_table: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'questions')",
            [],
            |r| r.get(0),
        )?;
        Ok(has_table.then_some(Self { conn }))
    }

    pub fn insert(&self, q: &Question) -> anyhow::Result<()> {
        self.conn.execute(
            &format!("INSERT INTO questions ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
            params![
                q.id,
                q.session,
                q.process,
                q.project,
                q.question,
                serde_json::to_string(&q.options)?,
                q.reply_topic,
                q.asked_at,
                q.timeout_secs,
                q.answer,
                q.answered_at,
                q.delivered_at,
                q.held_at,
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> anyhow::Result<Option<Question>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM questions WHERE id = ?1"),
                [id],
                row,
            )
            .optional()?)
    }

    /// Questions on this machine still waiting for an answer, oldest first.
    pub fn open_questions(&self, now: Timestamp) -> anyhow::Result<Vec<Question>> {
        self.select(
            "answer IS NULL AND asked_at + timeout_secs > ?1 ORDER BY asked_at",
            params![now.as_second()],
        )
    }

    /// The open questions of a hook's session or process, oldest first.
    pub fn open_for(
        &self,
        session: &str,
        processes: &[String],
        now: Timestamp,
    ) -> anyhow::Result<Vec<Question>> {
        self.select(
            &format!(
                "{THIS_SESSION} AND answer IS NULL AND asked_at + timeout_secs > ?3 \
                 ORDER BY asked_at"
            ),
            params![session, serde_json::to_string(processes)?, now.as_second()],
        )
    }

    /// Records `answer` when the question is still open and `answer` is one of its options.
    /// Returns whether it was recorded.
    pub fn record_answer(&self, id: &str, answer: &str, now: Timestamp) -> anyhow::Result<bool> {
        let Some(q) = self.get(id)? else {
            return Ok(false);
        };
        if q.status(now) != Status::Open || !q.options.iter().any(|o| o == answer) {
            return Ok(false);
        }
        let n = self.conn.execute(
            "UPDATE questions SET answer = ?2, answered_at = ?3 \
             WHERE id = ?1 AND answer IS NULL AND asked_at + timeout_secs > ?3",
            params![id, answer, now.as_second()],
        )?;
        Ok(n == 1)
    }

    /// Marks a settled question delivered; false when it was already.
    pub fn mark_delivered(&self, id: &str, now: Timestamp) -> anyhow::Result<bool> {
        let n = self.conn.execute(
            "UPDATE questions SET delivered_at = ?2 WHERE id = ?1 AND delivered_at IS NULL",
            params![id, now.as_second()],
        )?;
        Ok(n == 1)
    }

    /// The answered or timed-out questions of a hook's session (or of its Claude Code process,
    /// one of `processes`) not yet passed to Claude, marked delivered in the same transaction, so
    /// two hooks never pass on the same one.
    pub fn take_undelivered(
        &mut self,
        session: &str,
        processes: &[String],
        now: Timestamp,
    ) -> anyhow::Result<Vec<Question>> {
        self.take(
            "delivered_at IS NULL AND (answer IS NOT NULL OR asked_at + timeout_secs <= ?3)",
            "delivered_at",
            session,
            processes,
            now,
        )
    }

    /// The open questions of a hook's session or process that no Stop hook has held a turn for
    /// yet, marked held.
    pub fn take_unheld(
        &mut self,
        session: &str,
        processes: &[String],
        now: Timestamp,
    ) -> anyhow::Result<Vec<Question>> {
        self.take(
            "held_at IS NULL AND answer IS NULL AND asked_at + timeout_secs > ?3",
            "held_at",
            session,
            processes,
            now,
        )
    }

    /// Deletes the questions answered, or timed out, before `before`. Returns how many.
    pub fn prune(&self, before: Timestamp) -> anyhow::Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM questions WHERE answered_at < ?1 \
             OR (answer IS NULL AND asked_at + timeout_secs < ?1)",
            params![before.as_second()],
        )?)
    }

    fn take(
        &mut self,
        filter: &str,
        mark: &str,
        session: &str,
        processes: &[String],
        now: Timestamp,
    ) -> anyhow::Result<Vec<Question>> {
        let processes = serde_json::to_string(processes)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {COLUMNS} FROM questions WHERE {THIS_SESSION} AND {filter} ORDER BY asked_at"
            ))?;
            stmt.query_map(params![session, processes, now.as_second()], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for q in &found {
            tx.execute(
                &format!("UPDATE questions SET {mark} = ?2 WHERE id = ?1"),
                params![q.id, now.as_second()],
            )?;
        }
        tx.commit()?;
        Ok(found)
    }

    fn select(&self, filter: &str, params: impl rusqlite::Params) -> anyhow::Result<Vec<Question>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM questions WHERE {filter}"))?;
        Ok(stmt
            .query_map(params, row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

fn row(r: &Row) -> rusqlite::Result<Question> {
    let options: String = r.get(5)?;
    Ok(Question {
        id: r.get(0)?,
        session: r.get(1)?,
        process: r.get(2)?,
        project: r.get(3)?,
        question: r.get(4)?,
        options: serde_json::from_str(&options).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
        })?,
        reply_topic: r.get(6)?,
        asked_at: r.get(7)?,
        timeout_secs: r.get(8)?,
        answer: r.get(9)?,
        answered_at: r.get(10)?,
        delivered_at: r.get(11)?,
        held_at: r.get(12)?,
    })
}
