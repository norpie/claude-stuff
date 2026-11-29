use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use claude_usage::api::{LimitKind, ScopedShare, Snapshot, parse_snapshot};
use claude_usage::jsonl::{Counts, Ingester, totals_by_model};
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
        scoped_shares: vec![],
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

fn response(ts: &str, id: &str, model: &str, output: u64) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","requestId":"req_{id}","message":{{"id":"msg_{id}","model":"{model}","usage":{{"input_tokens":10,"output_tokens":{output}}}}}}}"#
    ) + "\n"
}

fn append(path: &Path, text: &str) {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn stored_totals(store: &Store) -> BTreeMap<String, Counts> {
    totals_by_model(&store.buckets(Timestamp::MIN).unwrap())
}

fn tables(path: &Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn a_schema_1_database_is_upgraded_and_keeps_its_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    let mut s = parse_snapshot(FIXTURE, t0()).unwrap();
    s.scoped_shares.clear();
    {
        let mut v1 = Store::open_at_version(&path, 1).unwrap();
        assert_eq!(v1.schema_version().unwrap(), 1);
        v1.insert(&s).unwrap();
    }
    assert!(!tables(&path).contains(&"token_buckets".to_string()));

    let store = Store::open(&path).unwrap();
    assert_eq!(SCHEMA_VERSION, 5);
    assert_eq!(store.schema_version().unwrap(), 5);
    assert_eq!(store.latest().unwrap(), Some(s));
    assert!(store.buckets(Timestamp::MIN).unwrap().is_empty());
    assert!(store.bucket_span().unwrap().is_none());
    let ingester = store.load_ingester().unwrap();
    assert!(ingester.files.is_empty() && ingester.seen.is_empty());
    drop(store);
    for t in ["ingest_files", "ingest_seen", "token_buckets"] {
        assert!(tables(&path).contains(&t.to_string()), "{t}");
    }
}

#[test]
fn a_schema_2_database_is_upgraded_and_keeps_its_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    let mut s = parse_snapshot(FIXTURE, t0()).unwrap();
    let shares = std::mem::take(&mut s.scoped_shares);
    assert!(!shares.is_empty());
    {
        let mut v2 = Store::open_at_version(&path, 2).unwrap();
        v2.insert(&s).unwrap();
    }
    assert!(!tables(&path).contains(&"scoped_shares".to_string()));

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
    assert_eq!(store.latest().unwrap(), Some(s));

    let next = Snapshot {
        fetched_at: t0() + SignedDuration::from_mins(5),
        scoped_shares: shares,
        ..parse_snapshot(FIXTURE, t0()).unwrap()
    };
    store.insert(&next).unwrap();
    assert_eq!(store.latest().unwrap(), Some(next));
}

#[test]
fn shares_round_trip_through_latest_and_the_range_query() {
    let mut store = Store::open_in_memory().unwrap();
    let a = parse_snapshot(FIXTURE, t0()).unwrap();
    assert_eq!(a.scoped_shares.len(), 1);
    let mut b = snapshot_at(t0() + SignedDuration::from_mins(5), 78.0);
    b.scoped_shares.push(ScopedShare {
        kind: LimitKind::WeeklyScoped,
        model: None,
        used_percent_of_weekly: None,
        allowance_percent_of_weekly: Some(10.0),
    });
    let c = Snapshot {
        scoped_shares: vec![],
        ..snapshot_at(t0() + SignedDuration::from_mins(10), 79.0)
    };
    for s in [&a, &b, &c] {
        store.insert(s).unwrap();
    }
    assert_eq!(store.latest().unwrap().as_ref(), Some(&c));
    let all = store.snapshots(t0(), c.fetched_at).unwrap();
    assert_eq!(all, [a, b, c]);
}

#[test]
fn ingest_state_round_trips_and_nothing_is_counted_twice() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("usage.db");
    let projects = dir.path().join("projects");
    fs::create_dir_all(projects.join("p/s1/subagents")).unwrap();
    let main = projects.join("p/s1.jsonl");
    let sub = projects.join("p/s1/subagents/agent-a.jsonl");
    append(
        &main,
        &(response("2026-11-29T10:00:10Z", "A", "claude-opus-5-5", 100)
            + &response("2026-11-29T10:01:10Z", "B", "claude-fable-5-2", 7)),
    );
    append(
        &sub,
        &response("2026-11-29T10:00:40Z", "C", "claude-opus-5-5", 5),
    );

    let first = {
        let mut store = Store::open(&db).unwrap();
        let mut ingester = store.load_ingester().unwrap();
        let batch = store.ingest(&mut ingester, &projects).unwrap();
        assert_eq!(batch.files_read, 2);
        assert_eq!(batch.buckets.len(), 2);
        stored_totals(&store)
    };
    assert_eq!(first["claude-opus-5-5"].output, 105);
    assert_eq!(first["claude-opus-5-5"].input, 20);
    assert_eq!(first["claude-fable-5-2"].output, 7);

    // After a restart nothing new is read. Then a streamed response grows, a copy of A appears in
    // another file (as in a forked session), and a new response arrives.
    let mut store = Store::open(&db).unwrap();
    let mut ingester = store.load_ingester().unwrap();
    assert_eq!(ingester.files.len(), 2);
    assert_eq!(ingester.seen.len(), 3);
    let batch = store.ingest(&mut ingester, &projects).unwrap();
    assert_eq!(batch.files_read, 0);
    assert!(batch.buckets.is_empty());
    assert_eq!(stored_totals(&store), first);

    append(
        &main,
        &response("2026-11-29T10:01:10Z", "B", "claude-fable-5-2", 9),
    );
    append(
        &projects.join("p/fork.jsonl"),
        &response("2026-11-29T10:00:10Z", "A", "claude-opus-5-5", 100),
    );
    append(
        &sub,
        &response("2026-11-29T10:02:00Z", "D", "claude-opus-5-5", 1),
    );
    store.ingest(&mut ingester, &projects).unwrap();
    drop(store);

    let mut store = Store::open(&db).unwrap();
    let totals = stored_totals(&store);
    assert_eq!(totals["claude-opus-5-5"].output, 106);
    assert_eq!(totals["claude-fable-5-2"].output, 9);
    let mut ingester = store.load_ingester().unwrap();
    let batch = store.ingest(&mut ingester, &projects).unwrap();
    assert!(batch.buckets.is_empty());
    assert_eq!(stored_totals(&store), totals);

    let direct = Ingester::new().ingest(&projects).unwrap();
    assert_eq!(store.buckets(Timestamp::MIN).unwrap(), direct.buckets);
    let (first_minute, last_minute) = store.bucket_span().unwrap().unwrap();
    assert_eq!(first_minute.to_string(), "2026-11-29T10:00:00Z");
    assert_eq!(last_minute.to_string(), "2026-11-29T10:02:00Z");
}

#[test]
fn a_failed_ingest_leaves_the_store_and_reloads_the_ingester() {
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    fs::create_dir_all(&projects).unwrap();
    append(
        &projects.join("s.jsonl"),
        &response("2026-11-29T10:00:10Z", "A", "claude-opus-5-5", 100),
    );
    let mut store = Store::open_in_memory().unwrap();
    let mut ingester = store.load_ingester().unwrap();
    store.ingest(&mut ingester, &projects).unwrap();
    let before = stored_totals(&store);

    assert!(
        store
            .ingest(&mut ingester, &dir.path().join("missing"))
            .is_err()
    );
    assert_eq!(ingester.files.len(), 1);
    assert_eq!(stored_totals(&store), before);
    let batch = store.ingest(&mut ingester, &projects).unwrap();
    assert!(batch.buckets.is_empty());
}

#[test]
fn snapshots_in_a_range_come_back_whole_and_in_order() {
    let mut store = Store::open_in_memory().unwrap();
    let mut want = Vec::new();
    for i in 0..4 {
        let mut s = snapshot_at(t0() + SignedDuration::from_mins(5 * i), 70.0 + i as f64);
        if i == 2 {
            s.breakdown = None;
        }
        want.push(s);
    }
    for s in want.iter().rev() {
        store.insert(s).unwrap();
    }
    let got = store
        .snapshots(want[1].fetched_at, want[3].fetched_at)
        .unwrap();
    assert_eq!(got, want[1..].to_vec());
    let before = t0() - SignedDuration::from_hours(1);
    assert!(store.snapshots(Timestamp::MIN, before).unwrap().is_empty());
}

/// `fixtures/schema-3.db` was written by the build before migration 4 (`f4b2837`): the fixture
/// snapshot fetched at 19:13:45Z and an ingest of `fixtures/jsonl`.
#[test]
fn a_schema_3_database_from_the_previous_build_is_upgraded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    fs::copy("tests/fixtures/schema-3.db", &path).unwrap();
    let jsonl = Path::new("tests/fixtures/jsonl");
    let direct = Ingester::new().ingest(jsonl).unwrap().buckets;
    assert!(!direct.is_empty());

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
    let s = parse_snapshot(FIXTURE, "2026-11-29T19:13:45Z".parse().unwrap()).unwrap();
    assert_eq!(store.latest().unwrap(), Some(s.clone()));
    assert_eq!(store.local_snapshots().unwrap(), std::slice::from_ref(&s));
    assert_eq!(
        store.latest_fetch().unwrap(),
        Some((s.fetched_at, String::new()))
    );
    assert_eq!(store.buckets(Timestamp::MIN).unwrap(), direct);
    assert_eq!(store.local_buckets().unwrap(), direct);

    let mut ingester = store.load_ingester().unwrap();
    let batch = store.ingest(&mut ingester, jsonl).unwrap();
    assert!(batch.buckets.is_empty());
    assert_eq!(store.buckets(Timestamp::MIN).unwrap(), direct);

    // New local tokens still add up now that the key includes the host.
    let more = dir.path().join("more");
    fs::create_dir_all(&more).unwrap();
    let first = &direct[0];
    append(
        &more.join("x.jsonl"),
        &response(&first.minute.to_string(), "new", &first.model, 3),
    );
    store.ingest(&mut Ingester::new(), &more).unwrap();
    let after = store.buckets(Timestamp::MIN).unwrap();
    assert_eq!(after[0].counts.output, first.counts.output + 3);
    assert_eq!(after.len(), direct.len());
    assert!(!store.exported("jupiter").unwrap());
    assert!(store.outbox().unwrap().is_empty());
}

#[test]
fn peer_fetches_lists_each_other_hosts_newest_reading() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.peer_fetches().unwrap().is_empty());
    store.insert(&snapshot_at(t0(), 10.0)).unwrap();
    assert!(store.peer_fetches().unwrap().is_empty());
    let at = |s: i64| t0() + SignedDuration::from_secs(s);
    store
        .import_readings(
            "b",
            &[snapshot_at(at(10), 11.0), snapshot_at(at(400), 12.0)],
            "b/readings.jsonl",
            1,
        )
        .unwrap();
    store
        .import_readings("a", &[snapshot_at(at(100), 11.0)], "a/readings.jsonl", 1)
        .unwrap();
    assert_eq!(
        store.peer_fetches().unwrap(),
        [("a".to_string(), at(100)), ("b".to_string(), at(400))]
    );
}

type Row = (String, String, Option<String>, u64, u64);

fn project_rows(store: &Store) -> Vec<Row> {
    store
        .local_project_buckets()
        .unwrap()
        .into_iter()
        .map(|b| {
            let minute = b.minute.strftime("%H:%M").to_string();
            (minute, b.model, b.project, b.counts.input, b.counts.output)
        })
        .collect()
}

fn row(minute: &str, model: &str, project: Option<&str>, input: u64, output: u64) -> Row {
    let project = project.map(|p| format!("/nonexistent-claude-usage/{p}"));
    (minute.into(), model.into(), project, input, output)
}

/// `fixtures/schema-4.db` was written by the build before migration 5 (`aeb1149`): the fixture
/// snapshot and an ingest of `fixtures/projects` while it also held `gone/s2.jsonl`, since
/// deleted. That file was read first and held a copy of `kept/s1.jsonl`'s response `d1` in a
/// later minute (10:03), and a response `g1` of its own.
#[test]
fn migration_5_gives_the_stored_buckets_their_projects_without_changing_totals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    fs::copy("tests/fixtures/schema-4.db", &path).unwrap();
    let (opus, fable, sonnet) = ("claude-opus-5-5", "claude-fable-5-2", "claude-sonnet-5-5");

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
    let totals = store.local_buckets().unwrap();
    assert_eq!(
        project_rows(&store),
        [
            row("10:00", opus, None, 20, 300),
            row("10:01", fable, None, 10, 30),
            row("10:03", opus, None, 10, 7),
            row("10:04", sonnet, None, 10, 50),
        ]
    );

    let ingester = store.load_ingester().unwrap();
    let recount = store.recount_projects(&ingester).unwrap().unwrap();
    assert_eq!(
        project_rows(&store),
        [
            row("10:00", opus, Some("alpha"), 10, 200),
            row("10:00", opus, Some("alpha/src"), 10, 100),
            // No `cwd` on its line.
            row("10:01", fable, None, 10, 30),
            // Counted in the minute of the copy that is gone, under the project of the one left.
            row("10:03", opus, Some("beta"), 10, 7),
            // Only in the file that is gone.
            row("10:04", sonnet, None, 10, 50),
        ]
    );
    assert_eq!(
        (recount.rows_before, recount.rows_after, recount.over),
        (4, 5, 0)
    );
    assert_eq!(
        (recount.tokens_with_project, recount.tokens_unknown),
        (337, 100)
    );
    assert_eq!(store.local_buckets().unwrap(), totals);
    assert_eq!(store.buckets(Timestamp::MIN).unwrap(), totals);
    assert!(store.outbox().unwrap().is_empty());

    // Once only, and the ingest state is kept, so the next ingest adds nothing.
    assert_eq!(store.load_ingester().unwrap().files, ingester.files);
    assert!(store.recount_projects(&ingester).unwrap().is_none());
    drop(store);
    let mut store = Store::open(&path).unwrap();
    let mut ingester = store.load_ingester().unwrap();
    assert!(store.recount_projects(&ingester).unwrap().is_none());
    let batch = store
        .ingest(&mut ingester, Path::new("tests/fixtures/projects"))
        .unwrap();
    assert!(batch.buckets.is_empty());
    assert_eq!(store.local_buckets().unwrap(), totals);
}

#[test]
fn a_new_database_has_nothing_to_recount() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    fs::create_dir_all(&logs).unwrap();
    append(
        &logs.join("s.jsonl"),
        &response("2026-11-20T10:00:00Z", "a", "claude-opus-5-5", 5),
    );
    let mut store = Store::open(&dir.path().join("usage.db")).unwrap();
    let mut ingester = Ingester::new();
    store.ingest(&mut ingester, &logs).unwrap();
    assert!(store.recount_projects(&ingester).unwrap().is_none());
}

#[test]
fn a_read_only_store_reads_schema_4_and_5_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.db");
    fs::copy("tests/fixtures/schema-4.db", &path).unwrap();
    let all = Timestamp::MIN;
    let end: Timestamp = "2027-01-01T00:00:00Z".parse().unwrap();

    let old = Store::open_read_only(&path).unwrap();
    assert_eq!(old.schema_version().unwrap(), 4);
    let buckets = old.project_buckets(all, end).unwrap();
    assert_eq!(buckets.len(), 4);
    assert!(buckets.iter().all(|b| b.project.is_none()));
    assert!(old.latest().unwrap().is_some());
    drop(old);

    let mut store = Store::open(&path).unwrap();
    let ingester = store.load_ingester().unwrap();
    store.recount_projects(&ingester).unwrap();
    drop(store);
    let new = Store::open_read_only(&path).unwrap();
    let buckets = new.project_buckets(all, end).unwrap();
    assert_eq!(buckets.len(), 5);
    let from: Timestamp = "2026-11-20T10:01:00Z".parse().unwrap();
    assert_eq!(new.project_buckets(from, end).unwrap().len(), 3);

    assert!(Store::open_read_only(&dir.path().join("missing.db")).is_err());
    assert!(!dir.path().join("missing.db").exists());
}
