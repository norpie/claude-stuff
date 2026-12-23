use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use claude_usage::api::{Credentials, parse_snapshot};
use claude_usage::daemon::{self, LimitForecast, Poller};
use claude_usage::mcp::{
    HistoryParams, MAX_POINTS, ModelParams, ProjectParams, Usage, UsageServer, thin,
};
use claude_usage::store::Store;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/usage-2026-11-29.json");
const SCALE: f64 = 0.5;
/// The state's scale per dollar at list price, for display and for readers that know no other.
const LIST_SCALE: f64 = 0.4;

fn now() -> Timestamp {
    "2026-11-29T19:13:45Z".parse().unwrap()
}

fn line(ts: &str, id: &str, model: &str, output: u64, cwd: Option<&Path>) -> String {
    let cwd = cwd.map_or(String::new(), |c| format!(r#","cwd":"{}""#, c.display()));
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","requestId":"req_{id}"{cwd},"message":{{"id":"msg_{id}","model":"{model}","usage":{{"input_tokens":0,"output_tokens":{output}}}}}}}"#
    ) + "\n"
}

struct World {
    _tmp: tempfile::TempDir,
    state_dir: PathBuf,
    app: String,
    lib: String,
}

/// A state dir as the daemon leaves it: 300 stored readings of `weekly_all` (0% to 29.9%, every
/// ten minutes from 2026-11-26), one poll at [`now`] that ingested the logs, and the state's scale
/// and Fable factor set to round numbers.
///
/// At list price with output tokens only (5 × the input price per million) and the scale 0.5:
/// `app` used 1M Opus output on the 28th and 0.5M on the 29th (from a worktree): $30, 15%; `lib`
/// 0.1M Fable output on the 29th: $4, ×2 for the factor, 4%; 0.2M Opus without `cwd`: $4, 2%.
fn world() -> World {
    world_with("")
}

/// [`world`] with `extra` lines in its log.
fn world_with(extra: &str) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let app = root.join("repos/app");
    let lib = root.join("repos/lib");
    for repo in [&app, &lib] {
        fs::create_dir_all(repo.join(".git")).unwrap();
    }
    fs::create_dir_all(app.join("src")).unwrap();
    let logs = root.join("projects/p");
    fs::create_dir_all(&logs).unwrap();
    let opus = "claude-opus-5-5";
    fs::write(
        logs.join("s.jsonl"),
        [
            line(
                "2026-11-28T10:00:00Z",
                "a1",
                opus,
                1_000_000,
                Some(&app.join("src")),
            ),
            line(
                "2026-11-29T10:00:00Z",
                "a2",
                opus,
                500_000,
                Some(&app.join(".claude/worktrees/w/x")),
            ),
            line(
                "2026-11-29T11:00:00Z",
                "l1",
                "claude-fable-5-2",
                100_000,
                Some(&lib),
            ),
            line("2026-11-29T12:00:00Z", "u1", opus, 200_000, None),
            extra.to_string(),
        ]
        .concat(),
    )
    .unwrap();

    let state_dir = root.join("state");
    fs::create_dir_all(&state_dir).unwrap();
    let mut store = Store::open(&state_dir.join("usage.db")).unwrap();
    let start: Timestamp = "2026-11-26T00:00:00Z".parse().unwrap();
    for i in 0..300 {
        let at = start + SignedDuration::from_mins(10 * i);
        let mut s = parse_snapshot(FIXTURE, at).unwrap();
        s.limits[0].percent = i as f64 / 10.0;
        store.insert(&s).unwrap();
    }
    let mut poller = Poller::new(
        store,
        state_dir.join("state.json"),
        Duration::from_secs(300),
        Duration::from_secs(1800),
    )
    .unwrap()
    .with_projects(root.join("projects"))
    .unwrap();
    let credentials = Credentials::new("t".into(), now() + SignedDuration::from_hours(8));
    poller
        .poll(now(), Ok(credentials), |_| {
            Ok(parse_snapshot(FIXTURE, now()).unwrap())
        })
        .unwrap();

    let path = state_dir.join("state.json");
    let mut state = daemon::read_state(&path).unwrap();
    match state.forecasts.get_mut("weekly_all") {
        Some(Some(LimitForecast::Projected {
            scale, limit_scale, ..
        })) => (*scale, *limit_scale) = (Some(LIST_SCALE), Some(SCALE)),
        other => panic!("no projection for weekly_all: {other:?}"),
    }
    state.factors = [("fable".to_string(), 2.0)].into();
    daemon::write_state(&path, &state).unwrap();
    let s = |p: &Path| p.to_str().unwrap().to_string();
    World {
        _tmp: tmp,
        state_dir,
        app: s(&app),
        lib: s(&lib),
    }
}

fn server(w: &World) -> UsageServer {
    UsageServer::new(usage(&w.state_dir))
}

fn usage(dir: &Path) -> Usage {
    Usage::new(dir.to_path_buf())
        .with_time_zone(TimeZone::UTC)
        .at(now() + SignedDuration::from_secs(90))
}

fn text(r: &CallToolResult) -> &str {
    r.content[0].as_text().expect("a text block").text.as_str()
}

fn ok(r: CallToolResult) -> Value {
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    serde_json::from_str(text(&r)).unwrap()
}

fn error(r: CallToolResult) -> String {
    assert_eq!(r.is_error, Some(true), "{}", text(&r));
    text(&r).to_string()
}

fn close(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < 1e-6)
}

#[tokio::test]
async fn usage_now_gives_each_limit_its_forecast_and_the_readings_age() {
    let w = world();
    let v = ok(server(&w).usage_now().await.unwrap());
    assert_eq!(v["status"], "ok");
    assert_eq!(v["fetched_at"], "2026-11-29T19:13:45Z");
    assert_eq!(v["fetched_at_local"], "Sun 2026-11-29 19:13 UTC");
    assert_eq!(v["reading_age_seconds"], 90);
    let limits = v["limits"].as_array().unwrap();
    assert_eq!(limits.len(), 2);

    let all = &limits[0];
    assert_eq!(all["key"], "weekly_all");
    assert_eq!(all["percent"], 77.0);
    assert_eq!(all["blocked"], false);
    assert_eq!(all["resets_at"], "2026-12-02T23:00:00Z");
    assert_eq!(all["resets_used_this_window"], 0);
    for key in [
        "current",
        "expected_at_reset",
        "spread",
        "daily_budget",
        "elsewhere",
        "pace_per_hour",
    ] {
        assert!(all[key].is_number(), "{key}: {}", all[key]);
    }
    let (e, s) = (
        all["expected_at_reset"].as_f64().unwrap(),
        all["spread"].as_f64().unwrap(),
    );
    let low = all["expected_range"][0].as_f64().unwrap();
    let high = all["expected_range"][1].as_f64().unwrap();
    let current = all["current"].as_f64().unwrap();
    assert!((low - (e - s).max(current)).abs() < 0.002 && (high - (e + s)).abs() < 0.002);
    assert!(all.get("reaches_100_at").is_some() && all.get("reaches_100_at_local").is_some());

    let fable = &limits[1];
    assert_eq!(fable["key"], "weekly_scoped:Fable");
    assert_eq!(fable["blocked"], true);
    assert_eq!(fable["blocked_until"], "2026-12-02T23:00:00Z");
}

#[tokio::test]
async fn the_expected_range_does_not_go_under_the_current_percent() {
    let w = world();
    let path = w.state_dir.join("state.json");
    let mut state = daemon::read_state(&path).unwrap();
    match state.forecasts.get_mut("weekly_all") {
        Some(Some(LimitForecast::Projected { spread, .. })) => *spread = 1000.0,
        other => panic!("no projection for weekly_all: {other:?}"),
    }
    daemon::write_state(&path, &state).unwrap();
    let v = ok(server(&w).usage_now().await.unwrap());
    let all = &v["limits"][0];
    assert_eq!(all["expected_range"][0], all["current"]);
}

#[tokio::test]
async fn usage_now_advises_leads_and_counts_this_machines_agents() {
    let w = world();
    let at = now() + SignedDuration::from_secs(90);
    let projects = w.state_dir.parent().unwrap().join("active");
    let agents = projects.join("p/s/subagents");
    fs::create_dir_all(&agents).unwrap();
    let recent = line(&at.to_string(), "r", "claude-opus-5-5", 1, None);
    fs::write(projects.join("p/s.jsonl"), &recent).unwrap();
    fs::write(agents.join("agent-a.jsonl"), &recent).unwrap();

    let srv = UsageServer::new(usage(&w.state_dir).with_projects(projects));
    let a = ok(srv.usage_now().await.unwrap())["advice"].take();
    assert_eq!(a["limit"], "weekly_all");
    assert!(
        ["normal", "hold"].contains(&a["answer"].as_str().unwrap()),
        "{a}"
    );
    assert!(
        a["why"]
            .as_str()
            .unwrap()
            .contains("The weekly limit is at")
    );
    assert_eq!(a["active_agents"]["total"], 2);
    assert_eq!(a["active_agents"]["sessions"], 1);
    assert_eq!(a["active_agents"]["subagents"], 1);
    assert!(a["more_agents_fit"].is_null());
    assert!(a["notes"].as_str().unwrap().contains("on this machine"));

    // Without transcripts the answer stands, and the fit is left out.
    let a = ok(server(&w).usage_now().await.unwrap())["advice"].take();
    assert!(a["answer"].is_string());
    assert!(a["active_agents"].is_null() && a["more_agents_fit"].is_null());
    assert!(a["notes"].as_str().unwrap().contains("can't be counted"));

    let late = usage(&w.state_dir).at(now() + SignedDuration::from_hours(1));
    let a = ok(UsageServer::new(late).usage_now().await.unwrap())["advice"].take();
    assert!(a["answer"].is_null());
    assert!(
        a["why"]
            .as_str()
            .unwrap()
            .contains("stale, from 60 minutes ago")
    );
}

#[tokio::test]
async fn usage_history_thins_the_window_to_at_most_200_points() {
    let w = world();
    let srv = server(&w);
    let v = ok(srv
        .usage_history(Parameters(HistoryParams::default()))
        .await
        .unwrap());
    assert_eq!(v["limit"], "weekly_all");
    assert_eq!(v["from"], "2026-11-25T23:00:00Z");
    assert_eq!(v["readings"], 301);
    assert_eq!(v["thinned"], true);
    let points = v["points"].as_array().unwrap();
    assert_eq!(points.len(), MAX_POINTS);
    assert_eq!(points[0]["at"], "2026-11-26T00:00:00Z");
    assert_eq!(points[0]["percent"], 0.0);
    assert_eq!(points[MAX_POINTS - 1]["at"], "2026-11-29T19:13:45Z");
    assert_eq!(points[MAX_POINTS - 1]["percent"], 77.0);
    let times: Vec<&str> = points.iter().map(|p| p["at"].as_str().unwrap()).collect();
    assert!(times.windows(2).all(|t| t[0] < t[1]));

    // A range, and the scoped limit by its model in any case.
    let v = ok(srv
        .usage_history(Parameters(HistoryParams {
            limit: None,
            from: Some("2026-11-26T00:00:00Z".into()),
            to: Some("2026-11-26T00:30:00Z".into()),
        }))
        .await
        .unwrap());
    let percents: Vec<f64> = v["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["percent"].as_f64().unwrap())
        .collect();
    assert_eq!(percents, [0.0, 0.1, 0.2, 0.3]);
    let v = ok(srv
        .usage_history(Parameters(HistoryParams {
            limit: Some("weekly_scoped:fable".into()),
            ..HistoryParams::default()
        }))
        .await
        .unwrap());
    assert_eq!(v["readings"], 301);
    assert_eq!(v["points"][0]["percent"], 100.0);

    let err = error(
        srv.usage_history(Parameters(HistoryParams {
            from: Some("yesterday".into()),
            ..HistoryParams::default()
        }))
        .await
        .unwrap(),
    );
    assert!(err.contains("RFC 3339"), "{err}");
}

#[test]
fn thinning_keeps_the_first_and_last_and_spreads_the_rest() {
    assert_eq!(thin(3, 200), [0, 1, 2]);
    assert_eq!(thin(5, 3), [0, 2, 4]);
    let t = thin(2017, 200);
    assert_eq!((t.len(), t[0], t[199]), (200, 0, 2016));
    assert!(t.windows(2).all(|w| w[0] < w[1]));
}

fn model<'a>(rows: &'a Value, name: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|r| r["model"] == name)
        .unwrap_or_else(|| panic!("no {name} in {rows}"))
}

#[tokio::test]
async fn usage_by_model_gives_tokens_and_percent_per_model_and_day() {
    let w = world();
    let v = ok(server(&w)
        .usage_by_model(Parameters(ModelParams::default()))
        .await
        .unwrap());
    assert_eq!(v["scale_percent_per_usd"], LIST_SCALE);
    assert_eq!(v["cache_read_weight"], 0.033);
    assert!(close(&v["total"]["percent"], 21.0), "{}", v["total"]);
    assert_eq!(v["total"]["tokens"], 1_800_000);
    let opus = model(&v["models"], "claude-opus-5-5");
    assert_eq!(opus["output"], 1_700_000);
    assert_eq!(opus["input"], 0);
    assert!(close(&opus["percent"], 17.0));
    assert!(close(&opus["list_usd"], 34.0));
    let fable = model(&v["models"], "claude-fable-5-2");
    assert!(close(&fable["percent"], 4.0));
    assert!(close(&fable["list_usd"], 4.0));
    assert_eq!(v["models"][0]["model"], "claude-opus-5-5");

    let days = v["days"].as_array().unwrap();
    assert_eq!(days.len(), 2);
    assert_eq!(days[0]["date"], "2026-11-28");
    assert!(close(&days[0]["percent"], 10.0));
    assert_eq!(days[1]["date"], "2026-11-29");
    assert!(close(&days[1]["percent"], 11.0));

    // A range that leaves out the 28th, without days.
    let v = ok(server(&w)
        .usage_by_model(Parameters(ModelParams {
            from: Some("2026-11-29T00:00:00Z".into()),
            to: None,
            per_day: Some(false),
        }))
        .await
        .unwrap());
    assert!(close(&v["total"]["percent"], 11.0));
    assert!(v.get("days").is_none());
}

/// 10M cache reads on Opus: $4 at list price, 1.32 units of the limit.
fn cache_reads() -> String {
    r#"{"type":"assistant","timestamp":"2026-11-29T13:00:00Z","requestId":"req_c","message":{"id":"msg_c","model":"claude-opus-5-5","usage":{"input_tokens":0,"output_tokens":0,"cache_read_input_tokens":10000000}}}"#
        .to_string()
        + "\n"
}

#[tokio::test]
async fn cache_reads_count_at_the_states_weight_and_cost_list_price() {
    let w = world_with(&cache_reads());
    let by_model = || async {
        let srv = server(&w);
        let v = srv.usage_by_model(Parameters(ModelParams::default())).await;
        ok(v.unwrap())
    };
    let in_view = || {
        let v = claude_usage::view::load(&w.state_dir, 1, now()).unwrap();
        let models = &v.history.windows.last().unwrap().models;
        models.iter().map(|m| m.value).sum::<f64>()
    };
    let v = by_model().await;
    assert!(close(&v["total"]["percent"], 21.66), "{}", v["total"]);
    assert!(close(&v["total"]["list_usd"], 42.0), "{}", v["total"]);
    assert!((in_view() - 21.66).abs() < 1e-6, "{}", in_view());

    // A state from before the limits' own weight: its one scale goes with list prices.
    let path = w.state_dir.join("state.json");
    let mut old: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("cache_read_weight");
    let forecast = old["forecasts"]["weekly_all"].as_object_mut().unwrap();
    forecast.remove("limit_scale");
    fs::write(&path, old.to_string()).unwrap();
    let v = by_model().await;
    assert_eq!(v["cache_read_weight"], 0.1);
    // ($42 and $4 more for Fable's factor) x 0.4.
    assert!(close(&v["total"]["percent"], 18.4), "{}", v["total"]);
    assert!(close(&v["total"]["list_usd"], 42.0), "{}", v["total"]);
    assert!((in_view() - 18.4).abs() < 1e-6, "{}", in_view());
}

#[tokio::test]
async fn usage_by_project_sorts_by_percent_and_matches_by_path_or_name() {
    let w = world();
    let srv = server(&w);
    let v = ok(srv
        .usage_by_project(Parameters(ProjectParams::default()))
        .await
        .unwrap());
    let projects = v["projects"].as_array().unwrap();
    let got: Vec<(Value, f64)> = projects
        .iter()
        .map(|p| (p["project"].clone(), p["percent"].as_f64().unwrap()))
        .collect();
    assert_eq!(
        got,
        [
            (Value::from(w.app.clone()), 15.0),
            (Value::from(w.lib.clone()), 4.0),
            (Value::Null, 2.0)
        ]
    );
    assert_eq!(projects[0]["name"], "app");
    assert_eq!(projects[2]["name"], "(unknown)");
    assert!(close(&v["total"]["percent"], 21.0));
    assert!(projects[0].get("days").is_none());

    for wanted in ["app", w.app.as_str()] {
        let v = ok(srv
            .usage_by_project(Parameters(ProjectParams {
                project: Some(wanted.into()),
                per_day: Some(true),
                ..ProjectParams::default()
            }))
            .await
            .unwrap());
        let projects = v["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 1, "{wanted}");
        let app = &projects[0];
        assert_eq!(app["tokens"], 1_500_000);
        let days: Vec<(&str, f64)> = app["days"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["date"].as_str().unwrap(), d["percent"].as_f64().unwrap()))
            .collect();
        assert_eq!(days, [("2026-11-28", 10.0), ("2026-11-29", 5.0)]);
    }

    let err = error(
        srv.usage_by_project(Parameters(ProjectParams {
            project: Some("nothing".into()),
            ..ProjectParams::default()
        }))
        .await
        .unwrap(),
    );
    assert!(err.contains(&w.lib), "{err}");
}

#[tokio::test]
async fn a_missing_state_file_or_database_is_an_error_result() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = UsageServer::new(usage(tmp.path()));
    let err = error(srv.usage_now().await.unwrap());
    assert!(err.contains("state.json"), "{err}");
    let err = error(
        srv.usage_by_project(Parameters(ProjectParams::default()))
            .await
            .unwrap(),
    );
    assert!(err.contains("state.json"), "{err}");

    let w = world();
    fs::remove_file(w.state_dir.join("usage.db")).unwrap();
    let srv = server(&w);
    assert!(ok(srv.usage_now().await.unwrap())["limits"].is_array());
    let err = error(
        srv.usage_by_model(Parameters(ModelParams::default()))
            .await
            .unwrap(),
    );
    assert!(err.contains("usage.db"), "{err}");
    assert!(!w.state_dir.join("usage.db").exists());
}

#[test]
fn the_binary_answers_initialize_tools_list_and_tools_call_over_stdio() {
    let w = world();
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-usage"))
        .args(["mcp", "--state-dir"])
        .arg(&w.state_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |msg: &str, reply: bool| -> Value {
        stdin.write_all(msg.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
        if !reply {
            return Value::Null;
        }
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
    };

    let init = ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        true,
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "claude-usage");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    ask(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        false,
    );

    let list = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, true);
    let tools = list["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "usage_by_model",
            "usage_by_project",
            "usage_history",
            "usage_now"
        ]
    );
    for t in tools {
        assert!(t["description"].as_str().unwrap().len() > 50);
        assert_eq!(t["inputSchema"]["type"], "object");
    }
    let by_project = tools
        .iter()
        .find(|t| t["name"] == "usage_by_project")
        .unwrap();
    assert!(by_project["inputSchema"]["properties"]["project"].is_object());

    let call = ask(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"usage_by_project","arguments":{"project":"lib"}}}"#,
        true,
    );
    assert_ne!(call["result"]["isError"], true, "{call}");
    let body: Value =
        serde_json::from_str(call["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["projects"][0]["project"], w.lib.as_str());

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success(), "{status}");
}
