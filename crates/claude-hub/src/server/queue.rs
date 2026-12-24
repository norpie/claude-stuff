//! The review queue's store: the items the lead posts for the user, their seen, done and answered
//! state, and the file they live in. No locking and no I/O but `load` and `save`; the server holds
//! it behind a lock.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use super::config::write_atomic;
use super::queue_files::MAX_FILES_TOTAL;
use crate::protocol::{
    QueueAnswer, QueueFile, QueueItem, QueueKind, QueueLink, QueueMark, QueueProject,
};

/// How long a cleared item stays as history.
const HISTORY_MS: u64 = 48 * 3600 * 1000;

const MAX_KEY: usize = 128;
const MAX_TITLE: usize = 200;
const MAX_TEXT: usize = 2000;
const MAX_LINKS: usize = 10;
const MAX_LINK: usize = 1000;
const MAX_OPTIONS: usize = 6;
const MAX_OPTION: usize = 200;
const MAX_DEFAULT: usize = 1000;
const MAX_ANSWER: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueError {
    BadRequest,
    UnknownKind,
    UnknownItem,
    NotAction,
    NotDecision,
    BadAnswer,
    QueueFull,
}

impl QueueError {
    pub fn as_str(self) -> &'static str {
        match self {
            QueueError::BadRequest => "bad_request",
            QueueError::UnknownKind => "unknown_kind",
            QueueError::UnknownItem => "unknown_item",
            QueueError::NotAction => "not_action",
            QueueError::NotDecision => "not_decision",
            QueueError::BadAnswer => "bad_answer",
            QueueError::QueueFull => "queue_full",
        }
    }
}

/// What a poster sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub key: String,
    pub kind: QueueKind,
    pub title: String,
    pub text: String,
    pub links: Vec<QueueLink>,
    /// Copies already made by `queue_files::copy_in`.
    pub files: Vec<QueueFile>,
    pub default: Option<String>,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    item: QueueItem,
    /// The lines as the user last saw them; what `new_lines` is measured against.
    #[serde(default)]
    seen_lines: Vec<String>,
    /// A device's done mark the poster hasn't been told of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tell: Option<Tell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Tell {
    at_ms: u64,
    /// A session has the prompt queued.
    #[serde(default)]
    sent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Queue {
    next_id: u64,
    last_opened_ms: Option<u64>,
    items: Vec<Stored>,
}

fn cut(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

fn by_order(a: &QueueItem, b: &QueueItem) -> std::cmp::Ordering {
    a.order_ms
        .cmp(&b.order_ms)
        .then_with(|| a.posted_ms.cmp(&b.posted_ms))
        .then_with(|| a.id.len().cmp(&b.id.len()))
        .then_with(|| a.id.cmp(&b.id))
}

impl Queue {
    /// Reads the file: missing is an empty queue; unreadable is moved to `<path>.bad` with a line on
    /// stderr and an empty queue. Expired items are dropped.
    pub fn load(path: &Path, now: u64) -> Queue {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Queue::default(),
            Err(e) => {
                eprintln!("queue: can't read {}: {e}", path.display());
                return Queue::default();
            }
        };
        let mut queue = match serde_json::from_slice::<Queue>(&bytes) {
            Ok(q) => q,
            Err(e) => {
                let bad = path.with_extension("json.bad");
                eprintln!(
                    "queue: {} is unreadable ({e}); moved to {}",
                    path.display(),
                    bad.display()
                );
                if let Err(e) = std::fs::rename(path, &bad) {
                    eprintln!("queue: can't move it aside: {e}");
                }
                return Queue::default();
            }
        };
        // Queued in a session before the restart: told, as far as we know.
        for stored in &mut queue.items {
            stored.tell.take_if(|t| t.sent);
        }
        queue.expire(now);
        queue
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(self).context("encoding the queue")?;
        write_atomic(path, &bytes, 0o600)
    }

    /// Adds an item, or updates the kept one with the same key in the same project, or else the
    /// poster's stray with that key, which moves here. The flag is true for a new item.
    pub fn post(
        &mut self,
        project: QueueProject,
        session_id: &str,
        machine: &str,
        post: Post,
        now: u64,
    ) -> Result<(QueueItem, bool), QueueError> {
        if post.kind == QueueKind::Other {
            return Err(QueueError::UnknownKind);
        }
        let key = post.key.trim().to_string();
        let title = cut(&post.title, MAX_TITLE);
        if key.is_empty() || key.chars().count() > MAX_KEY || title.is_empty() {
            return Err(QueueError::BadRequest);
        }
        if post.links.len() > MAX_LINKS || post.options.len() > MAX_OPTIONS {
            return Err(QueueError::BadRequest);
        }
        let mut links = Vec::new();
        for link in post.links {
            let target = link.target.trim().to_string();
            if target.is_empty() || target.chars().count() > MAX_LINK {
                return Err(QueueError::BadRequest);
            }
            let label = link
                .label
                .map(|l| cut(&l, MAX_TITLE))
                .filter(|l| !l.is_empty());
            links.push(QueueLink { label, target });
        }
        let options: Vec<String> = post
            .options
            .iter()
            .map(|o| cut(o, MAX_OPTION))
            .filter(|o| !o.is_empty())
            .collect();
        let default = post
            .default
            .map(|d| cut(&d, MAX_DEFAULT))
            .filter(|d| !d.is_empty());
        let text: String = post.text.chars().take(MAX_TEXT).collect();
        let lines: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();

        let new_total: u64 = post.files.iter().map(|f| f.size).sum();
        if self.files_total_except(&project.id, session_id, &key) + new_total > MAX_FILES_TOTAL {
            return Err(QueueError::QueueFull);
        }

        if let Some(at) = self.replaced_by(&project.id, session_id, &key) {
            let stored = &mut self.items[at];
            let item = &mut stored.item;
            item.project = project;
            item.kind = post.kind;
            item.title = title;
            item.new_lines = if stored.seen_lines.is_empty() {
                Vec::new()
            } else {
                new_lines(&lines, &stored.seen_lines)
            };
            item.lines = lines;
            item.links = links;
            item.files = post.files;
            item.default = default;
            item.options = options;
            item.session_id = session_id.to_string();
            item.machine = machine.to_string();
            item.updated_ms = now;
            item.order_ms = now;
            item.updates += 1;
            item.seen_ms = None;
            item.done_ms = None;
            item.done_by = None;
            item.cleared_ms = None;
            stored.tell = None;
            return Ok((stored.item.clone(), false));
        }

        self.next_id += 1;
        let item = QueueItem {
            id: format!("q{}", self.next_id),
            project,
            key,
            kind: post.kind,
            title,
            lines,
            new_lines: Vec::new(),
            links,
            files: post.files,
            default,
            options,
            session_id: session_id.to_string(),
            machine: machine.to_string(),
            posted_ms: now,
            updated_ms: now,
            updates: 0,
            order_ms: now,
            seen_ms: None,
            done_ms: None,
            done_by: None,
            answer: None,
            cleared_ms: None,
        };
        self.items.push(Stored {
            item: item.clone(),
            seen_lines: Vec::new(),
            tell: None,
        });
        Ok((item, true))
    }

    /// The item a post by `session` with this key updates: the project's, else the stray.
    fn replaced_by(&self, project_id: &str, session: &str, key: &str) -> Option<usize> {
        self.items
            .iter()
            .position(|s| s.item.project.id == project_id && s.item.key == key)
            .or_else(|| self.stray(project_id, session, key))
    }

    fn stray(&self, project_id: &str, session: &str, key: &str) -> Option<usize> {
        self.items
            .iter()
            .position(|s| s.is_stray(project_id, session) && s.item.key == key)
    }

    /// The bytes of every item's files but those of the one a post with this key would replace.
    pub fn files_total_except(&self, project_id: &str, session: &str, key: &str) -> u64 {
        let replaced = self.replaced_by(project_id, session, key);
        self.items
            .iter()
            .enumerate()
            .filter(|(at, _)| Some(*at) != replaced)
            .flat_map(|(_, s)| &s.item.files)
            .map(|f| f.size)
            .sum()
    }

    /// The ids of the copies of the item a post with this key would replace.
    pub fn file_ids_of(&self, project_id: &str, session: &str, key: &str) -> Vec<String> {
        self.replaced_by(project_id, session, key)
            .into_iter()
            .flat_map(|at| self.items[at].item.files.iter().map(|f| f.id.clone()))
            .collect()
    }

    /// The ids of every item's copies.
    pub fn file_ids(&self) -> HashSet<String> {
        self.items
            .iter()
            .flat_map(|s| s.item.files.iter().map(|f| f.id.clone()))
            .collect()
    }

    /// The ids of the copies of the items that `expire` would drop at `now`.
    pub fn expired_file_ids(&self, now: u64) -> Vec<String> {
        self.items
            .iter()
            .filter(|s| s.is_expired(now))
            .flat_map(|s| s.item.files.iter().map(|f| f.id.clone()))
            .collect()
    }

    /// The project's items and the session's strays, in queue order.
    pub fn list(&self, project_id: &str, session: &str) -> Vec<QueueItem> {
        let mut out: Vec<QueueItem> = self
            .items
            .iter()
            .filter(|s| s.item.project.id == project_id || s.is_stray(project_id, session))
            .map(|s| s.item.clone())
            .collect();
        out.sort_by(by_order);
        out
    }

    /// Every item, in queue order.
    pub fn items(&self) -> Vec<QueueItem> {
        let mut out: Vec<QueueItem> = self.items.iter().map(|s| s.item.clone()).collect();
        out.sort_by(by_order);
        out
    }

    pub fn get(&self, id: &str) -> Option<QueueItem> {
        self.find(id).map(|s| s.item.clone())
    }

    fn find(&self, id: &str) -> Option<&Stored> {
        self.items.iter().find(|s| s.item.id == id)
    }

    fn find_mut(&mut self, id: &str) -> Result<&mut Stored, QueueError> {
        self.items
            .iter_mut()
            .find(|s| s.item.id == id)
            .ok_or(QueueError::UnknownItem)
    }

    /// The lead closes an item of any kind, seen or not: an action it saw done, or a decision or
    /// problem settled with the user in the terminal.
    pub fn close(
        &mut self,
        project_id: &str,
        session: &str,
        key: &str,
        now: u64,
    ) -> Result<QueueItem, QueueError> {
        let key = key.trim();
        // An open item of the project, else the open stray, else the project's cleared one.
        let own = self
            .items
            .iter()
            .position(|s| s.item.project.id == project_id && s.item.key == key);
        let at = own
            .filter(|at| self.items[*at].item.cleared_ms.is_none())
            .or_else(|| self.stray(project_id, session, key))
            .or(own)
            .ok_or(QueueError::UnknownItem)?;
        let stored = &mut self.items[at];
        let item = &mut stored.item;
        if item.done_ms.is_none() {
            item.done_ms = Some(now);
            item.done_by = Some("lead".to_string());
        }
        item.cleared_ms.get_or_insert(now);
        stored.tell = None;
        Ok(stored.item.clone())
    }

    /// A mark from a device. `Seen` clears every kind but an action; `Done` is for actions only and
    /// marks the item seen too; `Back` changes the order only.
    pub fn mark(
        &mut self,
        item_id: &str,
        mark: QueueMark,
        by: &str,
        now: u64,
    ) -> Result<QueueItem, QueueError> {
        let stored = self.find_mut(item_id)?;
        match mark {
            QueueMark::Seen => stored.see(now),
            QueueMark::Back => stored.item.order_ms = now,
            QueueMark::Done => {
                if stored.item.kind != QueueKind::Action {
                    return Err(QueueError::NotAction);
                }
                stored.see(now);
                let item = &mut stored.item;
                if item.done_ms.is_none() {
                    item.done_ms = Some(now);
                    item.done_by = Some(by.to_string());
                    stored.tell = Some(Tell {
                        at_ms: now,
                        sent: false,
                    });
                }
                stored.item.cleared_ms.get_or_insert(now);
            }
        }
        Ok(stored.item.clone())
    }

    /// The done marks still to be told, oldest first, each with the time of its mark.
    pub fn untold(&self) -> Vec<(QueueItem, u64)> {
        let mut out: Vec<(QueueItem, u64)> = self
            .items
            .iter()
            .filter_map(|s| {
                let tell = s.tell.filter(|t| !t.sent)?;
                Some((s.item.clone(), tell.at_ms))
            })
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| by_order(&a.0, &b.0)));
        out
    }

    /// Records whether a session has the prompt for the mark made at `at_ms` queued. Nothing
    /// happens if the item was closed or posted again since. True if something changed.
    pub fn tell_sent(&mut self, item_id: &str, at_ms: u64, sent: bool) -> bool {
        let tell = self
            .find_mut(item_id)
            .ok()
            .and_then(|s| s.tell.as_mut())
            .filter(|t| t.at_ms == at_ms && t.sent != sent);
        match tell {
            Some(tell) => {
                tell.sent = sent;
                true
            }
            None => false,
        }
    }

    /// The poster has been told of the mark made at `at_ms`. True if something changed.
    pub fn told(&mut self, item_id: &str, at_ms: u64) -> bool {
        self.find_mut(item_id)
            .ok()
            .and_then(|s| s.tell.take_if(|t| t.at_ms == at_ms))
            .is_some()
    }

    /// The user opened the queue.
    pub fn opened(&mut self, now: u64) {
        self.last_opened_ms = Some(now);
    }

    pub fn last_opened_ms(&self) -> Option<u64> {
        self.last_opened_ms
    }

    /// Keeps the answer (text trimmed, 1 to 4000 characters) on a decision and marks it seen. A
    /// second answer replaces the first.
    pub fn set_answer(
        &mut self,
        item_id: &str,
        mut answer: QueueAnswer,
        now: u64,
    ) -> Result<QueueItem, QueueError> {
        let stored = self.find_mut(item_id)?;
        if stored.item.kind != QueueKind::Decision {
            return Err(QueueError::NotDecision);
        }
        let text = answer.text.trim();
        if text.is_empty() || text.chars().count() > MAX_ANSWER {
            return Err(QueueError::BadAnswer);
        }
        answer.text = text.to_string();
        stored.item.answer = Some(answer);
        stored.see(now);
        Ok(stored.item.clone())
    }

    /// Drops the cleared items older than the history; returns their ids.
    pub fn expire(&mut self, now: u64) -> Vec<String> {
        let mut dropped = Vec::new();
        self.items.retain(|s| {
            let gone = s.is_expired(now);
            if gone {
                dropped.push(s.item.id.clone());
            }
            !gone
        });
        dropped
    }
}

impl Stored {
    /// An open item the session posted under another project.
    fn is_stray(&self, project_id: &str, session: &str) -> bool {
        self.item.cleared_ms.is_none()
            && self.item.session_id == session
            && self.item.project.id != project_id
    }

    fn is_expired(&self, now: u64) -> bool {
        self.tell.is_none()
            && self
                .item
                .cleared_ms
                .is_some_and(|c| now.saturating_sub(c) >= HISTORY_MS)
    }

    fn see(&mut self, now: u64) {
        let item = &mut self.item;
        if item.seen_ms.is_none() {
            item.seen_ms = Some(now);
            self.seen_lines = item.lines.clone();
            item.new_lines.clear();
        }
        if item.kind != QueueKind::Action {
            item.cleared_ms.get_or_insert(now);
        }
    }
}

/// The indexes of `lines` that aren't among `seen`.
fn new_lines(lines: &[String], seen: &[String]) -> Vec<usize> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !seen.contains(l))
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3600 * 1000;

    fn project(id: &str) -> QueueProject {
        let id = id.to_string();
        QueueProject {
            name: id.rsplit('/').next().unwrap().to_string(),
            id,
            path: "/w".to_string(),
        }
    }

    fn post(key: &str, kind: QueueKind, text: &str) -> Post {
        Post {
            key: key.into(),
            kind,
            title: format!("title {key}"),
            text: text.into(),
            links: Vec::new(),
            files: Vec::new(),
            default: None,
            options: Vec::new(),
        }
    }

    fn add(q: &mut Queue, key: &str, kind: QueueKind, text: &str, now: u64) -> QueueItem {
        q.post(project("host/u/r"), "s1", "m", post(key, kind, text), now)
            .unwrap()
            .0
    }

    #[test]
    fn a_new_post() {
        let mut q = Queue::default();
        let (item, new) = q
            .post(
                project("host/u/r"),
                "s1",
                "m",
                post("k", QueueKind::Decision, "one\n\n two \nthree"),
                10,
            )
            .unwrap();
        assert!(new);
        assert_eq!(item.id, "q1");
        assert_eq!(item.lines, ["one", "two", "three"]);
        assert_eq!(
            (item.posted_ms, item.updated_ms, item.order_ms, item.updates),
            (10, 10, 10, 0)
        );
        assert_eq!((item.seen_ms, item.cleared_ms), (None, None));
        assert_eq!(q.get("q1"), Some(item));
        assert_eq!(q.get("q9"), None);
    }

    #[test]
    fn an_update_by_key_keeps_the_id_and_replaces_the_fields() {
        let mut q = Queue::default();
        let first = add(&mut q, "k", QueueKind::Problem, "a", 10);
        let (item, new) = q
            .post(
                project("host/u/r"),
                "s2",
                "m2",
                Post {
                    title: "other".into(),
                    links: vec![QueueLink {
                        label: None,
                        target: "/x".into(),
                    }],
                    default: Some("d".into()),
                    options: vec!["d".into()],
                    ..post("k", QueueKind::Decision, "b")
                },
                20,
            )
            .unwrap();
        assert!(!new);
        assert_eq!(item.id, first.id);
        assert_eq!(item.kind, QueueKind::Decision);
        assert_eq!(item.title, "other");
        assert_eq!(item.lines, ["b"]);
        assert_eq!(item.links.len(), 1);
        assert_eq!(item.default.as_deref(), Some("d"));
        assert_eq!(item.options, ["d"]);
        assert_eq!(
            (item.session_id.as_str(), item.machine.as_str()),
            ("s2", "m2")
        );
        assert_eq!(
            (item.posted_ms, item.updated_ms, item.order_ms, item.updates),
            (10, 20, 20, 1)
        );
        assert_eq!(q.items().len(), 1);
    }

    #[test]
    fn the_same_key_in_another_project_is_a_new_item() {
        let mut q = Queue::default();
        add(&mut q, "k", QueueKind::Done, "", 1);
        let (other, new) = q
            .post(
                project("host/u/other"),
                "s2",
                "m",
                post("k", QueueKind::Done, ""),
                2,
            )
            .unwrap();
        assert!(new);
        assert_eq!(other.id, "q2");
        assert_eq!(q.list("host/u/r", "s9").len(), 1);
        assert_eq!(q.list("host/u/other", "s9").len(), 1);
        assert_eq!(q.items().len(), 2);
    }

    #[test]
    fn an_update_of_a_seen_item_is_unseen_with_the_new_lines() {
        let mut q = Queue::default();
        add(&mut q, "k", QueueKind::Problem, "a\nb", 1);
        let seen = q.mark("q1", QueueMark::Seen, "phone", 5).unwrap();
        assert_eq!(seen.seen_ms, Some(5));
        assert_eq!(seen.cleared_ms, Some(5));
        let (item, _) = q
            .post(
                project("host/u/r"),
                "s1",
                "m",
                post("k", QueueKind::Problem, "a\nc\nb\nd"),
                9,
            )
            .unwrap();
        assert_eq!(item.seen_ms, None);
        assert_eq!(item.cleared_ms, None);
        assert_eq!(item.new_lines, [1, 3]);
        // Unseen again and updated again: still measured against what the user saw.
        let (item, _) = q
            .post(
                project("host/u/r"),
                "s1",
                "m",
                post("k", QueueKind::Problem, "a\nb\ne"),
                11,
            )
            .unwrap();
        assert_eq!(item.new_lines, [2]);
        assert_eq!(item.updates, 2);
        // Seeing it again clears them.
        let item = q.mark("q1", QueueMark::Seen, "phone", 12).unwrap();
        assert!(item.new_lines.is_empty());
    }

    #[test]
    fn an_update_of_an_item_never_seen_has_no_new_lines() {
        let mut q = Queue::default();
        add(&mut q, "k", QueueKind::Done, "a", 1);
        let (item, _) = q
            .post(
                project("host/u/r"),
                "s",
                "m",
                post("k", QueueKind::Done, "b"),
                2,
            )
            .unwrap();
        assert!(item.new_lines.is_empty());
    }

    #[test]
    fn an_update_keeps_the_answer_and_clears_done() {
        let mut q = Queue::default();
        add(&mut q, "d", QueueKind::Decision, "a", 1);
        let answer = QueueAnswer {
            text: " yes ".into(),
            by: "phone".into(),
            at_ms: 2,
            session_id: Some("s1".into()),
        };
        let item = q.set_answer("q1", answer, 2).unwrap();
        assert_eq!(item.answer.as_ref().unwrap().text, "yes");
        assert_eq!(item.seen_ms, Some(2));
        let (item, _) = q
            .post(
                project("host/u/r"),
                "s1",
                "m",
                post("d", QueueKind::Decision, "a\nb"),
                3,
            )
            .unwrap();
        assert!(item.answer.is_some());
        assert_eq!(item.seen_ms, None);

        add(&mut q, "a", QueueKind::Action, "x", 4);
        q.mark("q2", QueueMark::Done, "phone", 5).unwrap();
        let (item, _) = q
            .post(
                project("host/u/r"),
                "s1",
                "m",
                post("a", QueueKind::Action, "y"),
                6,
            )
            .unwrap();
        assert_eq!(
            (item.done_ms, item.done_by, item.cleared_ms),
            (None, None, None)
        );
    }

    #[test]
    fn an_action_seen_stays_open_until_done_or_closed() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        add(&mut q, "b", QueueKind::Action, "y", 1);
        let seen = q.mark("q1", QueueMark::Seen, "phone", 2).unwrap();
        assert_eq!((seen.seen_ms, seen.cleared_ms), (Some(2), None));
        let done = q.mark("q1", QueueMark::Done, "phone", 3).unwrap();
        assert_eq!(done.done_ms, Some(3));
        assert_eq!(done.done_by.as_deref(), Some("phone"));
        assert_eq!(done.cleared_ms, Some(3));
        assert_eq!(done.seen_ms, Some(2));

        let closed = q.close("host/u/r", "s9", "b", 4).unwrap();
        assert_eq!(closed.done_by.as_deref(), Some("lead"));
        assert_eq!(closed.cleared_ms, Some(4));
        assert_eq!(closed.seen_ms, None);
    }

    #[test]
    fn the_lead_closes_a_decision_or_problem() {
        let mut q = Queue::default();
        add(&mut q, "d", QueueKind::Decision, "x", 1);
        add(&mut q, "p", QueueKind::Problem, "y", 1);
        for key in ["d", "p"] {
            let closed = q.close("host/u/r", "s9", key, 3).unwrap();
            assert_eq!(closed.done_by.as_deref(), Some("lead"));
            assert_eq!((closed.cleared_ms, closed.answer), (Some(3), None));
        }
    }

    #[test]
    fn done_marks_an_unseen_action_seen() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        let done = q.mark("q1", QueueMark::Done, "phone", 3).unwrap();
        assert_eq!(done.seen_ms, Some(3));
    }

    #[test]
    fn done_is_for_actions() {
        let mut q = Queue::default();
        add(&mut q, "d", QueueKind::Decision, "x", 1);
        assert_eq!(
            q.mark("q1", QueueMark::Done, "p", 2),
            Err(QueueError::NotAction)
        );
        assert_eq!(
            q.close("host/u/r", "s9", "zz", 2),
            Err(QueueError::UnknownItem)
        );
        assert_eq!(
            q.mark("q9", QueueMark::Seen, "p", 2),
            Err(QueueError::UnknownItem)
        );
        add(&mut q, "p", QueueKind::Problem, "x", 1);
        assert_eq!(
            q.set_answer(
                "q2",
                QueueAnswer {
                    text: "a".into(),
                    by: "p".into(),
                    at_ms: 1,
                    session_id: None
                },
                2
            ),
            Err(QueueError::NotDecision)
        );
    }

    #[test]
    fn back_moves_the_order_only() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Problem, "x", 1);
        add(&mut q, "b", QueueKind::Problem, "y", 2);
        assert_eq!(q.items()[0].id, "q1");
        let before = q.get("q1").unwrap();
        let after = q.mark("q1", QueueMark::Back, "p", 9).unwrap();
        assert_eq!(after.order_ms, 9);
        assert_eq!(
            QueueItem {
                order_ms: 1,
                ..after
            },
            before
        );
        assert_eq!(q.items()[0].id, "q2");
        assert_eq!(q.list("host/u/r", "s9")[1].id, "q1");
    }

    fn file(id: &str, size: u64) -> QueueFile {
        QueueFile {
            id: id.into(),
            name: id.into(),
            label: None,
            size,
            media_type: "text/plain".into(),
        }
    }

    fn with_files(key: &str, files: Vec<QueueFile>) -> Post {
        Post {
            files,
            ..post(key, QueueKind::Done, "")
        }
    }

    #[test]
    fn the_total_cap_counts_a_replaced_items_files_out() {
        let mut q = Queue::default();
        let p = || project("host/u/r");
        let big = MAX_FILES_TOTAL / 2 + 1;
        q.post(p(), "s", "m", with_files("a", vec![file("f1", big)]), 1)
            .unwrap();
        assert_eq!(
            q.post(p(), "s", "m", with_files("b", vec![file("f2", big)]), 2)
                .unwrap_err(),
            QueueError::QueueFull
        );
        assert!(q.get("q2").is_none());
        // Replacing "a" frees its own bytes, so the same size fits again.
        let (item, new) = q
            .post(p(), "s", "m", with_files("a", vec![file("f3", big)]), 3)
            .unwrap();
        assert!(!new);
        assert_eq!(item.files[0].id, "f3");
        assert_eq!(q.files_total_except("host/u/r", "s9", "a"), 0);
        assert_eq!(q.files_total_except("host/u/r", "s9", "other"), big);
        assert_eq!(q.file_ids_of("host/u/r", "s9", "a"), ["f3"]);
        // A post without files drops them.
        let (item, _) = q.post(p(), "s", "m", with_files("a", vec![]), 4).unwrap();
        assert!(item.files.is_empty());
        assert!(q.file_ids().is_empty());
    }

    #[test]
    fn expiry_names_the_copies_it_drops() {
        let mut q = Queue::default();
        q.post(
            project("host/u/r"),
            "s",
            "m",
            with_files("a", vec![file("f1", 1)]),
            0,
        )
        .unwrap();
        q.post(
            project("host/u/r"),
            "s",
            "m",
            with_files("b", vec![file("f2", 1)]),
            0,
        )
        .unwrap();
        q.mark("q1", QueueMark::Seen, "p", 10).unwrap();
        assert!(q.expired_file_ids(10 + 48 * HOUR - 1).is_empty());
        assert_eq!(q.expired_file_ids(10 + 48 * HOUR), ["f1"]);
        q.expire(10 + 48 * HOUR);
        assert_eq!(q.file_ids(), HashSet::from(["f2".to_string()]));
    }

    #[test]
    fn files_survive_a_save_and_old_items_load_without_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut q = Queue::default();
        q.post(
            project("host/u/r"),
            "s",
            "m",
            with_files("a", vec![file("f1", 5)]),
            1,
        )
        .unwrap();
        q.save(&path).unwrap();
        assert_eq!(
            Queue::load(&path, 2).get("q1").unwrap().files,
            [file("f1", 5)]
        );
        let old = serde_json::to_string(&Queue::default()).unwrap();
        assert!(serde_json::from_str::<Queue>(&old).is_ok());
    }

    #[test]
    fn history_is_kept_for_48_hours_and_unseen_items_for_ever() {
        let mut q = Queue::default();
        add(&mut q, "done", QueueKind::Done, "x", 0);
        add(&mut q, "open", QueueKind::Problem, "x", 0);
        add(&mut q, "act", QueueKind::Action, "x", 0);
        q.mark("q1", QueueMark::Seen, "p", 10).unwrap();
        q.mark("q3", QueueMark::Seen, "p", 10).unwrap();
        assert!(q.expire(10 + 48 * HOUR - 1).is_empty());
        assert_eq!(q.expire(10 + 48 * HOUR), ["q1"]);
        assert!(q.get("q1").is_none());
        // Unseen, and an action seen but not done, never expire.
        assert!(q.expire(1000 * HOUR).is_empty());
        assert_eq!(q.items().len(), 2);
        // A post on a dropped key makes a new item.
        let (item, new) = q
            .post(
                project("host/u/r"),
                "s",
                "m",
                post("done", QueueKind::Done, "x"),
                5000 * HOUR,
            )
            .unwrap();
        assert!(new);
        assert_eq!(item.id, "q4");
    }

    #[test]
    fn save_then_load_gives_the_same_queue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Problem, "x\ny", 1);
        add(&mut q, "b", QueueKind::Decision, "z", 2);
        q.mark("q1", QueueMark::Seen, "p", 3).unwrap();
        q.opened(4);
        q.save(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
            0o600
        );

        let mut back = Queue::load(&path, 5);
        assert_eq!(back, q);
        assert_eq!(back.last_opened_ms(), Some(4));
        // The seen lines survived, and ids go on from the file's counter.
        let (item, _) = back
            .post(
                project("host/u/r"),
                "s",
                "m",
                post("a", QueueKind::Problem, "x\nnew"),
                6,
            )
            .unwrap();
        assert_eq!(item.new_lines, [1]);
        let next = add(&mut back, "c", QueueKind::Done, "", 7);
        assert_eq!(next.id, "q3");
    }

    #[test]
    fn ids_are_not_reused_after_items_expire() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Done, "", 0);
        q.mark("q1", QueueMark::Seen, "p", 0).unwrap();
        q.save(&path).unwrap();
        let mut back = Queue::load(&path, 49 * HOUR);
        assert!(back.items().is_empty());
        assert_eq!(add(&mut back, "b", QueueKind::Done, "", 49 * HOUR).id, "q2");
    }

    #[test]
    fn a_missing_file_is_empty_and_a_corrupt_one_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        assert_eq!(Queue::load(&path, 1), Queue::default());
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(Queue::load(&path, 1), Queue::default());
        assert!(!path.exists());
        assert_eq!(
            std::fs::read(dir.path().join("queue.json.bad")).unwrap(),
            b"{not json"
        );
    }

    #[test]
    fn limits() {
        let mut q = Queue::default();
        let p = || project("host/u/r");
        let long = "x".repeat(5000);
        let (item, _) = q
            .post(
                p(),
                "s",
                "m",
                Post {
                    title: long.clone(),
                    text: long.clone(),
                    default: Some(long.clone()),
                    options: vec![long.clone(); 6],
                    ..post("k", QueueKind::Decision, "")
                },
                1,
            )
            .unwrap();
        assert_eq!(item.title.chars().count(), 200);
        assert_eq!(item.lines[0].chars().count(), 2000);
        assert_eq!(item.default.unwrap().chars().count(), 1000);
        assert!(item.options.iter().all(|o| o.chars().count() == 200));

        let bad = |post: Post| p_err(&mut Queue::default(), post);
        fn p_err(q: &mut Queue, post: Post) -> QueueError {
            q.post(project("host/u/r"), "s", "m", post, 1).unwrap_err()
        }
        assert_eq!(bad(post("", QueueKind::Done, "")), QueueError::BadRequest);
        assert_eq!(bad(post("  ", QueueKind::Done, "")), QueueError::BadRequest);
        assert_eq!(
            bad(post(&"k".repeat(129), QueueKind::Done, "")),
            QueueError::BadRequest
        );
        assert_eq!(
            bad(Post {
                title: " ".into(),
                ..post("k", QueueKind::Done, "")
            }),
            QueueError::BadRequest
        );
        assert_eq!(
            bad(post("k", QueueKind::Other, "")),
            QueueError::UnknownKind
        );
        let link = |t: String| QueueLink {
            label: None,
            target: t,
        };
        assert_eq!(
            bad(Post {
                links: vec![link("/x".into()); 11],
                ..post("k", QueueKind::Done, "")
            }),
            QueueError::BadRequest
        );
        assert_eq!(
            bad(Post {
                links: vec![link("x".repeat(1001))],
                ..post("k", QueueKind::Done, "")
            }),
            QueueError::BadRequest
        );
        assert_eq!(
            bad(Post {
                options: vec!["o".into(); 7],
                ..post("k", QueueKind::Decision, "")
            }),
            QueueError::BadRequest
        );
        let ok = q
            .post(
                p(),
                "s",
                "m",
                Post {
                    links: vec![link("x".repeat(1000)); 10],
                    ..post("l", QueueKind::Done, "")
                },
                2,
            )
            .unwrap();
        assert_eq!(ok.0.links.len(), 10);
    }

    #[test]
    fn answers_are_checked() {
        let mut q = Queue::default();
        add(&mut q, "d", QueueKind::Decision, "x", 1);
        let answer = |t: &str| QueueAnswer {
            text: t.into(),
            by: "p".into(),
            at_ms: 2,
            session_id: None,
        };
        assert_eq!(
            q.set_answer("q1", answer("  "), 2),
            Err(QueueError::BadAnswer)
        );
        assert_eq!(
            q.set_answer("q1", answer(&"a".repeat(4001)), 2),
            Err(QueueError::BadAnswer)
        );
        assert_eq!(q.get("q1").unwrap().seen_ms, None);
        q.set_answer("q1", answer("one"), 2).unwrap();
        let item = q.set_answer("q1", answer("two"), 3).unwrap();
        assert_eq!(item.answer.unwrap().text, "two");
        assert_eq!(item.seen_ms, Some(2));
        assert_eq!(item.cleared_ms, Some(2));
        assert_eq!(
            q.set_answer("q9", answer("x"), 3),
            Err(QueueError::UnknownItem)
        );
    }

    #[test]
    fn a_done_mark_is_to_be_told_once() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        q.mark("q1", QueueMark::Done, "phone", 3).unwrap();
        assert_eq!(q.untold(), [(q.get("q1").unwrap(), 3)]);
        assert!(q.told("q1", 3));
        q.mark("q1", QueueMark::Done, "phone", 5).unwrap();
        assert!(q.untold().is_empty());
    }

    #[test]
    fn close_and_a_new_post_drop_what_was_to_be_told() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        q.mark("q1", QueueMark::Done, "phone", 2).unwrap();
        q.close("host/u/r", "s9", "a", 3).unwrap();
        assert!(q.untold().is_empty());

        add(&mut q, "a", QueueKind::Action, "y", 4);
        q.mark("q1", QueueMark::Done, "phone", 5).unwrap();
        add(&mut q, "a", QueueKind::Action, "z", 6);
        assert!(q.untold().is_empty());
        q.mark("q1", QueueMark::Done, "phone", 7).unwrap();
        assert_eq!(q.untold()[0].1, 7);
    }

    #[test]
    fn seen_and_back_leave_nothing_to_tell() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        q.mark("q1", QueueMark::Seen, "phone", 2).unwrap();
        q.mark("q1", QueueMark::Back, "phone", 3).unwrap();
        assert!(q.untold().is_empty());
    }

    #[test]
    fn a_save_keeps_an_unsent_tell_and_a_load_drops_a_sent_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        add(&mut q, "b", QueueKind::Action, "y", 1);
        q.mark("q1", QueueMark::Done, "phone", 2).unwrap();
        q.mark("q2", QueueMark::Done, "phone", 3).unwrap();
        assert!(q.tell_sent("q2", 3, true));
        assert_eq!(q.untold().len(), 1);
        q.save(&path).unwrap();
        let mut back = Queue::load(&path, 4);
        assert_eq!(back.untold(), [(back.get("q1").unwrap(), 2)]);
        assert!(!back.told("q2", 3));
        assert!(!back.tell_sent("q2", 3, false));
    }

    #[test]
    fn a_file_without_tells_loads() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        let old = serde_json::to_string(&q).unwrap();
        assert!(!old.contains("\"tell\""));
        let back: Queue = serde_json::from_str(&old).unwrap();
        assert!(back.untold().is_empty());
    }

    #[test]
    fn an_untold_item_outlives_the_history_and_goes_once_told() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 0);
        q.mark("q1", QueueMark::Done, "phone", 10).unwrap();
        assert!(q.expired_file_ids(1000 * HOUR).is_empty());
        assert!(q.expire(1000 * HOUR).is_empty());
        q.told("q1", 10);
        assert_eq!(q.expire(1000 * HOUR), ["q1"]);
    }

    #[test]
    fn a_stale_time_tells_nothing() {
        let mut q = Queue::default();
        add(&mut q, "a", QueueKind::Action, "x", 1);
        q.mark("q1", QueueMark::Done, "phone", 2).unwrap();
        assert!(!q.told("q1", 1));
        assert!(!q.tell_sent("q1", 1, true));
        assert_eq!(q.untold().len(), 1);
    }

    /// `s1`'s items `a` (with a file) and `b`, filed under `host/u/notes`.
    fn misfiled() -> Queue {
        let mut q = Queue::default();
        let notes = || project("host/u/notes");
        q.post(notes(), "s1", "m", with_files("a", vec![file("f1", 5)]), 1)
            .unwrap();
        q.post(notes(), "s1", "m", post("b", QueueKind::Action, "x"), 2)
            .unwrap();
        q
    }

    fn keys(items: Vec<QueueItem>) -> Vec<String> {
        items.into_iter().map(|i| i.key).collect()
    }

    #[test]
    fn a_session_lists_the_open_items_it_posted_elsewhere() {
        let mut q = misfiled();
        add(&mut q, "c", QueueKind::Done, "", 3);
        assert_eq!(keys(q.list("host/u/r", "s1")), ["a", "b", "c"]);
        assert_eq!(keys(q.list("host/u/r", "s2")), ["c"]);
        q.mark("q1", QueueMark::Seen, "p", 4).unwrap();
        assert_eq!(keys(q.list("host/u/r", "s1")), ["b", "c"]);
    }

    #[test]
    fn a_post_moves_the_posters_stray_to_its_project() {
        let mut q = misfiled();
        assert_eq!(q.files_total_except("host/u/r", "s1", "a"), 0);
        assert_eq!(q.file_ids_of("host/u/r", "s1", "a"), ["f1"]);
        assert_eq!(q.files_total_except("host/u/r", "s2", "a"), 5);
        assert!(q.file_ids_of("host/u/r", "s2", "a").is_empty());

        let (item, new) = q
            .post(
                project("host/u/r"),
                "s2",
                "m",
                post("a", QueueKind::Done, ""),
                3,
            )
            .unwrap();
        assert!(new);
        assert_eq!(item.id, "q3");
        let item = add(&mut q, "b", QueueKind::Action, "y", 4);
        assert_eq!(
            (item.id.as_str(), item.project.id.as_str()),
            ("q2", "host/u/r")
        );
        assert_eq!(keys(q.list("host/u/notes", "s9")), ["a"]);
    }

    #[test]
    fn close_takes_the_open_item_then_the_stray_then_the_cleared_one() {
        let mut q = misfiled();
        assert_eq!(
            q.close("host/u/r", "s2", "a", 3),
            Err(QueueError::UnknownItem)
        );
        add(&mut q, "b", QueueKind::Action, "own", 3);
        // `add` moved the stray `b` here; `a` is still one.
        assert_eq!(q.close("host/u/r", "s1", "a", 4).unwrap().id, "q1");
        assert_eq!(
            q.close("host/u/r", "s1", "a", 5),
            Err(QueueError::UnknownItem)
        );

        let mut q = misfiled();
        q.post(
            project("host/u/r"),
            "s2",
            "m",
            post("b", QueueKind::Action, "z"),
            3,
        )
        .unwrap();
        assert_eq!(q.close("host/u/r", "s1", "b", 4).unwrap().id, "q3");
        assert_eq!(q.close("host/u/r", "s1", "b", 5).unwrap().id, "q2");
        assert_eq!(q.close("host/u/r", "s1", "b", 6).unwrap().id, "q3");
    }

    #[test]
    fn error_names() {
        assert_eq!(QueueError::UnknownKind.as_str(), "unknown_kind");
        assert_eq!(QueueError::BadAnswer.as_str(), "bad_answer");
    }
}
