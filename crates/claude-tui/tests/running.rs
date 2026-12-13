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

fn task(id: &str, description: &str, command: &str) -> serde_json::Value {
    json!({"id": id, "kind": "shell", "description": description, "command": command,
           "started_ms": 1_700_000_000_000u64})
}

/// The right column's lines of a rendered screen: the last 34 of its `width` cells.
fn right_column(screen: &str, width: usize) -> String {
    screen
        .lines()
        .map(|l| {
            l.chars()
                .skip(width - 34)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_right_column_lists_tasks_and_cron_jobs_and_drops_them_at_the_end() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let (_dir, mut h) = mount(&hub, 160, 40).await;
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    let screen = h.screen();
    assert!(!screen.contains("Running"), "{screen}");
    assert!(!screen.contains("Scheduled"), "{screen}");

    hub.events(
        "s1",
        json!([
            {"type": "tasks", "tasks": [
                task("b1", "wait for build", "sleep 600"),
                task("b2", "日本語の説明".repeat(6).as_str(), "日本語の説明".repeat(6).as_str()),
            ]},
            {"type": "crons", "crons": [
                {"id": "c1", "cron": "*/2 * * * *", "human": "Every 2 minutes",
                 "prompt": "check the queue", "recurring": true, "next_ms": 4_000_000_000_000u64},
                {"id": "c2", "cron": "31 01 10 12 *", "human": "31 01 10 12 *",
                 "prompt": "ship it\nnow", "recurring": false, "next_ms": 4_000_000_000_000u64},
            ]},
        ]),
    )
    .await;
    wait_for(&mut h, "wait for build", true).await;
    wait_for(&mut h, "check the queue", true).await;
    let screen = h.screen();
    eprintln!("{}", right_column(&screen, 160));
    for needle in [
        "Running",
        "Scheduled",
        "shell · since",
        "sleep 600",
        "every 2 minutes",
        "next ",
        "ship it now",
        "once · ",
        "Agents",
    ] {
        assert!(screen.contains(needle), "{needle}:\n{screen}");
    }
    assert!(screen.contains("tasks \u{200d}running"), "{screen}");
    // The running group comes before the scheduled one and both before the agents.
    let mut row = |t: &str| h.find_text(t).unwrap().1;
    assert!(row("Running") < row("Scheduled") && row("Scheduled") < row("Agents"));

    hub.events("s1", json!([{"type": "tasks", "tasks": []}]))
        .await;
    wait_for(&mut h, "Running", false).await;
    assert!(h.screen().contains("Scheduled"));

    hub.events("s1", json!([{"type": "end"}])).await;
    wait_for(&mut h, "Scheduled", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_terminal_clips_the_groups_and_keeps_the_agents_tree() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let tasks: Vec<_> = (0..8)
        .map(|i| task(&format!("b{i}"), &format!("job number {i}"), "make"))
        .collect();
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "a1", "agent_type": "Explore",
             "description": "look around", "status": "running"},
            {"type": "tasks", "tasks": tasks},
        ]),
    )
    .await;
    let (_dir, mut h) = mount(&hub, 160, 18).await;
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "job number 0", true).await;
    wait_for(&mut h, "Explore", true).await;
    eprintln!("{}", right_column(&h.screen(), 160));
    let (_, agents_row) = h.find_text("Agents").unwrap();
    assert!(agents_row < 18);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_lead_with_a_task_says_so_in_the_footer_below_the_wide_width() {
    for (width, strip) in [(100u16, true), (120, false)] {
        let hub = common::start("testbox").await;
        hub.hello("s1", "/work/alpha", "main").await;
        hub.events(
            "s1",
            json!([{"type": "tasks", "tasks": [task("b1", "wait for build", "sleep 600")]}]),
        )
        .await;
        let (_dir, mut h) = mount(&hub, width, 40).await;
        wait_for(&mut h, "alpha", true).await;
        h.press(KeyCode::Enter);
        wait_for(&mut h, "Message the session", true).await;
        wait_for(&mut h, "tasks", true).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        let footer = screen.lines().find(|l| l.contains("· normal")).unwrap();
        assert!(
            footer.contains("tasks") && footer.contains("running"),
            "{screen}"
        );
        assert_eq!(footer.contains("wait for build"), strip, "{screen}");
        hub.handle.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_on_the_running_group_shows_every_line_in_full() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let (_dir, mut h) = mount(&hub, 160, 40).await;
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda ZZEND";
    hub.events(
        "s1",
        json!([{"type": "tasks", "tasks": [task("b1", long, "make")]}]),
    )
    .await;
    wait_for(&mut h, "Running ▸", true).await;
    assert!(!h.screen().contains("ZZEND"), "{}", h.screen());

    h.click_text("Running ▸");
    wait_for(&mut h, "Running ▾", true).await;
    wait_for(&mut h, "ZZEND", true).await;

    h.click_text("Running ▾");
    wait_for(&mut h, "ZZEND", false).await;
    wait_for(&mut h, "Running ▸", true).await;
}
