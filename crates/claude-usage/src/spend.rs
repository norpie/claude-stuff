//! What a set of transcripts used of each weekly limit, with the daemon's own rules.
//!
//! [`Rates`] is read from the daemon's `state.json`: its weights and per-limit scales and windows.
//! [`Tally`] reads transcript files incrementally (only the bytes added since the last
//! [`Tally::read`]) into per-file buckets, deduplicating responses across the files it is given, so
//! a session's files share one `Tally`. [`Rates::spend`] turns buckets into percent of each limit.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use jiff::{Timestamp, Unit};

use crate::api::LimitKind;
use crate::daemon::{State, limit_key};
use crate::jsonl::{Counts, Seen, parse_line};
use crate::mcp::Pricing;
use crate::predict::{Scope, WEEK, Weights};

/// Tokens per UTC minute and model.
pub type Buckets = BTreeMap<(Timestamp, String), Counts>;

/// One weekly limit's way of turning tokens into percent.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitRate {
    /// [`limit_key`], e.g. `weekly_scoped:Fable`.
    pub key: String,
    pub scope: Scope,
    /// The scoped model's display name; `None` for the all-models limit.
    pub model: Option<String>,
    /// Percent per unit of the state's weights.
    pub scale: f64,
    /// Start of the limit's current window, to the minute.
    pub start: Timestamp,
}

#[derive(Debug, Clone)]
pub struct Rates {
    weights: Weights,
    all: LimitRate,
    scoped: Vec<LimitRate>,
}

/// Percent of each weekly limit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spend {
    pub all: f64,
    /// `(model display name, percent)`, only for limits whose models had tokens in the window.
    pub scoped: Vec<(String, f64)>,
}

impl Rates {
    /// The daemon's weights (with `state.factors` and the state's cache-read weight) and, for each
    /// weekly limit of the snapshot whose forecast has a scale, its scale and window. A window
    /// starts a week before the limit's reset, or at the latest `weekly` reset the daemon found
    /// inside it. `None` without a scale for `weekly_all`.
    pub fn from_state(state: &State) -> Option<Rates> {
        let weights = Pricing::from_state(state).weights;
        let mut all = None;
        let mut scoped = Vec::new();
        for limit in &state.snapshot.as_ref()?.limits {
            if !matches!(limit.kind, LimitKind::WeeklyAll | LimitKind::WeeklyScoped) {
                continue;
            }
            let key = limit_key(limit);
            let Some(Some(scale)) = state
                .forecasts
                .get(&key)
                .map(|f| f.as_ref().and_then(|f| Pricing::limit_scale(state, f)))
            else {
                continue;
            };
            let Some(resets_at) = limit.resets_at else {
                continue;
            };
            let end = minute(resets_at);
            let mut start = end.checked_sub(WEEK).ok()?;
            if let Some(reset) = state
                .resets
                .get(&key)
                .into_iter()
                .flatten()
                .filter(|r| r.kind == "weekly" && minute(r.at) > start && minute(r.at) < end)
                .map(|r| minute(r.at))
                .max()
            {
                start = reset;
            }
            let rate = LimitRate {
                key,
                scope: Scope::for_limit(limit),
                model: limit.model.clone(),
                scale,
                start,
            };
            if limit.kind == LimitKind::WeeklyAll {
                all.get_or_insert(rate);
            } else if limit.model.is_some() {
                scoped.push(rate);
            }
        }
        Some(Rates {
            weights,
            all: all?,
            scoped,
        })
    }

    /// The limits' windows: the all-models one first.
    pub fn limits(&self) -> impl Iterator<Item = &LimitRate> {
        std::iter::once(&self.all).chain(&self.scoped)
    }

    /// Percent of each limit over the buckets (of any number of files) inside its window. The
    /// weights' factors apply to every limit alike, as in the daemon's forecasts.
    pub fn spend<'a>(&self, buckets: impl IntoIterator<Item = &'a Buckets>) -> Spend {
        let mut all = 0.0;
        let mut scoped = vec![(0.0, 0u64); self.scoped.len()];
        for buckets in buckets {
            for ((at, model), counts) in buckets {
                if *at >= self.all.start {
                    all += self.weights.weigh_at(model, counts, *at);
                }
                for (limit, (weighted, tokens)) in self.scoped.iter().zip(&mut scoped) {
                    if *at >= limit.start && limit.scope.matches(model) {
                        *weighted += self.weights.weigh_at(model, counts, *at);
                        *tokens += counts.total();
                    }
                }
            }
        }
        Spend {
            all: all * self.all.scale,
            scoped: self
                .scoped
                .iter()
                .zip(scoped)
                .filter(|(_, (_, tokens))| *tokens > 0)
                .map(|(limit, (weighted, _))| {
                    (
                        limit.model.clone().unwrap_or_default(),
                        weighted * limit.scale,
                    )
                })
                .collect(),
        }
    }
}

fn minute(t: Timestamp) -> Timestamp {
    t.round(Unit::Minute).unwrap_or(t)
}

#[derive(Debug, Default)]
struct FileTally {
    /// Bytes consumed so far; always just after a newline.
    offset: u64,
    buckets: Buckets,
    /// The responses this file added counts for.
    keys: Vec<String>,
}

/// Incremental reading of several transcript files that share one dedup map.
#[derive(Debug, Default)]
pub struct Tally {
    seen: HashMap<String, Seen>,
    files: BTreeMap<PathBuf, FileTally>,
}

impl Tally {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads what was appended to `path` since the last call; a last line without its newline
    /// waits. Returns whether this changed the file's buckets. A file that got shorter is read
    /// again from the start, after dropping what it had counted.
    pub fn read(&mut self, path: &Path) -> io::Result<bool> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let tally = self.files.entry(path.to_path_buf()).or_default();
        let mut changed = false;
        if len < tally.offset {
            for key in tally.keys.drain(..) {
                self.seen.remove(&key);
            }
            tally.buckets.clear();
            tally.offset = 0;
            changed = true;
        }
        if len == tally.offset {
            return Ok(changed);
        }
        file.seek(SeekFrom::Start(tally.offset))?;
        let mut reader = BufReader::with_capacity(1 << 16, file.take(len - tally.offset));
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = reader.read_until(b'\n', &mut line)?;
            if n == 0 || line.last() != Some(&b'\n') {
                break;
            }
            tally.offset += n as u64;
            if !contains(&line, b"\"assistant\"") {
                continue;
            }
            let Ok(Some(response)) = parse_line(&line) else {
                continue;
            };
            let seen = self
                .seen
                .entry(response.key.clone())
                .or_insert_with(|| Seen::new(response.minute));
            let minute = seen.minute;
            let gained = seen.absorb(response.counts);
            if gained.is_empty() {
                continue;
            }
            tally.keys.push(response.key);
            for (model, delta) in gained {
                tally
                    .buckets
                    .entry((minute, model))
                    .or_default()
                    .add(&delta);
            }
            changed = true;
        }
        Ok(changed)
    }

    /// What `path` has counted so far; `None` for a file never read.
    pub fn buckets(&self, path: &Path) -> Option<&Buckets> {
        self.files.get(path).map(|f| &f.buckets)
    }

    /// Forgets `path`: its buckets go, and its responses can be counted again from another file.
    pub fn forget(&mut self, path: &Path) {
        if let Some(file) = self.files.remove(path) {
            for key in file.keys {
                self.seen.remove(&key);
            }
        }
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}
