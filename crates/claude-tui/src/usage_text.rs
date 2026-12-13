//! What the usage screen says: the readings of `claude_usage::view::View` (as the hub sends it
//! in `UsageInfo.view`), the hubs' roles, and the figures of a session's spend and context.
//! The words follow the app's usage page.

use claude_hub::protocol::{ContextInfo, Spend};
pub use claude_hub::protocol::{pct, share_pct};
use claude_transcript::usage::{Role, Shown, UsageEntry};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

/// After this long without a reading the account is called stale: the daemon polls every 5
/// minutes.
pub const STALE_MS: i64 = 15 * 60_000;

/// How a limit stands, from the API's `severity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    Warning,
    Critical,
}

/// One limit as the screen draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitText {
    pub label: String,
    /// The label in a few cells: `5h`, `Week`, the model's name for a scoped weekly.
    pub short: String,
    pub level: Level,
    /// The bar's fill, 0 to 1.
    pub fraction: f64,
    /// `40% → 88%  resets in 3 d 21 h`
    pub figures: String,
    /// What the forecast says, when there is one.
    pub forecast: Option<String>,
    /// Where an even use of the window would stand now, 0 to 1; weekly limits only.
    pub pace: Option<f64>,
    /// What is expected at the reset, 0 to 1; only with a projection.
    pub projected: Option<f64>,
}

/// One account's reading as the screen draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountText {
    pub machine: String,
    /// `Read 3 min ago`, `Read 3 min ago by jupiter` when another machine read it, or
    /// `Stale · 20 min ago`.
    pub read: String,
    pub stale: bool,
    pub limits: Vec<LimitText>,
}

fn time(v: &Value) -> Option<Timestamp> {
    v.as_str()?.parse().ok()
}

fn ms(v: &Value) -> Option<i64> {
    time(v).map(|t| t.as_millisecond())
}

/// `just now`, `5 min ago`, `2 h 5 min ago`, `3 d ago`.
pub fn since(then_ms: i64, now_ms: i64) -> String {
    let m = ((now_ms - then_ms) as f64 / 60_000.0).round() as i64;
    if m < 1 {
        "just now".to_string()
    } else if m < 60 {
        format!("{m} min ago")
    } else if m < 1440 {
        format!("{} h {} min ago", m / 60, m % 60)
    } else {
        format!("{} d ago", m / 1440)
    }
}

/// `3 d 21 h`, `2 h 5 min`, `40 min`.
pub fn until(then_ms: i64, now_ms: i64) -> String {
    let m = (((then_ms - now_ms) as f64 / 60_000.0).round() as i64).max(0);
    let (d, h, mm) = (m / 1440, (m % 1440) / 60, m % 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {mm} min")
    } else {
        format!("{mm} min")
    }
}

fn clock(at_ms: i64, tz: &TimeZone) -> String {
    Timestamp::from_millisecond(at_ms)
        .map(|t| t.to_zoned(tz.clone()).strftime("%H:%M").to_string())
        .unwrap_or_default()
}

/// `Wed 11:43`
fn when(at_ms: i64, tz: &TimeZone) -> String {
    Timestamp::from_millisecond(at_ms)
        .map(|t| t.to_zoned(tz.clone()).strftime("%a %H:%M").to_string())
        .unwrap_or_default()
}

fn level_of(severity: &Value) -> Level {
    match severity.as_str() {
        Some("critical") => Level::Critical,
        Some("warning") => Level::Warning,
        _ => Level::Normal,
    }
}

fn label_of(limit: &Value) -> String {
    match (limit["kind"].as_str(), limit["model"].as_str()) {
        (Some("weekly_all"), _) => "Weekly · all models".to_string(),
        (_, Some(model)) => format!("Weekly · {model}"),
        _ => limit["label"].as_str().unwrap_or("Limit").to_string(),
    }
}

fn short_label_of(limit: &Value) -> String {
    match (limit["kind"].as_str(), limit["model"].as_str()) {
        (Some("session" | "five_hour"), _) => "5h".to_string(),
        (Some("weekly_all"), _) => "Week".to_string(),
        (_, Some(model)) => model.to_string(),
        _ => limit["label"].as_str().unwrap_or("Limit").to_string(),
    }
}

/// The forecast line of a projected limit; none for a blocked one or without a forecast.
fn forecast_line(f: &Value, tz: &TimeZone) -> Option<String> {
    if f["state"] != "projected" {
        return None;
    }
    let expected = f["expected_at_reset"].as_f64()?;
    let mut parts = Vec::new();
    let mut at = format!("expected {} at reset", pct(expected.min(100.0)));
    if let Some(spread) = f["spread"].as_f64() {
        at.push_str(&format!(" ± {spread:.1}"));
    }
    parts.push(at);
    if let Some(t) = ms(&f["crosses_at"]) {
        parts.push(format!("runs out {}", when(t, tz)));
    } else if let Some(t) = ms(&f["upper_crosses_at"]) {
        parts.push(format!("could run out {}", when(t, tz)));
    }
    if let Some(budget) = f["daily_budget"].as_f64() {
        parts.push(format!("budget {} a day", pct(budget)));
    }
    if let Some(t) = ms(&f["pace_crosses_at"]) {
        parts.push(format!("at this pace 100% {}", when(t, tz)));
    }
    Some(parts.join(" · "))
}

const WEEK_MS: f64 = 7.0 * 24.0 * 3_600_000.0;

/// Where a weekly limit would stand if its window were used evenly: the share of the window
/// passed, 0 to 1.
fn even_pace(limit: &Value, forecast: &Value, now_ms: i64) -> Option<f64> {
    if !matches!(limit["kind"].as_str(), Some("weekly_all" | "weekly_scoped")) {
        return None;
    }
    let resets = ms(&forecast["resets_at"])
        .or_else(|| ms(&forecast["until"]))
        .or_else(|| ms(&limit["resets_at"]))?;
    let left = (resets - now_ms) as f64;
    Some((1.0 - left / WEEK_MS).clamp(0.0, 1.0))
}

fn limit_text(
    limit: &Value,
    forecast: &Value,
    excluded: &[String],
    now_ms: i64,
    generated_ms: i64,
    tz: &TimeZone,
) -> LimitText {
    let projected = forecast["state"] == "projected";
    let current = if projected {
        forecast["current"].as_f64()
    } else {
        None
    }
    .or_else(|| limit["percent"].as_f64())
    .unwrap_or(0.0);
    let mut figures = pct(current);
    if projected && let Some(e) = forecast["expected_at_reset"].as_f64() {
        figures.push_str(&format!(" → {}", pct(e.min(100.0))));
    }
    if forecast["state"] == "blocked"
        && let Some(t) = ms(&forecast["until"])
    {
        figures.push_str(&format!("  blocked until {}", clock(t, tz)));
    } else if let Some(t) = ms(&forecast["resets_at"]).or_else(|| ms(&limit["resets_at"])) {
        figures.push_str(&format!("  resets in {}", until(t, now_ms)));
    }
    let mut label = label_of(limit);
    if limit["kind"] != "weekly_all"
        && limit["model"]
            .as_str()
            .is_some_and(|m| excluded.contains(&m.to_lowercase()))
    {
        label.push_str(" · left out of the forecast above");
    }
    let pace = even_pace(limit, forecast, generated_ms);
    if let Some(p) = pace {
        figures.push_str(&format!("  even pace {}", pct(p * 100.0)));
    }
    LimitText {
        label,
        short: short_label_of(limit),
        level: level_of(&limit["severity"]),
        fraction: (current / 100.0).clamp(0.0, 1.0),
        figures,
        forecast: forecast_line(forecast, tz),
        pace,
        projected: forecast["expected_at_reset"]
            .as_f64()
            .filter(|_| projected)
            .map(|e| (e / 100.0).clamp(0.0, 1.0)),
    }
}

/// The rows of the pace card: now, at this pace, expected, headroom, elsewhere and the method;
/// none without a projection.
pub fn pace_facts(forecast: &Value, tz: &TimeZone) -> Option<Vec<(String, String)>> {
    if forecast["state"] != "projected" {
        return None;
    }
    let crossing = |v: &Value| match ms(v) {
        Some(t) => format!("100% {}", when(t, tz)),
        None => "stays under".to_string(),
    };
    let expected = forecast["expected_at_reset"].as_f64().unwrap_or(0.0);
    let row = |k: &str, v: String| (k.to_string(), v);
    Some(vec![
        row(
            "Now",
            format!(
                "{}/h",
                pct(forecast["pace_per_hour"].as_f64().unwrap_or(0.0))
            ),
        ),
        row("At this pace", crossing(&forecast["pace_crosses_at"])),
        row("Expected", crossing(&forecast["crosses_at"])),
        row("Headroom", pct((100.0 - expected).max(0.0))),
        row(
            "Elsewhere",
            pct(forecast["elsewhere"].as_f64().unwrap_or(0.0)),
        ),
        row(
            "Method",
            format!(
                "{}, {} wk",
                forecast["method"].as_str().unwrap_or(""),
                forecast["profile_windows"].as_i64().unwrap_or(0)
            ),
        ),
    ])
}

/// A window's top five projects with at least 0.05%, as `(name, percent)`.
pub fn project_rows(window: &Value) -> Vec<(String, f64)> {
    window["projects"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|p| Some((p["name"].as_str()?, p["value"].as_f64()?)))
                .filter(|(_, v)| *v >= 0.05)
                .take(5)
                .map(|(name, v)| {
                    let name = if name == "(unknown)" {
                        "Before projects were recorded"
                    } else {
                        name
                    };
                    (name.to_string(), v)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// An account's limits and when it was read, from a shown reading.
pub fn account(shown: &Shown, now_ms: i64, tz: &TimeZone) -> AccountText {
    let state = &shown.view["state"];
    let fetched = ms(&state["fetched_at"]);
    let status = state["status"].as_str().unwrap_or("ok");
    let old = fetched.is_none_or(|f| now_ms - f > STALE_MS);
    // The line already starts with the shown machine, so only another reader is named.
    let by = state["shared"]["snapshot_from"]
        .as_str()
        .filter(|by| *by != shown.machine)
        .map(|by| format!(" by {by}"))
        .unwrap_or_default();
    let read = match (status, fetched) {
        ("ok", Some(f)) => format!("Read {}{by}", since(f, now_ms)),
        ("ok", None) => "Read".to_string(),
        (s, f) => format!(
            "{}{}",
            if s == "stale" { "Stale" } else { "Error" },
            f.map(|f| format!(" · {}", since(f, now_ms)))
                .unwrap_or_default()
        ),
    };
    let generated_ms = ms(&shown.view["generated_at"]).unwrap_or(now_ms);
    let excluded: Vec<String> = state["forecasts"]["weekly_all"]["excluded"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let limits = state["snapshot"]["limits"]
        .as_array()
        .map(|limits| {
            limits
                .iter()
                .map(|l| {
                    let key = match l["model"].as_str() {
                        Some(m) => format!("{}:{m}", l["kind"].as_str().unwrap_or("")),
                        None => l["kind"].as_str().unwrap_or("").to_string(),
                    };
                    limit_text(
                        l,
                        &state["forecasts"][key.as_str()],
                        &excluded,
                        now_ms,
                        generated_ms,
                        tz,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    AccountText {
        machine: shown.machine.clone(),
        read,
        stale: status != "ok" || old,
        limits,
    }
}

/// What a hub's reading is, in a line. `shown_machines` are the machines of the shown readings.
pub fn role_text(entry: &UsageEntry, shown_machines: &[String], now_ms: i64) -> String {
    let read = entry
        .fetched_ms
        .map(|f| format!("read {}", since(f, now_ms)))
        .unwrap_or_default();
    match entry.role {
        Role::Shown => format!("shown, {read}"),
        Role::Older => {
            let same = entry
                .shown
                .and_then(|i| shown_machines.get(i))
                .map_or("another hub", String::as_str);
            format!("same account as {same}, {read}")
        }
        Role::Ended => format!("an ended week, {read}"),
        Role::Unavailable => format!(
            "unavailable: {}",
            match entry.reason.as_deref() {
                Some("off") => "its hub reads no usage",
                Some("no_daemon") => "no usage daemon",
                Some("read_failed") => "its hub couldn't read the daemon's figures",
                Some(other) => other,
                None => "no reason given",
            }
        ),
        Role::Unheard => "nothing yet".to_string(),
    }
}

/// The Fable limit's share in a spend, when it has one.
pub fn fable(spend: &Spend) -> Option<f64> {
    spend
        .scoped
        .iter()
        .find(|s| s.model == "Fable")
        .map(|s| s.percent)
}

/// `812`, `3.2k`, `45k`, `210k`, `1M`, `1.5M`.
pub fn kilo(n: u64) -> String {
    if n >= 1_000_000 {
        let s = format!("{:.1}", n as f64 / 1_000_000.0);
        format!("{}M", s.strip_suffix(".0").unwrap_or(&s))
    } else if n < 1000 {
        n.to_string()
    } else if n < 100_000 {
        let s = format!("{:.1}", n as f64 / 1000.0);
        format!("{}k", s.strip_suffix(".0").unwrap_or(&s))
    } else {
        format!("{}k", (n as f64 / 1000.0).round() as u64)
    }
}

/// Two rows: with an auto-compact point the figure against it (`142k of 317k · 45%`) and the
/// model's window under it (`1M window`); otherwise the figure against the window and an empty row.
pub fn context_lines(ctx: &ContextInfo) -> Vec<String> {
    let share = |of: u64| (ctx.tokens as f64 / of as f64 * 100.0).round();
    if let Some(at) = ctx.autocompact_at.filter(|a| *a > 0) {
        return vec![
            format!("{} of {} · {}%", kilo(ctx.tokens), kilo(at), share(at)),
            ctx.window
                .filter(|w| *w > 0)
                .map(|w| format!("{} window", kilo(w)))
                .unwrap_or_default(),
        ];
    }
    let first = match ctx.window.filter(|w| *w > 0) {
        Some(w) => format!("{} of {} · {}%", kilo(ctx.tokens), kilo(w), share(w)),
        None => kilo(ctx.tokens),
    };
    vec![first, String::new()]
}

/// How full the context is against its auto-compact point: over 95% critical, over 80% a warning.
/// Without an auto-compact point there is nothing to measure against.
pub fn context_level(ctx: &ContextInfo) -> Level {
    let Some(at) = ctx.autocompact_at.filter(|a| *a > 0) else {
        return Level::Normal;
    };
    let share = ctx.tokens as f64 / at as f64 * 100.0;
    if share > 95.0 {
        Level::Critical
    } else if share > 80.0 {
        Level::Warning
    } else {
        Level::Normal
    }
}

/// The model's family (`opus`, `sonnet`, `haiku`, `fable`) found in its id, else the id.
pub fn model_name(id: &str) -> String {
    let lower = id.to_lowercase();
    ["opus", "sonnet", "haiku", "fable"]
        .into_iter()
        .find(|name| lower.contains(name))
        .map_or_else(|| id.to_string(), str::to_string)
}

/// `12s`, `3m 12s`, `1h 04m`.
pub fn span(ms: u64) -> String {
    let secs = ms / 1000;
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
    }
}

/// `opus · 3m 12s · 12k out`: the model, how long it ran (to its end, else to now) and the output
/// tokens, each left out when not known.
pub fn run_line(
    model: Option<&str>,
    started_ms: Option<u64>,
    ended_ms: Option<u64>,
    output: Option<u64>,
    now_ms: u64,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(model) = model.filter(|m| !m.is_empty()) {
        parts.push(model_name(model));
    }
    if let Some(start) = started_ms {
        parts.push(span(ended_ms.unwrap_or(now_ms).saturating_sub(start)));
    }
    if let Some(out) = output.filter(|o| *o > 0) {
        parts.push(format!("{} out", kilo(out)));
    }
    parts.join(" · ")
}

/// Two rows: `x% own` and `y% with agents` for a conversation with agents, else the share and an
/// empty row. The Fable share rides on the last row.
pub fn plan_lines(own: &Spend, total: &Spend, has_agents: bool) -> Vec<String> {
    let mut lines = if has_agents {
        vec![
            format!("{} own", share_pct(own.all)),
            format!("{} with agents", share_pct(total.all)),
        ]
    } else {
        vec![share_pct(total.all), String::new()]
    };
    if let Some(f) = fable(total)
        && let Some(last) = lines.last_mut()
    {
        if last.is_empty() {
            *last = format!("Fable {}", share_pct(f));
        } else {
            last.push_str(&format!(" · Fable {}", share_pct(f)));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::ScopedSpend;
    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_796_000_000_000;

    fn iso(at_ms: i64) -> String {
        Timestamp::from_millisecond(at_ms).unwrap().to_string()
    }

    /// The shape of the daemon's `state.json`, with times relative to `NOW`.
    fn state() -> Value {
        let day = 86_400_000;
        json!({
            "version": 2,
            "status": "ok",
            "fetched_at": iso(NOW - 3 * 60_000),
            "snapshot": {
                "fetched_at": iso(NOW - 3 * 60_000),
                "limits": [
                    {"kind": "weekly_all", "group": "weekly", "label": "Weekly, all models",
                     "model": null, "percent": 40.0, "resets_at": iso(NOW + 3 * day + 21 * 3_600_000),
                     "severity": "normal", "active": true},
                    {"kind": "weekly_scoped", "group": "weekly", "label": "Weekly, Fable",
                     "model": "Fable", "percent": 90.0, "resets_at": iso(NOW + 3 * day),
                     "severity": "critical", "active": false}
                ]
            },
            "forecasts": {
                "weekly_all": {
                    "state": "projected", "resets_at": iso(NOW + 3 * day + 21 * 3_600_000),
                    "current": 41.0, "expected_at_reset": 87.8, "spread": 20.9,
                    "crosses_at": null, "upper_crosses_at": iso(NOW + 2 * day),
                    "daily_budget": 15.3, "pace_crosses_at": iso(NOW + day)
                },
                "weekly_scoped:Fable": {"state": "blocked", "until": iso(NOW + 2 * 3_600_000)}
            },
            "shared": {"host": "jupiter", "snapshot_from": "jupiter"}
        })
    }

    fn shown(state: Value) -> Shown {
        Shown {
            hub_id: "h".into(),
            machine: "box".into(),
            view: json!({"generated_at": iso(NOW), "state": state, "history": {}}),
        }
    }

    #[test]
    fn a_limit_has_a_short_label() {
        let a = account(&shown(state()), NOW, &TimeZone::UTC);
        let shorts: Vec<&str> = a.limits.iter().map(|l| l.short.as_str()).collect();
        assert_eq!(shorts, ["Week", "Fable"]);
        assert_eq!(short_label_of(&json!({"kind": "session"})), "5h");
        assert_eq!(short_label_of(&json!({"kind": "x", "label": "Odd"})), "Odd");
    }

    #[test]
    fn a_projected_limit_says_where_it_stands_and_where_it_is_going() {
        let a = account(&shown(state()), NOW, &TimeZone::UTC);
        assert_eq!(a.read, "Read 3 min ago by jupiter");
        assert!(!a.stale);
        let mut own = shown(state());
        own.machine = "jupiter".into();
        let a = account(&own, NOW, &TimeZone::UTC);
        assert_eq!(a.read, "Read 3 min ago");
        let all = &a.limits[0];
        assert_eq!(all.label, "Weekly · all models");
        assert_eq!(all.level, Level::Normal);
        assert_eq!(all.fraction, 0.41);
        assert_eq!(
            all.figures,
            "41.0% → 87.8%  resets in 3 d 21 h  even pace 44.6%"
        );
        let line = all.forecast.as_deref().unwrap();
        assert!(
            line.starts_with("expected 87.8% at reset ± 20.9 · could run out "),
            "{line}"
        );
        assert!(line.contains("budget 15.3% a day"), "{line}");
        assert!(line.contains("at this pace 100% "), "{line}");
    }

    #[test]
    fn a_blocked_limit_says_until_when_and_a_critical_one_is_critical() {
        let a = account(&shown(state()), NOW, &TimeZone::UTC);
        let fable = &a.limits[1];
        assert_eq!(fable.label, "Weekly · Fable");
        assert_eq!(fable.level, Level::Critical);
        assert!(
            fable.figures.starts_with("90.0%  blocked until "),
            "{}",
            fable.figures
        );
        assert_eq!(fable.forecast, None);
    }

    #[test]
    fn an_old_reading_is_stale_and_an_error_says_so() {
        let mut s = state();
        s["fetched_at"] = json!(iso(NOW - 20 * 60_000));
        let a = account(&shown(s.clone()), NOW, &TimeZone::UTC);
        assert!(a.stale);
        s["status"] = json!("error");
        let a = account(&shown(s), NOW, &TimeZone::UTC);
        assert_eq!(a.read, "Error · 20 min ago");
    }

    #[test]
    fn missing_fields_leave_out_what_they_would_have_said() {
        let bare = json!({"snapshot": {"limits": [{"kind": "weekly_all", "percent": 12.0}]}});
        let a = account(&shown(bare), NOW, &TimeZone::UTC);
        assert!(a.stale);
        assert_eq!(a.limits.len(), 1);
        assert_eq!(a.limits[0].figures, "12.0%");
        assert_eq!(a.limits[0].forecast, None);
        let empty = account(&shown(json!({})), NOW, &TimeZone::UTC);
        assert!(empty.limits.is_empty());
    }

    #[test]
    fn a_weekly_limit_has_an_even_pace_and_an_expected_mark() {
        let a = account(&shown(state()), NOW, &TimeZone::UTC);
        let all = &a.limits[0];
        let pace = 1.0 - (3.0 * 24.0 + 21.0) / (7.0 * 24.0);
        assert!((all.pace.unwrap() - pace).abs() < 1e-9);
        assert_eq!(all.projected, Some(0.878));
        assert!(
            all.figures.ends_with("  even pace 44.6%"),
            "{}",
            all.figures
        );
        let fable = &a.limits[1];
        assert!((fable.pace.unwrap() - (1.0 - 2.0 / 168.0)).abs() < 1e-9);
        assert_eq!(fable.projected, None);
        let session = json!({"snapshot": {"limits": [
            {"kind": "five_hour", "percent": 5.0, "resets_at": iso(NOW + 3_600_000)}]}});
        let a = account(&shown(session), NOW, &TimeZone::UTC);
        assert_eq!(a.limits[0].pace, None);
        assert!(!a.limits[0].figures.contains("even pace"));
        let mut over = state();
        over["forecasts"]["weekly_all"]["resets_at"] = json!(iso(NOW + 9 * 86_400_000));
        let a = account(&shown(over), NOW, &TimeZone::UTC);
        assert_eq!(a.limits[0].pace, Some(0.0));
        assert!(a.limits[0].figures.ends_with("  even pace 0%"));
    }

    #[test]
    fn a_limit_left_out_of_the_forecast_says_so() {
        let mut s = state();
        s["forecasts"]["weekly_all"]["excluded"] = json!(["fable"]);
        let a = account(&shown(s), NOW, &TimeZone::UTC);
        assert_eq!(a.limits[0].label, "Weekly · all models");
        assert_eq!(
            a.limits[1].label,
            "Weekly · Fable · left out of the forecast above"
        );
        let a = account(&shown(state()), NOW, &TimeZone::UTC);
        assert_eq!(a.limits[1].label, "Weekly · Fable");
    }

    #[test]
    fn the_pace_card_has_six_rows_and_only_for_a_projection() {
        let s = state();
        let rows = pace_facts(&s["forecasts"]["weekly_all"], &TimeZone::UTC).unwrap();
        let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "Now",
                "At this pace",
                "Expected",
                "Headroom",
                "Elsewhere",
                "Method"
            ]
        );
        assert_eq!(rows[2].1, "stays under");
        assert!(rows[1].1.starts_with("100% "), "{}", rows[1].1);
        assert_eq!(rows[3].1, "12.2%");
        let f = json!({"state": "projected", "expected_at_reset": 120.0, "pace_per_hour": 0.5,
            "crosses_at": iso(NOW), "elsewhere": 3.0, "method": "profile", "profile_windows": 4});
        let rows = pace_facts(&f, &TimeZone::UTC).unwrap();
        assert_eq!(rows[0].1, "0.5%/h");
        assert_eq!(rows[1].1, "stays under");
        assert!(rows[2].1.starts_with("100% "));
        assert_eq!(rows[3].1, "0%");
        assert_eq!(rows[4].1, "3.0%");
        assert_eq!(rows[5].1, "profile, 4 wk");
        assert_eq!(
            pace_facts(&s["forecasts"]["weekly_scoped:Fable"], &TimeZone::UTC),
            None
        );
        assert_eq!(pace_facts(&Value::Null, &TimeZone::UTC), None);
    }

    #[test]
    fn projects_are_the_top_five_above_a_twentieth_of_a_percent() {
        let p = |name: &str, value: f64| json!({"name": name, "value": value});
        let w = json!({"projects": [p("a", 9.0), p("(unknown)", 4.0), p("b", 3.0), p("c", 2.0),
            p("d", 1.0), p("e", 0.5), p("f", 0.01)]});
        let rows = project_rows(&w);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[1], ("Before projects were recorded".to_string(), 4.0));
        assert_eq!(rows[4].0, "d");
        let few = json!({"projects": [p("a", 1.0), p("b", 0.04)]});
        assert_eq!(project_rows(&few), [("a".to_string(), 1.0)]);
        assert!(project_rows(&json!({})).is_empty());
    }

    #[test]
    fn roles_are_said_in_words() {
        let entry = |role, reason: Option<&str>| UsageEntry {
            hub_id: "h".into(),
            machine: "m".into(),
            role,
            shown: Some(0),
            reason: reason.map(String::from),
            updated_ms: None,
            fetched_ms: Some(NOW - 60_000),
        };
        let shown = vec!["jupiter".to_string()];
        assert_eq!(
            role_text(&entry(Role::Shown, None), &shown, NOW),
            "shown, read 1 min ago"
        );
        assert_eq!(
            role_text(&entry(Role::Older, None), &shown, NOW),
            "same account as jupiter, read 1 min ago"
        );
        assert_eq!(
            role_text(&entry(Role::Unavailable, Some("no_daemon")), &shown, NOW),
            "unavailable: no usage daemon"
        );
        assert_eq!(
            role_text(&entry(Role::Unheard, None), &shown, NOW),
            "nothing yet"
        );
    }

    #[test]
    fn limits_and_shares_follow_the_apps_rules() {
        assert_eq!(
            [12.34, 1.0, 0.1234, 0.049, 0.00001, 0.0].map(pct),
            ["12.3%", "1.0%", "0.1%", "<0.1%", "<0.1%", "0%"]
        );
        assert_eq!(
            [12.34, 1.0, 0.1234, 0.05, 0.0012, 0.0004, 0.0].map(share_pct),
            [
                "12.3%", "1.0%", "0.123%", "0.05%", "0.001%", "<0.001%", "0%"
            ]
        );
    }

    #[test]
    fn the_context_level_follows_the_autocompact_point() {
        let at = |tokens, autocompact_at| ContextInfo {
            tokens,
            window: Some(1_000_000),
            autocompact_at,
        };
        assert_eq!(context_level(&at(80_000, Some(100_000))), Level::Normal);
        assert_eq!(context_level(&at(80_001, Some(100_000))), Level::Warning);
        assert_eq!(context_level(&at(95_000, Some(100_000))), Level::Warning);
        assert_eq!(context_level(&at(95_001, Some(100_000))), Level::Critical);
        assert_eq!(context_level(&at(999_999, None)), Level::Normal);
        assert_eq!(context_level(&at(999_999, Some(0))), Level::Normal);
    }

    #[test]
    fn a_model_is_named_by_its_family() {
        assert_eq!(model_name("claude-opus-4-1-20250805"), "opus");
        assert_eq!(model_name("claude-sonnet-4-5"), "sonnet");
        assert_eq!(model_name("Claude-Haiku-4"), "haiku");
        assert_eq!(model_name("fable-1"), "fable");
        assert_eq!(model_name("gpt-9"), "gpt-9");
    }

    #[test]
    fn spans_are_short() {
        assert_eq!(span(0), "0s");
        assert_eq!(span(12_000), "12s");
        assert_eq!(span(59_999), "59s");
        assert_eq!(span(192_000), "3m 12s");
        assert_eq!(span(185_000), "3m 5s");
        assert_eq!(span(3_600_000 + 4 * 60_000 + 30_000), "1h 04m");
        assert_eq!(span(26 * 3_600_000), "26h 00m");
    }

    #[test]
    fn a_run_line_leaves_out_what_it_lacks() {
        let started = 1_000_000;
        assert_eq!(
            run_line(
                Some("claude-opus-4"),
                Some(started),
                None,
                Some(12_000),
                started + 192_000
            ),
            "opus · 3m 12s · 12k out"
        );
        assert_eq!(
            run_line(
                None,
                Some(started),
                Some(started + 5_000),
                None,
                started + 99_000
            ),
            "5s"
        );
        assert_eq!(run_line(Some("claude-opus-4"), None, None, None, 5), "opus");
        assert_eq!(run_line(None, None, None, None, 5), "");
        assert_eq!(run_line(Some(""), None, None, Some(800), 5), "800 out");
        assert_eq!(
            run_line(Some("claude-opus-4"), None, None, Some(0), 5),
            "opus"
        );
    }

    #[test]
    fn times_and_token_counts_are_short() {
        assert_eq!(until(NOW + 40 * 60_000, NOW), "40 min");
        assert_eq!(until(NOW + 125 * 60_000, NOW), "2 h 5 min");
        assert_eq!(until(NOW - 5, NOW), "0 min");
        assert_eq!(since(NOW - 20_000, NOW), "just now");
        assert_eq!(since(NOW - 125 * 60_000, NOW), "2 h 5 min ago");
        assert_eq!(since(NOW - 3 * 86_400_000, NOW), "3 d ago");
        assert_eq!(kilo(812), "812");
        assert_eq!(kilo(3200), "3.2k");
        assert_eq!(kilo(45_000), "45k");
        assert_eq!(kilo(210_400), "210k");
        assert_eq!(kilo(1_000_000), "1M");
        assert_eq!(kilo(1_500_000), "1.5M");
    }

    #[test]
    fn context_and_plan_lines_are_present_only_with_their_figures() {
        let ctx = ContextInfo {
            tokens: 45_000,
            window: Some(200_000),
            autocompact_at: Some(160_000),
        };
        assert_eq!(context_lines(&ctx), ["45k of 160k · 28%", "200k window"]);
        let off = ContextInfo {
            autocompact_at: None,
            ..ctx.clone()
        };
        assert_eq!(context_lines(&off), ["45k of 200k · 23%", ""]);
        let big = ContextInfo {
            tokens: 142_000,
            window: Some(1_000_000),
            autocompact_at: Some(317_000),
        };
        assert_eq!(context_lines(&big), ["142k of 317k · 45%", "1M window"]);
        let bare = ContextInfo {
            tokens: 900,
            window: None,
            autocompact_at: None,
        };
        assert_eq!(context_lines(&bare), ["900", ""]);
        let spend = |all, fable: Option<f64>| Spend {
            all,
            scoped: fable
                .map(|percent| ScopedSpend {
                    model: "Fable".into(),
                    percent,
                })
                .into_iter()
                .collect(),
        };
        assert_eq!(
            plan_lines(&spend(0.4, None), &spend(1.2, Some(0.5)), true),
            ["0.4% own", "1.2% with agents · Fable 0.5%"]
        );
        assert_eq!(
            plan_lines(&spend(0.4, None), &spend(0.4, None), false),
            ["0.4%", ""]
        );
        assert_eq!(
            plan_lines(&spend(0.4, None), &spend(0.4, Some(0.2)), false),
            ["0.4%", "Fable 0.2%"]
        );
    }
}
