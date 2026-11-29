use claude_usage::api::{LimitKind, Snapshot, parse_snapshot};
use claude_usage::store::{SCHEMA_VERSION, Store};
use jiff::{SignedDuration, Timestamp};

const FIXTURE: &str = include_str!("fixtures/usage-2026-11-29.json");

fn t0() -> Timestamp {
    "2026-11-29T19:13:45.123Z".parse().unwrap()
}

fn snapshot_at(fetched_at: Timestamp, all_percent: f64) -> Snapshot {
    let mut s = parse_snapshot(FIXTURE, fetched_at).unwrap();
    s.limits[0].percent = all_percent;
    s
}

#[test]
fn a_new_database_is_migrated_to_the_latest_schema() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert!(store.latest().unwrap().is_none());
}

#[test]
fn latest_returns_the_inserted_snapshot_unchanged() {
    let mut store = Store::open_in_memory().unwrap();
    let s = parse_snapshot(FIXTURE, t0()).unwrap();
    assert!(s.breakdown.is_some());
    store.insert(&s).unwrap();
    assert_eq!(store.latest().unwrap(), Some(s));
}

#[test]
fn a_snapshot_without_limits_or_breakdown_round_trips() {
    let mut store = Store::open_in_memory().unwrap();
    let s = Snapshot {
        fetched_at: t0(),
        limits: vec![],
        breakdown: None,
    };
    store.insert(&s).unwrap();
    assert_eq!(store.latest().unwrap(), Some(s));
}

#[test]
fn latest_is_by_fetch_time_not_insertion_order() {
    let mut store = Store::open_in_memory().unwrap();
    let later = snapshot_at(t0() + SignedDuration::from_mins(5), 78.0);
    store.insert(&later).unwrap();
    store.insert(&snapshot_at(t0(), 77.0)).unwrap();
    assert_eq!(store.latest().unwrap(), Some(later));
}

#[test]
fn readings_select_one_limit_within_the_range() {
    let mut store = Store::open_in_memory().unwrap();
    for i in 0..6 {
        let at = t0() + SignedDuration::from_mins(5 * i);
        store.insert(&snapshot_at(at, 70.0 + i as f64)).unwrap();
    }
    let from = t0() + SignedDuration::from_mins(5);
    let to = t0() + SignedDuration::from_mins(15);

    let all = store
        .readings(&LimitKind::WeeklyAll, None, from, to)
        .unwrap();
    let got: Vec<_> = all
        .iter()
        .map(|r| (r.fetched_at, r.limit.percent))
        .collect();
    assert_eq!(
        got,
        vec![
            (from, 71.0),
            (t0() + SignedDuration::from_mins(10), 72.0),
            (to, 73.0),
        ]
    );
    assert!(all.iter().all(|r| r.limit.model.is_none()));

    let scoped = store
        .readings(&LimitKind::WeeklyScoped, Some("Fable"), from, to)
        .unwrap();
    assert_eq!(scoped.len(), 3);
    assert!(scoped.iter().all(|r| r.limit.percent == 100.0));

    for model in [None, Some("Other")] {
        let none = store
            .readings(&LimitKind::WeeklyScoped, model, from, to)
            .unwrap();
        assert!(none.is_empty(), "{model:?}");
    }
}

#[test]
fn reopening_a_file_keeps_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    let s = parse_snapshot(FIXTURE, t0()).unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.insert(&s).unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(store.latest().unwrap(), Some(s));

    let next = snapshot_at(t0() + SignedDuration::from_mins(5), 78.0);
    store.insert(&next).unwrap();
    let all = store
        .readings(&LimitKind::WeeklyAll, None, t0(), next.fetched_at)
        .unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn a_database_from_a_newer_build_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    drop(Store::open(&path).unwrap());
    rusqlite::Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    let err = Store::open(&path).err().unwrap().to_string();
    assert!(err.contains("newer"), "{err}");
}
