//! `claude-usage mcp`: an MCP server over stdio for Claude Code sessions.
//!
//! It reads what the daemon writes, `state.json` and `usage.db` (opened read-only, again on each
//! call), and Claude Code's transcripts for the agents active now, and never calls the usage
//! endpoint. Each tool returns one JSON object as text.
//! [`Usage`] holds the tools' logic, so it can be called without a transport; [`UsageServer`]
//! puts it behind the protocol.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, Unit};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::advice;
use crate::api::{Limit, LimitKind};
use crate::daemon::{self, LimitForecast, STATE_FILE, State};
use crate::jsonl::{Counts, ProjectBucket};
use crate::predict::{LIST_CACHE_READ, Scope, WEEK, Weights};
use crate::store::{DB_FILE, Store};

/// Readings returned by `usage_history` at most.
pub const MAX_POINTS: usize = 200;
const SESSION: SignedDuration = SignedDuration::from_hours(5);
const UNKNOWN_PROJECT: &str = "(unknown)";

/// The tools' logic over one state dir.
#[derive(Debug, Clone)]
pub struct Usage {
    state_dir: PathBuf,
    projects: Option<PathBuf>,
    tz: TimeZone,
    now: Option<Timestamp>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct HistoryParams {
    /// The limit: `weekly_all` (the default), `weekly_scoped:<model>` such as
    /// `weekly_scoped:Fable`, or `session`.
    pub limit: Option<String>,
    /// RFC 3339 start; defaults to the start of the limit's current window.
    pub from: Option<String>,
    /// RFC 3339 end; defaults to now.
    pub to: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ModelParams {
    /// RFC 3339 start; defaults to the start of the current weekly window.
    pub from: Option<String>,
    /// RFC 3339 end; defaults to now.
    pub to: Option<String>,
    /// Also break the usage down per local day (default true).
    pub per_day: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ProjectParams {
    /// RFC 3339 start; defaults to the start of the current weekly window.
    pub from: Option<String>,
    /// RFC 3339 end; defaults to now.
    pub to: Option<String>,
    /// Only this project: its full path (the git root, e.g. `/home/me/repos/app`) or its last
    /// path component (`app`).
    pub project: Option<String>,
    /// Also break each project's usage down per local day (default false).
    pub per_day: Option<bool>,
}

type ToolResult = Result<Value, String>;

impl Usage {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            projects: None,
            tz: TimeZone::system(),
            now: None,
        }
    }

    /// Counts the active agents from the transcripts under `dir`.
    pub fn with_projects(mut self, dir: PathBuf) -> Self {
        self.projects = Some(dir);
        self
    }

    /// Local times in `tz` instead of the system's.
    pub fn with_time_zone(mut self, tz: TimeZone) -> Self {
        self.tz = tz;
        self
    }

    /// Answers as of `now` instead of the clock.
    pub fn at(mut self, now: Timestamp) -> Self {
        self.now = Some(now);
        self
    }

    fn now(&self) -> Timestamp {
        self.now.unwrap_or_else(Timestamp::now)
    }

    fn state(&self) -> Result<State, String> {
        let path = self.state_dir.join(STATE_FILE);
        if !path.exists() {
            return Err(format!(
                "no {}: the claude-usage daemon hasn't written its state there yet (is it \
                 running with this state dir?)",
                path.display()
            ));
        }
        daemon::read_state(&path).map_err(|e| format!("{e:#}"))
    }

    fn store(&self) -> Result<Store, String> {
        let path = self.state_dir.join(DB_FILE);
        if !path.exists() {
            return Err(format!(
                "no {}: the claude-usage daemon hasn't created its database there yet",
                path.display()
            ));
        }
        Store::open_read_only(&path).map_err(|e| format!("{e:#}"))
    }

    /// `usage_now`.
    pub fn now_report(&self) -> ToolResult {
        let state = self.state()?;
        let now = self.now();
        let mut out = Map::new();
        out.insert("now".into(), json!(fmt_time(now)));
        out.insert("status".into(), json!(state.status));
        out.insert("message".into(), json!(state.message));
        self.put_time(&mut out, "fetched_at", state.fetched_at);
        out.insert(
            "reading_age_seconds".into(),
            json!(state.fetched_at.map(|t| now.duration_since(t).as_secs())),
        );
        self.put_time(&mut out, "last_attempt_at", Some(state.last_attempt_at));
        self.put_time(&mut out, "next_poll_at", Some(state.next_poll_at));
        if let Some(sh) = &state.shared {
            out.insert("reading_from_host".into(), json!(sh.snapshot_from));
        }
        out.insert("advice".into(), self.advice(&state, now));
        let limits: Vec<Value> = state
            .snapshot
            .iter()
            .flat_map(|s| &s.limits)
            .map(|l| self.limit_now(&state, l))
            .collect();
        out.insert("limits".into(), Value::Array(limits));
        out.insert(
            "notes".into(),
            json!(
                "Percentages are of each limit. `percent` is the API's last reading, a \
                 whole number rounded up: 15 means between 14 and 15. `current` estimates where in \
                 that percent the usage is, from the usage logged since the reading last went up. \
                 `elsewhere` is the part of this \
                 window the logged Claude Code tokens don't explain (claude.ai, the desktop app, \
                 machines that don't share). The pace is over the last two hours."
            ),
        );
        Ok(Value::Object(out))
    }

    /// The answer for leads on `weekly_all`, the agents active now and how many more fit.
    fn advice(&self, state: &State, now: Timestamp) -> Value {
        let advice = advice::advise(state, now, &self.tz);
        let active = match &self.projects {
            Some(dir) => advice::active_agents(dir, now)
                .map_err(|e| format!("{} can't be read: {e}", dir.display())),
            None => Err("there is no transcripts dir".into()),
        };
        let fit = match (&advice, &active) {
            (Ok(a), Ok(active)) => a.more_agents(now, active.total()),
            _ => None,
        };
        let (answer, why) = match advice {
            Ok(a) => (Some(a.answer), a.why),
            Err(why) => (None, why),
        };
        let (active, note) = match active {
            Ok(a) => (
                json!({"total": a.total(), "sessions": a.sessions, "subagents": a.subagents}),
                "`active_agents` had a response in the last 10 minutes on this machine; those on \
                 other machines aren't counted."
                    .to_string(),
            ),
            Err(e) => (
                Value::Null,
                format!("The active agents can't be counted: {e}."),
            ),
        };
        json!({
            "limit": "weekly_all",
            "answer": answer,
            "why": why,
            "active_agents": active,
            "more_agents_fit": fit,
            "notes": format!(
                "{note} `more_agents_fit`, given only with `spend`, is how many more could be \
                 active without a pause until the reset, at {}% of the week an hour each.",
                advice::AGENT_HOUR
            ),
        })
    }

    fn limit_now(&self, state: &State, l: &Limit) -> Value {
        let key = daemon::limit_key(l);
        let mut m = Map::new();
        m.insert("key".into(), json!(key));
        m.insert("label".into(), json!(l.label));
        m.insert("percent".into(), json!(l.percent));
        self.put_time(&mut m, "resets_at", l.resets_at);
        let resets = state.resets.get(&key).cloned().unwrap_or_default();
        m.insert("resets_used_this_window".into(), json!(resets.len()));
        if !resets.is_empty() {
            m.insert("resets".into(), json!(resets));
        }
        match state.forecasts.get(&key).cloned().flatten() {
            Some(LimitForecast::Blocked { until }) => {
                m.insert("blocked".into(), json!(true));
                self.put_time(&mut m, "blocked_until", Some(until));
            }
            Some(LimitForecast::Projected {
                current,
                expected_at_reset,
                spread,
                residuals,
                crosses_at,
                upper_crosses_at,
                daily_budget,
                method,
                intensity,
                unattributed,
                elsewhere,
                excluded,
                excluded_until,
                pace_per_hour,
                pace_crosses_at,
                ..
            }) => {
                m.insert("blocked".into(), json!(false));
                m.insert("current".into(), json!(round(current)));
                m.insert("expected_at_reset".into(), json!(round(expected_at_reset)));
                m.insert("spread".into(), json!(round(spread)));
                m.insert(
                    "expected_range".into(),
                    json!([
                        round(expected_at_reset - spread),
                        round(expected_at_reset + spread)
                    ]),
                );
                m.insert("spread_from_past_windows".into(), json!(residuals));
                self.put_time(&mut m, "reaches_100_at", crosses_at);
                self.put_time(&mut m, "reaches_100_at_upper", upper_crosses_at);
                m.insert("pace_per_hour".into(), json!(pace_per_hour.map(round)));
                self.put_time(&mut m, "pace_reaches_100_at", pace_crosses_at);
                m.insert("daily_budget".into(), json!(round(daily_budget)));
                m.insert("elsewhere".into(), json!(round(elsewhere)));
                m.insert(
                    "elsewhere_share_of_current".into(),
                    json!((current > 0.0).then(|| round(elsewhere / current))),
                );
                m.insert("unattributed".into(), json!(round(unattributed)));
                m.insert("method".into(), json!(method));
                m.insert("intensity".into(), json!(round(intensity)));
                if !excluded.is_empty() {
                    m.insert("excluded_models".into(), json!(excluded));
                    self.put_time(&mut m, "excluded_until", excluded_until);
                }
            }
            None => {
                m.insert("blocked".into(), json!(l.percent >= 100.0));
                m.insert("forecast".into(), Value::Null);
            }
        }
        Value::Object(m)
    }

    /// `usage_history`.
    pub fn history(&self, p: HistoryParams) -> ToolResult {
        let state = self.state()?;
        let store = self.store()?;
        let key = p.limit.unwrap_or_else(|| "weekly_all".into());
        let (kind, model) = match key.split_once(':') {
            Some((k, m)) => (k.to_string(), Some(m.to_string())),
            None => (key.clone(), None),
        };
        let known = state.snapshot.as_ref().and_then(|s| {
            s.limits.iter().find(|l| {
                String::from(l.kind.clone()) == kind
                    && match (&l.model, &model) {
                        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                        (None, None) => true,
                        _ => false,
                    }
            })
        });
        let model = known.and_then(|l| l.model.clone()).or(model);
        let kind = LimitKind::from(kind);
        let to = parse_time(p.to.as_deref(), "to")?.unwrap_or(self.now());
        let from = match parse_time(p.from.as_deref(), "from")? {
            Some(t) => t,
            None => known
                .and_then(window_start)
                .unwrap_or_else(|| to - SignedDuration::from_hours(7 * 24)),
        };
        if from > to {
            return Err(format!("from ({from}) is after to ({to})"));
        }
        let readings = store
            .readings(&kind, model.as_deref(), from, to)
            .map_err(|e| format!("{e:#}"))?;
        let points: Vec<Value> = thin(readings.len(), MAX_POINTS)
            .into_iter()
            .map(|i| {
                let r = &readings[i];
                let mut m = Map::new();
                self.put_time(&mut m, "at", Some(r.fetched_at));
                m.insert("percent".into(), json!(r.limit.percent));
                Value::Object(m)
            })
            .collect();
        let mut out = Map::new();
        out.insert("limit".into(), json!(key));
        self.put_time(&mut out, "from", Some(from));
        self.put_time(&mut out, "to", Some(to));
        out.insert("readings".into(), json!(readings.len()));
        out.insert("thinned".into(), json!(points.len() < readings.len()));
        out.insert("points".into(), Value::Array(points));
        Ok(Value::Object(out))
    }

    /// `usage_by_model`.
    pub fn by_model(&self, p: ModelParams) -> ToolResult {
        let state = self.state()?;
        let (from, to) = self.range(&state, p.from.as_deref(), p.to.as_deref())?;
        let buckets = self.buckets(from, to)?;
        let pricing = Pricing::from_state(&state);
        let mut out = self.range_header(&state, &pricing, from, to);
        let rows = pricing.models(buckets.iter());
        out.insert("total".into(), pricing.total(&rows));
        out.insert("models".into(), json!(rows));
        if p.per_day.unwrap_or(true) {
            out.insert("days".into(), self.days(&pricing, &buckets));
        }
        Ok(Value::Object(out))
    }

    /// `usage_by_project`.
    pub fn by_project(&self, p: ProjectParams) -> ToolResult {
        let state = self.state()?;
        let (from, to) = self.range(&state, p.from.as_deref(), p.to.as_deref())?;
        let buckets = self.buckets(from, to)?;
        let pricing = Pricing::from_state(&state);
        let mut groups: BTreeMap<Option<String>, Vec<ProjectBucket>> = BTreeMap::new();
        for b in buckets {
            groups.entry(b.project.clone()).or_default().push(b);
        }
        if let Some(wanted) = &p.project {
            let wanted = wanted.trim_end_matches('/');
            let matches = |path: &str| path == wanted || last_component(path) == wanted;
            let found: Vec<Option<String>> = groups
                .keys()
                .filter(|k| k.as_deref().is_some_and(matches))
                .cloned()
                .collect();
            if found.is_empty() {
                let known: Vec<&str> = groups.keys().flatten().map(String::as_str).collect();
                return Err(format!(
                    "no usage from a project matching {wanted:?} in this range; projects with \
                     usage: {}",
                    if known.is_empty() {
                        "none".to_string()
                    } else {
                        known.join(", ")
                    }
                ));
            }
            groups.retain(|k, _| found.contains(k));
        }
        let per_day = p.per_day.unwrap_or(false);
        let mut projects: Vec<(f64, u64, Value)> = groups
            .iter()
            .map(|(project, buckets)| {
                let rows = pricing.models(buckets.iter());
                let mut m = Map::new();
                m.insert("project".into(), json!(project));
                m.insert(
                    "name".into(),
                    json!(project.as_deref().map_or(UNKNOWN_PROJECT, last_component)),
                );
                let total = pricing.total(&rows);
                let percent = total["percent"].as_f64().unwrap_or(0.0);
                let tokens = total["tokens"].as_u64().unwrap_or(0);
                m.insert("percent".into(), total["percent"].clone());
                m.insert("tokens".into(), json!(tokens));
                m.insert("list_usd".into(), total["list_usd"].clone());
                m.insert("models".into(), json!(rows));
                if per_day {
                    m.insert("days".into(), self.days(&pricing, buckets));
                }
                (percent, tokens, Value::Object(m))
            })
            .collect();
        projects.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut out = self.range_header(&state, &pricing, from, to);
        let all = pricing.models(groups.values().flatten());
        out.insert("total".into(), pricing.total(&all));
        out.insert(
            "projects".into(),
            Value::Array(projects.into_iter().map(|(_, _, v)| v).collect()),
        );
        Ok(Value::Object(out))
    }

    fn buckets(&self, from: Timestamp, to: Timestamp) -> Result<Vec<ProjectBucket>, String> {
        self.store()?
            .project_buckets(from, to)
            .map_err(|e| format!("{e:#}"))
    }

    /// `[from, to)` from the parameters, defaulting to the current weekly window up to now.
    fn range(
        &self,
        state: &State,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<(Timestamp, Timestamp), String> {
        let to = parse_time(to, "to")?.unwrap_or(self.now());
        let from = match parse_time(from, "from")? {
            Some(t) => t,
            None => weekly_window_start(state).unwrap_or(to - WEEK),
        };
        if from > to {
            return Err(format!("from ({from}) is after to ({to})"));
        }
        Ok((from, to))
    }

    fn range_header(
        &self,
        state: &State,
        pricing: &Pricing,
        from: Timestamp,
        to: Timestamp,
    ) -> Map<String, Value> {
        let mut out = Map::new();
        self.put_time(&mut out, "from", Some(from));
        self.put_time(&mut out, "to", Some(to));
        out.insert("scale_percent_per_usd".into(), json!(pricing.usd_scale));
        out.insert(
            "cache_read_weight".into(),
            json!(pricing.weights.kinds.cache_read),
        );
        out.insert("model_factors".into(), json!(state.factors));
        let elsewhere = match state.forecasts.get("weekly_all") {
            Some(Some(LimitForecast::Projected { elsewhere, .. })) => Some(round(*elsewhere)),
            _ => None,
        };
        out.insert("weekly_all_elsewhere".into(), json!(elsewhere));
        let mut notes = vec![
            "`percent` estimates the share of `weekly_all`: each model's tokens at list price \
             but for cache reads, which count at `cache_read_weight` of the input price, times its \
             fitted factor, times the fitted scale. `list_usd` has cache reads at list price, and \
             `scale_percent_per_usd` is the average percent per such dollar over the last week, \
             before the model factors. It covers the Claude Code logs of this machine and the \
             machines sharing with it; `weekly_all_elsewhere` is this window's usage outside them."
                .to_string(),
        ];
        if pricing.scale.is_none() {
            notes.push("No scale has been fitted yet, so `percent` is null.".into());
        }
        if state
            .resets
            .get("weekly_all")
            .is_some_and(|r| !r.is_empty())
        {
            notes.push(
                "A limit reset in this window gave usage back; tokens from before it are still \
                 counted here."
                    .into(),
            );
        }
        self.put_time(
            &mut out,
            "tokens_through",
            state.ingest.as_ref().and_then(|i| i.usage_through),
        );
        out.insert("notes".into(), json!(notes));
        out
    }

    /// Per local day, oldest first.
    fn days(&self, pricing: &Pricing, buckets: &[ProjectBucket]) -> Value {
        let mut days: BTreeMap<Date, Vec<&ProjectBucket>> = BTreeMap::new();
        for b in buckets {
            days.entry(b.minute.to_zoned(self.tz.clone()).date())
                .or_default()
                .push(b);
        }
        Value::Array(
            days.into_iter()
                .map(|(date, bs)| {
                    let rows = pricing.models(bs.into_iter());
                    let total = pricing.total(&rows);
                    json!({
                        "date": date.to_string(),
                        "percent": total["percent"],
                        "tokens": total["tokens"],
                        "models": rows,
                    })
                })
                .collect(),
        )
    }

    /// Inserts `key` (RFC 3339) and `<key>_local`, both rounded to the second.
    fn put_time(&self, m: &mut Map<String, Value>, key: &str, t: Option<Timestamp>) {
        let t = t.map(|t| t.round(Unit::Second).unwrap_or(t));
        m.insert(key.into(), json!(t.map(|t| t.to_string())));
        m.insert(
            format!("{key}_local"),
            json!(t.map(|t| {
                t.to_zoned(self.tz.clone())
                    .strftime("%a %Y-%m-%d %H:%M %Z")
                    .to_string()
            })),
        );
    }
}

/// How tokens are turned into percent of `weekly_all`, and into dollars.
pub(crate) struct Pricing {
    /// What `scale` and [`limit_scale`](Self::limit_scale) multiply.
    pub(crate) weights: Weights,
    /// List prices, without factors.
    pub(crate) list: Weights,
    pub(crate) scale: Option<f64>,
    /// Percent per dollar at list price, for display.
    usd_scale: Option<f64>,
}

impl Pricing {
    pub(crate) fn from_state(state: &State) -> Self {
        let list = Weights::list();
        // Each state's scales go with the weight it was fitted with, whichever daemon wrote it.
        let mut weights = list
            .clone()
            .with_cache_read(state.cache_read_weight.unwrap_or(LIST_CACHE_READ));
        weights.factors = state
            .factors
            .iter()
            .map(|(m, f)| (Scope::Model(m.clone()), *f))
            .collect();
        let forecast = state.forecasts.get("weekly_all").and_then(Option::as_ref);
        let usd_scale = match forecast {
            Some(LimitForecast::Projected { scale, .. }) => *scale,
            _ => None,
        };
        Self {
            weights,
            list,
            scale: forecast.and_then(|f| Self::limit_scale(state, f)),
            usd_scale,
        }
    }

    /// Percent per unit of [`weights`](Self::weights) for the limit `forecast` is for.
    pub(crate) fn limit_scale(state: &State, forecast: &LimitForecast) -> Option<f64> {
        match forecast {
            LimitForecast::Projected {
                scale, limit_scale, ..
            } => match state.cache_read_weight {
                Some(_) => *limit_scale,
                None => *scale,
            },
            LimitForecast::Blocked { .. } => None,
        }
    }

    /// One row per model, highest percent (or tokens) first.
    fn models<'a>(&self, buckets: impl Iterator<Item = &'a ProjectBucket>) -> Vec<Value> {
        let mut by_model: BTreeMap<&str, (Counts, f64)> = BTreeMap::new();
        for b in buckets {
            let (counts, counted) = by_model.entry(&b.model).or_default();
            counts.add(&b.counts);
            *counted += self.weights.weigh_at(&b.model, &b.counts, b.minute);
        }
        let mut rows: Vec<(f64, Value)> = by_model
            .into_iter()
            .map(|(model, (c, counted))| {
                let weighted = self.weights.weigh(model, &c);
                let percent = self.scale.map(|s| round(counted * s));
                let row = json!({
                    "model": model,
                    "input": c.input,
                    "output": c.output,
                    "cache_write_5m": c.cache_write_5m,
                    "cache_write_1h": c.cache_write_1h,
                    "cache_read": c.cache_read,
                    "tokens": c.total(),
                    "list_usd": round(self.list.weigh(model, &c)),
                    "percent": percent,
                });
                (weighted, row)
            })
            .collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        rows.into_iter().map(|(_, r)| r).collect()
    }

    fn total(&self, rows: &[Value]) -> Value {
        let tokens: u64 = rows.iter().filter_map(|r| r["tokens"].as_u64()).sum();
        let usd: f64 = rows.iter().filter_map(|r| r["list_usd"].as_f64()).sum();
        let percent = self.scale.map(|_| {
            round(
                rows.iter()
                    .filter_map(|r| r["percent"].as_f64())
                    .sum::<f64>(),
            )
        });
        json!({"tokens": tokens, "list_usd": round(usd), "percent": percent})
    }
}

fn window_start(l: &Limit) -> Option<Timestamp> {
    let length = if l.kind == LimitKind::Session {
        SESSION
    } else {
        WEEK
    };
    let start = l.resets_at?.checked_sub(length).ok()?;
    Some(start.round(Unit::Minute).unwrap_or(start))
}

fn weekly_window_start(state: &State) -> Option<Timestamp> {
    state
        .snapshot
        .as_ref()?
        .limits
        .iter()
        .find(|l| l.kind == LimitKind::WeeklyAll)
        .and_then(window_start)
}

fn parse_time(s: Option<&str>, name: &str) -> Result<Option<Timestamp>, String> {
    s.map(|s| {
        s.parse::<Timestamp>()
            .map_err(|e| format!("{name}: {s:?} isn't an RFC 3339 time: {e}"))
    })
    .transpose()
}

fn fmt_time(t: Timestamp) -> String {
    t.round(Unit::Second).unwrap_or(t).to_string()
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn last_component(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}

/// At most `max` indices into `0..n`, evenly spread, first and last kept.
pub fn thin(n: usize, max: usize) -> Vec<usize> {
    if n <= max {
        return (0..n).collect();
    }
    if max < 2 {
        return vec![n - 1; max];
    }
    (0..max).map(|i| i * (n - 1) / (max - 1)).collect()
}

/// The MCP server: [`Usage`] behind four tools.
#[derive(Clone)]
pub struct UsageServer {
    usage: Arc<Usage>,
    tool_router: ToolRouter<Self>,
}

fn reply(result: ToolResult) -> Result<CallToolResult, ErrorData> {
    Ok(match result {
        Ok(v) => CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string_pretty(&v).unwrap_or_else(|e| e.to_string()),
        )]),
        Err(msg) => CallToolResult::error(vec![ContentBlock::text(msg)]),
    })
}

#[tool_router]
impl UsageServer {
    pub fn new(usage: Usage) -> Self {
        Self {
            usage: Arc::new(usage),
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Read `advice` before deciding how many agents to run: `spend`, `normal` \
                       or `hold` on the weekly limit and why, the agents active now and, with `spend`, \
                       how many more fit. Also, per limit (weekly_all, weekly_scoped:<model>, session): \
                       the API's last percent; the forecast at the reset with its spread and \
                       range; when it reaches 100% on the forecast and at the current pace; the \
                       pace in percent per hour; the daily budget that lands at 100% at the \
                       reset; the reset time; whether it is blocked; limit resets used this \
                       window; the share used outside the logged Claude Code sessions \
                       ('elsewhere'); and the reading's age and the daemon's status. Use it for \
                       'when do I run out' and 'how much is left'."
    )]
    pub async fn usage_now(&self) -> Result<CallToolResult, ErrorData> {
        reply(self.usage.now_report())
    }

    #[tool(
        description = "One limit's recorded API readings (percent over time) between two RFC \
                       3339 times, by default over the limit's current window; thinned to at \
                       most 200 points, first and last kept."
    )]
    pub async fn usage_history(
        &self,
        Parameters(p): Parameters<HistoryParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(self.usage.history(p))
    }

    #[tool(
        description = "Claude Code tokens per model and kind (input, output, cache writes, cache \
                       reads), their list price, and the estimated percent of the weekly \
                       all-models limit each used, with the current calibration; for the \
                       current weekly window by default or a given RFC 3339 range, with a \
                       breakdown per local day."
    )]
    pub async fn usage_by_model(
        &self,
        Parameters(p): Parameters<ModelParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(self.usage.by_model(p))
    }

    #[tool(
        description = "Claude Code usage per project (the git repository a session ran in, \
                       worktrees counted with their repo): tokens per model and kind and the \
                       estimated percent of the weekly all-models limit, highest first, for the \
                       current weekly window by default or a given RFC 3339 range. Optionally \
                       one project only (by path or by its last path component, e.g. the \
                       current repo's directory name) and per local day. Use it for 'how much \
                       of my week did this repo use'."
    )]
    pub async fn usage_by_project(
        &self,
        Parameters(p): Parameters<ProjectParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(self.usage.by_project(p))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for UsageServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "claude-usage",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "Claude plan usage as recorded by the claude-usage daemon on this machine: \
                 current limits and forecasts (usage_now), past readings (usage_history), and \
                 usage per model (usage_by_model) and per project (usage_by_project). Times are \
                 RFC 3339 in and out; each time also has a `_local` string for display.",
            )
    }
}

/// Serves the tools over stdin and stdout until the client closes the connection.
pub fn serve(usage: Usage) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let service = UsageServer::new(usage)
            .serve(rmcp::transport::stdio())
            .await?;
        service.waiting().await?;
        anyhow::Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weekly(resets_at: &str) -> Limit {
        Limit {
            kind: LimitKind::WeeklyAll,
            group: None,
            label: "Weekly".into(),
            model: None,
            percent: 10.0,
            resets_at: Some(resets_at.parse().unwrap()),
            severity: None,
            active: true,
        }
    }

    #[test]
    fn the_default_from_is_the_windows_first_minute() {
        let want: Timestamp = "2026-12-02T23:00:00Z".parse().unwrap();
        for reset in ["2026-12-09T23:00:00.155Z", "2026-12-09T22:59:59.747Z"] {
            assert_eq!(window_start(&weekly(reset)), Some(want), "{reset}");
        }
    }
}
