use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use claude_usage::api::{ApiError, Credentials, LimitKind, Snapshot, parse_snapshot};
use claude_usage::daemon::{
    Backoff, LimitForecast, Outcome, Poller, STATE_VERSION, State, Status, next_delay, read_state,
    stagger, write_state,
};
use claude_usage::predict::LIMIT_CACHE_READ;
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
        forecasts: poll.state.forecasts.clone(),
        factors: poll.state.factors.clone(),
        cache_read_weight: Some(LIMIT_CACHE_READ),
        resets: BTreeMap::new(),
        elsewhere: Vec::new(),
        ingest: None,
        shared: None,
    };
    let keys: Vec<_> = want.forecasts.keys().collect();
    assert_eq!(keys, ["weekly_all", "weekly_scoped:Fable"]);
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
fn the_first_reading_is_forecast_although_fetched_after_the_poll_began() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path());
    let fetched = t0() + SignedDuration::from_millis(700);
    let poll = p
        .poll(t0(), valid_credentials(), fixture_at(fetched))
        .unwrap();
    assert!(poll.warnings.is_empty(), "{:?}", poll.warnings);
    assert!(poll.state.forecasts.values().all(Option::is_some));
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
        forecasts: BTreeMap::new(),
        factors: BTreeMap::new(),
        cache_read_weight: None,
        resets: BTreeMap::new(),
        elsewhere: Vec::new(),
        ingest: None,
        shared: None,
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
    assert_eq!(json["version"], 2);
    assert!(json["message"].is_null());
}

/// One Opus response every six hours from `from` to `to`.
fn synthetic_logs(dir: &Path, from: Timestamp, to: Timestamp) {
    fs::create_dir_all(dir.join("proj")).unwrap();
    let mut text = String::new();
    let mut t = from;
    let mut i = 0;
    while t < to {
        text.push_str(&format!(
            r#"{{"type":"assistant","timestamp":"{t}","requestId":"r{i}","message":{{"id":"m{i}","model":"claude-opus-5-5","usage":{{"input_tokens":1000,"output_tokens":20000}}}}}}"#
        ));
        text.push('\n');
        t += SignedDuration::from_hours(6);
        i += 1;
    }
    fs::write(dir.join("proj/session.jsonl"), text).unwrap();
}

#[test]
fn a_poll_ingests_the_logs_and_writes_a_forecast_per_limit() {
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    let first: Timestamp = "2026-11-08T00:00:00Z".parse().unwrap();
    synthetic_logs(&projects, first, t0());
    let mut p = poller(dir.path()).with_projects(projects).unwrap();

    let poll = p.poll(t0(), valid_credentials(), fixture_at(t0())).unwrap();
    assert!(poll.warnings.is_empty(), "{:?}", poll.warnings);
    let ingest = poll.state.ingest.clone().unwrap();
    assert_eq!(ingest.files_read, 1);
    assert_eq!(ingest.new_buckets, 88);
    assert_eq!(ingest.error, None);
    assert_eq!(
        ingest.usage_through,
        Some("2026-11-29T18:00:00Z".parse().unwrap())
    );

    // The predictor rounds reset times to the minute; the API jitters them between polls.
    let resets: Timestamp = "2026-12-02T23:00:00Z".parse().unwrap();
    assert_eq!(
        poll.state.forecasts["weekly_scoped:Fable"],
        Some(LimitForecast::Blocked { until: resets })
    );
    match &poll.state.forecasts["weekly_all"] {
        Some(LimitForecast::Projected {
            resets_at,
            current,
            expected_at_reset,
            method,
            profile_windows,
            scale: Some(scale),
            limit_scale: Some(limit_scale),
            unattributed,
            excluded,
            excluded_until,
            pace_per_hour,
            ..
        }) => {
            assert_eq!(*resets_at, resets);
            assert!(pace_per_hour.is_some_and(|r| r > 0.0), "{pace_per_hour:?}");
            assert_eq!(excluded, &["fable"]);
            assert_eq!(*excluded_until, Some(resets));
            assert!((current - 77.0).abs() < 1e-9, "{current}");
            // Steady use: about the same rate for the 3.2 days left as for the 3.8 days so far.
            assert!(
                (130.0..150.0).contains(expected_at_reset),
                "{expected_at_reset}"
            );
            assert_eq!(method, "profile");
            assert_eq!(*profile_windows, 2);
            // No cache reads in these logs, so the two weights agree.
            assert!((scale / limit_scale - 1.0).abs() < 1e-9);
            assert_eq!(*unattributed, 0.0);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        poll.log.contains("weekly_scoped:Fable blocked"),
        "{}",
        poll.log
    );

    let path = dir.path().join("state.json");
    assert_eq!(read_state(&path).unwrap(), poll.state);
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(json["version"], 2);
    assert_eq!(json["forecasts"]["weekly_scoped:Fable"]["state"], "blocked");
    assert_eq!(json["forecasts"]["weekly_all"]["state"], "projected");
    assert_eq!(json["forecasts"]["weekly_all"]["excluded"][0], "fable");
    assert!(json["forecasts"]["weekly_all"]["pace_per_hour"].is_number());
    assert!(
        json["forecasts"]["weekly_all"]
            .get("pace_crosses_at")
            .is_some()
    );
    assert!(
        json["forecasts"]["weekly_all"]
            .get("upper_crosses_at")
            .is_some()
    );
    assert!(json["factors"].is_object());

    // A later poll reads nothing new, and a restart doesn't ingest the logs again.
    let later = t0() + SignedDuration::from_mins(5);
    let poll = p
        .poll(later, valid_credentials(), fixture_at(later))
        .unwrap();
    assert_eq!(poll.state.ingest.as_ref().unwrap().new_buckets, 0);
    drop(p);
    let mut p = poller(dir.path())
        .with_projects(dir.path().join("projects"))
        .unwrap();
    let expired = t0() + SignedDuration::from_hours(9);
    let poll = p
        .poll(expired, valid_credentials(), |_| unreachable!())
        .unwrap();
    assert_eq!(poll.state.ingest.as_ref().unwrap().files_read, 0);
    assert_eq!(poll.state.status, Status::Stale);
    assert!(matches!(
        poll.state.forecasts["weekly_all"],
        Some(LimitForecast::Projected { .. })
    ));
}

#[test]
fn an_ingest_error_is_reported_and_the_forecast_still_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = poller(dir.path())
        .with_projects(dir.path().join("missing"))
        .unwrap();
    let poll = p
        .poll(t0(), valid_credentials(), |_| {
            Err(ApiError::Transport("down".into()))
        })
        .unwrap();
    assert!(poll.state.forecasts.is_empty());
    assert!(poll.state.ingest.as_ref().unwrap().error.is_some());
    assert_eq!(poll.warnings.len(), 1, "{:?}", poll.warnings);

    let poll = p.poll(t0(), valid_credentials(), fixture_at(t0())).unwrap();
    let ingest = poll.state.ingest.as_ref().unwrap();
    assert!(ingest.error.as_deref().unwrap().contains("missing"));
    assert_eq!(ingest.usage_through, None);
    // Without usage the weekly limit falls back to the linear pace on the reading.
    match &poll.state.forecasts["weekly_all"] {
        Some(LimitForecast::Projected { method, scale, .. }) => {
            assert_eq!(method, "linear");
            assert_eq!(*scale, None);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        read_state(&dir.path().join("state.json")).unwrap(),
        poll.state
    );
}

fn peer(name: &str, at: Timestamp) -> (String, Timestamp) {
    (name.into(), at)
}

fn secs(s: i64) -> SignedDuration {
    SignedDuration::from_secs(s)
}

#[test]
fn a_lone_host_keeps_its_interval() {
    assert_eq!(stagger(INTERVAL, t0(), "b", &[], INTERVAL), INTERVAL);
}

#[test]
fn the_first_host_by_name_never_moves() {
    let peers = [peer("b", t0() - secs(10))];
    assert_eq!(stagger(INTERVAL, t0(), "a", &peers, INTERVAL), INTERVAL);
}

#[test]
fn the_later_host_waits_until_half_an_interval_after_the_first() {
    // a's reading is 10 s old; b aims for 150 s after it, so waits 140 s more.
    let peers = [peer("a", t0() - secs(10))];
    assert_eq!(
        stagger(INTERVAL, t0(), "b", &peers, INTERVAL),
        INTERVAL + Duration::from_secs(140)
    );
    let peers = [peer("a", t0() - secs(150))];
    assert_eq!(stagger(INTERVAL, t0(), "b", &peers, INTERVAL), INTERVAL);
    let peers = [peer("a", t0() - secs(290))];
    assert_eq!(stagger(INTERVAL, t0(), "b", &peers, INTERVAL), INTERVAL);
    // The phase is taken modulo the interval: 310 s is 10 s after a reading.
    let peers = [peer("a", t0() - secs(310))];
    assert_eq!(
        stagger(INTERVAL, t0(), "b", &peers, INTERVAL),
        INTERVAL + Duration::from_secs(140)
    );
}

#[test]
fn a_host_that_stopped_or_is_ahead_is_ignored() {
    let old = [peer("a", t0() - secs(600))];
    assert_eq!(stagger(INTERVAL, t0(), "b", &old, INTERVAL), INTERVAL);
    let ahead = [peer("a", t0() + secs(5))];
    assert_eq!(stagger(INTERVAL, t0(), "b", &ahead, INTERVAL), INTERVAL);
}

#[test]
fn ranks_split_the_interval_among_the_live_hosts() {
    let peers = [peer("a", t0() - secs(10)), peer("c", t0() - secs(100))];
    // b is rank 1 of 3: aims for 100 s after a's reading.
    assert_eq!(
        stagger(INTERVAL, t0(), "b", &peers, INTERVAL),
        INTERVAL + Duration::from_secs(90)
    );
    // d is rank 2 of 3 (a, c, d): aims for 200 s after a's reading.
    assert_eq!(
        stagger(INTERVAL, t0(), "d", &peers, INTERVAL),
        INTERVAL + Duration::from_secs(190)
    );
    // With c's reading stale, b is rank 1 of 2 again.
    let peers = [peer("a", t0() - secs(10)), peer("c", t0() - secs(700))];
    assert_eq!(
        stagger(INTERVAL, t0(), "b", &peers, INTERVAL),
        INTERVAL + Duration::from_secs(140)
    );
}

/// Hosts polling on their own clocks, each seeing another host's readings only `latency` seconds
/// after they were taken, with the poller's skip rule (any visible reading under 80% of the
/// interval old) and the daemon's 0 to 5% jitter. Returns every API call as (seconds, host index).
fn simulate(
    names: &[&str],
    starts: &[i64],
    latency: i64,
    seed: u64,
    until: i64,
) -> Vec<(i64, usize)> {
    const LCG: (u64, u64) = (6364136223846793005, 1442695040888963407);
    let interval = INTERVAL.as_millis() as i64;
    let latency = latency * 1000;
    let at = |ms: i64| t0() + SignedDuration::from_millis(ms);
    let mut rng = seed.wrapping_mul(LCG.0).wrapping_add(LCG.1);
    let mut next: Vec<i64> = starts.iter().map(|s| s * 1000).collect();
    let mut reads: Vec<Vec<i64>> = vec![Vec::new(); names.len()];
    let mut calls = Vec::new();
    loop {
        let (h, &t) = next.iter().enumerate().min_by_key(|(_, t)| **t).unwrap();
        if t > until * 1000 {
            return calls;
        }
        let visible = |o: usize| -> Vec<i64> {
            reads[o]
                .iter()
                .copied()
                .filter(|r| o == h || *r <= t - latency)
                .collect()
        };
        let fresh = (0..names.len())
            .flat_map(visible)
            .any(|r| t - r >= 0 && (t - r) * 10 < interval * 8);
        let peers: Vec<(String, Timestamp)> = (0..names.len())
            .filter(|o| *o != h)
            .filter_map(|o| {
                let newest = visible(o).into_iter().max()?;
                Some((names[o].to_string(), at(newest)))
            })
            .collect();
        if !fresh {
            reads[h].push(t);
            calls.push((t / 1000, h));
        }
        rng = rng.wrapping_mul(LCG.0).wrapping_add(LCG.1);
        let jitter = (rng >> 33) as i64 % (interval / 20);
        let delay = stagger(INTERVAL, at(t), names[h], &peers, INTERVAL);
        next[h] = t + delay.as_millis() as i64 + jitter;
    }
}

/// From `settle` seconds on, every gap between API calls is at least `min_gap` seconds, and there
/// is one call per interval up to a call either way at the ends.
fn assert_settled(calls: &[(i64, usize)], settle: i64, until: i64, min_gap: i64, context: &str) {
    let late: Vec<i64> = calls
        .iter()
        .map(|(t, _)| *t)
        .filter(|t| *t >= settle)
        .collect();
    for pair in late.windows(2) {
        assert!(pair[1] - pair[0] >= min_gap, "{context}: {late:?}");
    }
    let intervals = (until - settle) / INTERVAL.as_secs() as i64;
    assert!(
        (intervals - 1..=intervals + 1).contains(&(late.len() as i64)),
        "{context}: {} calls in {intervals} intervals: {late:?}",
        late.len()
    );
}

#[test]
fn two_hosts_in_lock_step_separate_and_make_one_call_per_interval() {
    for latency in [20, 40, 60] {
        for seed in 0..12 {
            let calls = simulate(&["jupiter", "mars"], &[0, 2], latency, seed, 12_000);
            let context = format!("latency {latency}, seed {seed}");
            assert_settled(&calls, 6_000, 12_000, 120, &context);
        }
    }
}

#[test]
fn three_hosts_in_lock_step_make_one_call_per_interval() {
    for latency in [20, 40, 60] {
        for seed in 0..12 {
            let calls = simulate(&["a", "b", "c"], &[0, 2, 4], latency, seed, 12_000);
            let context = format!("latency {latency}, seed {seed}");
            assert_settled(&calls, 6_000, 12_000, 100, &context);
        }
    }
}

#[test]
fn readings_ahead_of_the_logs_put_rises_in_the_state_and_old_files_still_read() {
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    let first: Timestamp = "2026-11-08T00:00:00Z".parse().unwrap();
    synthetic_logs(&projects, first, t0());
    let mut p = poller(dir.path()).with_projects(projects).unwrap();
    let poll = p.poll(t0(), valid_credentials(), fixture_at(t0())).unwrap();
    assert!(
        poll.state.elsewhere.is_empty(),
        "{:?}",
        poll.state.elsewhere
    );

    let later = t0() + SignedDuration::from_hours(2);
    let ahead = move |_: &Credentials| {
        let mut snapshot = parse_snapshot(FIXTURE, later).unwrap();
        for l in &mut snapshot.limits {
            if l.kind == LimitKind::WeeklyAll {
                l.percent += 8.0;
            }
        }
        Ok(snapshot)
    };
    let poll = p.poll(later, valid_credentials(), ahead).unwrap();
    let rises = &poll.state.elsewhere;
    assert!(!rises.is_empty());
    let total: f64 = rises.iter().map(|r| r.percent).sum();
    assert!(total > 3.0, "{total}");
    assert!(rises.iter().all(|r| r.from <= r.at && r.at <= later));
    assert!(rises.windows(2).all(|w| w[0].at <= w[1].at));
    // serde_json can read a float back one digit off, so both sides go through it.
    let json = serde_json::to_string(&poll.state).unwrap();
    let read = read_state(&dir.path().join("state.json")).unwrap();
    assert_eq!(read, serde_json::from_str(&json).unwrap());

    let text = fs::read_to_string(dir.path().join("state.json")).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json.as_object_mut().unwrap().remove("elsewhere").unwrap();
    let old: State = serde_json::from_value(json).unwrap();
    assert!(old.elsewhere.is_empty());
}

#[test]
fn a_forecast_parses_with_and_without_residuals() {
    let mut json = serde_json::json!({
        "state": "projected",
        "resets_at": "2026-12-02T23:00:00Z",
        "current": 40.0,
        "expected_at_reset": 70.0,
        "spread": 12.0,
        "residuals": 3,
        "crosses_at": null,
        "daily_budget": 10.0,
        "method": "profile",
        "profile_windows": 3,
        "intensity": 1.0,
        "scale": null,
        "scale_lower_bound": false,
        "unattributed": 0.0,
    });
    let old: LimitForecast = serde_json::from_value(json.clone()).unwrap();
    assert!(matches!(old, LimitForecast::Projected { residuals: 3, .. }));
    json.as_object_mut().unwrap().remove("residuals");
    let new: LimitForecast = serde_json::from_value(json).unwrap();
    assert!(matches!(new, LimitForecast::Projected { residuals: 0, .. }));
}
