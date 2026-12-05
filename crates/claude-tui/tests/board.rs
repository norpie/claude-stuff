mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 110;
const HEIGHT: u16 = 16;

async fn pair_with(dir: &Path, hub: &common::TempHub) {
    drop(
        hubs::pair(dir, &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
}

fn mount(dir: &Path) -> Harness {
    let dir = dir.to_path_buf();
    Harness::new(WIDTH, HEIGHT, move || ui::root(dir))
}

/// Waits until the screen has `needle` (or, with `present` false, no longer has it).
async fn wait_for(h: &mut Harness, needle: &str, present: bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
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

/// The row that carries tuidom's selection bar.
fn selected_row(h: &mut Harness) -> Option<String> {
    let screen = h.screen();
    screen
        .lines()
        .find(|l| l.trim_start().starts_with('┃'))
        .map(str::to_string)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_from_the_snapshot_shows() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "feature").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    let screen = h.screen();
    let line = screen.lines().find(|l| l.contains("alpha")).unwrap();
    assert!(line.contains("feature"), "{line}");
    assert!(line.contains("testbox"), "{line}");
    assert!(line.contains("idle"), "{line}");
    assert!(screen.contains("testbox connected"), "{screen}");
    assert!(screen.contains("1 session"), "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_event_adds_a_line_and_an_end_removes_the_row() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;

    hub.events(
        "s1",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    wait_for(&mut h, "look around", true).await;
    let screen = h.screen();
    let agent = screen.lines().find(|l| l.contains("look around")).unwrap();
    assert!(
        agent.contains("Explore") && agent.contains("idle"),
        "{agent}"
    );

    hub.events("s1", json!([{"type": "end", "at_ms": 5}])).await;
    wait_for(&mut h, "alpha", false).await;
    assert!(!h.screen().contains("look around"));
    assert!(
        h.screen().contains("0 sessions · 1 ended"),
        "{}",
        h.screen()
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_hubs_both_show() {
    let (one, two) = (common::start("mars").await, common::start("jupiter").await);
    one.hello("m1", "/work/alpha", "main").await;
    two.hello("j1", "/work/beta", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &one).await;
    pair_with(dir.path(), &two).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "beta", true).await;
    wait_for(&mut h, "alpha", true).await;
    let screen = h.screen();
    assert!(screen.contains("mars connected"), "{screen}");
    assert!(screen.contains("jupiter connected"), "{screen}");
    let strip = screen
        .lines()
        .find(|l| l.contains("mars connected"))
        .unwrap();
    assert!(
        strip.contains("jupiter connected · mars connected"),
        "{strip}"
    );
    assert!(screen.contains("2 sessions"), "{screen}");
    one.handle.stop().await;
    two.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_hub_shows_unreachable_while_the_other_stays_live() {
    let (one, two) = (common::start("mars").await, common::start("jupiter").await);
    one.hello("m1", "/work/alpha", "main").await;
    two.hello("j1", "/work/beta", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &one).await;
    pair_with(dir.path(), &two).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    wait_for(&mut h, "beta", true).await;

    one.handle.stop().await;
    wait_for(&mut h, "mars unreachable since", true).await;
    let screen = h.screen();
    assert!(screen.contains("jupiter connected"), "{screen}");
    let alpha = screen.lines().find(|l| l.contains("alpha")).unwrap();
    assert!(alpha.contains("stale"), "{alpha}");

    two.hello("j1", "/work/beta", "second-branch").await;
    wait_for(&mut h, "second-branch", true).await;
    two.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn j_and_k_move_the_selection() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.hello("s2", "/work/beta", "main").await;
    hub.hello("s3", "/work/gamma", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "gamma", true).await;
    assert!(selected_row(&mut h).unwrap().contains("alpha"));
    h.type_text("j");
    assert!(selected_row(&mut h).unwrap().contains("beta"));
    h.type_text("j");
    h.type_text("j");
    assert!(
        selected_row(&mut h).unwrap().contains("gamma"),
        "stops at the last line"
    );
    h.type_text("k");
    assert!(selected_row(&mut h).unwrap().contains("beta"));
    h.type_text("g");
    assert!(selected_row(&mut h).unwrap().contains("alpha"));
    h.type_text("G");
    assert!(selected_row(&mut h).unwrap().contains("gamma"));
    h.press(KeyCode::Up);
    assert!(selected_row(&mut h).unwrap().contains("beta"));
    h.type_text("g");
    h.type_text("k");
    assert!(
        selected_row(&mut h).unwrap().contains("alpha"),
        "k on the first row leaves focus on the list"
    );
    h.type_text("j");
    assert!(selected_row(&mut h).unwrap().contains("beta"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_and_help_open_and_the_empty_board_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = mount(dir.path());
    let screen = h.screen();
    let at = |text: &str| screen.lines().position(|l| l.contains(text));
    assert!(at("No hub paired").is_some(), "{screen}");
    assert!(
        at("claude-tui pair '<payload>'") > at("No hub paired"),
        "the hint is under the line: {screen}"
    );

    h.type_text("?");
    assert!(h.screen().contains("half a page down"), "{}", h.screen());
    h.press(KeyCode::Esc);
    assert!(!h.screen().contains("half a page down"));

    h.type_text(":");
    let screen = h.screen();
    for heading in ["Suggested", "Session", "New session"] {
        assert!(screen.contains(heading), "{screen}");
    }
    // The hints are spelled as typed.
    h.type_text("Back");
    assert!(h.screen().contains("esc"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_selection_stays_on_its_session_when_a_line_is_added_above() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/beta", "main").await;
    hub.hello("s2", "/work/gamma", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "gamma", true).await;
    h.type_text("j");
    assert!(selected_row(&mut h).unwrap().contains("gamma"));

    // A session that sorts above both takes the first line; the selection stays on gamma.
    hub.hello("s3", "/work/alpha", "main").await;
    wait_for(&mut h, "alpha", true).await;
    let row = selected_row(&mut h).unwrap();
    assert!(row.contains("gamma"), "{row}\n{}", h.screen());
    h.type_text("k");
    assert!(selected_row(&mut h).unwrap().contains("beta"));
    h.type_text("k");
    assert!(selected_row(&mut h).unwrap().contains("alpha"));

    // When the selected line goes away the selection falls to the line now at its index.
    hub.events("s3", json!([{"type": "end", "at_ms": 5}])).await;
    wait_for(&mut h, "alpha", false).await;
    assert!(selected_row(&mut h).unwrap().contains("beta"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_taller_than_the_screen_scrolls_to_keep_the_selection_in_view() {
    let hub = common::start("testbox").await;
    for i in 0..30 {
        hub.hello(&format!("s{i:02}"), &format!("/work/p{i:02}"), "main")
            .await;
    }
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "p00", true).await;
    assert!(!h.screen().contains("p29"), "{}", h.screen());

    h.type_text("G");
    wait_for(&mut h, "p29", true).await;
    assert!(selected_row(&mut h).unwrap().contains("p29"));
    h.type_text("g");
    wait_for(&mut h, "p00", true).await;
    assert!(selected_row(&mut h).unwrap().contains("p00"));

    // Past the fold one row at a time.
    for _ in 0..14 {
        h.type_text("j");
    }
    assert!(
        selected_row(&mut h).is_some_and(|r| r.contains("p14")),
        "{}",
        h.screen()
    );

    // Half a page down and up; the arrows work as the list's own.
    h.press_with(KeyCode::Char('d'), KeyModifiers::CONTROL);
    let down = selected_row(&mut h).expect("the selection is on screen");
    assert!(!down.contains("p14"), "{down}");
    h.press_with(KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert!(selected_row(&mut h).unwrap().contains("p14"));
    h.press(KeyCode::End);
    wait_for(&mut h, "p29", true).await;
    assert!(selected_row(&mut h).unwrap().contains("p29"));
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_row_an_agent_row_and_the_footer_show() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.hello("s2", "/work/beta", "dev").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "beta", true).await;
    hub.events(
        "s2",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    let questions = json!([{"question": "Which?", "header": "Pick",
        "options": [{"label": "a", "description": ""}, {"label": "b", "description": ""}],
        "multi_select": false}]);
    let _held = hub.ask("s1", "q1", questions);
    wait_for(&mut h, "waiting", true).await;
    wait_for(&mut h, "look around", true).await;

    let screen = h.screen();
    let row = |text: &str| screen.lines().find(|l| l.contains(text)).unwrap();
    assert!(row("alpha").contains("waiting"), "{screen}");
    assert!(row("Explore").starts_with("   "), "{screen}");
    assert!(screen.contains("1 open question"), "{screen}");
    let last = screen.lines().rev().find(|l| !l.trim().is_empty()).unwrap();
    assert!(last.trim_end().ends_with("? keys"), "{screen}");
    assert!(last.contains("enter open"), "{screen}");
    hub.handle.stop().await;
}
