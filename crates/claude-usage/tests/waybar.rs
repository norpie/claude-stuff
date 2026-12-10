use std::path::PathBuf;

use claude_usage::daemon::{LimitForecast, ResetState};
use claude_usage::waybar::{GLYPH, Output, STALE_MARK, read, render};
use jiff::Timestamp;
use jiff::tz::{self, TimeZone};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/waybar")
        .join(name)
}

fn now() -> Timestamp {
    "2026-11-29T20:00:00Z".parse().unwrap()
}

fn render_at(name: &str, now: Timestamp, tz: &TimeZone) -> Output {
    let state = read(&fixture(name));
    render(state.as_ref().map_err(String::as_str), now, tz)
}

fn utc(name: &str) -> Output {
    render_at(name, now(), &TimeZone::UTC)
}

fn classes(o: &Output) -> Vec<&str> {
    o.class.iter().map(String::as_str).collect()
}

#[test]
fn normal_shows_the_limit_with_the_highest_projection() {
    let o = utc("normal.json");
    assert_eq!(o.text, format!("{GLYPH} Fable 55.0% → 81.6%"));
    assert_eq!(classes(&o), ["ok"]);
    assert_eq!(o.percentage, 82);
}

#[test]
fn the_tooltip_has_every_limit_the_breakdown_and_the_reading_time() {
    let o = utc("normal.json");
    let expected = "\
<b>Weekly, all models</b>: 41.3% now, 62.4% ± 8.2 at reset
  stays under 100% at the expected pace
  budget 19.1% a day to stay under 100%
  resets Wed 2 Dec 22:59
<b>Weekly, Fable</b>: 55.0% now, 81.6% ± 10.4 at reset
  stays under 100% at the expected pace
  budget 14.6% a day to stay under 100%
  resets Wed 2 Dec 22:59

By surface:
  Claude Code: 37.0% of the weekly limit
  Chats &amp; &lt;other&gt;: 4.0% of the weekly limit

Reading from Sun 29 Nov 19:55 (5 min ago)";
    assert_eq!(o.tooltip, expected);
}

#[test]
fn times_are_shown_in_the_given_time_zone() {
    let o = render_at("all-blocked.json", now(), &TimeZone::fixed(tz::offset(1)));
    assert_eq!(o.text, format!("{GLYPH} blocked until Wed 23:59"));
    assert!(
        o.tooltip.contains("Reading from Sun 29 Nov 20:55"),
        "{}",
        o.tooltip
    );
}

#[test]
fn a_projection_from_90_to_100_is_a_warning() {
    let o = utc("warning.json");
    assert_eq!(o.text, format!("{GLYPH} Fable 80.4% → 94.6%"));
    assert_eq!(classes(&o), ["warning"]);
}

#[test]
fn a_projection_over_100_is_critical_and_says_when_it_crosses() {
    let o = utc("critical.json");
    assert_eq!(o.text, format!("{GLYPH} Fable 85.0% → 131.7%"));
    assert_eq!(classes(&o), ["critical"]);
    assert_eq!(o.percentage, 100);
    assert!(
        o.tooltip.contains("reaches 100% Tue 1 Dec 02:54"),
        "{}",
        o.tooltip
    );
    assert!(
        o.tooltip.contains("reaches 100% Wed 2 Dec 20:10"),
        "{}",
        o.tooltip
    );
}

#[test]
fn a_blocked_limit_is_a_marker_beside_the_one_most_at_risk() {
    let o = utc("one-blocked.json");
    assert_eq!(o.text, format!("{GLYPH} 79.5% → 132.8% · Fable blocked"));
    assert_eq!(classes(&o), ["critical", "partly-blocked"]);
    assert!(
        o.tooltip
            .contains("<b>Weekly, Fable</b>: blocked until Wed 2 Dec 22:59"),
        "{}",
        o.tooltip
    );
}

#[test]
fn with_every_limit_blocked_the_text_is_when_the_block_ends() {
    // weekly_all covers every model, so Fable's earlier reset frees nothing.
    let o = utc("all-blocked.json");
    assert_eq!(o.text, format!("{GLYPH} blocked until Wed 22:59"));
    assert_eq!(classes(&o), ["critical", "blocked"]);
    assert_eq!(o.percentage, 100);
}

#[test]
fn a_stale_status_is_marked_in_the_bar_and_explained_escaped() {
    let o = utc("stale.json");
    assert_eq!(o.text, format!("{GLYPH} 43.0% → 70.0% {STALE_MARK}"));
    assert_eq!(classes(&o), ["ok", "stale"]);
    assert!(
        o.tooltip
            .contains("Reading from Sun 29 Nov 16:58 (3 h 2 min ago)")
    );
    assert!(o.tooltip.ends_with(
        "<i>Stale: OAuth token expired at 2026-11-29T17:00:00Z &lt;refresh it in Claude Code&gt;</i>"
    ));
}

#[test]
fn an_ok_reading_older_than_15_minutes_is_stale() {
    let fresh = render_at(
        "normal.json",
        "2026-11-29T20:10:00Z".parse().unwrap(),
        &TimeZone::UTC,
    );
    assert!(!fresh.class.contains(&"stale".into()));
    let o = render_at(
        "normal.json",
        "2026-11-29T20:10:01Z".parse().unwrap(),
        &TimeZone::UTC,
    );
    assert!(o.class.contains(&"stale".into()));
    assert!(o.text.ends_with(STALE_MARK));
    assert!(
        o.tooltip.ends_with("<i>Stale: no new reading</i>"),
        "{}",
        o.tooltip
    );
}

#[test]
fn a_daemon_that_stopped_polling_is_named_in_the_tooltip() {
    let o = render_at(
        "normal.json",
        "2026-11-29T21:00:00Z".parse().unwrap(),
        &TimeZone::UTC,
    );
    assert!(
        o.tooltip
            .ends_with("<i>The daemon hasn't polled since Sun 29 Nov 19:55</i>")
    );
}

#[test]
fn a_v1_state_shows_the_current_percent_only() {
    let o = render_at(
        "v1.json",
        "2026-11-29T19:58:00Z".parse().unwrap(),
        &TimeZone::UTC,
    );
    assert_eq!(
        o.text,
        format!("{GLYPH} 79.0% · Fable blocked {STALE_MARK}")
    );
    assert_eq!(classes(&o), ["ok", "partly-blocked", "stale"]);
    assert_eq!(o.percentage, 79);
    assert!(o.tooltip.starts_with(
        "<b>Weekly, all models</b>: 79.0% now, no forecast\n  resets Wed 2 Dec 22:59\n\
         <b>Weekly, Fable</b>: blocked until Wed 2 Dec 22:59\n"
    ));
}

#[test]
fn limits_past_their_reset_are_not_shown_as_blocked() {
    let o = render_at(
        "one-blocked.json",
        "2026-12-03T08:00:00Z".parse().unwrap(),
        &TimeZone::UTC,
    );
    assert_eq!(o.text, format!("{GLYPH} reset {STALE_MARK}"));
    assert_eq!(classes(&o), ["ok", "stale"]);
    assert!(
        o.tooltip
            .contains("<b>Weekly, Fable</b>: reset Wed 2 Dec 22:59, no reading since")
    );
}

#[test]
fn a_missing_file_is_claude_question_mark() {
    let o = utc("does-not-exist.json");
    assert_eq!(o.text, "claude ?");
    assert_eq!(classes(&o), ["missing"]);
    assert!(o.tooltip.starts_with("No usage state: can&#39;t read "));
}

#[test]
fn a_file_that_does_not_parse_is_missing() {
    let o = utc("malformed.json");
    assert_eq!(o.text, "claude ?");
    assert_eq!(classes(&o), ["missing"]);
    assert!(o.tooltip.contains("can&#39;t parse"));
}

#[test]
fn the_output_is_one_line_of_waybar_json() {
    let line = serde_json::to_string(&utc("one-blocked.json")).unwrap();
    assert!(!line.contains('\n'));
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    for key in ["text", "tooltip", "class", "percentage"] {
        assert!(v.get(key).is_some(), "{key} missing from {line}");
    }
}

#[test]
fn the_tooltip_has_the_spread_crossing_and_the_current_pace() {
    let o = utc("pace.json");
    assert_eq!(o.text, format!("{GLYPH} 82.1% → 97.6% · Fable blocked"));
    let expected = "\
<b>Weekly, all models</b>: 82.1% now, 97.6% ± 8.6 at reset
  could reach 100% around Wed 2 Dec 15:00
  at the last 2 h's pace (2.9% an hour): 100% Mon 30 Nov 04:09
  budget 5.8% a day to stay under 100%
  resets Wed 2 Dec 22:59
<b>Weekly, Fable</b>: blocked until Wed 2 Dec 22:59
";
    assert!(o.tooltip.starts_with(expected), "{}", o.tooltip);
}

#[test]
fn a_pace_that_does_not_cross_stays_under_100() {
    let mut state = read(&fixture("pace.json")).unwrap();
    let Some(Some(LimitForecast::Projected {
        upper_crosses_at,
        pace_crosses_at,
        pace_per_hour,
        ..
    })) = state.forecasts.get_mut("weekly_all")
    else {
        panic!("weekly_all isn't projected");
    };
    *upper_crosses_at = None;
    *pace_crosses_at = None;
    *pace_per_hour = Some(0.04);
    let o = render(Ok(&state), now(), &TimeZone::UTC);
    assert!(
        o.tooltip.contains(
            "  stays under 100% at the expected pace\n  \
             at the last 2 h's pace (<0.1% an hour): stays under 100%\n"
        ),
        "{}",
        o.tooltip
    );
}

#[test]
fn a_state_without_pace_fields_has_no_pace_line() {
    let o = utc("one-blocked.json");
    assert!(!o.tooltip.contains("pace ("), "{}", o.tooltip);
    assert!(
        o.tooltip.contains("reaches 100% Tue 1 Dec 01:45"),
        "{}",
        o.tooltip
    );
}

#[test]
fn usage_elsewhere_gets_a_line_when_there_is_some() {
    let mut state = read(&fixture("pace.json")).unwrap();
    let Some(Some(LimitForecast::Projected { elsewhere, .. })) =
        state.forecasts.get_mut("weekly_all")
    else {
        panic!("weekly_all isn't projected");
    };
    *elsewhere = 6.2;
    let o = render(Ok(&state), now(), &TimeZone::UTC);
    assert!(
        o.tooltip.contains(
            "pace (2.9% an hour): 100% Mon 30 Nov 04:09\n  \
             6.2% of it from elsewhere (claude.ai, other machines)\n"
        ),
        "{}",
        o.tooltip
    );
    assert!(!utc("pace.json").tooltip.contains("elsewhere"));
}

#[test]
fn a_reset_this_window_is_noted_under_its_limit() {
    let mut state = read(&fixture("normal.json")).unwrap();
    assert!(state.resets.is_empty());
    let reset = |kind: &str, model: Option<&str>, zeroed: &str, from, to, ambiguous| ResetState {
        at: "2026-11-29T18:02:30Z".parse().unwrap(),
        before: "2026-11-29T18:00:00Z".parse().unwrap(),
        after: "2026-11-29T18:05:00Z".parse().unwrap(),
        kind: kind.into(),
        model: model.map(Into::into),
        zeroed: zeroed.into(),
        from,
        to,
        ambiguous,
    };
    state.resets.insert(
        "weekly_all".into(),
        vec![reset("model", Some("fable"), "fable", 80.0, 30.0, false)],
    );
    state.resets.insert(
        "weekly_scoped:Fable".into(),
        vec![reset("weekly", None, "all", 100.0, 0.0, true)],
    );
    let o = render(Ok(&state), now(), &TimeZone::UTC);
    let lines: Vec<&str> = o.tooltip.lines().collect();
    let all = lines
        .iter()
        .position(|l| l.contains("Weekly, all"))
        .unwrap();
    let fable = lines
        .iter()
        .position(|l| l.contains("Weekly, Fable"))
        .unwrap();
    assert_eq!(
        lines[all + 4],
        "  Fable reset used around Sun 29 Nov 18:02: 80.0% to 30.0%"
    );
    assert_eq!(
        lines[fable + 4],
        "  weekly reset used around Sun 29 Nov 18:02: 100.0% to 0% (unclear which kind)"
    );
}
