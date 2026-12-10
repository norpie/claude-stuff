use std::fs;
use std::path::Path;
use std::time::SystemTime;

use claude_usage::advice::{ACTIVE_WITHIN, Active, Answer, active_agents, advise, more_agents};
use claude_usage::daemon::{LimitForecast, State, Status};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

const NORMAL: &str = include_str!("fixtures/waybar/normal.json");

fn now() -> Timestamp {
    "2026-12-09T12:00:00Z".parse().unwrap()
}

fn hours(h: i64) -> SignedDuration {
    SignedDuration::from_hours(h)
}

fn second() -> SignedDuration {
    SignedDuration::from_secs(1)
}

/// A fresh reading, with `weekly_all` at 60% and these figures.
fn state(until_reset: SignedDuration, expected: f64, crosses: Option<SignedDuration>) -> State {
    let mut s: State = serde_json::from_str(NORMAL).unwrap();
    s.fetched_at = Some(now());
    match s.forecasts.get_mut("weekly_all") {
        Some(Some(LimitForecast::Projected {
            resets_at,
            current,
            expected_at_reset,
            crosses_at,
            ..
        })) => {
            *resets_at = now() + until_reset;
            *current = 60.0;
            *expected_at_reset = expected;
            *crosses_at = crosses.map(|d| now() + d);
        }
        other => panic!("no projection for weekly_all: {other:?}"),
    }
    s
}

fn answer(s: &State) -> Answer {
    advise(s, now(), &TimeZone::UTC).unwrap().answer
}

fn why(s: &State) -> String {
    advise(s, now(), &TimeZone::UTC).unwrap().why
}

fn refusal(s: &State) -> String {
    advise(s, now(), &TimeZone::UTC).unwrap_err()
}

#[test]
fn spend_is_for_a_forecast_under_100_within_12_hours_of_the_reset() {
    let s = state(hours(3), 70.0, None);
    assert_eq!(answer(&s), Answer::Spend);
    assert_eq!(
        why(&s),
        "The weekly limit is at 60.0% and forecast at 70.0% by the reset at Wed 15:00, in 3.0 \
         hours, leaving 30.0% unused."
    );
    assert_eq!(answer(&state(hours(12), 70.0, None)), Answer::Spend);
    assert_eq!(
        answer(&state(hours(12) + second(), 70.0, None)),
        Answer::Normal
    );
    assert_eq!(answer(&state(hours(3), 99.9, None)), Answer::Spend);
    assert_eq!(answer(&state(hours(3), 100.0, None)), Answer::Normal);
}

#[test]
fn hold_is_for_reaching_100_more_than_12_hours_before_the_reset() {
    let s = state(hours(48), 120.0, Some(hours(24)));
    assert_eq!(answer(&s), Answer::Hold);
    assert_eq!(
        why(&s),
        "The weekly limit is at 60.0% and forecast at 120.0% by the reset at Fri 12:00, in 48.0 \
         hours; it would reach 100% at Thu 12:00, 24.0 hours before that."
    );
    let twelve_before = state(hours(48), 120.0, Some(hours(36)));
    assert_eq!(answer(&twelve_before), Answer::Normal);
    let earlier = state(hours(48), 120.0, Some(hours(36) - second()));
    assert_eq!(answer(&earlier), Answer::Hold);
}

#[test]
fn there_is_no_hold_in_the_first_24_hours_of_the_week() {
    let week = hours(7 * 24);
    let s = state(week - hours(24) + second(), 116.0, Some(hours(100)));
    assert_eq!(answer(&s), Answer::Normal);
    assert!(why(&s).ends_with("The week is under 24 hours old, too early to hold on that."));
    let s = state(week - hours(24), 116.0, Some(hours(100)));
    assert_eq!(answer(&s), Answer::Hold);
    assert!(!why(&s).contains("too early"));
}

#[test]
fn a_used_up_limit_holds_until_12_hours_before_the_reset() {
    let blocked = |left| {
        let mut s = state(left, 100.0, None);
        let until = now() + left;
        s.forecasts
            .insert("weekly_all".into(), Some(LimitForecast::Blocked { until }));
        s
    };
    assert_eq!(answer(&blocked(hours(13))), Answer::Hold);
    assert_eq!(answer(&blocked(hours(12))), Answer::Normal);
    assert_eq!(answer(&blocked(hours(160))), Answer::Hold);
    assert_eq!(
        why(&blocked(hours(13))),
        "The weekly limit is used up until the reset at Thu 01:00, in 13.0 hours."
    );
}

#[test]
fn stale_or_missing_data_gives_the_reason_instead_of_an_answer() {
    let fresh = state(hours(3), 70.0, None);

    let mut s = fresh.clone();
    s.fetched_at = Some(now() - SignedDuration::from_mins(15));
    assert_eq!(answer(&s), Answer::Spend);
    s.fetched_at = Some(now() - SignedDuration::from_mins(16));
    assert_eq!(
        refusal(&s),
        "No answer: the last reading is stale, from 16 minutes ago."
    );

    let mut s = fresh.clone();
    s.status = Status::Stale;
    s.message = Some("the token has expired".into());
    assert_eq!(
        refusal(&s),
        "No answer: the last reading is stale, from 0 minutes ago (the token has expired)."
    );

    let mut s = fresh.clone();
    s.fetched_at = None;
    assert!(refusal(&s).contains("no reading yet"));

    let mut s = fresh;
    s.forecasts.insert("weekly_all".into(), None);
    assert!(refusal(&s).contains("no forecast"));

    let reset = state(SignedDuration::ZERO, 70.0, None);
    assert!(refusal(&reset).contains("was reset at Wed 12:00"));
}

#[test]
fn what_fits_is_the_percent_left_over_the_hours_and_the_cost_less_those_active() {
    // 10% over 5 hours at 0.24% an agent-hour is 8.3 agents.
    assert_eq!(more_agents(90.0, hours(5), 0), 8);
    assert_eq!(more_agents(90.0, hours(5), 3), 5);
    assert_eq!(more_agents(90.0, hours(5), 9), 0);
    assert_eq!(more_agents(101.0, hours(5), 0), 0);
    // The last minutes count as an hour: 1% is 4.2 agents.
    assert_eq!(more_agents(99.0, SignedDuration::from_mins(5), 0), 4);
}

#[test]
fn what_fits_is_given_only_with_spend() {
    let fit = |s: &State| {
        let advice = advise(s, now(), &TimeZone::UTC).unwrap();
        advice.more_agents(now(), 3)
    };
    // 40% over 10 hours is 16.7 agents.
    assert_eq!(fit(&state(hours(10), 70.0, None)), Some(13));
    assert_eq!(fit(&state(hours(13), 70.0, None)), None);
    assert_eq!(fit(&state(hours(48), 120.0, Some(hours(24)))), None);
}

fn response(at: Timestamp) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{at}","requestId":"r","message":{{"id":"m","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":1}}}}}}"#
    ) + "\n"
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

#[test]
fn active_agents_are_the_transcripts_with_a_response_in_the_last_10_minutes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let now = Timestamp::now();
    let edge = now - ACTIVE_WITHIN;
    let user = format!(r#"{{"type":"user","timestamp":"{now}"}}"#) + "\n";

    write(root, "p/lead.jsonl", &response(edge));
    write(root, "p/old.jsonl", &(response(edge - second()) + &user));
    write(root, "p/prompted.jsonl", &user);
    write(root, "q/lead/subagents/agent-a.jsonl", &response(now));
    // Its last response is further back than the first read goes, and a line is being written.
    let long = format!(r#"{{"type":"user","text":"{}"}}"#, "x".repeat(600_000)) + "\n";
    write(
        root,
        "q/lead/subagents/agent-b.jsonl",
        &(response(now) + &long + r#"{"type":"assist"#),
    );
    write(root, "q/lead/subagents/agent-c.meta.json", &response(now));
    // Not written to since the window began, so not read.
    write(root, "q/untouched.jsonl", &response(now));
    fs::File::options()
        .write(true)
        .open(root.join("q/untouched.jsonl"))
        .unwrap()
        .set_modified(SystemTime::from(edge - second()))
        .unwrap();

    let active = active_agents(root, now).unwrap();
    assert_eq!(
        active,
        Active {
            sessions: 1,
            subagents: 2
        }
    );
    assert_eq!(active.total(), 3);
    assert!(active_agents(&root.join("missing"), now).is_err());
}
