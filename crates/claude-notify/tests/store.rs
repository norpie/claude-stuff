use claude_notify::store::{Question, Status, Store, fmt_secs};
use jiff::Timestamp;

const T0: i64 = 1_796_040_000;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_second(T0 + secs).unwrap()
}

fn question(id: &str, session: &str) -> Question {
    Question {
        id: id.into(),
        session: Some(session.into()),
        process: None,
        project: "claude".into(),
        question: "Deploy now?".into(),
        options: vec!["yes".into(), "no".into()],
        reply_topic: format!("claude-reply-{id}"),
        asked_at: T0,
        timeout_secs: 600,
        answer: None,
        answered_at: None,
        delivered_at: None,
        held_at: None,
    }
}

#[test]
fn a_question_round_trips_and_is_open_until_its_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let q = question("q1", "s1");
    store.insert(&q).unwrap();
    let got = store.get("q1").unwrap().unwrap();
    assert_eq!(got, q);
    assert_eq!(got.status(at(599)), Status::Open);
    assert_eq!(got.status(at(600)), Status::TimedOut);
    assert_eq!(store.get("nope").unwrap(), None);
    assert_eq!(
        store.open_questions(at(10)).unwrap(),
        std::slice::from_ref(&q)
    );
    assert!(store.open_questions(at(600)).unwrap().is_empty());
}

#[test]
fn only_an_option_is_recorded_and_only_while_open() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store.insert(&question("q1", "s1")).unwrap();
    store.insert(&question("q2", "s1")).unwrap();

    assert!(!store.record_answer("q1", "maybe", at(5)).unwrap());
    assert!(store.record_answer("q1", "yes", at(5)).unwrap());
    assert!(
        !store.record_answer("q1", "no", at(6)).unwrap(),
        "first wins"
    );
    let q1 = store.get("q1").unwrap().unwrap();
    assert_eq!(q1.answer.as_deref(), Some("yes"));
    assert_eq!(q1.answered_at, Some(T0 + 5));
    assert_eq!(q1.status(at(10_000)), Status::Answered("yes".into()));

    assert!(!store.record_answer("q2", "yes", at(600)).unwrap(), "late");
    assert!(!store.record_answer("missing", "yes", at(5)).unwrap());
}

#[test]
fn undelivered_answers_and_timeouts_are_taken_once_per_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut late = question("timed", "s1");
    late.timeout_secs = 60;
    store.insert(&late).unwrap();
    store.insert(&question("answered", "s1")).unwrap();
    store.insert(&question("open", "s1")).unwrap();
    store.insert(&question("other", "s2")).unwrap();
    store.record_answer("answered", "no", at(30)).unwrap();
    store.record_answer("other", "yes", at(30)).unwrap();

    let taken = store.take_undelivered("s1", &[], at(100)).unwrap();
    let ids: Vec<&str> = taken.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, ["timed", "answered"]);
    assert!(
        store
            .take_undelivered("s1", &[], at(101))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.get("timed").unwrap().unwrap().delivered_at,
        Some(T0 + 100)
    );
    assert_eq!(store.get("other").unwrap().unwrap().delivered_at, None);
    assert!(!store.mark_delivered("answered", at(102)).unwrap());
    assert!(store.mark_delivered("other", at(102)).unwrap());
}

#[test]
fn open_questions_are_held_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.insert(&question("q1", "s1")).unwrap();
    assert_eq!(store.take_unheld("s1", &[], at(10)).unwrap().len(), 1);
    assert!(store.take_unheld("s1", &[], at(11)).unwrap().is_empty());
    store.insert(&question("q2", "s1")).unwrap();
    let again = store.take_unheld("s1", &[], at(12)).unwrap();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, "q2");
}

#[test]
fn a_question_follows_its_claude_process_to_a_new_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    // Asked before `/clear`, by a server under process 100.
    let mut q = question("q1", "old");
    q.process = Some("100:5".into());
    store.insert(&q).unwrap();
    let mut other = question("q2", "elsewhere");
    other.process = Some("200:5".into());
    store.insert(&other).unwrap();
    store.record_answer("q1", "yes", at(5)).unwrap();
    store.record_answer("q2", "yes", at(5)).unwrap();

    let ancestors = ["300:9".to_owned(), "100:5".to_owned()];
    // A reused pid has another start time.
    let reused = ["100:6".to_owned()];
    assert!(
        store
            .take_undelivered("new", &reused, at(10))
            .unwrap()
            .is_empty()
    );
    let taken = store.take_undelivered("new", &ancestors, at(10)).unwrap();
    let ids: Vec<&str> = taken.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, ["q1"]);
}

#[test]
fn a_hook_finds_no_store_where_none_was_made() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Store::open_existing(dir.path()).unwrap().is_none());
    rusqlite::Connection::open(dir.path().join("questions.db"))
        .unwrap()
        .execute_batch("CREATE TABLE other (x)")
        .unwrap();
    assert!(Store::open_existing(dir.path()).unwrap().is_none());
    Store::open(dir.path()).unwrap();
    assert!(Store::open_existing(dir.path()).unwrap().is_some());
}

#[test]
fn texts_name_the_question_and_its_id() {
    let mut q = question("q1", "s1");
    assert_eq!(q.settled_text(at(10)), None);
    assert_eq!(
        q.open_text(at(185)),
        r#"q1 ("Deploy now?", options "yes", "no"; asked 3m ago, times out in 6m)"#
    );
    assert!(
        q.settled_text(at(600))
            .unwrap()
            .starts_with(r#"Your question q1 ("Deploy now?") timed out after 10m"#)
    );
    q.answer = Some("no".into());
    assert_eq!(
        q.settled_text(at(600)).unwrap(),
        r#"The user answered your question q1 ("Deploy now?") on the phone: "no"."#
    );
    assert_eq!(fmt_secs(3900), "1h 05m");
}

#[test]
fn prune_deletes_only_what_settled_before_the_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let expired_early = Question {
        timeout_secs: 60,
        ..question("t1", "s1")
    };
    let open = Question {
        asked_at: T0 + 900,
        ..question("o1", "s1")
    };
    for q in [
        &question("a1", "s1"),
        &question("a2", "s1"),
        &expired_early,
        &open,
    ] {
        store.insert(q).unwrap();
    }
    assert!(store.record_answer("a1", "yes", at(10)).unwrap());
    assert!(store.record_answer("a2", "no", at(500)).unwrap());

    assert_eq!(store.prune(at(10)).unwrap(), 0);
    assert_eq!(store.prune(at(100)).unwrap(), 2);
    assert_eq!(store.get("a1").unwrap(), None);
    assert_eq!(store.get("t1").unwrap(), None);
    assert!(store.get("a2").unwrap().is_some());
    assert!(store.get("o1").unwrap().is_some());
    assert_eq!(
        store.prune(at(1400)).unwrap(),
        1,
        "a2; o1 is open until 1500"
    );
    assert!(store.get("o1").unwrap().is_some());
}
