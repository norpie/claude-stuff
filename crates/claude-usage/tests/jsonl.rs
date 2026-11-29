use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use claude_usage::jsonl::{Bucket, Counts, Ingester, totals_by_model};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jsonl")
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("jsonl")
        .join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn counts(input: u64, output: u64, w5m: u64, w1h: u64, read: u64) -> Counts {
    Counts {
        input,
        output,
        cache_write_5m: w5m,
        cache_write_1h: w1h,
        cache_read: read,
    }
}

fn bucket<'a>(buckets: &'a [Bucket], minute: &str, model: &str) -> Option<&'a Counts> {
    buckets
        .iter()
        .find(|b| b.minute.to_string() == minute && b.model == model)
        .map(|b| &b.counts)
}

const RESPONSE_A: Counts = Counts {
    input: 3,
    output: 100,
    cache_write_5m: 0,
    cache_write_1h: 50,
    cache_read: 1000,
};

#[test]
fn totals_over_the_fixture_tree() {
    let mut ingester = Ingester::new();
    let batch = ingester.ingest(&fixtures()).unwrap();
    let totals = totals_by_model(&batch.buckets);

    // A once (despite two lines in s1 and a copy in s2), plus B's two message iterations.
    assert_eq!(totals["claude-opus-5-5"], counts(7, 130, 20, 80, 2100));
    // B's advisor iteration.
    assert_eq!(totals["claude-fable-5-1"], counts(4000, 300, 0, 0, 0));
    assert_eq!(totals["claude-haiku-5-5"], counts(5, 6, 8, 0, 7));
    assert_eq!(totals["claude-fable-5-2"], counts(1, 2, 0, 4, 3));
    assert!(!totals.contains_key("<synthetic>"));
    assert_eq!(totals.len(), 4);
    assert_eq!(batch.malformed_lines, 1);
    assert_eq!(batch.files_read, 3);
    assert_eq!(ingester.files.len(), 3);
}

#[test]
fn multi_line_response_counted_once_in_its_first_minute() {
    let batch = Ingester::new().ingest(&fixtures()).unwrap();
    assert_eq!(
        bucket(&batch.buckets, "2026-11-20T10:00:00Z", "claude-opus-5-5"),
        Some(&RESPONSE_A)
    );
    // A's second line is at 10:01:03; only B belongs to that minute.
    assert_eq!(
        bucket(&batch.buckets, "2026-11-20T10:01:00Z", "claude-opus-5-5"),
        Some(&counts(4, 30, 20, 30, 1100))
    );
}

#[test]
fn duplicate_across_files_counted_once_even_when_read_later() {
    let root = scratch("duplicate");
    fs::create_dir_all(root.join("proj-a")).unwrap();
    fs::copy(
        fixtures().join("proj-a/s1.jsonl"),
        root.join("proj-a/s1.jsonl"),
    )
    .unwrap();

    let mut ingester = Ingester::new();
    let first = ingester.ingest(&root).unwrap();
    assert_eq!(
        bucket(&first.buckets, "2026-11-20T10:00:00Z", "claude-opus-5-5"),
        Some(&RESPONSE_A)
    );

    fs::create_dir_all(root.join("proj-b")).unwrap();
    fs::copy(
        fixtures().join("proj-b/s2.jsonl"),
        root.join("proj-b/s2.jsonl"),
    )
    .unwrap();
    let second = ingester.ingest(&root).unwrap();
    assert_eq!(second.buckets.len(), 1, "{:?}", second.buckets);
    assert_eq!(second.buckets[0].model, "claude-fable-5-2");
}

#[test]
fn subagent_transcripts_are_read() {
    let batch = Ingester::new().ingest(&fixtures()).unwrap();
    assert_eq!(
        bucket(&batch.buckets, "2026-11-20T10:02:00Z", "claude-haiku-5-5"),
        Some(&counts(5, 6, 8, 0, 7))
    );
}

#[test]
fn malformed_line_is_skipped_and_later_lines_still_count() {
    let batch = Ingester::new().ingest(&fixtures()).unwrap();
    assert_eq!(batch.malformed_lines, 1);
    assert!(bucket(&batch.buckets, "2026-11-20T10:01:00Z", "claude-fable-5-1").is_some());
}

#[test]
fn partial_last_line_waits_for_the_next_read_and_state_survives_serde() {
    let root = scratch("partial");
    let source = fs::read_to_string(fixtures().join("proj-b/s2.jsonl")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let last = lines[2];
    let (head, tail) = last.split_at(last.len() / 2);
    let path = root.join("s.jsonl");
    fs::write(&path, format!("{}\n{}\n{head}", lines[0], lines[1])).unwrap();

    let mut ingester = Ingester::new();
    let first = ingester.ingest(&root).unwrap();
    assert_eq!(first.malformed_lines, 0);
    assert_eq!(totals_by_model(&first.buckets).len(), 1);
    assert_eq!(
        bucket(&first.buckets, "2026-11-20T10:00:00Z", "claude-opus-5-5"),
        Some(&RESPONSE_A)
    );

    let saved = serde_json::to_string(&ingester).unwrap();
    let mut ingester: Ingester = serde_json::from_str(&saved).unwrap();

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(file, "{tail}").unwrap();
    drop(file);
    let second = ingester.ingest(&root).unwrap();
    assert_eq!(second.malformed_lines, 0);
    assert_eq!(second.buckets.len(), 1);
    assert_eq!(
        bucket(&second.buckets, "2026-11-20T10:05:00Z", "claude-fable-5-2"),
        Some(&counts(1, 2, 0, 4, 3))
    );

    let third = ingester.ingest(&root).unwrap();
    assert!(third.buckets.is_empty());
    assert_eq!(third.files_read, 0);
}

#[test]
fn second_ingest_with_nothing_appended_is_empty() {
    let mut ingester = Ingester::new();
    ingester.ingest(&fixtures()).unwrap();
    let again = ingester.ingest(&fixtures()).unwrap();
    assert!(again.buckets.is_empty());
    assert_eq!(again.files_read, 0);
    assert_eq!(again.malformed_lines, 0);
}

#[test]
fn deleted_file_drops_its_offset_but_keeps_its_responses() {
    let root = scratch("deleted");
    fs::copy(fixtures().join("proj-b/s2.jsonl"), root.join("a.jsonl")).unwrap();
    let mut ingester = Ingester::new();
    ingester.ingest(&root).unwrap();
    fs::remove_file(root.join("a.jsonl")).unwrap();
    ingester.ingest(&root).unwrap();
    assert!(ingester.files.is_empty());

    fs::copy(fixtures().join("proj-b/s2.jsonl"), root.join("b.jsonl")).unwrap();
    assert!(ingester.ingest(&root).unwrap().buckets.is_empty());
}
