use std::path::Path;
use std::time::Duration;

use claude_usage::api::{ApiError, Credentials, LimitKind, Snapshot, parse_snapshot};
use claude_usage::daemon::{
    Backoff, Outcome, Poller, STATE_VERSION, State, Status, next_delay, read_state, write_state,
};
use claude_usage::store::Store;
use jiff::{SignedDuration, Timestamp};

const FIXTURE: &str = include_str!("fixtures/usage-2026-11-29.json");
const MIN: Duration = Duration::from_secs(60);
const INTERVAL: Duration = Duration::from_secs(5 * 60);
const MAX: Duration = Duration::from_secs(30 * 60);

fn t0() -> Timestamp {
    "2026-11-29T19:13:45Z".parse().unwrap()
}

fn delays(outcomes: &[Outcome]) -> Vec<Duration> {
    let mut backoff = Backoff::default();
    outcomes
        .iter()
        .map(|o| next_delay(o, &mut backoff, INTERVAL, MAX))
        .collect()
}

#[test]
fn success_and_expired_token_keep_the_interval() {
    assert_eq!(
        delays(&[Outcome::Ok, Outcome::TokenExpired, Outcome::Ok]),
        vec![INTERVAL; 3]
    );
}

#[test]
fn failures_back_off_exponentially_up_to_the_cap() {
    let got = delays(&[const { Outcome::Failed }; 5]);
    assert_eq!(got, vec![10 * MIN, 20 * MIN, 30 * MIN, 30 * MIN, 30 * MIN]);
}

#[test]
fn a_success_returns_to_the_interval() {
    let got = delays(&[
        Outcome::Failed,
        Outcome::Failed,
        Outcome::Ok,
        Outcome::Failed,
    ]);
    assert_eq!(got, vec![10 * MIN, 20 * MIN, INTERVAL, 10 * MIN]);
}

#[test]
fn an_expired_token_resets_the_backoff() {
    let got = delays(&[Outcome::Failed, Outcome::TokenExpired, Outcome::Failed]);
    assert_eq!(got, vec![10 * MIN, INTERVAL, 10 * MIN]);
}

#[test]
fn rate_limits_honour_a_longer_retry_after() {
    let long = Outcome::RateLimited {
        retry_after: Some(Duration::from_secs(3600)),
    };
    let short = Outcome::RateLimited {
        retry_after: Some(Duration::from_secs(5)),
    };
    let none = Outcome::RateLimited { retry_after: None };
    assert_eq!(
        delays(&[long, short, none]),
        vec![Duration::from_secs(3600), 20 * MIN, 30 * MIN]
    );
}

#[test]
fn the_backoff_never_drops_below_a_long_interval() {
    let mut backoff = Backoff::default();
    let hour = Duration::from_secs(3600);
    assert_eq!(next_delay(&Outcome::Failed, &mut backoff, hour, MAX), hour);
}

#[test]
fn many_failures_do_not_overflow() {
    let mut backoff = Backoff {
        failures: u32::MAX - 1,
    };
    for _ in 0..3 {
        assert_eq!(
            next_delay(&Outcome::Failed, &mut backoff, INTERVAL, MAX),
            MAX
        );
    }
}

#[test]
fn outcomes_map_from_api_errors() {
    let snapshot = parse_snapshot(FIXTURE, t0()).unwrap();
    assert_eq!(Outcome::of(&Ok(snapshot)), Outcome::Ok);
    let cases = [
        (
            ApiError::TokenExpired { expires_at: None },
            Outcome::TokenExpired,
        ),
        (
            ApiError::RateLimited {
                retry_after: Some(MIN),
            },
            Outcome::RateLimited {
                retry_after: Some(MIN),
            },
        ),
        (ApiError::Transport("x".into()), Outcome::Failed),
        (
            ApiError::Status {
                status: 500,
                body: String::new(),
            },
            Outcome::Failed,
        ),
        (ApiError::Parse("x".into()), Outcome::Failed),
        (ApiError::Credentials("x".into()), Outcome::Failed),
    ];
    for (err, want) in cases {
        assert_eq!(Outcome::of(&Err(err)), want);
    }
}

fn poller(dir: &Path) -> Poller {
    let store = Store::open(&dir.join("usage.db")).unwrap();
    Poller::new(store, dir.join("state.json"), INTERVAL, MAX).unwrap()
}

fn valid_credentials() -> Result<Credentials, ApiError> {
    Ok(Credentials::new(
        "test-token".into(),
        t0() + SignedDuration::from_hours(8),
    ))
}

fn fixture_at(now: Timestamp) -> impl FnOnce(&Credentials) -> Result<Snapshot, ApiError> {
    move |_| Ok(parse_snapshot(FIXTURE, now).unwrap())
}

#[test]
fn a_successful_poll_is_recorded_and_written_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path());
    let poll = p.poll(t0(), valid_credentials(), fixture_at(t0())).unwrap();

    assert_eq!(poll.outcome, Outcome::Ok);
    assert_eq!(poll.delay, INTERVAL);
    let want = State {
        version: STATE_VERSION,
        status: Status::Ok,
        message: None,
        fetched_at: Some(t0()),
        last_attempt_at: t0(),
        next_poll_at: t0() + SignedDuration::from_mins(5),
        snapshot: Some(parse_snapshot(FIXTURE, t0()).unwrap()),
    };
    assert_eq!(poll.state, want);
    assert_eq!(read_state(&dir.path().join("state.json")).unwrap(), want);
    assert!(!dir.path().join("state.json.tmp").exists());
    assert_eq!(p.store().latest().unwrap(), want.snapshot);
    assert!(poll.log.contains("weekly_all=77%"), "{}", poll.log);
    assert!(
        poll.log.contains("weekly_scoped(Fable)=100%"),
        "{}",
        poll.log
    );
}

#[test]
fn an_expired_token_is_not_sent_and_the_last_reading_goes_stale() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path());
    p.poll(t0(), valid_credentials(), fixture_at(t0())).unwrap();

    let later = t0() + SignedDuration::from_hours(9);
    let poll = p
        .poll(later, valid_credentials(), |_| {
            panic!("fetch called with an expired token")
        })
        .unwrap();
    assert_eq!(poll.outcome, Outcome::TokenExpired);
    assert_eq!(poll.delay, INTERVAL);
    assert_eq!(poll.state.status, Status::Stale);
    assert!(poll.state.message.as_deref().unwrap().contains("expired"));
    assert_eq!(poll.state.fetched_at, Some(t0()));
    assert_eq!(poll.state.last_attempt_at, later);
    assert!(poll.state.snapshot.is_some());
    assert!(!poll.log.contains("test-token"), "{}", poll.log);
}

#[test]
fn a_new_token_is_used_once_claude_code_writes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path());
    let later = t0() + SignedDuration::from_hours(9);
    let expired = p
        .poll(later, valid_credentials(), |_| unreachable!())
        .unwrap();
    assert_eq!(expired.outcome, Outcome::TokenExpired);

    let refreshed = Ok(Credentials::new(
        "new-token".into(),
        later + SignedDuration::from_hours(8),
    ));
    let poll = p.poll(later, refreshed, fixture_at(later)).unwrap();
    assert_eq!(poll.outcome, Outcome::Ok);
    assert_eq!(poll.state.status, Status::Ok);
}

#[test]
fn errors_keep_the_last_snapshot_and_back_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path());
    p.poll(t0(), valid_credentials(), fixture_at(t0())).unwrap();

    let t1 = t0() + SignedDuration::from_mins(5);
    let poll = p
        .poll(t1, valid_credentials(), |_| {
            Err(ApiError::Transport("connection refused".into()))
        })
        .unwrap();
    assert_eq!(poll.state.status, Status::Error);
    assert_eq!(
        poll.state.message.as_deref(),
        Some("request failed: connection refused")
    );
    assert_eq!(poll.delay, 10 * MIN);
    assert_eq!(poll.state.next_poll_at, t1 + SignedDuration::from_mins(10));
    assert_eq!(poll.state.fetched_at, Some(t0()));
    assert_eq!(p.backoff().failures, 1);

    let t2 = t1 + SignedDuration::from_mins(10);
    let poll = p
        .poll(
            t2,
            Err(ApiError::Credentials("no accessToken".into())),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(poll.state.status, Status::Error);
    assert_eq!(poll.delay, 20 * MIN);

    let t3 = t2 + SignedDuration::from_mins(20);
    let poll = p.poll(t3, valid_credentials(), fixture_at(t3)).unwrap();
    assert_eq!(poll.delay, INTERVAL);
    assert_eq!(p.backoff().failures, 0);

    let readings = p
        .store()
        .readings(&LimitKind::WeeklyAll, None, t0(), t3)
        .unwrap();
    assert_eq!(readings.len(), 2);
}

#[test]
fn a_rate_limit_is_stale_and_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path());
    let poll = p
        .poll(t0(), valid_credentials(), |_| {
            Err(ApiError::RateLimited {
                retry_after: Some(Duration::from_secs(3600)),
            })
        })
        .unwrap();
    assert_eq!(poll.state.status, Status::Stale);
    assert_eq!(poll.delay, Duration::from_secs(3600));
    assert_eq!(poll.state.snapshot, None);
    assert_eq!(poll.state.fetched_at, None);
}

#[test]
fn a_restart_starts_from_the_recorded_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    poller(dir.path())
        .poll(t0(), valid_credentials(), fixture_at(t0()))
        .unwrap();

    let mut p = poller(dir.path());
    let later = t0() + SignedDuration::from_hours(9);
    let poll = p
        .poll(later, valid_credentials(), |_| unreachable!())
        .unwrap();
    assert_eq!(poll.state.status, Status::Stale);
    assert_eq!(poll.state.fetched_at, Some(t0()));
    assert_eq!(
        poll.state.snapshot,
        Some(parse_snapshot(FIXTURE, t0()).unwrap())
    );
}

#[test]
fn the_state_file_is_replaced_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.json");
    let mut state = State {
        version: STATE_VERSION,
        status: Status::Error,
        message: Some("x".into()),
        fetched_at: None,
        last_attempt_at: t0(),
        next_poll_at: t0(),
        snapshot: None,
    };
    write_state(&path, &state).unwrap();
    state.status = Status::Ok;
    state.message = None;
    write_state(&path, &state).unwrap();
    assert_eq!(read_state(&path).unwrap(), state);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec!["state.json"]);

    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(json["status"], "ok");
    assert_eq!(json["version"], 1);
    assert!(json["message"].is_null());
}
