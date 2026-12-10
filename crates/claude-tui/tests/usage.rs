mod common;

use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

async fn mount(hub: &common::TempHub, width: u16, height: u16) -> (tempfile::TempDir, Harness) {
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let h = Harness::new(width, height, move || ui::root(path));
    (dir, h)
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

/// A hub with usage and the fixture session `session` in `/work/alpha`; the usage screen is up.
async fn usage_screen(width: u16, height: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let (hub, transcript) = common::start_with_usage("testbox").await;
    hub.hello_with_transcript("session", "/work/alpha", &transcript)
        .await;
    let (dir, mut h) = mount(&hub, width, height).await;
    wait_for(&mut h, "alpha", true).await;
    h.type_text("U");
    wait_for(&mut h, "Weekly · all models", true).await;
    (hub, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_screen_shows_the_limits_their_forecasts_and_the_sessions_shares() {
    let (_hub, _dir, mut h) = usage_screen(120, 40).await;
    wait_for(&mut h, "Sessions by share of the week", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    for needle in [
        "Weekly · Fable",
        "resets in 3 d 2",
        "expected",
        "at reset",
        "budget",
        "shown, read",
        "alpha",
        "Own",
    ] {
        assert!(screen.contains(needle), "{needle}:\n{screen}");
    }
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Weekly · all models", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_account_names_its_machine_once_and_the_table_has_a_row_above() {
    for width in [80u16, 120] {
        let (_hub, _dir, mut h) = usage_screen(width, 40).await;
        wait_for(&mut h, "Sessions by share of the week", true).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        let lines: Vec<&str> = screen.lines().collect();
        let account = lines
            .iter()
            .find(|l| l.contains("Read "))
            .unwrap_or_else(|| panic!("{screen}"));
        assert_eq!(account.matches("testbox").count(), 1, "{account:?}");
        let heading = lines
            .iter()
            .position(|l| l.contains("Sessions by share"))
            .unwrap();
        assert!(lines[heading - 1].trim().is_empty(), "{screen}");
        assert!(lines[heading - 2].contains("testbox: shown"), "{screen}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_without_usage_says_why() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let (_dir, mut h) = mount(&hub, 120, 30).await;
    wait_for(&mut h, "alpha", true).await;
    h.type_text("U");
    wait_for(&mut h, "unavailable: its hub reads no usage", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("No usage to show"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sidebar_shows_the_sessions_context_and_plan_share() {
    let (hub, transcript) = common::start_with_usage("testbox").await;
    hub.hello_with_transcript("session", "/work/alpha", &transcript)
        .await;
    hub.context("session", 45_000, 200_000, Some(160_000)).await;
    let (_dir, mut h) = mount(&hub, 120, 36).await;
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    wait_for(&mut h, "45k of 160k · 28%", true).await;
    wait_for(&mut h, "Plan", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    for needle in ["Context", "200k window", "Fable"] {
        assert!(screen.contains(needle), "{needle}:\n{screen}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_figures_has_no_context_or_plan_group() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let (_dir, mut h) = mount(&hub, 120, 30).await;
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    let screen = h.screen();
    assert!(!screen.contains("Context"), "{screen}");
    assert!(!screen.contains("Plan"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_screen_fits_80_columns_and_scrolls_past_a_short_terminal() {
    let (_hub, _dir, mut h) = usage_screen(80, 14).await;
    let screen = h.screen();
    eprintln!("{screen}");
    for line in screen.lines() {
        assert!(line.chars().count() <= 80, "{line:?}");
    }
    assert!(
        !screen.contains("Hubs"),
        "the lower part is below the fold:\n{screen}"
    );
    for _ in 0..4 {
        h.press(KeyCode::PageDown);
    }
    wait_for(&mut h, "Hubs", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_left_column_shows_a_bar_per_limit_at_both_widths() {
    for width in [80u16, 120] {
        let (hub, transcript) = common::start_with_usage("testbox").await;
        hub.hello_with_transcript("session", "/work/alpha", &transcript)
            .await;
        hub.review_post(
            "session",
            "p1",
            "decision",
            "Ship it?",
            serde_json::json!({}),
        )
        .await;
        let (_dir, mut h) = mount(&hub, width, 36).await;
        wait_for(&mut h, "Week", true).await;
        wait_for(&mut h, "Fable", true).await;
        wait_for(&mut h, "Ship it?", true).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        let week = screen
            .lines()
            .find(|l| l.contains("Week"))
            .unwrap_or_else(|| panic!("{screen}"));
        let left: String = week.chars().take(30).collect();
        assert!(left.trim_end().ends_with('%'), "{left:?}");
        let fable = screen.lines().find(|l| l.contains("Fable")).unwrap();
        let left: String = fable.chars().take(30).collect();
        assert!(left.trim_end().ends_with("21.0%"), "{left:?}");
        // The bar is a track on another background than the column's, 13 cells from the sixth.
        let (_, y) = h.find_text("Week").unwrap();
        let card = h.cell(1, y).unwrap().bg;
        for x in 8..20 {
            assert_ne!(h.cell(x, y).unwrap().bg, card, "no track at {x}:\n{screen}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_context_and_plan_stay_for_an_agent_with_dashes_and_the_agents_do_not_move() {
    let (hub, transcript) = common::start_with_usage("testbox").await;
    hub.hello_with_transcript("session", "/work/alpha", &transcript)
        .await;
    hub.context("session", 142_000, 1_000_000, Some(317_000))
        .await;
    hub.events(
        "session",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look", "status": "running"}]),
    )
    .await;
    let (_dir, mut h) = mount(&hub, 120, 36).await;
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "142k of 317k · 45%", true).await;
    wait_for(&mut h, "1M window", true).await;
    wait_for(&mut h, "Explore", true).await;
    let rows = |h: &mut Harness| {
        ["Context", "Plan", "Agents", "Explore"].map(|t| h.find_text(t).unwrap().1)
    };
    let before = rows(&mut h);
    h.type_text("l");
    h.type_text("j");
    wait_for(&mut h, "–", true).await;
    assert!(!h.screen().contains("142k of 317k"), "{}", h.screen());
    assert_eq!(rows(&mut h), before, "{}", h.screen());
}
