mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 36;
const ASK: &str = "Start the orchestrator?";

/// Waits until the screen has `needle` (or, with `present` false, no longer has it).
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

/// The screen, paired with the hub.
async fn screen(hub: &common::TempHub, dir: &Path) -> Harness {
    drop(
        hubs::pair(dir, &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let dir = dir.to_path_buf();
    let mut h = Harness::new(WIDTH, HEIGHT, move || ui::root(dir));
    wait_for(&mut h, "testbox connected", true).await;
    h
}

#[tokio::test(flavor = "multi_thread")]
async fn the_orchestrator_is_started_from_its_row_only_after_a_yes() {
    let hub = common::start_with_orchestrator("testbox").await;
    let dir = tempfile::tempdir().unwrap();
    let mut h = screen(&hub, dir.path()).await;
    wait_for(&mut h, "◆ ○ Orchestrator", true).await;
    wait_for(&mut h, "not running", true).await;

    // The dialog's focus is on Cancel, so a second Enter in passing closes it.
    h.press(KeyCode::Enter);
    wait_for(&mut h, ASK, true).await;
    assert!(
        h.screen().contains("A session starts on testbox."),
        "{}",
        h.screen()
    );
    h.press(KeyCode::Enter);
    wait_for(&mut h, ASK, false).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hub.tmux_log().is_empty(), "{:?}", hub.tmux_log());

    h.press(KeyCode::Enter);
    wait_for(&mut h, ASK, true).await;
    h.type_text("y");
    wait_for(&mut h, ASK, false).await;
    let id = hub.started_session_id().await;
    wait_for(&mut h, "waiting for Claude", true).await;
    // While it is on its way, Enter asks nothing.
    h.press(KeyCode::Enter);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!h.screen().contains(ASK), "{}", h.screen());

    hub.hello_orchestrator(&id).await;
    wait_for(&mut h, "Message the session", true).await;
    wait_for(&mut h, "◆ ● Orchestrator", true).await;
    let screen = h.screen();
    assert!(!screen.contains("waiting for Claude"), "{screen}");
    assert!(!screen.contains("not running"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_answered_running_opens_the_session_that_runs() {
    let hub = common::start_with_orchestrator("testbox").await;
    let dir = tempfile::tempdir().unwrap();
    let mut h = screen(&hub, dir.path()).await;
    wait_for(&mut h, "not running", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, ASK, true).await;
    hub.hello_orchestrator("orch-1").await;
    wait_for(&mut h, "not running", false).await;
    assert!(!h.screen().contains("Message the session"));

    h.type_text("y");
    wait_for(&mut h, "Message the session", true).await;
    assert!(!h.screen().contains("Start failed"), "{}", h.screen());
    assert!(hub.tmux_log().is_empty(), "{:?}", hub.tmux_log());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_selection_is_the_first_ordinary_session() {
    let hub = common::start_with_orchestrator("testbox").await;
    let proj = hub.root.join("proj");
    hub.hello("s1", &proj.display().to_string(), "dev").await;
    let dir = tempfile::tempdir().unwrap();
    let mut h = screen(&hub, dir.path()).await;
    wait_for(&mut h, "▾ proj", true).await;
    wait_for(&mut h, "◆ ○ Orchestrator", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    assert!(!h.screen().contains(ASK), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_without_an_orchestrator_directory_has_no_row() {
    let hub = common::start_with_starts("testbox", Duration::from_secs(60)).await;
    hub.hello_orchestrator("orch-1").await;
    let dir = tempfile::tempdir().unwrap();
    let mut h = screen(&hub, dir.path()).await;
    wait_for(&mut h, "▾ orchestrator  1", true).await;
    assert!(!h.screen().contains('◆'), "{}", h.screen());
}
