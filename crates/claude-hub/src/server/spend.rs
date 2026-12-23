//! Each session's and agent's share of the weekly limits, from the transcripts the hub already
//! knows, weighed with the usage daemon's own weights, scales and windows (`claude_usage::spend`).
//!
//! A tick reads only what was appended to each live session's files (a stat and a read of the new
//! bytes per file, a directory listing per session), so it is cheap enough to run every few
//! seconds however large the transcripts are.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use claude_usage::daemon::{STATE_FILE, read_state};
use claude_usage::spend::{Buckets, Rates, Spend as Figures, Tally};

use super::Shared;
use crate::history;
use crate::protocol::{ScopedSpend, Spend, SpendInfo};

pub const SPEND_EVERY: Duration = Duration::from_secs(10);

/// How long an ended session's files are still read after the first tick that saw it ended.
const SETTLE: Duration = Duration::from_secs(60);

/// What the loop needs to know of a session, taken from the hub's state.
#[derive(Debug, Clone)]
pub struct Target {
    pub session_id: String,
    /// Not ended: its files can still grow.
    pub live: bool,
    /// The transcript the hub knows of, if any.
    pub known: Option<PathBuf>,
    /// The agents the hub knows: (id, parent id).
    pub agents: Vec<(String, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSpend {
    pub session_id: String,
    pub session: Option<SpendInfo>,
    pub agents: Vec<(String, Option<SpendInfo>)>,
}

struct SessionTally {
    tally: Tally,
    main: PathBuf,
    files: Vec<PathBuf>,
    /// When a tick first saw the session ended; `None` while it is live. Its files are read until
    /// `SETTLE` after this, to catch a last write.
    ended_at: Option<Instant>,
}

#[derive(Default)]
pub struct Spender {
    sessions: HashMap<String, SessionTally>,
    rates: Option<Rates>,
    state_mtime: Option<SystemTime>,
}

impl Spender {
    /// One pass over `targets`: reads what was appended and returns every session's figures. The
    /// state is read again only when `state.json`'s mtime changed. Sessions that are no longer
    /// targets are dropped.
    pub fn tick(
        &mut self,
        usage_dir: Option<&Path>,
        projects_dir: Option<&Path>,
        targets: &[Target],
    ) -> Vec<SessionSpend> {
        self.tick_at(Instant::now(), usage_dir, projects_dir, targets)
    }

    fn tick_at(
        &mut self,
        now: Instant,
        usage_dir: Option<&Path>,
        projects_dir: Option<&Path>,
        targets: &[Target],
    ) -> Vec<SessionSpend> {
        self.refresh_rates(usage_dir);
        let ids: HashSet<&str> = targets.iter().map(|t| t.session_id.as_str()).collect();
        self.sessions.retain(|id, _| ids.contains(id.as_str()));
        targets
            .iter()
            .map(|t| self.figures(now, t, projects_dir))
            .collect()
    }

    fn refresh_rates(&mut self, usage_dir: Option<&Path>) {
        let path = usage_dir.map(|d| d.join(STATE_FILE));
        let mtime = path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        if mtime.is_some() && mtime == self.state_mtime {
            return;
        }
        self.state_mtime = mtime;
        self.rates = match (&path, mtime) {
            (Some(p), Some(_)) => read_state(p).ok().and_then(|s| Rates::from_state(&s)),
            _ => None,
        };
    }

    fn figures(&mut self, now: Instant, t: &Target, projects_dir: Option<&Path>) -> SessionSpend {
        let none = SessionSpend {
            session_id: t.session_id.clone(),
            session: None,
            agents: t.agents.iter().map(|(id, _)| (id.clone(), None)).collect(),
        };
        let Some(rates) = &self.rates else {
            return none;
        };
        let main = t
            .known
            .clone()
            .filter(|p| p.is_file())
            .or_else(|| projects_dir.and_then(|d| history::find_transcript(d, &t.session_id)));
        let Some(main) = main else {
            return none;
        };
        let st = self
            .sessions
            .entry(t.session_id.clone())
            .or_insert_with(|| SessionTally {
                tally: Tally::new(),
                main: main.clone(),
                files: Vec::new(),
                ended_at: None,
            });
        if st.main != main {
            *st = SessionTally {
                tally: Tally::new(),
                main: main.clone(),
                files: Vec::new(),
                ended_at: None,
            };
        }
        if t.live {
            st.ended_at = None;
        } else {
            st.ended_at.get_or_insert(now);
        }
        let settled = st
            .ended_at
            .is_some_and(|at| now.duration_since(at) >= SETTLE);
        if !settled {
            st.files = session_files(&main);
            for f in &st.files {
                let _ = st.tally.read(f);
            }
        }

        let tally = &st.tally;
        let buckets = |p: &Path| tally.buckets(p);
        let own_main: Vec<&Buckets> = buckets(&main).into_iter().collect();
        let all: Vec<&Buckets> = st.files.iter().filter_map(|f| buckets(f)).collect();
        let session = Some(info(rates, own_main, all));

        let parents: HashMap<&str, Option<&str>> = t
            .agents
            .iter()
            .map(|(id, p)| (id.as_str(), p.as_deref()))
            .collect();
        let agents = t
            .agents
            .iter()
            .map(|(id, _)| {
                let own = history::agent_path(&main, id).and_then(|p| tally.buckets(&p));
                let Some(own) = own else {
                    return (id.clone(), None);
                };
                let mut total = vec![own];
                for (other, _) in &t.agents {
                    if other != id
                        && descends(&parents, other, id)
                        && let Some(b) =
                            history::agent_path(&main, other).and_then(|p| tally.buckets(&p))
                    {
                        total.push(b);
                    }
                }
                (id.clone(), Some(info(rates, vec![own], total)))
            })
            .collect();
        SessionSpend {
            session_id: t.session_id.clone(),
            session,
            agents,
        }
    }
}

/// Whether `id` is under `ancestor` by `parent_id`, at any depth; a cycle ends it.
fn descends(parents: &HashMap<&str, Option<&str>>, id: &str, ancestor: &str) -> bool {
    let mut seen = HashSet::new();
    let mut at = id;
    while let Some(Some(parent)) = parents.get(at) {
        if *parent == ancestor {
            return true;
        }
        if !seen.insert(*parent) {
            return false;
        }
        at = parent;
    }
    false
}

fn info(rates: &Rates, own: Vec<&Buckets>, total: Vec<&Buckets>) -> SpendInfo {
    SpendInfo {
        own: convert(rates.spend(own)),
        total: convert(rates.spend(total)),
    }
}

/// To three significant figures, so a share under 0.001 % is sent as itself and not as 0. Zero and
/// non-finite values are unchanged.
fn round(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let scale = 10f64.powi(2 - x.abs().log10().floor() as i32);
    (x * scale).round() / scale
}

fn convert(f: Figures) -> Spend {
    Spend {
        all: round(f.all),
        scoped: f
            .scoped
            .into_iter()
            .map(|(model, percent)| ScopedSpend {
                model,
                percent: round(percent),
            })
            .collect(),
    }
}

/// The main file and every `*.jsonl` under the folder named like it, recursively, sorted.
fn session_files(main: &Path) -> Vec<PathBuf> {
    let mut files = vec![main.to_path_buf()];
    if let Some(stem) = main.file_stem() {
        let mut found = Vec::new();
        collect(&main.with_file_name(stem), &mut found);
        found.sort();
        files.extend(found);
    }
    files
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => collect(&path, out),
            Ok(t) if t.is_file() && path.extension().is_some_and(|e| e == "jsonl") => {
                out.push(path)
            }
            _ => {}
        }
    }
}

pub(super) async fn run(sh: Arc<Shared>, usage_dir: Option<PathBuf>, every: Duration) {
    let Some(usage_dir) = usage_dir else {
        return;
    };
    let mut spender = Spender::default();
    let mut tick = tokio::time::interval(every);
    loop {
        tick.tick().await;
        let wanted = sh.state().spend_targets();
        let targets: Vec<Target> = {
            let known = sh.claude.transcripts();
            wanted
                .into_iter()
                .map(|(session_id, live, agents)| Target {
                    known: known.get(&session_id).cloned(),
                    session_id,
                    live,
                    agents,
                })
                .collect()
        };
        let worker = sh.clone();
        let dir = usage_dir.clone();
        let (back, figures) = tokio::task::spawn_blocking(move || {
            let figures = spender.tick(Some(&dir), worker.claude.projects_dir(), &targets);
            (spender, figures)
        })
        .await
        .map(|(s, f)| (Some(s), f))
        .unwrap_or_else(|_| (None, Vec::new()));
        spender = back.unwrap_or_default();
        for f in figures {
            let out = sh.state().set_spend(&f.session_id, f.session, f.agents);
            sh.publish(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn round_keeps_three_significant_figures() {
        assert_eq!(round(0.000432), 0.000432);
        assert_eq!(round(0.0004321987), 0.000432);
        assert_eq!(round(6.5432), 6.54);
        assert_eq!(round(0.0), 0.0);
        assert!(round(f64::NAN).is_nan());
        assert_eq!(round(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn a_tiny_share_is_not_sent_as_zero() {
        let spend = convert(Figures {
            all: 0.0004321,
            scoped: vec![("Fable".into(), 0.0000123)],
        });
        assert_eq!(spend.all, 0.000432);
        assert!(spend.scoped[0].percent > 0.0);
    }

    const SESSION: &str = "session";

    fn usage_fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../claude-usage/tests/fixtures/spend")
    }

    /// The usage fixtures laid out as a projects dir and a usage dir.
    fn world() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("projects/p");
        let sub = project.join("session/subagents");
        fs::create_dir_all(&sub).unwrap();
        let from = usage_fixtures();
        fs::copy(from.join("session.jsonl"), project.join("session.jsonl")).unwrap();
        for a in ["a1", "a2"] {
            let name = format!("agent-{a}.jsonl");
            fs::copy(from.join("session/subagents").join(&name), sub.join(&name)).unwrap();
        }
        let usage = tmp.path().join("usage");
        fs::create_dir_all(&usage).unwrap();
        // The fixture's scales are small enough to round every figure to 0.
        let mut state: serde_json::Value =
            serde_json::from_slice(&fs::read(from.join("state.json")).unwrap()).unwrap();
        for (key, scale) in [("weekly_all", 5000.0), ("weekly_scoped:Fable", 2500.0)] {
            state["forecasts"][key]["scale"] = scale.into();
        }
        fs::write(usage.join(STATE_FILE), state.to_string()).unwrap();
        (tmp, project.join("session.jsonl"), usage)
    }

    fn target(main: Option<&Path>, agents: &[(&str, Option<&str>)]) -> Target {
        Target {
            session_id: SESSION.into(),
            live: true,
            known: main.map(Path::to_path_buf),
            agents: agents
                .iter()
                .map(|(id, p)| (id.to_string(), p.map(String::from)))
                .collect(),
        }
    }

    /// What the usage crate gives for these files, rounded.
    fn expect(usage: &Path, main: &Path, files: &[&str]) -> Spend {
        let rates = Rates::from_state(&read_state(&usage.join(STATE_FILE)).unwrap()).unwrap();
        let mut tally = Tally::new();
        let paths: Vec<PathBuf> = files
            .iter()
            .map(|f| match *f {
                "main" => main.to_path_buf(),
                a => history::agent_path(main, a).unwrap(),
            })
            .collect();
        for p in [
            main.to_path_buf(),
            history::agent_path(main, "a1").unwrap(),
            history::agent_path(main, "a2").unwrap(),
        ] {
            tally.read(&p).unwrap();
        }
        convert(rates.spend(paths.iter().map(|p| tally.buckets(p).unwrap())))
    }

    #[test]
    fn a_session_with_an_agent_and_a_sub_agent_adds_up() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let t = target(Some(&main), &[("a1", None), ("a2", Some("a1"))]);
        let got = spender.tick(Some(&usage), None, &[t]);
        let SessionSpend {
            session, agents, ..
        } = &got[0];
        let session = session.clone().unwrap();

        assert_eq!(session.own, expect(&usage, &main, &["main"]));
        assert_eq!(session.total, expect(&usage, &main, &["main", "a1", "a2"]));
        assert!(session.total.all > session.own.all);
        let a1 = agents[0].1.clone().unwrap();
        let a2 = agents[1].1.clone().unwrap();
        assert_eq!(a1.own, expect(&usage, &main, &["a1"]));
        assert_eq!(a1.total, expect(&usage, &main, &["a1", "a2"]));
        assert_eq!(a2.own, expect(&usage, &main, &["a2"]));
        assert_eq!(a2.total, a2.own);
        assert_eq!(session.total.scoped.len(), 1);
        assert_eq!(session.total.scoped[0].model, "Fable");
    }

    #[test]
    fn an_agent_the_hub_does_not_know_still_counts_in_the_session_total() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let t = target(Some(&main), &[("a1", None)]);
        let got = spender.tick(Some(&usage), None, &[t]);
        let session = got[0].session.clone().unwrap();
        assert_eq!(session.total, expect(&usage, &main, &["main", "a1", "a2"]));
        let a1 = got[0].agents[0].1.clone().unwrap();
        assert_eq!(a1.total, a1.own);
    }

    #[test]
    fn a_cycle_of_parents_ends_and_missing_figures_are_none() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let t = target(
            Some(&main),
            &[("a1", Some("a2")), ("a2", Some("a1")), ("zz", None)],
        );
        let got = spender.tick(Some(&usage), None, &[t]);
        assert!(got[0].agents[0].1.is_some());
        assert!(got[0].agents[2].1.is_none());

        // No usage dir, no figures at all; a transcript found under the projects dir.
        let projects = main.parent().unwrap().parent().unwrap().to_path_buf();
        let t = target(None, &[("a1", None)]);
        let mut spender = Spender::default();
        let off = spender.tick(None, Some(&projects), std::slice::from_ref(&t));
        assert_eq!(off[0].session, None);
        assert_eq!(off[0].agents, vec![("a1".to_string(), None)]);
        let on = spender.tick(Some(&usage), Some(&projects), &[t]);
        assert!(on[0].session.is_some());
    }

    fn ended(mut t: Target) -> Target {
        t.live = false;
        t
    }

    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-04T10:00:00Z","requestId":"r_late","message":{"id":"m_late","model":"claude-opus-5-5","usage":{"input_tokens":1000000,"output_tokens":0}}}"#;

    fn append_line(main: &Path) {
        let mut f = fs::OpenOptions::new().append(true).open(main).unwrap();
        std::io::Write::write_all(&mut f, format!("{LINE}\n").as_bytes()).unwrap();
    }

    fn own_all(spender: &mut Spender, now: Instant, usage: &Path, t: &Target) -> f64 {
        spender.tick_at(now, Some(usage), None, std::slice::from_ref(t))[0]
            .session
            .clone()
            .unwrap()
            .own
            .all
    }

    #[test]
    fn an_ended_session_still_counts_a_line_written_soon_after() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let t = ended(target(Some(&main), &[]));
        let t0 = Instant::now();
        let before = own_all(&mut spender, t0, &usage, &t);
        append_line(&main);
        let after = own_all(&mut spender, t0 + Duration::from_secs(10), &usage, &t);
        assert!(after > before + 1000.0, "{before} {after}");
    }

    #[test]
    fn an_ended_session_settles_after_the_settle_time() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let t = ended(target(Some(&main), &[]));
        let t0 = Instant::now();
        let before = own_all(&mut spender, t0, &usage, &t);
        let at_settle = own_all(&mut spender, t0 + SETTLE, &usage, &t);
        assert_eq!(at_settle, before);
        append_line(&main);
        let later = own_all(
            &mut spender,
            t0 + SETTLE + Duration::from_secs(10),
            &usage,
            &t,
        );
        assert_eq!(later, before);
    }

    #[test]
    fn a_session_that_is_live_again_is_read_again() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let gone = ended(target(Some(&main), &[]));
        let t0 = Instant::now();
        let before = own_all(&mut spender, t0, &usage, &gone);
        let settled = t0 + SETTLE + Duration::from_secs(10);
        own_all(&mut spender, settled, &usage, &gone);
        append_line(&main);
        let live = target(Some(&main), &[]);
        let after = own_all(
            &mut spender,
            settled + Duration::from_secs(10),
            &usage,
            &live,
        );
        assert!(after > before + 1000.0, "{before} {after}");
    }

    #[test]
    fn appended_lines_change_the_figures_and_removed_sessions_are_dropped() {
        let (_tmp, main, usage) = world();
        let mut spender = Spender::default();
        let t = target(Some(&main), &[]);
        let before = spender.tick(Some(&usage), None, std::slice::from_ref(&t))[0]
            .session
            .clone()
            .unwrap();
        let line = r#"{"type":"assistant","timestamp":"2026-12-04T10:00:00Z","requestId":"r_new","message":{"id":"m_new","model":"claude-opus-5-5","usage":{"input_tokens":1000000,"output_tokens":0}}}"#;
        let mut f = fs::OpenOptions::new().append(true).open(&main).unwrap();
        std::io::Write::write_all(&mut f, format!("{line}\n").as_bytes()).unwrap();
        let after = spender.tick(Some(&usage), None, std::slice::from_ref(&t))[0]
            .session
            .clone()
            .unwrap();
        // 1M opus input tokens at $4 per million, times the all-models scale of 5000, to three figures.
        assert!((after.own.all - before.own.all - 20_000.0).abs() < 100.0);

        spender.tick(Some(&usage), None, &[]);
        assert!(spender.sessions.is_empty());
    }
}
