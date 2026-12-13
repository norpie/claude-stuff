mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

async fn wait_for(h: &mut Harness, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let screen = h.screen();
        if screen.contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {needle:?}:\n{screen}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn mount(dir: &Path) -> Harness {
    let dir = dir.to_path_buf();
    Harness::new(120, 36, move || ui::root(dir))
}

/// The inbox is open and empty when a question arrives: Enter opens it, so the table has the
/// keyboard although it was built after the screen.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_arrives_while_the_inbox_is_open_can_be_opened_with_enter() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha").await;
    h.type_text("A");
    wait_for(&mut h, "No open questions").await;
    let held = hub.ask(
        "s1",
        "q1",
        json!([{"question": "Which colour?", "header": "Colour", "multi_select": false,
                "options": [{"label": "Red"}, {"label": "Blue"}]}]),
    );
    wait_for(&mut h, "Colour: Which colour?").await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Open: Enter to answer").await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    held.await.unwrap();
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn on_a_wide_screen_the_question_shows_what_the_fixed_width_cut() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(220, 36, move || ui::root(path));
    wait_for(&mut h, "alpha").await;
    h.type_text("A");
    wait_for(&mut h, "No open questions").await;
    let question = format!(
        "{} ENDMARK",
        "which of the many long options should this be".repeat(2)
    );
    let held = hub.ask(
        "s1",
        "q1",
        json!([{"question": question, "header": "Colour", "multi_select": false,
                "options": [{"label": "Red"}, {"label": "Blue"}]}]),
    );
    wait_for(&mut h, "ENDMARK").await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    held.await.unwrap();
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_inbox_shows_the_branch_and_how_many_more_questions_a_card_holds() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "feature-x").await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let mut h = Harness::new(200, 36, {
        let dir = dir.path().to_path_buf();
        move || ui::root(dir)
    });
    wait_for(&mut h, "alpha").await;
    let held = hub.ask(
        "s1",
        "q1",
        json!([
            {"question": "Which colour?", "header": "Colour", "multi_select": false,
             "options": [{"label": "Red"}, {"label": "Blue"}]},
            {"question": "Which size?", "header": "Size", "multi_select": false,
             "options": [{"label": "S"}, {"label": "L"}]}
        ]),
    );
    h.type_text("A");
    wait_for(&mut h, "(+1 more)").await;
    let screen = h.screen();
    for header in [
        "Machine", "Project", "Branch", "Session", "Agent", "Question", "Age",
    ] {
        assert!(screen.contains(header), "{header}:\n{screen}");
    }
    let row = screen.lines().find(|l| l.contains("(+1 more)")).unwrap();
    assert!(row.contains("feature-x") && row.contains("main"), "{row}");
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    held.await.unwrap();
    hub.handle.stop().await;
}
