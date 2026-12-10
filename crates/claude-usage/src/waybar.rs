//! `claude-usage waybar`: one line of waybar custom-module JSON from `state.json`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::api::{Limit, LimitKind};
use crate::daemon::{LimitForecast, ResetState, State, Status, limit_key};

/// The bar's prefix, Material Design "brain" from the Nerd Fonts set the other modules use.
pub const GLYPH: &str = "\u{f09d1}";

/// Marks a stale reading in the bar: Font Awesome "warning", also in Nerd Fonts.
pub const STALE_MARK: &str = "\u{f071}";

/// A reading older than this is marked stale even when the last poll succeeded.
pub const STALE_AFTER: SignedDuration = SignedDuration::from_mins(15);

/// What waybar reads with `"return-type": "json"`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Output {
    pub text: String,
    /// Pango markup.
    pub tooltip: String,
    pub class: Vec<String>,
    pub percentage: u8,
}

/// Reads `state.json`. A v1 file, which has no `forecasts`, reads as one with none.
pub fn read(path: &Path) -> Result<State, String> {
    let json =
        fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let mut value: serde_json::Value =
        serde_json::from_str(&json).map_err(|e| format!("can't parse {}: {e}", path.display()))?;
    if let Some(obj) = value.as_object_mut() {
        obj.entry("forecasts")
            .or_insert_with(|| serde_json::json!({}));
    }
    serde_json::from_value(value).map_err(|e| format!("can't parse {}: {e}", path.display()))
}

#[derive(Debug, Clone)]
enum Reading {
    Blocked {
        until: Timestamp,
    },
    Projected {
        current: f64,
        expected: f64,
        spread: f64,
        crosses_at: Option<Timestamp>,
        upper_crosses_at: Option<Timestamp>,
        daily_budget: f64,
        resets_at: Timestamp,
        pace_per_hour: Option<f64>,
        pace_crosses_at: Option<Timestamp>,
        elsewhere: f64,
    },
    /// No forecast (a v1 state, or the predictor had none): the API's percent only.
    Current {
        percent: f64,
        resets_at: Option<Timestamp>,
    },
    /// The window reset after the last reading, so nothing is known about the new one.
    Reset {
        at: Timestamp,
    },
}

#[derive(Debug, Clone)]
struct View<'a> {
    limit: &'a Limit,
    reading: Reading,
    /// Limit resets used this window.
    resets: &'a [ResetState],
}

impl View<'_> {
    /// What the limit is expected to reach by its reset; the bar shows the highest.
    fn risk(&self) -> f64 {
        match self.reading {
            Reading::Blocked { .. } => f64::INFINITY,
            Reading::Projected { expected, .. } => expected,
            Reading::Current { percent, .. } => percent,
            Reading::Reset { .. } => 0.0,
        }
    }

    fn is_blocked(&self) -> bool {
        matches!(self.reading, Reading::Blocked { .. })
    }

    fn short_name(&self) -> String {
        if let Some(m) = &self.limit.model {
            return m.clone();
        }
        match &self.limit.kind {
            LimitKind::Session => "session".into(),
            LimitKind::WeeklyAll => "weekly".into(),
            LimitKind::WeeklyScoped => "scoped".into(),
            LimitKind::Other(k) => k.clone(),
        }
    }
}

fn views<'a>(state: &'a State, now: Timestamp) -> Vec<View<'a>> {
    let Some(snapshot) = &state.snapshot else {
        return Vec::new();
    };
    snapshot
        .limits
        .iter()
        .map(|limit| {
            let key = limit_key(limit);
            let forecast = state.forecasts.get(&key).cloned().flatten();
            let resets = state.resets.get(&key).map_or(&[][..], Vec::as_slice);
            let reading = match forecast {
                Some(LimitForecast::Blocked { until }) => Reading::Blocked { until },
                Some(LimitForecast::Projected {
                    resets_at,
                    current,
                    expected_at_reset,
                    spread,
                    crosses_at,
                    upper_crosses_at,
                    daily_budget,
                    pace_per_hour,
                    pace_crosses_at,
                    elsewhere,
                    ..
                }) => Reading::Projected {
                    current,
                    expected: expected_at_reset,
                    spread,
                    crosses_at,
                    upper_crosses_at,
                    daily_budget,
                    resets_at,
                    pace_per_hour,
                    pace_crosses_at,
                    elsewhere,
                },
                None => match limit.resets_at {
                    Some(until) if limit.percent >= 100.0 => Reading::Blocked { until },
                    resets_at => Reading::Current {
                        percent: limit.percent,
                        resets_at,
                    },
                },
            };
            let reset_at = match &reading {
                Reading::Blocked { until } => Some(*until),
                Reading::Projected { resets_at, .. } => Some(*resets_at),
                Reading::Current { resets_at, .. } => *resets_at,
                Reading::Reset { .. } => None,
            };
            let (reading, resets) = match reset_at {
                Some(at) if at <= now => (Reading::Reset { at }, &[][..]),
                _ => (reading, resets),
            };
            View {
                limit,
                reading,
                resets,
            }
        })
        .collect()
}

fn class_for(percent: f64, crosses: bool) -> &'static str {
    if percent > 100.0 || crosses {
        "critical"
    } else if percent >= 90.0 {
        "warning"
    } else {
        "ok"
    }
}

/// A share of a usage limit, to a tenth of a percent: `0%` for none, `<0.1%` for one that would
/// round to `0.0%`.
pub fn pct(v: f64) -> String {
    if v <= 0.0 {
        return "0%".to_string();
    }
    let tenths = format!("{v:.1}");
    if tenths == "0.0" {
        "<0.1%".to_string()
    } else {
        format!("{tenths}%")
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn short_time(t: Timestamp, tz: &TimeZone) -> String {
    t.to_zoned(tz.clone()).strftime("%a %H:%M").to_string()
}

fn long_time(t: Timestamp, tz: &TimeZone) -> String {
    t.to_zoned(tz.clone())
        .strftime("%a %-d %b %H:%M")
        .to_string()
}

fn ago(d: SignedDuration) -> String {
    let mins = d.as_secs().max(0) / 60;
    match mins {
        0 => "just now".into(),
        1..60 => format!("{mins} min ago"),
        60..2880 => format!("{} h {} min ago", mins / 60, mins % 60),
        _ => format!("{} days ago", mins / 1440),
    }
}

/// When something can be used again with every limit blocked: an unscoped limit blocks all
/// models, so it is the latest of those; with only scoped ones blocked, the first to reset.
fn unblocked_at(views: &[View]) -> Option<Timestamp> {
    let until = |v: &View| match v.reading {
        Reading::Blocked { until } => Some(until),
        _ => None,
    };
    let unscoped = views
        .iter()
        .filter(|v| v.limit.model.is_none())
        .filter_map(until)
        .max();
    unscoped.or_else(|| views.iter().filter_map(until).min())
}

/// Whether the last poll failed or the reading is older than [`STALE_AFTER`].
pub fn is_stale(state: &State, now: Timestamp) -> bool {
    let age = state.fetched_at.map(|t| now.duration_since(t));
    state.status != Status::Ok || age.is_none_or(|a| a > STALE_AFTER)
}

/// The module's output for `state` (or why there is none) at `now`, times shown in `tz`.
pub fn render(state: Result<&State, &str>, now: Timestamp, tz: &TimeZone) -> Output {
    let state = match state {
        Ok(s) => s,
        Err(reason) => {
            return Output {
                text: "claude ?".into(),
                tooltip: format!("No usage state: {}", escape(reason)),
                class: vec!["missing".into()],
                percentage: 0,
            };
        }
    };
    let views = views(state, now);
    let mut class = Vec::new();
    let (text, percentage) = bar_text(&views, tz, &mut class);
    if !views.is_empty() && views.iter().all(View::is_blocked) {
        class.push("blocked");
    } else if views.iter().any(View::is_blocked) {
        class.push("partly-blocked");
    }
    let stale = is_stale(state, now);
    if stale {
        class.push("stale");
    }
    let text = if stale {
        format!("{text} {STALE_MARK}")
    } else {
        text
    };
    Output {
        text,
        tooltip: tooltip(state, &views, now, tz, stale),
        class: class.into_iter().map(String::from).collect(),
        percentage,
    }
}

fn bar_text(views: &[View], tz: &TimeZone, class: &mut Vec<&'static str>) -> (String, u8) {
    if views.is_empty() {
        class.push("ok");
        return (format!("{GLYPH} –"), 0);
    }
    let open: Vec<&View> = views.iter().filter(|v| !v.is_blocked()).collect();
    let Some(top) = open
        .iter()
        .max_by(|a, b| a.risk().total_cmp(&b.risk()))
        .copied()
    else {
        class.push("critical");
        let text = match unblocked_at(views) {
            Some(t) => format!("{GLYPH} blocked until {}", short_time(t, tz)),
            None => format!("{GLYPH} blocked"),
        };
        return (text, 100);
    };
    let name = match top.limit.kind {
        LimitKind::WeeklyAll => String::new(),
        _ => format!("{} ", top.short_name()),
    };
    let (mut text, shown) = match &top.reading {
        Reading::Projected {
            current,
            expected,
            crosses_at,
            ..
        } => {
            class.push(class_for(*expected, crosses_at.is_some()));
            (
                format!("{GLYPH} {name}{} → {}", pct(*current), pct(*expected)),
                *expected,
            )
        }
        Reading::Current { percent, .. } => {
            class.push(class_for(*percent, false));
            (format!("{GLYPH} {name}{}", pct(*percent)), *percent)
        }
        Reading::Reset { .. } => {
            class.push("ok");
            (format!("{GLYPH} reset"), 0.0)
        }
        Reading::Blocked { .. } => unreachable!("blocked limits are filtered out"),
    };
    for v in views.iter().filter(|v| v.is_blocked()) {
        write!(text, " · {} blocked", v.short_name()).unwrap();
    }
    (text, shown.round().clamp(0.0, 100.0) as u8)
}

fn tooltip(state: &State, views: &[View], now: Timestamp, tz: &TimeZone, stale: bool) -> String {
    let mut lines: Vec<String> = Vec::new();
    if views.is_empty() {
        lines.push("No reading yet".into());
    }
    for v in views {
        let name = format!("<b>{}</b>", escape(&v.limit.label));
        match &v.reading {
            Reading::Blocked { until } => {
                lines.push(format!("{name}: blocked until {}", long_time(*until, tz)));
            }
            Reading::Projected {
                current,
                expected,
                spread,
                crosses_at,
                upper_crosses_at,
                daily_budget,
                resets_at,
                pace_per_hour,
                pace_crosses_at,
                elsewhere,
            } => {
                lines.push(format!(
                    "{name}: {} now, {} ± {spread:.1} at reset",
                    pct(*current),
                    pct(*expected),
                ));
                match (crosses_at, upper_crosses_at) {
                    (Some(t), _) => lines.push(format!("  reaches 100% {}", long_time(*t, tz))),
                    (None, Some(t)) => {
                        lines.push(format!("  could reach 100% around {}", long_time(*t, tz)))
                    }
                    (None, None) => lines.push("  stays under 100% at the expected pace".into()),
                }
                if let Some(rate) = pace_per_hour {
                    let outcome = match pace_crosses_at {
                        Some(t) => format!("100% {}", long_time(*t, tz)),
                        None => "stays under 100%".into(),
                    };
                    lines.push(format!(
                        "  at the last 2 h's pace ({} an hour): {outcome}",
                        pct(*rate)
                    ));
                }
                if *elsewhere >= 0.5 {
                    lines.push(format!(
                        "  {} of it from elsewhere (claude.ai, other machines)",
                        pct(*elsewhere)
                    ));
                }
                if *current < 100.0 {
                    lines.push(format!(
                        "  budget {} a day to stay under 100%",
                        pct(*daily_budget)
                    ));
                }
                lines.push(format!("  resets {}", long_time(*resets_at, tz)));
            }
            Reading::Current { percent, resets_at } => {
                lines.push(format!("{name}: {} now, no forecast", pct(*percent)));
                if let Some(t) = resets_at {
                    lines.push(format!("  resets {}", long_time(*t, tz)));
                }
            }
            Reading::Reset { at } => {
                lines.push(format!(
                    "{name}: reset {}, no reading since",
                    long_time(*at, tz)
                ));
            }
        }
        for r in v.resets {
            let what = match &r.model {
                Some(m) if r.kind == "model" => format!("{} reset", escape(&capitalized(m))),
                _ => "weekly reset".into(),
            };
            lines.push(format!(
                "  {what} used around {}: {} to {}{}",
                long_time(r.at, tz),
                pct(r.from),
                pct(r.to),
                if r.ambiguous {
                    " (unclear which kind)"
                } else {
                    ""
                }
            ));
        }
    }
    if let Some(b) = state.snapshot.as_ref().and_then(|s| s.breakdown.as_ref()) {
        let rows: Vec<String> = b
            .rows
            .iter()
            .filter_map(|r| {
                let of_limit = r.percent_of_limit?;
                let name = r.display_name.as_deref().unwrap_or(&r.key);
                Some(format!(
                    "  {}: {} of the weekly limit",
                    escape(name),
                    pct(of_limit)
                ))
            })
            .collect();
        if !rows.is_empty() {
            lines.push(String::new());
            lines.push("By surface:".into());
            lines.extend(rows);
        }
    }
    lines.push(String::new());
    match state.fetched_at {
        Some(t) => lines.push(format!(
            "Reading from {} ({})",
            long_time(t, tz),
            ago(now.duration_since(t))
        )),
        None => lines.push("No successful reading yet".into()),
    }
    if stale {
        let why = match (&state.message, state.status) {
            (Some(m), _) => escape(m),
            (None, Status::Ok) => "no new reading".into(),
            (None, s) => format!("{s:?}").to_lowercase(),
        };
        lines.push(format!("<i>Stale: {why}</i>"));
    }
    if now.duration_since(state.next_poll_at) > STALE_AFTER {
        lines.push(format!(
            "<i>The daemon hasn't polled since {}</i>",
            long_time(state.last_attempt_at, tz)
        ));
    }
    lines.join("\n")
}
