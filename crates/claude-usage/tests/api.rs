use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use claude_usage::api::{
    ApiError, Credentials, LimitKind, ScopedShare, Severity, fetch, fetch_response, parse_response,
    parse_snapshot,
};
use jiff::{SignedDuration, Timestamp};

const FIXTURE: &str = include_str!("fixtures/usage-2026-11-29.json");

fn now() -> Timestamp {
    "2026-11-29T19:13:45Z".parse().unwrap()
}

#[test]
fn parses_the_live_fixture() {
    let s = parse_snapshot(FIXTURE, now()).unwrap();
    assert_eq!(s.fetched_at, now());
    assert_eq!(s.limits.len(), 2);

    let all = &s.limits[0];
    assert_eq!(all.kind, LimitKind::WeeklyAll);
    assert_eq!(all.group.as_deref(), Some("weekly"));
    assert_eq!(all.percent, 77.0);
    assert_eq!(all.severity, Some(Severity::Warning));
    assert!(!all.active);
    assert_eq!(all.model, None);
    let reset: Timestamp = "2026-12-02T22:59:59.747317Z".parse().unwrap();
    assert_eq!(all.resets_at, Some(reset));

    let scoped = &s.limits[1];
    assert_eq!(scoped.kind, LimitKind::WeeklyScoped);
    assert_eq!(scoped.model.as_deref(), Some("Fable"));
    assert_eq!(scoped.label, "Weekly, Fable");
    assert_eq!(scoped.percent, 100.0);
    assert_eq!(scoped.severity, Some(Severity::Critical));
    assert!(scoped.active);

    let b = s.breakdown.as_ref().unwrap();
    assert_eq!(
        b.window_started_at,
        Some("2026-11-25T22:59:59.747317Z".parse().unwrap())
    );
    assert_eq!(b.rows.len(), 4);
    let cc = b.row("claude_code").unwrap();
    assert_eq!(cc.percent, Some(100.0));
    assert_eq!(cc.percent_of_limit, Some(77.0));
}

#[test]
fn falls_back_to_windows_without_limits() {
    let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    v.as_object_mut().unwrap().remove("limits");
    v["five_hour"] = serde_json::json!({"utilization": 12.5, "resets_at": "2026-11-29T22:00:00Z"});
    let s = parse_snapshot(&v.to_string(), now()).unwrap();

    assert_eq!(s.limits.len(), 2);
    assert_eq!(s.limits[0].kind, LimitKind::Session);
    assert_eq!(s.limits[0].percent, 12.5);
    assert_eq!(s.limits[1].kind, LimitKind::WeeklyAll);
    assert_eq!(s.limits[1].percent, 77.0);
    assert_eq!(s.limits[1].severity, None);
    assert!(s.breakdown.is_some());
}

#[test]
fn falls_back_when_limits_is_empty_and_skips_null_windows() {
    let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    v["limits"] = serde_json::json!([]);
    let s = parse_snapshot(&v.to_string(), now()).unwrap();
    assert_eq!(s.limits.len(), 1);
    assert_eq!(s.limits[0].kind, LimitKind::WeeklyAll);
}

#[test]
fn unknown_kind_and_severity_parse() {
    let body = r#"{"limits":[{"kind":"monthly_thing","group":"weekly","percent":5,
        "severity":"apocalyptic","resets_at":null,"scope":null,"is_active":true}]}"#;
    let s = parse_snapshot(body, now()).unwrap();
    let l = &s.limits[0];
    assert_eq!(l.kind, LimitKind::Other("monthly_thing".into()));
    assert_eq!(l.severity, Some(Severity::Other("apocalyptic".into())));
    assert_eq!(l.label, "monthly_thing");
    assert_eq!(l.resets_at, None);
    assert!(s.breakdown.is_none());
}

#[test]
fn scoped_shares_point_at_their_limit() {
    let r = parse_response(FIXTURE, now()).unwrap();
    assert_eq!(r.snapshot, parse_snapshot(FIXTURE, now()).unwrap());
    assert_eq!(
        r.scoped_shares,
        [ScopedShare {
            kind: LimitKind::WeeklyScoped,
            model: Some("Fable".into()),
            used_percent_of_weekly: Some(50.0),
            allowance_percent_of_weekly: Some(50.0),
        }]
    );
}

#[test]
fn a_share_counts_limits_skipped_for_having_no_percent() {
    let body = r#"{"limits":[
        {"kind":"weekly_all","group":"weekly","percent":null},
        {"kind":"weekly_scoped","group":"weekly","percent":40,"scope":{"model":{"display_name":"Opus"}}}
    ],"weekly_scoped_shares":[
        {"limit_index":1,"used_percent_of_weekly":12,"allowance_percent_of_weekly":30},
        {"limit_index":7,"used_percent_of_weekly":1,"allowance_percent_of_weekly":1}
    ]}"#;
    let r = parse_response(body, now()).unwrap();
    assert_eq!(r.snapshot.limits.len(), 1);
    assert_eq!(r.scoped_shares.len(), 1);
    assert_eq!(r.scoped_shares[0].model.as_deref(), Some("Opus"));
    assert_eq!(r.scoped_shares[0].used_percent_of_weekly, Some(12.0));
}

#[test]
fn no_shares_is_an_empty_list() {
    let body = r#"{"limits":[{"kind":"weekly_all","group":"weekly","percent":3}]}"#;
    assert!(
        parse_response(body, now())
            .unwrap()
            .scoped_shares
            .is_empty()
    );
}

#[test]
fn an_unknown_kind_outside_the_weekly_group_is_the_session() {
    let body = r#"{"limits":[
        {"kind":"session","group":"session","percent":20,"resets_at":"2026-11-29T23:00:00Z"},
        {"kind":"five_hour_window","group":"rolling","percent":21},
        {"kind":"weekly_all","group":"weekly","percent":30},
        {"kind":"weekly_thing","group":"weekly","percent":31},
        {"kind":"mystery","group":null,"percent":32}
    ]}"#;
    let s = parse_snapshot(body, now()).unwrap();
    let kinds: Vec<&LimitKind> = s.limits.iter().map(|l| &l.kind).collect();
    assert_eq!(
        kinds,
        [
            &LimitKind::Session,
            &LimitKind::Session,
            &LimitKind::WeeklyAll,
            &LimitKind::Other("weekly_thing".into()),
            &LimitKind::Other("mystery".into()),
        ]
    );
    assert_eq!(s.limits[1].label, "Session (5h)");
    assert_eq!(s.limits[1].group.as_deref(), Some("rolling"));
}

#[test]
fn snapshot_round_trips_through_json() {
    let s = parse_snapshot(FIXTURE, now()).unwrap();
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains(r#""kind":"weekly_scoped""#));
    let back = serde_json::from_str(&json).unwrap();
    assert_eq!(s, back);
}

#[test]
fn credentials_expiry_from_expires_at() {
    let json = r#"{"claudeAiOauth":{"accessToken":"secret-token","expiresAt":1796000000000,
        "refreshToken":"x","scopes":[]}}"#;
    let c = Credentials::parse(json).unwrap();
    assert_eq!(
        c.expires_at,
        Timestamp::from_millisecond(1_796_000_000_000).unwrap()
    );
    assert!(!c.is_expired(c.expires_at - SignedDuration::from_secs(1)));
    assert!(c.is_expired(c.expires_at));
    assert!(!format!("{c:?}").contains("secret-token"));
}

#[test]
fn credentials_without_a_token_are_an_error() {
    assert!(matches!(
        Credentials::parse(r#"{"claudeAiOauth":{"expiresAt":1}}"#),
        Err(ApiError::Credentials(_))
    ));
    assert!(matches!(
        Credentials::parse("{}"),
        Err(ApiError::Credentials(_))
    ));
}

#[test]
fn expired_token_is_not_sent() {
    let c = Credentials::new("t".into(), now());
    // Port 9 (discard) would fail with a transport error if a request were made.
    let err = fetch("http://127.0.0.1:9", &c).unwrap_err();
    assert!(matches!(
        err,
        ApiError::TokenExpired {
            expires_at: Some(_)
        }
    ));
}

/// Serves one request with `response`, and returns the request's head.
fn serve_once(response: String) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        stream.write_all(response.as_bytes()).unwrap();
        head
    });
    (base, handle)
}

fn http(status: &str, extra: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn fresh() -> Credentials {
    Credentials::new(
        "test-token".into(),
        Timestamp::now() + SignedDuration::from_hours(1),
    )
}

#[test]
fn fetch_sends_headers_and_parses() {
    let (base, server) = serve_once(http("200 OK", "", FIXTURE));
    let s = fetch(&base, &fresh()).unwrap();
    assert_eq!(s.limits.len(), 2);

    let head = server.join().unwrap().to_ascii_lowercase();
    assert!(head.starts_with("get /api/oauth/usage "));
    assert!(head.contains("authorization: bearer test-token\r\n"));
    assert!(head.contains("anthropic-beta: oauth-2025-04-20\r\n"));
}

#[test]
fn fetch_response_carries_the_shares() {
    let (base, server) = serve_once(http("200 OK", "", FIXTURE));
    let r = fetch_response(&base, &fresh()).unwrap();
    assert_eq!(r.scoped_shares.len(), 1);
    assert_eq!(r.snapshot.limits.len(), 2);
    server.join().unwrap();
}

#[test]
fn unauthorized_means_expired() {
    let (base, server) = serve_once(http("401 Unauthorized", "", "{}"));
    let err = fetch(&base, &fresh()).unwrap_err();
    assert!(matches!(err, ApiError::TokenExpired { expires_at: None }));
    server.join().unwrap();
}

#[test]
fn rate_limit_reads_retry_after() {
    let (base, server) = serve_once(http("429 Too Many Requests", "Retry-After: 30\r\n", "{}"));
    let err = fetch(&base, &fresh()).unwrap_err();
    assert!(matches!(
        err,
        ApiError::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(30)
    ));
    server.join().unwrap();
}
