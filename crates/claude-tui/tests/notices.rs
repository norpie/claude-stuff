mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

async fn pair_with(dir: &Path, hub: &common::TempHub) {
    drop(
        hubs::pair(dir, &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
}

fn mount(dir: &Path, width: u16) -> Harness {
    let dir = dir.to_path_buf();
    Harness::new(width, 36, move || ui::root(dir))
}

async fn wait_for(h: &mut Harness, needle: &str, present: bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let screen = h.screen();
        if screen.contains(needle) == present {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {needle:?} to be {}:\n{screen}",
            if present { "shown" } else { "gone" }
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A paired hub with a command-running session `s1` in `/work/alpha`, the screen on the board.
async fn board(width: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), width);
    wait_for(&mut h, "alpha", true).await;
    wait_for(&mut h, "testbox", true).await;
    (hub, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notify_shows_and_enter_opens_its_session_which_withdraws_it() {
    let (hub, _dir, mut h) = board(120).await;
    hub.notify("s1", "Heads up", "the build is red\nsee the log")
        .await;
    h.type_text("N");
    wait_for(&mut h, "Heads up", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("notify"), "{screen}");
    assert!(screen.contains("the build is red"), "{screen}");
    assert!(
        !screen.contains("see the log"),
        "only the first line:\n{screen}"
    );
    assert!(screen.contains("1 notification"), "{screen}");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    // The session was looked at: the hub took the notification back.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    h.type_text("N");
    wait_for(&mut h, "No notifications", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_questions_notification_opens_the_answer_and_answering_settles_it() {
    let (hub, _dir, mut h) = board(120).await;
    let held = hub.ask(
        "s1",
        "q1",
        json!([{"question": "Which colour?", "header": "Colour", "multi_select": false,
                "options": [{"label": "Red"}, {"label": "Blue"}]}]),
    );
    h.type_text("N");
    wait_for(&mut h, "question", true).await;
    wait_for(&mut h, "Which colour?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Send answer", true).await;
    h.type_text(" ");
    wait_for(&mut h, "(•) Red", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    let reply = held.await.unwrap();
    assert_eq!(reply["status"], "answered", "{reply}");
    assert_eq!(reply["answers"], json!({"Which colour?": "Red"}));
    wait_for(&mut h, "Send answer", false).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    h.type_text("N");
    wait_for(&mut h, "No notifications", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_notification_opens_the_queue_on_its_item() {
    let (hub, _dir, mut h) = board(120).await;
    hub.review_post("s1", "p1", "problem", "Build is red", json!({}))
        .await;
    h.type_text("N");
    wait_for(&mut h, "review", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "first line", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("Unseen 1"), "{screen}");
    assert!(screen.contains("Build is red"), "{screen}");
    assert!(screen.contains("s seen"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn w_watches_the_session_and_a_turn_end_then_notifies() {
    let (hub, _dir, mut h) = board(120).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    assert!(!h.screen().contains("watched"), "{}", h.screen());
    h.type_text("w");
    wait_for(&mut h, "watched", true).await;
    // The session on screen is seen already, so another one is opened before the turn ends.
    hub.hello("s2", "/work/beta", "main").await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "▾ beta", true).await;
    h.type_text("kk");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "main · testbox · idle", true).await;
    wait_for(&mut h, "beta", true).await;
    assert!(!h.screen().contains("watched"), "{}", h.screen());
    hub.turn_ended("s1", "All done here.").await;
    h.type_text("N");
    wait_for(&mut h, "All done here.", true).await;
    assert!(h.screen().contains("turn"), "{}", h.screen());
    // Unwatching takes the fact away again.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    h.type_text("w");
    wait_for(&mut h, "watched", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notifications_fit_80_columns() {
    let (hub, _dir, mut h) = board(80).await;
    hub.notify("s1", "Heads up", "the build of the second stage failed")
        .await;
    h.type_text("N");
    wait_for(&mut h, "Heads up", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    let last = screen
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    assert!(
        last.contains("esc board") && last.contains("keys"),
        "the footer is cut: {last:?}\n{screen}"
    );
    assert!(
        screen.lines().all(|l| l.chars().count() <= 80),
        "a line is wider than the screen:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_notification_toasts_its_kind_project_and_title() {
    let (hub, _dir, mut h) = board(120).await;
    hub.notify("s1", "Heads up", "the build is red").await;
    common::wait_toast(&mut h, "notify · alpha").await;
    assert!(h.screen().contains("Heads up"), "{}", h.screen());
}
