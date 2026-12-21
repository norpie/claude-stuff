use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use claude_usage::daemon::{self, LimitForecast, ResetState, State};
use claude_usage::jsonl::{Counts, Ingester, totals_by_model};
use claude_usage::predict::{Scope, Weights};
use claude_usage::spend::{Buckets, Rates, Tally};
use jiff::Timestamp;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spend")
}

fn files() -> [PathBuf; 3] {
    [
        dir().join("session.jsonl"),
        dir().join("session/subagents/agent-a1.jsonl"),
        dir().join("session/subagents/agent-a2.jsonl"),
    ]
}

fn state() -> State {
    daemon::read_state(&dir().join("state.json")).unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("spend")
        .join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn tally_all() -> Tally {
    let mut tally = Tally::new();
    for f in files() {
        assert!(tally.read(&f).unwrap());
    }
    tally
}

fn merged<'a>(buckets: impl IntoIterator<Item = &'a Buckets>) -> Buckets {
    let mut out = Buckets::new();
    for b in buckets {
        for (k, c) in b {
            out.entry(k.clone()).or_default().add(c);
        }
    }
    out
}

/// The fixture weights: list prices, as the fixture is from before the limits' own cache-read
/// weight, and the state's factor for Fable.
fn weights() -> Weights {
    Weights {
        factors: vec![(Scope::Model("fable".into()), 2.0)],
        ..Weights::list()
    }
}

#[test]
fn tally_matches_the_ingester() {
    let tally = tally_all();
    let mut ingester = Ingester::new();
    let batch = ingester.ingest(&dir()).unwrap();
    let from_ingester = totals_by_model(&batch.buckets);

    let all = files().map(|f| tally.buckets(&f).unwrap().clone());
    let merged = merged(&all);
    let mut from_tally: std::collections::BTreeMap<String, Counts> = Default::default();
    for ((_, model), c) in &merged {
        from_tally.entry(model.clone()).or_default().add(c);
    }
    assert_eq!(from_tally, from_ingester);
    let minutes: Vec<_> = batch
        .buckets
        .iter()
        .map(|b| ((b.minute, b.model.clone()), b.counts))
        .collect();
    assert_eq!(merged.into_iter().collect::<Vec<_>>(), minutes);
}

#[test]
fn spend_is_the_weighted_window_over_the_ingesters_buckets() {
    let rates = Rates::from_state(&state()).unwrap();
    let tally = tally_all();
    let all = files().map(|f| tally.buckets(&f).unwrap().clone());
    let spend = rates.spend(&all);

    let mut ingester = Ingester::new();
    let batch = ingester.ingest(&dir()).unwrap();
    let start = at("2026-12-02T23:00:00Z");
    let w = weights();
    let in_window = batch.buckets.iter().filter(|b| b.minute >= start);
    let expect_all: f64 = in_window
        .clone()
        .map(|b| w.weigh(&b.model, &b.counts))
        .sum::<f64>()
        * 0.5;
    let expect_fable: f64 = in_window
        .filter(|b| b.model.contains("fable"))
        .map(|b| w.weigh(&b.model, &b.counts))
        .sum::<f64>()
        * 0.25;
    assert!(expect_all > 0.0 && expect_fable > 0.0);
    assert!((spend.all - expect_all).abs() < 1e-12, "{spend:?}");
    assert_eq!(spend.scoped.len(), 1);
    assert_eq!(spend.scoped[0].0, "Fable");
    assert!((spend.scoped[0].1 - expect_fable).abs() < 1e-12);

    // The response before the window is in the buckets but not in the figure.
    let everything: f64 = batch
        .buckets
        .iter()
        .map(|b| w.weigh(&b.model, &b.counts))
        .sum::<f64>()
        * 0.5;
    assert!(everything > spend.all);
}

#[test]
fn fable_only_buckets_scale_by_the_ratio_of_the_two_scales() {
    let mut s = state();
    for (key, new) in [("weekly_all", 0.0233), ("weekly_scoped:Fable", 0.0482)] {
        match s.forecasts.get_mut(key) {
            Some(Some(LimitForecast::Projected { scale, .. })) => *scale = Some(new),
            other => panic!("{other:?}"),
        }
    }
    s.factors.insert("fable".into(), 1.98);
    let rates = Rates::from_state(&s).unwrap();

    let tally = tally_all();
    let fable_file: Buckets = tally
        .buckets(&files()[0])
        .unwrap()
        .iter()
        .filter(|((_, model), _)| model.contains("fable"))
        .map(|(k, c)| (k.clone(), *c))
        .collect();
    let spend = rates.spend([&fable_file]);

    let start = at("2026-12-02T23:00:00Z");
    let w = Weights {
        factors: vec![(Scope::Model("fable".into()), 1.98)],
        ..Weights::list()
    };
    let dollars: f64 = fable_file
        .iter()
        .filter(|((minute, model), _)| *minute >= start && model.contains("fable"))
        .map(|((_, model), c)| w.weigh(model, c))
        .sum();
    assert!(dollars > 0.0);
    let (name, scoped) = &spend.scoped[0];
    assert_eq!(name, "Fable");
    assert!((scoped - dollars * 0.0482).abs() < 1e-12, "{spend:?}");

    assert!((spend.all - dollars * 0.0233).abs() < 1e-12);
    assert!((scoped / spend.all - 0.0482 / 0.0233).abs() < 1e-9);
    assert!((scoped / spend.all - 2.07).abs() < 0.01);
}

#[test]
fn a_response_in_two_files_counts_once() {
    let tally = tally_all();
    let main = tally.buckets(&files()[0]).unwrap();
    let agent2 = tally.buckets(&files()[2]).unwrap();
    let fable = |b: &Buckets| b.iter().filter(|((_, m), _)| m.contains("fable")).count();
    assert_eq!(fable(main), 1);
    assert_eq!(fable(agent2), 0);
}

#[test]
fn window_start_follows_the_reset_and_a_weekly_reset_inside_it() {
    let rates = Rates::from_state(&state()).unwrap();
    let starts: Vec<_> = rates.limits().map(|l| (l.key.as_str(), l.start)).collect();
    // The scoped limit's reset is 0.3 s before the minute; both round to it.
    assert_eq!(
        starts,
        vec![
            ("weekly_all", at("2026-12-02T23:00:00Z")),
            ("weekly_scoped:Fable", at("2026-12-02T23:00:00Z")),
        ]
    );

    let mut s = state();
    let reset = |when: &str, kind: &str| ResetState {
        at: at(when),
        before: at(when),
        after: at(when),
        kind: kind.into(),
        model: None,
        zeroed: "all".into(),
        from: 40.0,
        to: 2.0,
        ambiguous: false,
    };
    s.resets.insert(
        "weekly_all".into(),
        vec![
            reset("2026-12-03T06:00:00Z", "weekly"),
            reset("2026-12-04T00:00:00Z", "weekly"),
            reset("2026-12-04T12:00:00Z", "model"),
            reset("2026-11-20T00:00:00Z", "weekly"),
        ],
    );
    let rates = Rates::from_state(&s).unwrap();
    let starts: Vec<_> = rates.limits().map(|l| l.start).collect();
    // `weekly_scoped:Fable` has no resets of its own.
    assert_eq!(
        starts,
        vec![at("2026-12-04T00:00:00Z"), at("2026-12-02T23:00:00Z")]
    );

    let tally = tally_all();
    let all = files().map(|f| tally.buckets(&f).unwrap().clone());
    let spend = rates.spend(&all);
    // Everything in the fixture is before the all-models window now; Fable's still has its response.
    assert_eq!(spend.all, 0.0);
    assert_eq!(spend.scoped.len(), 1);
}

#[test]
fn a_state_with_its_own_cache_read_weight_is_read_with_it() {
    let mut s = state();
    s.cache_read_weight = Some(0.033);
    let rates = Rates::from_state(&s);
    assert!(rates.is_none(), "`scale` doesn't go with that weight");
    for (key, fitted) in [("weekly_all", 0.7), ("weekly_scoped:Fable", 0.35)] {
        match s.forecasts.get_mut(key) {
            Some(Some(LimitForecast::Projected { limit_scale, .. })) => *limit_scale = Some(fitted),
            other => panic!("{other:?}"),
        }
    }
    let tally = tally_all();
    let all = files().map(|f| tally.buckets(&f).unwrap().clone());
    let spend = Rates::from_state(&s).unwrap().spend(&all);
    let start = at("2026-12-02T23:00:00Z");
    let total = |w: &Weights, only: &str| -> f64 {
        merged(&all)
            .iter()
            .filter(|((minute, model), _)| *minute >= start && model.contains(only))
            .map(|((_, model), c)| w.weigh(model, c))
            .sum()
    };
    let w = weights().with_cache_read(0.033);
    assert!(total(&w, "") < total(&weights(), ""));
    assert!((spend.all - 0.7 * total(&w, "")).abs() < 1e-12, "{spend:?}");
    assert!((spend.scoped[0].1 - 0.35 * total(&w, "fable")).abs() < 1e-12);
}

#[test]
fn no_scale_for_weekly_all_gives_no_rates() {
    let mut s = state();
    match s.forecasts.get_mut("weekly_all") {
        Some(Some(LimitForecast::Projected { scale, .. })) => *scale = None,
        other => panic!("{other:?}"),
    }
    assert!(Rates::from_state(&s).is_none());

    // A scoped limit without a scale is left out; the all-models figure stays.
    let mut s = state();
    match s.forecasts.get_mut("weekly_scoped:Fable") {
        Some(Some(LimitForecast::Projected { scale, .. })) => *scale = None,
        other => panic!("{other:?}"),
    }
    let rates = Rates::from_state(&s).unwrap();
    assert_eq!(rates.limits().count(), 1);
    let tally = tally_all();
    let all = files().map(|f| tally.buckets(&f).unwrap().clone());
    assert!(rates.spend(&all).scoped.is_empty());
}

fn response(id: &str, ts: &str, output: u64) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","requestId":"r_{id}","message":{{"id":"m_{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":{output}}}}}}}"#
    )
}

fn output_total(tally: &Tally, path: &Path) -> u64 {
    tally
        .buckets(path)
        .map_or(0, |b| b.values().map(|c| c.output).sum())
}

#[test]
fn reads_only_appended_lines_and_waits_for_a_whole_one() {
    let dir = scratch("append");
    let path = dir.join("s.jsonl");
    let mut tally = Tally::new();
    let a = response("a", "2026-12-03T10:00:00Z", 10);
    let b = response("b", "2026-12-03T10:01:00Z", 20);

    fs::write(&path, format!("{a}\n{}", &b[..40])).unwrap();
    assert!(tally.read(&path).unwrap());
    assert_eq!(output_total(&tally, &path), 10);
    assert!(!tally.read(&path).unwrap());

    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(f, "{}", &b[40..]).unwrap();
    assert!(tally.read(&path).unwrap());
    assert_eq!(output_total(&tally, &path), 30);

    // A line that isn't an assistant response is passed over without a change.
    writeln!(f, r#"{{"type":"user","timestamp":"2026-12-03T10:02:00Z"}}"#).unwrap();
    assert!(!tally.read(&path).unwrap());
    // The same response again, no bigger: nothing new.
    writeln!(f, "{a}").unwrap();
    assert!(!tally.read(&path).unwrap());
    assert_eq!(output_total(&tally, &path), 30);
}

#[test]
fn a_shorter_file_is_read_again_from_the_start() {
    let dir = scratch("shorter");
    let path = dir.join("s.jsonl");
    let other = dir.join("o.jsonl");
    let mut tally = Tally::new();
    let a = response("a", "2026-12-03T10:00:00Z", 10);
    let b = response("b", "2026-12-03T10:01:00Z", 20);
    let c = response("c", "2026-12-03T10:02:00Z", 40);

    fs::write(&path, format!("{a}\n{b}\n")).unwrap();
    fs::write(&other, format!("{c}\n")).unwrap();
    tally.read(&path).unwrap();
    tally.read(&other).unwrap();
    assert_eq!(output_total(&tally, &path), 30);

    fs::write(&path, format!("{a}\n")).unwrap();
    assert!(tally.read(&path).unwrap());
    assert_eq!(output_total(&tally, &path), 10);
    // The other file is untouched.
    assert_eq!(output_total(&tally, &other), 40);

    // The dropped response counts again if the file grows back.
    fs::write(&path, format!("{a}\n{b}\n")).unwrap();
    tally.read(&path).unwrap();
    assert_eq!(output_total(&tally, &path), 30);
}

#[test]
fn a_missing_file_is_an_error_and_forget_drops_a_file() {
    let dir = scratch("missing");
    let path = dir.join("s.jsonl");
    let mut tally = Tally::new();
    assert!(tally.read(&path).is_err());
    fs::write(
        &path,
        format!("{}\n", response("a", "2026-12-03T10:00:00Z", 5)),
    )
    .unwrap();
    tally.read(&path).unwrap();
    tally.forget(&path);
    assert!(tally.buckets(&path).is_none());
}

#[test]
fn buckets_inside_a_promotion_count_at_its_factor() {
    let rates = Rates::from_state(&state()).unwrap();
    let counts = Counts {
        input: 1_000_000,
        ..Counts::default()
    };
    let model = "claude-opus-5-5".to_string();
    let bucket = |minute: &str| Buckets::from([((at(minute), model.clone()), counts)]);
    let before = rates.spend([&bucket("2026-12-21T18:59:00Z")]);
    let after = rates.spend([&bucket("2026-12-21T19:00:00Z")]);
    assert!(before.all > 0.0);
    assert!(
        (after.all - before.all / 2.0).abs() < 1e-12,
        "{before:?} {after:?}"
    );
    let ended = rates.spend([&bucket("2027-01-04T00:00:00Z")]);
    assert!((ended.all - before.all).abs() < 1e-12);
}
