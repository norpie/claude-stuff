//! Whether a lead should spend, carry on or hold, from `weekly_all`'s forecast, and how many more
//! agents the rest of the week has room for. The rule and its thresholds are the user's, from
//! "How many agents" in `workflow/LEAD.md`; change them there first.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::daemon::{LimitForecast, State};
use crate::jsonl::parse_line;
use crate::predict::WEEK;
use crate::waybar;

/// Usage left over is worth spending this close to the reset, and running out earlier than this
/// before it is worth holding for.
pub const NEAR_RESET: SignedDuration = SignedDuration::from_hours(12);
/// A forecast built on less of the week than this is too rough to hold on.
pub const EARLY: SignedDuration = SignedDuration::from_hours(24);
/// An agent with a response this recent is active.
pub const ACTIVE_WITHIN: SignedDuration = SignedDuration::from_mins(10);
/// Percent of `weekly_all` one active agent, session or subagent, uses in an hour. Measured by
/// `examples/advice_replay.rs`.
pub const AGENT_HOUR: f64 = 0.24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Spend,
    Normal,
    Hold,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Advice {
    pub answer: Answer,
    /// One sentence with the figures behind the answer.
    pub why: String,
    pub current: f64,
    pub resets_at: Timestamp,
}

/// The answer at `now`, or a sentence saying why there is none. Times in the sentences are in `tz`.
pub fn advise(state: &State, now: Timestamp, tz: &TimeZone) -> Result<Advice, String> {
    let at = |t: Timestamp| t.to_zoned(tz.clone()).strftime("%a %H:%M").to_string();
    let Some(fetched_at) = state.fetched_at else {
        return Err("No answer: the daemon has no reading yet.".into());
    };
    if waybar::is_stale(state, now) {
        let age = now.duration_since(fetched_at).as_mins();
        let reason = match &state.message {
            Some(m) => format!(" ({m})"),
            None => String::new(),
        };
        return Err(format!(
            "No answer: the last reading is stale, from {age} minutes ago{reason}."
        ));
    }
    let Some(forecast) = state.forecasts.get("weekly_all").and_then(Option::as_ref) else {
        return Err("No answer: there is no forecast for the weekly limit.".into());
    };
    let (resets_at, current, expected, crosses_at) = match forecast {
        LimitForecast::Blocked { until } => (*until, 100.0, 100.0, Some(now)),
        LimitForecast::Projected {
            resets_at,
            current,
            expected_at_reset,
            crosses_at,
            ..
        } => (*resets_at, *current, *expected_at_reset, *crosses_at),
    };
    let left = resets_at.duration_since(now);
    if !left.is_positive() {
        return Err(format!(
            "No answer: the weekly limit was reset at {}, after the last reading.",
            at(resets_at)
        ));
    }
    let early = crosses_at.map(|t| resets_at.duration_since(t));
    let blocked = matches!(forecast, LimitForecast::Blocked { .. });
    let too_early = !blocked && WEEK - left < EARLY;
    let runs_out = early.is_some_and(|e| e > NEAR_RESET);
    let answer = if runs_out && !too_early {
        Answer::Hold
    } else if left <= NEAR_RESET && expected < 100.0 {
        Answer::Spend
    } else {
        Answer::Normal
    };

    let reset = format!(
        "the reset at {}, in {:.1} hours",
        at(resets_at),
        hours(left)
    );
    let figures = format!(
        "The weekly limit is at {} and forecast at {} by {reset}",
        waybar::pct(current),
        waybar::pct(expected)
    );
    let why = match (forecast, crosses_at, early) {
        (LimitForecast::Blocked { .. }, ..) => {
            format!("The weekly limit is used up until {reset}.")
        }
        (_, Some(t), Some(e)) => {
            let rough = if runs_out && too_early {
                " The week is under 24 hours old, too early to hold on that."
            } else {
                ""
            };
            format!(
                "{figures}; it would reach 100% at {}, {:.1} hours before that.{rough}",
                at(t),
                hours(e)
            )
        }
        _ if answer == Answer::Spend => format!(
            "{figures}, leaving {} unused.",
            waybar::pct(100.0 - expected)
        ),
        _ => format!("{figures}."),
    };
    Ok(Advice {
        answer,
        why,
        current,
        resets_at,
    })
}

impl Advice {
    /// How many more agents fit beside the `active` ones. Only with `spend`: further from the reset
    /// agents pause too much for the figure to mean anything.
    pub fn more_agents(&self, now: Timestamp, active: usize) -> Option<usize> {
        (self.answer == Answer::Spend)
            .then(|| more_agents(self.current, self.resets_at.duration_since(now), active))
    }
}

/// How many more agents fit beside the `active` ones, if all of them stay active until the reset,
/// counted as at least an hour away.
pub fn more_agents(current: f64, until_reset: SignedDuration, active: usize) -> usize {
    let room = (100.0 - current).max(0.0) / hours(until_reset).max(1.0) / AGENT_HOUR;
    (room - active as f64).max(0.0) as usize
}

fn hours(d: SignedDuration) -> f64 {
    d.as_secs_f64() / 3600.0
}

/// Agents of this machine with a response in the last [`ACTIVE_WITHIN`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Active {
    pub sessions: usize,
    pub subagents: usize,
}

impl Active {
    pub fn total(&self) -> usize {
        self.sessions + self.subagents
    }

    /// Counts the agent whose transcript is `path`.
    pub fn add(&mut self, path: &Path) {
        if path.components().any(|c| c.as_os_str() == "subagents") {
            self.subagents += 1;
        } else {
            self.sessions += 1;
        }
    }
}

/// The agents active at `now`, from the transcripts under `projects`.
pub fn active_agents(projects: &Path, now: Timestamp) -> io::Result<Active> {
    let since = now - ACTIVE_WITHIN;
    let mut active = Active::default();
    // Below this dir errors are passed over, since transcripts come and go.
    fs::read_dir(projects)?;
    for entry in walkdir::WalkDir::new(projects).into_iter().flatten() {
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let written = entry.metadata().ok().and_then(|m| m.modified().ok());
        if written.is_none_or(|t| t < SystemTime::from(since)) {
            continue;
        }
        if responded_since(path, since, now).unwrap_or(false) {
            active.add(path);
        }
    }
    Ok(active)
}

/// Whether the transcript's last response up to `now` is at `since` or later.
fn responded_since(path: &Path, since: Timestamp, now: Timestamp) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut take = 256 * 1024;
    loop {
        let start = len.saturating_sub(take);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        (&mut file).take(len - start).read_to_end(&mut tail)?;
        // A line cut at the start, or still being written at the end, doesn't parse.
        for line in tail.rsplit(|b| *b == b'\n') {
            if let Ok(Some(r)) = parse_line(line)
                && r.at <= now
            {
                return Ok(r.at >= since);
            }
        }
        if start == 0 {
            return Ok(false);
        }
        take *= 4;
    }
}
