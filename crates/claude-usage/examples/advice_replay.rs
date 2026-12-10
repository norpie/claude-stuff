//! What an agent-hour costs, and the advice `usage_now` would have given over a past range.
//!
//! `cargo run --release --example advice_replay -- <copy of the state dir> <projects dir> cost`
//! prints, per day from the first reading on (days start at the weekly reset's hour, 23:00 UTC),
//! the percent of `weekly_all` used against the hours of active agents. An agent counts as active
//! in each 10-minute slot its transcript has a response in. The percent is this machine's: the
//! readings' increases times its share of the logged usage. Then, from each transcript's own tokens
//! at today's scale, the same cost per kind of agent and the model it mostly used.
//!
//! `... replay <from> <to> [<minutes>]` (RFC 3339, every 5 minutes by default) prints the advice
//! at each step, from the readings and tokens up to then, with today's predictor.
//!
//! Opening the store runs its migrations, so give it a copy. The transcripts are only read.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use claude_usage::advice::{self, ACTIVE_WITHIN, Active};
use claude_usage::api::LimitKind;
use claude_usage::daemon::{self, HISTORY, LimitForecast, STATE_FILE, State, Status};
use claude_usage::jsonl::{Bucket, Seen, parse_line};
use claude_usage::predict::{Scope, Weights};
use claude_usage::store::{DB_FILE, Store};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

const SLOT: i64 = 600;
const DAY: SignedDuration = SignedDuration::from_hours(24);

struct Transcript {
    path: PathBuf,
    /// Each response's time, sorted.
    responses: Vec<Timestamp>,
    /// Tokens per minute and model; a response copied into several transcripts counts in one.
    buckets: Vec<Bucket>,
}

impl Transcript {
    fn is_subagent(&self) -> bool {
        let mut kind = Active::default();
        kind.add(&self.path);
        kind.subagents > 0
    }

    /// Hours of the 10-minute slots in `[from, to)` with a response.
    fn active_hours(&self, from: Timestamp, to: Timestamp) -> f64 {
        let slots: BTreeSet<i64> = self
            .responses
            .iter()
            .filter(|r| **r >= from && **r < to)
            .map(|r| r.as_second() / SLOT)
            .collect();
        slots.len() as f64 * SLOT as f64 / 3600.0
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().context("give a copy of the state dir")?);
    let projects = PathBuf::from(args.next().context("give the projects dir")?);
    let store = Store::open(&dir.join(DB_FILE))?;
    let state = daemon::read_state(&dir.join(STATE_FILE))?;
    let transcripts = transcripts(&projects)?;
    match args.next().as_deref() {
        Some("cost") => cost(&store, &state, &transcripts),
        Some("replay") => {
            let from = args.next().context("give a start time")?.parse()?;
            let to = args.next().context("give an end time")?.parse()?;
            let step = args.next().map_or(Ok(5), |m| m.parse())?;
            anyhow::ensure!(step > 0, "the step must be at least a minute");
            replay(&store, &state, &transcripts, from, to, step)
        }
        _ => bail!("say cost or replay"),
    }
}

fn transcripts(projects: &Path) -> anyhow::Result<Vec<Transcript>> {
    let mut found = Vec::new();
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for entry in walkdir::WalkDir::new(projects) {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let mut responses = Vec::new();
        let mut buckets = Vec::new();
        for line in BufReader::new(File::open(path)?).split(b'\n') {
            if let Ok(Some(r)) = parse_line(&line?) {
                responses.push(r.at);
                let seen = seen.entry(r.key).or_insert_with(|| Seen::new(r.minute));
                let minute = seen.minute;
                buckets.extend(
                    seen.absorb(r.counts)
                        .into_iter()
                        .map(|(model, counts)| Bucket {
                            minute,
                            model,
                            counts,
                        }),
                );
            }
        }
        responses.sort();
        found.push(Transcript {
            path: path.to_path_buf(),
            responses,
            buckets,
        });
    }
    Ok(found)
}

fn cost(store: &Store, state: &State, transcripts: &[Transcript]) -> anyhow::Result<()> {
    let readings = store.readings(
        &LimitKind::WeeklyAll,
        None,
        Timestamp::UNIX_EPOCH,
        Timestamp::MAX,
    )?;
    let first = readings.first().context("no readings")?.fetched_at;
    let last = readings.last().context("no readings")?.fetched_at;
    let mut weights = Weights::limits();
    weights.factors = state
        .factors
        .iter()
        .map(|(m, f)| (Scope::Model(m.clone()), *f))
        .collect();
    let all = store.buckets(first)?;
    let local = store.local_buckets()?;

    println!(
        "| day from 23:00Z | points | local share | Fable share | session h | subagent h | \
         % per agent-hour | % per subagent-hour |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    let row = |name: &str, from: Timestamp, to: Timestamp| {
        let sum = |buckets: &[Bucket], model: &str| -> f64 {
            buckets
                .iter()
                .filter(|b| b.minute >= from && b.minute < to && b.model.contains(model))
                .map(|b| weights.weigh(&b.model, &b.counts))
                .sum()
        };
        // A drop is a reset; what follows it starts from zero.
        let before = readings
            .iter()
            .rfind(|r| r.fetched_at <= from)
            .map(|r| r.limit.percent);
        let inside = readings
            .iter()
            .filter(|r| r.fetched_at > from && r.fetched_at <= to)
            .map(|r| r.limit.percent);
        let levels: Vec<f64> = before.into_iter().chain(inside).collect();
        let points: f64 = levels
            .windows(2)
            .map(|w| if w[1] < w[0] { w[1] } else { w[1] - w[0] })
            .sum();
        let logged = sum(&all, "");
        let share = if logged > 0.0 {
            sum(&local, "") / logged
        } else {
            0.0
        };
        let (mut sessions, mut subagents) = (0.0, 0.0);
        for t in transcripts {
            let hours = t.active_hours(from, to);
            if t.is_subagent() {
                subagents += hours;
            } else {
                sessions += hours;
            }
        }
        println!(
            "| {name} | {points:.0} | {share:.2} | {:.2} | {sessions:.1} | {subagents:.1} | {:.3} | {:.3} |",
            sum(&all, "fable") / logged,
            points * share / (sessions + subagents),
            points * share / subagents,
        );
    };
    let reset: Timestamp = "2026-12-02T23:00:00Z".parse()?;
    let mut day = reset;
    while day > first {
        day -= DAY;
    }
    while day < last {
        row(
            &day.strftime("%a %m-%d").to_string(),
            day.max(first),
            (day + DAY).min(last),
        );
        day += DAY;
    }
    let mut week = reset - DAY * 7;
    while week < last {
        row(
            &format!("week from {}", week.strftime("%m-%d")),
            week.max(first),
            (week + DAY * 7).min(last),
        );
        week += DAY * 7;
    }
    row("all", first, last);

    let scale = match state.forecasts.get("weekly_all") {
        Some(Some(LimitForecast::Projected { limit_scale, .. })) => *limit_scale,
        _ => None,
    }
    .context("state.json has no fitted scale")?;
    println!("\n| from | agent | model | transcripts | h | % | % per agent-hour |");
    println!("|---|---|---|---|---|---|---|");
    for from in [first, reset] {
        let mut groups: BTreeMap<(&str, String), (usize, f64, f64)> = BTreeMap::new();
        for t in transcripts {
            let mut models: BTreeMap<&str, f64> = BTreeMap::new();
            for b in &t.buckets {
                if b.minute >= from && b.minute < last {
                    *models.entry(&b.model).or_default() += weights.weigh(&b.model, &b.counts);
                }
            }
            let Some((model, _)) = models.iter().max_by(|a, b| a.1.total_cmp(b.1)) else {
                continue;
            };
            let percent = models.values().sum::<f64>() * scale;
            let hours = t.active_hours(from, last);
            let kind = if t.is_subagent() {
                "subagent"
            } else {
                "session"
            };
            for model in [*model, "any"] {
                let g = groups.entry((kind, model.to_string())).or_default();
                *g = (g.0 + 1, g.1 + hours, g.2 + percent);
            }
        }
        for ((kind, model), (n, hours, percent)) in groups {
            println!(
                "| {} | {kind} | {model} | {n} | {hours:.1} | {percent:.1} | {:.3} |",
                from.strftime("%m-%d"),
                percent / hours
            );
        }
    }
    Ok(())
}

fn replay(
    store: &Store,
    state: &State,
    transcripts: &[Transcript],
    from: Timestamp,
    to: Timestamp,
    step: i64,
) -> anyhow::Result<()> {
    let tz = TimeZone::system();
    let history_from = from.checked_sub(HISTORY)?;
    let snapshots = store.snapshots(history_from, to)?;
    let buckets = store.buckets(history_from)?;
    let coverage = store.bucket_span()?.map(|(t, _)| t);

    println!("| at | now % | at reset % | crosses | answer | sessions | subagents | more fit |");
    println!("|---|---|---|---|---|---|---|---|");
    let mut now = from;
    while now <= to {
        let seen = &snapshots[..snapshots.partition_point(|s| s.fetched_at <= now)];
        let Some(latest) = seen.last() else {
            bail!("no reading before {now}");
        };
        let kept = &buckets[..buckets.partition_point(|b| b.minute < now)];
        let start = now.checked_sub(HISTORY)?;
        let mut errors = Vec::new();
        let f = daemon::forecasts(
            now,
            latest,
            seen,
            kept,
            coverage.map(|t| t.max(start)),
            &mut errors,
        );
        let then = State {
            status: Status::Ok,
            message: None,
            fetched_at: Some(latest.fetched_at),
            snapshot: Some(latest.clone()),
            forecasts: f.forecasts,
            ..state.clone()
        };
        let mut active = Active::default();
        for t in transcripts {
            let i = t.responses.partition_point(|r| *r <= now);
            if i > 0 && t.responses[i - 1] >= now - ACTIVE_WITHIN {
                active.add(&t.path);
            }
        }
        let show = |t: Timestamp| t.to_zoned(tz.clone()).strftime("%a %H:%M").to_string();
        let (expected, crosses) = match then.forecasts.get("weekly_all") {
            Some(Some(LimitForecast::Projected {
                expected_at_reset,
                crosses_at,
                ..
            })) => (
                format!("{expected_at_reset:.1}"),
                crosses_at.map_or("-".into(), show),
            ),
            Some(Some(LimitForecast::Blocked { .. })) => ("blocked".into(), "-".into()),
            _ => ("-".into(), "-".into()),
        };
        match advice::advise(&then, now, &tz) {
            Ok(a) => println!(
                "| {} | {:.1} | {expected} | {crosses} | {:?} | {} | {} | {} |",
                show(now),
                a.current,
                a.answer,
                active.sessions,
                active.subagents,
                a.more_agents(now, active.total())
                    .map_or("-".into(), |n| n.to_string()),
            ),
            Err(why) => println!(
                "| {} | - | {expected} | {crosses} | {why} | {} | {} | - |",
                show(now),
                active.sessions,
                active.subagents
            ),
        }
        now += SignedDuration::from_mins(step);
    }
    Ok(())
}
