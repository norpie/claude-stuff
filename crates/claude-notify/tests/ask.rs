mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use claude_notify::mcp::{AnswerParams, AskParams, Notifier, NotifyServer};
use claude_notify::origin::Origin;
use claude_notify::reachability::Reachability;
use claude_notify::store::Store;
use common::{Stub, write_config};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::json;

const REPLY_TOKEN: &str = "tk_reply";
const FULL_TOKEN: &str = "tk_full";
const POLL: Duration = Duration::from_millis(50);

fn t0() -> Timestamp {
    "2026-11-30T14:00:00Z".parse().unwrap()
}

struct World {
    dir: tempfile::TempDir,
    stub: Stub,
    now: Arc<Mutex<Timestamp>>,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("reply-token"), REPLY_TOKEN).unwrap();
        std::fs::write(dir.path().join("token"), FULL_TOKEN).unwrap();
        Self {
            dir,
            stub: Stub::start(),
            now: Arc::new(Mutex::new(t0())),
        }
    }

    fn config(&self, extra: &str) -> PathBuf {
        write_config(
            self.dir.path(),
            &self.stub.base,
            &format!(
                "token_file = \"token\"\nreply_token_file = \"reply-token\"\n\
                 reply_topic_prefix = \"claude-reply-test-\"\n{extra}"
            ),
        )
    }

    fn state_dir(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn notifier(&self, config: PathBuf, reach: Reachability) -> Notifier {
        let now = Arc::clone(&self.now);
        Notifier::new(config, Origin::new("jupiter", "claude"))
            .with_check(move |_| reach.clone())
            .with_time_zone(TimeZone::UTC)
            .with_state_dir(self.state_dir())
            .with_session(Some("s1".into()))
            .with_clock(move || *now.lock().unwrap())
            .with_poll_every(POLL)
    }

    fn server(&self) -> NotifyServer {
        NotifyServer::new(self.notifier(self.config(""), Reachability::Online))
    }

    fn advance(&self, secs: i64) {
        let mut now = self.now.lock().unwrap();
        *now += SignedDuration::from_secs(secs);
    }

    fn store(&self) -> Store {
        Store::open(&self.state_dir()).unwrap()
    }
}

fn text(r: &CallToolResult) -> String {
    let v = serde_json::to_value(r).unwrap();
    v["content"][0]["text"].as_str().unwrap().to_owned()
}

fn ask_params(question: &str, options: &[&str]) -> AskParams {
    AskParams {
        question: question.into(),
        options: options.iter().map(|o| o.to_string()).collect(),
        timeout_secs: None,
    }
}

fn answer_params(id: &str, wait_secs: Option<u64>) -> AnswerParams {
    AnswerParams {
        id: id.into(),
        wait_secs,
    }
}

/// The id in `asked (id X); ...`.
fn asked_id(reply: &str) -> String {
    reply
        .strip_prefix("asked (id ")
        .and_then(|r| r.split(')').next())
        .unwrap_or_else(|| panic!("{reply}"))
        .to_owned()
}

async fn ask(server: &NotifyServer, question: &str, options: &[&str]) -> String {
    let r = server
        .ask(Parameters(ask_params(question, options)))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    asked_id(&text(&r))
}

async fn answer(server: &NotifyServer, id: &str, wait: Option<u64>) -> String {
    let r = server
        .answer(Parameters(answer_params(id, wait)))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    text(&r)
}

#[tokio::test]
async fn ask_publishes_a_button_per_option_and_returns_the_id_at_once() {
    let w = World::new();
    let server = w.server();
    let r = server
        .ask(Parameters(ask_params(
            " Deploy now? ",
            &["yes", " no ", "later"],
        )))
        .await
        .unwrap();
    let reply = text(&r);
    let id = asked_id(&reply);
    assert!(reply.contains("phone online"), "{reply}");
    assert!(reply.contains("timeout 30m"), "{reply}");
    assert_eq!(id.len(), 12);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    );

    let topic = format!("claude-reply-test-{id}");
    let url = format!("{}/{topic}", w.stub.base);
    let button = |o: &str| {
        json!({
            "action": "http",
            "label": o,
            "url": url,
            "headers": { "Authorization": format!("Bearer {REPLY_TOKEN}") },
            "body": o,
            "clear": true,
        })
    };
    assert_eq!(
        w.stub.requests(),
        [json!({
            "topic": "test",
            "title": "jupiter · claude: question",
            "message": "Deploy now?",
            "priority": 4,
            "tags": ["question"],
            "click": "claude-app://session/s1",
            "actions": [button("yes"), button("no"), button("later")],
        })]
    );

    let q = w.store().get(&id).unwrap().unwrap();
    assert_eq!(q.session.as_deref(), Some("s1"));
    assert_eq!(q.project, "claude");
    assert_eq!(q.options, ["yes", "no", "later"]);
    assert_eq!(q.reply_topic, topic);
    assert_eq!(q.asked_at, t0().as_second());
    assert_eq!(q.timeout_secs, 1800);
}

#[tokio::test]
async fn an_unreachable_phone_gets_nothing() {
    for reach in [
        Reachability::Offline {
            last_seen: Some("2026-11-30T13:02:00Z".parse().unwrap()),
        },
        Reachability::Unknown {
            reason: "no phone configured".into(),
        },
    ] {
        let w = World::new();
        let server = NotifyServer::new(w.notifier(w.config(""), reach));
        let r = server
            .ask(Parameters(ask_params("Deploy?", &["yes"])))
            .await
            .unwrap();
        assert_ne!(r.is_error, Some(true));
        let t = text(&r);
        assert!(t.starts_with("unreachable: phone "), "{t}");
        assert!(t.contains("Nothing was sent"), "{t}");
        assert!(w.stub.requests().is_empty());
        assert!(w.store().open_questions(t0()).unwrap().is_empty());
    }
}

#[tokio::test]
async fn bad_questions_are_tool_errors_and_send_nothing() {
    let w = World::new();
    let server = w.server();
    let cases: [(&str, &[&str], Option<u64>); 6] = [
        ("Deploy?", &[], None),
        ("Deploy?", &["a", "b", "c", "d"], None),
        ("Deploy?", &["a", " "], None),
        ("Deploy?", &["a", "a"], None),
        ("  ", &["a"], None),
        ("Deploy?", &["a"], Some(43_201)),
    ];
    for (question, options, timeout) in cases {
        let mut p = ask_params(question, options);
        p.timeout_secs = timeout;
        let r = server.ask(Parameters(p)).await.unwrap();
        assert_eq!(r.is_error, Some(true), "{question:?} {options:?}");
    }
    assert!(w.stub.requests().is_empty());
}

#[tokio::test]
async fn ask_needs_the_reply_token() {
    let w = World::new();
    let config = write_config(w.dir.path(), &w.stub.base, "");
    let server = NotifyServer::new(w.notifier(config, Reachability::Online));
    let r = server
        .ask(Parameters(ask_params("Deploy?", &["yes"])))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("reply_token_file"), "{}", text(&r));
    assert!(w.stub.requests().is_empty());
}

#[tokio::test]
async fn answer_is_pending_then_the_option_tapped() {
    let w = World::new();
    let server = w.server();
    let id = ask(&server, "Deploy now?", &["yes", "no"]).await;

    let t = answer(&server, &id, None).await;
    assert!(
        t.starts_with(&format!("pending: no answer yet to {id} (")),
        "{t}"
    );

    w.stub.reply(&format!("claude-reply-test-{id}"), "no");
    let t = answer(&server, &id, None).await;
    assert_eq!(
        t,
        format!(r#"The user answered your question {id} ("Deploy now?") on the phone: "no"."#)
    );
    let q = w.store().get(&id).unwrap().unwrap();
    assert!(q.delivered_at.is_some(), "answer marks it delivered");

    let get = w.stub.gets().pop().unwrap();
    assert!(
        get.path.starts_with(&format!(
            "/claude-reply-test-{id}/json?poll=1&since={}",
            t0().as_second()
        )),
        "{get:?}"
    );
    assert_eq!(get.auth.as_deref(), Some("Bearer tk_full"));
}

#[tokio::test]
async fn a_reply_that_isnt_an_option_is_ignored() {
    let w = World::new();
    let server = w.server();
    let id = ask(&server, "Deploy now?", &["yes", "no"]).await;
    w.stub.reply(&format!("claude-reply-test-{id}"), "maybe");
    let t = answer(&server, &id, None).await;
    assert!(t.starts_with("pending:"), "{t}");
    w.stub.reply(&format!("claude-reply-test-{id}"), "yes");
    let t = answer(&server, &id, None).await;
    assert!(t.ends_with(r#"on the phone: "yes"."#), "{t}");
}

#[tokio::test]
async fn answer_says_timed_out_after_the_timeout() {
    let w = World::new();
    let server = w.server();
    let mut p = ask_params("Deploy now?", &["yes"]);
    p.timeout_secs = Some(60);
    let r = server.ask(Parameters(p)).await.unwrap();
    let id = asked_id(&text(&r));
    w.advance(60);
    // A reply after the deadline doesn't count.
    w.stub.reply(&format!("claude-reply-test-{id}"), "yes");
    let t = answer(&server, &id, None).await;
    assert_eq!(
        t,
        format!(
            r#"Your question {id} ("Deploy now?") timed out after 1m without an answer; go on with your default."#
        )
    );
}

#[tokio::test]
async fn answer_waits_for_a_reply() {
    let w = World::new();
    let server = w.server();
    let id = ask(&server, "Deploy now?", &["yes", "no"]).await;

    let wait = Duration::from_secs(1);
    let started = Instant::now();
    let t = answer(&server, &id, Some(wait.as_secs())).await;
    assert!(t.starts_with("pending:"), "{t}");
    let took = started.elapsed();
    assert!(took >= wait, "{took:?}");
    // Bounded by its polls, which a loaded machine can only make fewer.
    let polls = w.stub.gets().len() as u128;
    let most = wait.as_millis() / POLL.as_millis() + 1;
    assert!(polls > 1 && polls <= most, "{polls} polls in {took:?}");

    let stub = &w.stub;
    let wait = Duration::from_secs(120);
    let started = Instant::now();
    let waiter = server.answer(Parameters(answer_params(&id, Some(wait.as_secs()))));
    let delayed = async {
        let before = stub.gets().len();
        // The second read is the first after a sleep.
        while stub.gets().len() < before + 2 && started.elapsed() < wait {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stub.reply(&format!("claude-reply-test-{id}"), "yes");
    };
    let (r, ()) = tokio::join!(waiter, delayed);
    let t = text(&r.unwrap());
    assert!(t.ends_with(r#"on the phone: "yes"."#), "{t}");
    assert!(started.elapsed() < wait);
}

#[tokio::test]
async fn an_unknown_id_is_a_tool_error() {
    let w = World::new();
    let server = w.server();
    let r = server
        .answer(Parameters(answer_params("nope", None)))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("nope"));
}

#[tokio::test]
async fn the_background_pass_catches_up_on_replies() {
    let w = World::new();
    let server = w.server();
    let id = ask(&server, "Deploy now?", &["yes", "no"]).await;
    w.stub.reply(&format!("claude-reply-test-{id}"), "yes");

    // Another server on the same state dir, as after a restart.
    let notifier = w.notifier(w.config(""), Reachability::Online);
    assert_eq!(notifier.sync_all().unwrap(), 1);
    let q = w.store().get(&id).unwrap().unwrap();
    assert_eq!(q.answer.as_deref(), Some("yes"));
    assert_eq!(q.delivered_at, None, "the hooks pass it on");
    assert_eq!(notifier.sync_all().unwrap(), 0);
}

#[test]
fn sync_without_a_store_does_nothing() {
    let w = World::new();
    let notifier = w.notifier(w.config(""), Reachability::Online);
    assert_eq!(notifier.sync_all().unwrap(), 0);
    assert!(!Path::new(&w.state_dir()).exists());
    assert!(w.stub.gets().is_empty());
}

#[tokio::test]
async fn ask_prunes_questions_settled_over_a_week_ago() {
    let w = World::new();
    let server = w.server();
    let answered = ask(&server, "Deploy now?", &["yes", "no"]).await;
    let timed_out = ask(&server, "Merge now?", &["yes", "no"]).await;
    assert!(w.store().record_answer(&answered, "yes", t0()).unwrap());
    // Answered at t0, timed out at t0 + 30m: only the first is over a week old after this.
    w.advance(7 * 86400 + 1);

    let new = ask(&server, "Ship it?", &["yes", "no"]).await;
    let store = w.store();
    assert_eq!(store.get(&answered).unwrap(), None);
    assert!(store.get(&timed_out).unwrap().is_some());
    assert!(store.get(&new).unwrap().is_some());

    w.advance(1800);
    ask(&server, "Again?", &["yes", "no"]).await;
    assert_eq!(w.store().get(&timed_out).unwrap(), None);
}
