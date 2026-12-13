//! The key layer through the real screens: global keys from every view, the alt forms, the
//! palette and the Keys view.

mod common;

use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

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

/// A hub with usage and two sessions, alpha and beta, each with one message of its own.
async fn two_sessions(width: u16, height: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let (hub, _transcript) = common::start_with_usage("testbox").await;
    for (id, project) in [("s1", "alpha"), ("s2", "beta")] {
        hub.hello(id, &format!("/work/{project}"), "main").await;
        hub.say(
            id,
            "u1",
            None,
            "assistant",
            &format!("{project} says hello"),
        )
        .await;
    }
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(width, height, move || ui::root(path));
    wait_for(&mut h, "alpha", true).await;
    wait_for(&mut h, "beta", true).await;
    (hub, dir, h)
}

/// Opens the selected session and says which project it is and which is the other.
async fn open_first(h: &mut Harness) -> (&'static str, &'static str) {
    h.press(KeyCode::Enter);
    loop {
        let screen = h.screen();
        if screen.contains("alpha says hello") {
            return ("alpha", "beta");
        }
        if screen.contains("beta says hello") {
            return ("beta", "alpha");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn colour() -> serde_json::Value {
    json!([{"question": "Which colour?", "header": "Colour", "multi_select": false,
            "options": [{"label": "Red"}, {"label": "Blue"}]}])
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keys_view_lists_the_groups_and_escape_goes_home() {
    let (_hub, _dir, mut h) = two_sessions(200, 70).await;
    h.type_text("?");
    wait_for(&mut h, "The focused element", true).await;
    let screen = h.screen();
    for title in [
        "Global",
        "The shown session (home)",
        "Typing",
        "Review queue",
        "Confirmations",
    ] {
        assert!(screen.contains(title), "{title}:\n{screen}");
    }
    h.press(KeyCode::Esc);
    wait_for(&mut h, "The focused element", false).await;
    wait_for(&mut h, "alpha", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn views_switch_from_each_other() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    h.type_text("U");
    wait_for(&mut h, "Weekly · all models", true).await;
    h.type_text("H");
    wait_for(&mut h, "Weekly · all models", false).await;
    wait_for(&mut h, "Hubs", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "alpha", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drawer_opens_over_a_view_and_closing_it_returns_to_the_view() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    h.type_text("U");
    wait_for(&mut h, "Weekly · all models", true).await;
    h.type_text("R");
    wait_for(&mut h, "Inbox", true).await;
    assert!(h.screen().contains("Weekly · all models"), "{}", h.screen());
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Inbox", false).await;
    wait_for(&mut h, "Weekly · all models", true).await;
    // `q` closes the overlay, then the view; a second `R` closes the queue again.
    h.type_text("R");
    wait_for(&mut h, "Inbox", true).await;
    h.type_text("q");
    wait_for(&mut h, "Weekly · all models", true).await;
    h.type_text("q");
    wait_for(&mut h, "Weekly · all models", false).await;
    h.type_text("R");
    wait_for(&mut h, "Inbox", true).await;
    h.type_text("R");
    wait_for(&mut h, "Inbox", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn h_and_l_move_between_the_drawers_tabs_and_n_on_its_tab_closes_it() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    h.type_text("A");
    wait_for(&mut h, "No open questions", true).await;
    h.type_text("l");
    wait_for(&mut h, "Nothing to review", true).await;
    wait_for(&mut h, "No open questions", false).await;
    h.type_text("h");
    wait_for(&mut h, "No open questions", true).await;
    h.type_text("h");
    wait_for(&mut h, "No open questions", true).await;
    h.type_text("ll");
    wait_for(&mut h, "No notifications", true).await;
    h.type_text("l");
    wait_for(&mut h, "No notifications", true).await;
    h.type_text("N");
    wait_for(&mut h, "Inbox", false).await;
    wait_for(&mut h, "alpha", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_from_a_view_opens_the_next_questions_answer_and_goes_home() {
    let (hub, _dir, mut h) = two_sessions(120, 40).await;
    let held = hub.ask("s1", "q1", colour());
    wait_for(&mut h, "1 open question", true).await;
    h.type_text("U");
    wait_for(&mut h, "Weekly · all models", true).await;
    h.type_text("a");
    wait_for(&mut h, "1-3 pick", true).await;
    wait_for(&mut h, "Weekly · all models", false).await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    held.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_with_no_open_question_says_so() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    h.type_text("a");
    common::wait_toast(&mut h, "No open questions").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drawer_that_acts_over_a_view_lands_home_and_one_that_is_left_returns() {
    let (hub, _dir, mut h) = two_sessions(120, 40).await;
    let held = hub.ask("s1", "q1", colour());
    wait_for(&mut h, "1 open question", true).await;
    h.type_text("U");
    wait_for(&mut h, "Weekly · all models", true).await;
    h.type_text("A");
    wait_for(&mut h, "Colour: Which colour?", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Weekly · all models", true).await;

    h.type_text("A");
    wait_for(&mut h, "Colour: Which colour?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "answering below", true).await;
    wait_for(&mut h, "Weekly · all models", false).await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    held.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_closing_bracket_shows_the_next_session() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    let (_first, second) = open_first(&mut h).await;
    h.type_text("]");
    wait_for(&mut h, &format!("{second} says hello"), true).await;
}

/// With two sessions the previous one is the other, reached by wrapping round the list's top.
#[tokio::test(flavor = "multi_thread")]
async fn the_opening_bracket_wraps_to_the_last_session() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    let (_first, second) = open_first(&mut h).await;
    h.type_text("[");
    wait_for(&mut h, &format!("{second} says hello"), true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn in_the_prompt_plain_keys_type_and_alt_and_ctrl_p_reach_the_layer() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    open_first(&mut h).await;
    h.type_text("i");
    wait_for(&mut h, "esc normal", true).await;
    h.type_text("Rabbit");
    wait_for(&mut h, "Rabbit", true).await;
    assert!(!h.screen().contains("Inbox"), "{}", h.screen());

    h.press_with(KeyCode::Char('p'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Type a command", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Type a command", false).await;

    h.press_with(KeyCode::Char('R'), KeyModifiers::ALT);
    wait_for(&mut h, "Inbox", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn q_in_the_prompts_normal_mode_does_not_leave_it() {
    // The harness can't see `doc.quit()`, so this checks that the box keeps the key: it is
    // still in normal mode, with the hint for leaving, after `q`.
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    open_first(&mut h).await;
    h.type_text("i");
    wait_for(&mut h, "esc normal", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "esc leave", true).await;
    h.type_text("q");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h.screen().contains("esc leave"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn s_from_the_list_pane_reaches_the_stop_check() {
    let (_hub, _dir, mut h) = two_sessions(120, 40).await;
    open_first(&mut h).await;
    h.press(KeyCode::Esc);
    h.type_text("s");
    common::wait_toast(&mut h, "Nothing running").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_lists_its_groups_and_a_typed_name_shows_that_session() {
    let (_hub, _dir, mut h) = two_sessions(120, 50).await;
    let (_first, second) = open_first(&mut h).await;
    h.press_with(KeyCode::Char('p'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Type a command", true).await;
    let screen = h.screen();
    for heading in ["Suggested", "Sessions", "This session"] {
        assert!(screen.contains(heading), "{heading}:\n{screen}");
    }
    h.type_text(second);
    h.press(KeyCode::Enter);
    wait_for(&mut h, &format!("{second} says hello"), true).await;
    wait_for(&mut h, "Type a command", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keys_view_scrolls_on_a_short_screen() {
    let (_hub, _dir, mut h) = two_sessions(80, 20).await;
    h.type_text("?");
    wait_for(&mut h, "Global", true).await;
    assert!(!h.screen().contains("Confirmations"), "{}", h.screen());
    h.type_text("j");
    wait_for(&mut h, "Global", false).await;
    h.type_text("k");
    wait_for(&mut h, "Global", true).await;
    for _ in 0..40 {
        h.press(KeyCode::PageDown);
    }
    wait_for(&mut h, "Confirmations", true).await;
}
