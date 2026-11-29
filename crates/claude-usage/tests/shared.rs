use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use claude_usage::api::{ApiError, Credentials, Snapshot, parse_snapshot};
use claude_usage::daemon::{Outcome, Poll, Poller, Status};
use claude_usage::jsonl::{Bucket, Counts, Ingester};
use claude_usage::shared::Shared;
use claude_usage::store::Store;
use jiff::{SignedDuration, Timestamp};

const FIXTURE: &str = include_str!("fixtures/usage-2026-11-29.json");
const INTERVAL: Duration = Duration::from_secs(600);
const MAX: Duration = Duration::from_secs(30 * 60);

fn t0() -> Timestamp {
    "2026-11-29T19:13:45Z".parse().unwrap()
}

fn after(secs: i64) -> Timestamp {
    t0() + SignedDuration::from_secs(secs)
}

fn response(ts: &str, id: &str, model: &str, output: u64) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","requestId":"req_{id}","message":{{"id":"msg_{id}","model":"{model}","usage":{{"input_tokens":10,"output_tokens":{output}}}}}}}"#
    ) + "\n"
}

fn append(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn credentials() -> Result<Credentials, ApiError> {
    Ok(Credentials::new(
        "test-token".into(),
        t0() + SignedDuration::from_hours(8),
    ))
}

fn fixture_at(now: Timestamp) -> impl FnOnce(&Credentials) -> Result<Snapshot, ApiError> {
    move |_| Ok(parse_snapshot(FIXTURE, now).unwrap())
}

fn no_fetch(_: &Credentials) -> Result<Snapshot, ApiError> {
    panic!("the endpoint was called")
}

/// One machine: its state dir and logs under `root/<name>`, and the shared dir `root/shared`.
struct Host {
    name: String,
    root: PathBuf,
    poller: Poller,
}

impl Host {
    fn new(root: &Path, name: &str) -> Self {
        let poller = Self::open(root, name);
        Self {
            name: name.into(),
            root: root.into(),
            poller,
        }
    }

    fn open(root: &Path, name: &str) -> Poller {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("projects")).unwrap();
        let store = Store::open(&dir.join("usage.db")).unwrap();
        Poller::new(store, dir.join("state.json"), INTERVAL, MAX)
            .unwrap()
            .with_projects(dir.join("projects"))
            .unwrap()
            .with_shared(Shared::new(root.join("shared"), name.into()).unwrap())
    }

    fn restart(&mut self) {
        self.poller = Self::open(&self.root, &self.name);
    }

    fn log(&self) -> PathBuf {
        self.root.join(&self.name).join("projects/p/s.jsonl")
    }

    fn poll(&mut self, now: Timestamp) -> Poll {
        let poll = self
            .poller
            .poll(now, credentials(), fixture_at(now))
            .unwrap();
        assert!(poll.warnings.is_empty(), "{:?}", poll.warnings);
        poll
    }

    fn buckets(&self) -> Vec<Bucket> {
        self.poller.store().buckets(Timestamp::MIN).unwrap()
    }
}

fn root() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join("shared")).unwrap();
    (tmp, root)
}

/// Each host's own logs counted directly, summed per minute and model.
fn direct_sum(hosts: &[&Host]) -> Vec<Bucket> {
    let mut sum: BTreeMap<(Timestamp, String), Counts> = BTreeMap::new();
    for h in hosts {
        let batch = Ingester::new()
            .ingest(&h.root.join(&h.name).join("projects"))
            .unwrap();
        for b in batch.buckets {
            sum.entry((b.minute, b.model)).or_default().add(&b.counts);
        }
    }
    sum.into_iter()
        .map(|((minute, model), counts)| Bucket {
            minute,
            model,
            counts,
        })
        .collect()
}

fn two_hosts_with_logs(root: &Path) -> (Host, Host) {
    let a = Host::new(root, "a");
    let b = Host::new(root, "b");
    append(
        &a.log(),
        &(response("2026-11-29T10:00:10Z", "A1", "claude-opus-5-5", 100)
            + &response("2026-11-29T10:01:10Z", "A2", "claude-fable-5-2", 7)),
    );
    // Same minute and model as A1 on another machine: the buckets add up.
    append(
        &b.log(),
        &(response("2026-11-29T10:00:30Z", "B1", "claude-opus-5-5", 40)
            + &response("2026-11-29T11:00:00Z", "B2", "claude-opus-5-5", 3)),
    );
    (a, b)
}

#[test]
fn merged_buckets_equal_the_sum_of_each_hosts_own() {
    let (_tmp, root) = root();
    let (mut a, mut b) = two_hosts_with_logs(&root);

    let first = a.poll(t0());
    assert_eq!(first.outcome, Outcome::Ok);
    let sh = first.state.shared.clone().unwrap();
    assert_eq!(sh.skipped, None);
    assert_eq!(sh.snapshot_from.as_deref(), Some("a"));

    let second = b.poll(after(60));
    assert_eq!(second.outcome, Outcome::Skipped);
    assert_eq!(second.state.status, Status::Ok);
    assert_eq!(second.state.snapshot, first.state.snapshot);
    let sh = second.state.shared.clone().unwrap();
    assert_eq!(sh.snapshot_from.as_deref(), Some("a"));
    assert!(sh.skipped.unwrap().contains("a read the usage 60s ago"));
    let import = sh.import.unwrap();
    assert_eq!(
        (import.hosts, import.readings, import.bucket_lines),
        (1, 1, 2)
    );
    assert!(second.log.contains("skipped the poll"), "{}", second.log);

    a.poll(after(120));
    let want = direct_sum(&[&a, &b]);
    assert_eq!(want.len(), 3);
    assert_eq!(a.buckets(), want);
    assert_eq!(b.buckets(), want);
    let opus = &want[0];
    assert_eq!(
        (opus.model.as_str(), opus.counts.output),
        ("claude-opus-5-5", 140)
    );
}

#[test]
fn nothing_doubles_on_reimport_or_after_a_restart() {
    let (_tmp, root) = root();
    let (mut a, mut b) = two_hosts_with_logs(&root);
    a.poll(t0());
    b.poll(after(60));
    a.poll(after(120));
    let want = direct_sum(&[&a, &b]);

    for i in 0..2 {
        a.poll(after(180 + i));
        b.poll(after(180 + i));
    }
    assert_eq!(a.buckets(), want);
    assert_eq!(b.buckets(), want);

    a.restart();
    b.restart();
    a.poll(after(300));
    b.poll(after(300));
    assert_eq!(a.buckets(), want);
    assert_eq!(b.buckets(), want);
    assert_eq!(
        a.poller.store().snapshots(t0(), after(1000)).unwrap().len(),
        1
    );
    assert_eq!(
        b.poller.store().snapshots(t0(), after(1000)).unwrap().len(),
        1
    );

    // New tokens on one host arrive on the other as exactly the increase.
    append(
        &a.log(),
        &response("2026-11-29T10:00:50Z", "A3", "claude-opus-5-5", 5),
    );
    a.poll(after(400));
    b.poll(after(400));
    let want = direct_sum(&[&a, &b]);
    assert_eq!(want[0].counts.output, 145);
    assert_eq!(a.buckets(), want);
    assert_eq!(b.buckets(), want);
}

#[test]
fn a_file_that_shrank_is_read_again_from_the_start() {
    let (_tmp, root) = root();
    let (mut a, mut b) = two_hosts_with_logs(&root);
    a.poll(t0());
    append(
        &a.log(),
        &response("2026-11-29T10:00:50Z", "A3", "claude-opus-5-5", 5),
    );
    a.poll(after(30));
    b.poll(after(60));
    let want = direct_sum(&[&a, &b]);
    assert_eq!(b.buckets(), want);

    // The same month's tokens written in fewer lines, as a fresh export would write them.
    let file = root.join("shared/a/buckets-2026-11.jsonl");
    let before = fs::read_to_string(&file).unwrap();
    assert_eq!(before.lines().count(), 3);
    let mut lines = String::new();
    for b in a.poller.store().local_buckets().unwrap() {
        lines.push_str(&claude_usage::shared::bucket_line(&b).unwrap());
        lines.push('\n');
    }
    assert!(lines.len() < before.len());
    fs::write(&file, lines).unwrap();

    b.poll(after(90));
    assert_eq!(b.buckets(), want);
}

#[test]
fn a_partial_line_completes_on_the_next_read() {
    let (_tmp, root) = root();
    let mut a = Host::new(&root, "a");
    let file = root.join("shared/c/buckets-2026-11.jsonl");
    let line = |model: &str, output: u64| {
        format!(
            r#"{{"minute":"2026-11-29T10:00:00Z","model":"{model}","input":1,"output":{output},"cache_write_5m":0,"cache_write_1h":0,"cache_read":0}}"#
        ) + "\n"
    };
    let second = line("claude-fable-5-2", 9);
    let (head, tail) = second.split_at(30);
    append(
        &file,
        &(line("claude-opus-5-5", 4)
            + "not json\n"
            + &line("x", 1).replace("2026-11", "2026-10")
            + head),
    );

    let poll = a.poll(t0());
    let import = poll.state.shared.unwrap().import.unwrap();
    assert_eq!((import.bucket_lines, import.malformed_lines), (1, 2));
    let models: Vec<_> = a
        .buckets()
        .into_iter()
        .map(|b| (b.model, b.counts.output))
        .collect();
    assert_eq!(models, [("claude-opus-5-5".to_string(), 4)]);

    append(&file, tail);
    let poll = a.poll(after(10));
    let import = poll.state.shared.unwrap().import.unwrap();
    assert_eq!((import.bucket_lines, import.malformed_lines), (1, 0));
    let models: Vec<_> = a
        .buckets()
        .into_iter()
        .map(|b| (b.model, b.counts.output))
        .collect();
    assert_eq!(
        models,
        [
            ("claude-fable-5-2".to_string(), 9),
            ("claude-opus-5-5".to_string(), 4)
        ]
    );
}

#[test]
fn the_poll_is_skipped_while_any_hosts_reading_is_fresh() {
    let (_tmp, root) = root();
    let mut a = Host::new(&root, "a");
    let mut b = Host::new(&root, "b");
    let first = a.poll(t0());
    assert!(first.delay >= INTERVAL && first.delay < INTERVAL + INTERVAL / 20);

    // Under 80% of the interval since a's reading: b doesn't call the endpoint.
    let skipped = b.poller.poll(after(479), credentials(), no_fetch).unwrap();
    assert_eq!(skipped.outcome, Outcome::Skipped);
    assert!(skipped.delay >= INTERVAL && skipped.delay < INTERVAL + INTERVAL / 20);
    // A restarted a skips on its own fresh reading too.
    a.restart();
    let own = a.poller.poll(after(100), credentials(), no_fetch).unwrap();
    assert!(
        own.state
            .shared
            .unwrap()
            .skipped
            .unwrap()
            .contains("this host")
    );

    let polled = b.poll(after(481));
    assert_eq!(polled.outcome, Outcome::Ok);
    assert_eq!(polled.state.fetched_at, Some(after(481)));
    let a_sees = a.poll(after(600));
    assert_eq!(a_sees.outcome, Outcome::Skipped);
    assert_eq!(a_sees.state.fetched_at, Some(after(481)));
    assert_eq!(
        a_sees.state.shared.unwrap().snapshot_from.as_deref(),
        Some("b")
    );
}

#[test]
fn the_later_host_waits_to_poll_half_an_interval_after_the_first() {
    let (_tmp, root) = root();
    let mut a = Host::new(&root, "a");
    let mut b = Host::new(&root, "b");
    a.poll(t0());
    // b sees a's reading 100 s old: it aims for 300 s after it, so waits 200 s more.
    let skipped = b.poller.poll(after(100), credentials(), no_fetch).unwrap();
    assert_eq!(skipped.outcome, Outcome::Skipped);
    let extra = INTERVAL + Duration::from_secs(200);
    assert!(skipped.delay >= extra && skipped.delay < extra + INTERVAL / 20);
    // a is first by name: it keeps its interval whatever b's readings are.
    b.poll(after(450));
    let polled = a.poll(after(600));
    assert_eq!(polled.outcome, Outcome::Ok);
    assert!(polled.delay >= INTERVAL && polled.delay < INTERVAL + INTERVAL / 20);
}

#[test]
fn readings_within_a_second_of_a_stored_one_are_not_imported() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .insert(&parse_snapshot(FIXTURE, t0()).unwrap())
        .unwrap();
    let near = parse_snapshot(FIXTURE, t0() + SignedDuration::from_millis(900)).unwrap();
    let apart = parse_snapshot(FIXTURE, after(2)).unwrap();
    let stored = store
        .import_readings("b", &[near, apart.clone()], "b/readings-2026-11.jsonl", 10)
        .unwrap();
    assert_eq!(stored, 1);
    assert_eq!(store.latest().unwrap(), Some(apart));
    assert_eq!(store.latest_fetch().unwrap(), Some((after(2), "b".into())));
    assert_eq!(store.local_snapshots().unwrap().len(), 1);
}

#[test]
fn history_from_before_sharing_is_exported_once() {
    let (_tmp, root) = root();
    let dir = root.join("a");
    fs::create_dir_all(dir.join("projects")).unwrap();
    append(
        &dir.join("projects/p/s.jsonl"),
        &response("2026-11-29T10:00:10Z", "A1", "claude-opus-5-5", 100),
    );
    {
        let store = Store::open(&dir.join("usage.db")).unwrap();
        let mut alone = Poller::new(store, dir.join("state.json"), INTERVAL, MAX)
            .unwrap()
            .with_projects(dir.join("projects"))
            .unwrap();
        alone.poll(t0(), credentials(), fixture_at(t0())).unwrap();
    }

    let mut a = Host::new(&root, "a");
    let poll = a
        .poller
        .poll(after(700), credentials(), fixture_at(after(700)))
        .unwrap();
    assert_eq!(poll.state.shared.unwrap().exported_lines, 3);
    let buckets = fs::read_to_string(root.join("shared/a/buckets-2026-11.jsonl")).unwrap();
    let readings = fs::read_to_string(root.join("shared/a/readings-2026-11.jsonl")).unwrap();
    assert_eq!(buckets.lines().count(), 1);
    assert_eq!(readings.lines().count(), 2);
    a.restart();
    a.poll(after(1400));
    let readings = fs::read_to_string(root.join("shared/a/readings-2026-11.jsonl")).unwrap();
    assert_eq!(readings.lines().count(), 3);

    let mut b = Host::new(&root, "b");
    b.poller.poll(after(1500), credentials(), no_fetch).unwrap();
    assert_eq!(b.buckets(), a.buckets());
    assert_eq!(
        b.poller.store().snapshots(t0(), after(2000)).unwrap().len(),
        3
    );
}

#[test]
fn a_missing_shared_dir_means_working_alone_until_it_appears() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut a = Host::new(root, "a");
    let poll = a
        .poller
        .poll(t0(), credentials(), fixture_at(t0()))
        .unwrap();
    assert_eq!(poll.outcome, Outcome::Ok);
    assert_eq!(poll.warnings.len(), 1, "{:?}", poll.warnings);
    assert!(poll.warnings[0].contains("doesn't exist"));
    assert!(!root.join("shared").exists());

    fs::create_dir(root.join("shared")).unwrap();
    let poll = a.poll(after(700));
    assert_eq!(poll.state.shared.unwrap().exported_lines, 2);
    let readings = fs::read_to_string(root.join("shared/a/readings-2026-11.jsonl")).unwrap();
    assert_eq!(readings.lines().count(), 2);
}

fn response_in(ts: &str, id: &str, output: u64, cwd: &str) -> String {
    response(ts, id, "claude-opus-5-5", output).replacen(
        r#","message""#,
        &format!(r#","cwd":"{cwd}","message""#),
        1,
    )
}

fn by_project(store: &Store) -> Vec<(Option<String>, u64)> {
    let mut sums: BTreeMap<Option<String>, u64> = BTreeMap::new();
    for b in store
        .project_buckets(Timestamp::MIN, Timestamp::MAX)
        .unwrap()
    {
        *sums.entry(b.project).or_default() += b.counts.output;
    }
    sums.into_iter().collect()
}

#[test]
fn projects_go_through_the_export_and_old_lines_import_as_unknown() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (alpha, beta) = (
        "/nonexistent-claude-usage/alpha",
        "/nonexistent-claude-usage/beta",
    );
    let mut a = Host::new(root, "a");
    append(
        &a.log(),
        &(response_in("2026-11-29T10:00:10Z", "A1", 100, alpha)
            + &response_in("2026-11-29T10:00:20Z", "A2", 20, beta)
            + &response("2026-11-29T10:00:30Z", "A3", "claude-opus-5-5", 3)),
    );
    // Before the shared dir exists: the history export writes these.
    a.poller
        .poll(t0(), credentials(), fixture_at(t0()))
        .unwrap();
    fs::create_dir(root.join("shared")).unwrap();
    a.poll(after(700));
    // After it: the outbox writes these.
    append(
        &a.log(),
        &response_in("2026-11-29T10:01:00Z", "A4", 4000, beta),
    );
    a.poll(after(1400));

    let lines = fs::read_to_string(root.join("shared/a/buckets-2026-11.jsonl")).unwrap();
    let with_project = lines.lines().filter(|l| l.contains(r#""project""#)).count();
    assert_eq!((lines.lines().count(), with_project), (4, 3));

    // A peer from before projects writes lines without them.
    append(
        &root.join("shared/old/buckets-2026-11.jsonl"),
        &(r#"{"minute":"2026-11-29T10:00:00Z","model":"claude-opus-5-5","input":1,"output":50000,"cache_write_5m":0,"cache_write_1h":0,"cache_read":0}"#.to_string() + "\n"),
    );
    let mut b = Host::new(root, "b");
    b.poller.poll(after(1500), credentials(), no_fetch).unwrap();
    let want = vec![
        (None, 50003),
        (Some(alpha.to_string()), 100),
        (Some(beta.to_string()), 4020),
    ];
    assert_eq!(by_project(b.poller.store()), want);
    assert_eq!(b.buckets().len(), 2);
}
