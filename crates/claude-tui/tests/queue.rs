mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 36;

async fn pair_with(dir: &Path, hub: &common::TempHub) {
    drop(
        hubs::pair(dir, &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
}

fn mount(dir: &Path, width: u16) -> Harness {
    let dir = dir.to_path_buf();
    Harness::new(width, HEIGHT, move || ui::root(dir))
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

/// A paired hub with a live session `poster` in `/work/alpha`, which runs commands.
async fn hub_with_poster() -> (common::TempHub, tempfile::TempDir) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("poster", "/work/alpha", "main")
        .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    (hub, dir)
}

/// Opens the drawer on the Review tab from the board.
async fn open_queue(h: &mut Harness) {
    wait_for(h, "alpha", true).await;
    h.type_text("R");
    wait_for(h, "Inbox", true).await;
}

/// The row of `needle` in the screen, counting from the top.
fn line_of(screen: &str, needle: &str) -> usize {
    screen
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} isn't on the screen:\n{screen}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_posted_item_shows_under_unseen_and_the_board_counts_it() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "p1", "problem", "Build is red", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "To review", true).await;
    open_queue(&mut h).await;
    wait_for(&mut h, "Build is red", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("Review 1"), "{screen}");
    assert!(screen.contains("Unseen"), "{screen}");
    assert!(!screen.contains("Earlier"), "{screen}");
    assert!(screen.contains("● Build is red"), "{screen}");
    let facts = screen.lines().nth(line_of(&screen, "Build is red") + 1);
    let facts = facts.unwrap();
    assert!(
        facts.contains("problem") && facts.contains("alpha") && facts.contains("testbox"),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn s_marks_a_note_seen_and_it_moves_to_earlier() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "d1", "done", "Merged the thing", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Merged the thing", true).await;
    h.type_text("s");
    wait_for(&mut h, "Earlier", true).await;
    wait_for(&mut h, "Unseen", false).await;
    wait_for(&mut h, "Review 0", true).await;
    // The screen shows the mark before the hub has it, so the hub is asked until it does.
    let start = std::time::Instant::now();
    loop {
        let list = hub.review("poster", json!({"action": "list"})).await;
        if list["items"][0]["cleared_ms"].is_number() {
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the hub didn't take the mark: {list}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn b_sends_an_item_to_the_back() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "a", "problem", "First problem", json!({}))
        .await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    hub.review_post("poster", "b", "problem", "Second problem", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Second problem", true).await;
    let screen = h.screen();
    assert!(
        line_of(&screen, "First problem") < line_of(&screen, "Second problem"),
        "{screen}"
    );
    h.type_text("b");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let screen = h.screen();
        if line_of(&screen, "Second problem") < line_of(&screen, "First problem") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the order never changed:\n{screen}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    wait_for(&mut h, "Review 2", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seen_action_waits_under_open_until_it_is_done() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "act", "action", "Deploy the hub", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Deploy the hub", true).await;
    h.type_text("s");
    wait_for(&mut h, "Open", true).await;
    wait_for(&mut h, "Unseen", false).await;
    wait_for(&mut h, "Deploy the hub", true).await;
    // The cursor followed the item, so `d` is for it.
    h.type_text("d");
    wait_for(&mut h, "Earlier", true).await;
    wait_for(&mut h, "Open", false).await;
    wait_for(&mut h, "Deploy the hub", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cursor_stays_on_an_item_when_a_mark_moves_it() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post(
        "poster",
        "d1",
        "done",
        "Item A",
        json!({"text": "the text of A"}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    hub.review_post(
        "poster",
        "d2",
        "done",
        "Item B",
        json!({"text": "the text of B"}),
    )
    .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Item B", true).await;
    h.type_text("s");
    wait_for(&mut h, "Earlier", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the text of A", true).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let screen = h.screen();
    let drawer: String = screen
        .lines()
        .map(|l| l.chars().skip(60).collect::<String>())
        .collect();
    assert!(!drawer.contains("the text of B"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_opens_an_item_under_its_row_and_opens_it_again_to_close_it() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post(
        "poster",
        "act",
        "action",
        "Deploy the hub",
        json!({"text": "run the deploy\nthen look at the logs"}),
    )
    .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Deploy the hub", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "then look at the logs", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("s seen  b back"), "{screen}");
    assert!(screen.contains("posted"), "{screen}");
    assert!(
        line_of(&screen, "Deploy the hub") < line_of(&screen, "run the deploy"),
        "{screen}"
    );
    h.press(KeyCode::Enter);
    wait_for(&mut h, "then look at the logs", false).await;
    assert!(h.screen().contains("Review 1"), "{}", h.screen());
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Inbox", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decision_answered_reaches_the_session_as_a_prompt() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "d1", "decision", "Ship it?", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Ship it?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "a answer", true).await;
    h.type_text("a");
    wait_for(&mut h, "Your answer", true).await;
    wait_for(&mut h, "ctrl+s send", true).await;
    h.type_text("yes, go ahead");
    wait_for(&mut h, "yes, go ahead", true).await;
    h.press(KeyCode::Enter);
    let commands = hub.poll_commands("poster").await;
    eprintln!("poll commands: {commands:?}");
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(
        commands[0]["text"],
        json!("The user answered your review item d1 (\"Ship it?\"): yes, go ahead")
    );
    wait_for(&mut h, "Answered \"yes, go ahead\"", true).await;
    wait_for(&mut h, "Your answer", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decision_with_options_offers_them_and_other() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post(
        "poster",
        "d1",
        "decision",
        "Which way?",
        json!({"options": ["left", "right"], "default": "right"}),
    )
    .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Which way?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "a answer", true).await;
    h.type_text("a");
    wait_for(&mut h, "Other", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("left"), "{screen}");
    assert!(screen.contains("right"), "{screen}");
    assert!(screen.contains("Default: right"), "{screen}");
    // The default is picked; the answer goes out without a change.
    h.press_with(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let commands = hub.poll_commands("poster").await;
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(
        commands[0]["text"],
        json!("The user answered your review item d1 (\"Which way?\"): right")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_leaves_the_form_and_closes_the_item_and_h_l_and_marks_do_not_act_in_it() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post(
        "poster",
        "d1",
        "decision",
        "Which way?",
        json!({"options": ["left", "right"]}),
    )
    .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Which way?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "a answer", true).await;
    h.type_text("a");
    wait_for(&mut h, "Other", true).await;
    // With the options focused, the drawer's own keys leave them alone.
    h.type_text("l");
    h.type_text("s");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let screen = h.screen();
    assert!(screen.contains("Other"), "{screen}");
    assert!(screen.contains("Which way?"), "{screen}");
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Other", false).await;
    wait_for(&mut h, "second line", false).await;
    // The drawer is still there, on the same tab.
    assert!(h.screen().contains("Which way?"), "{}", h.screen());
    assert!(h.screen().contains("Inbox"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decision_whose_project_has_no_live_session_says_so() {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("poster", "/work/alpha", "main")
        .await;
    hub.review_post("poster", "d1", "decision", "Ship it?", json!({}))
        .await;
    // The session that posted is gone: its project has none running.
    hub.events(
        "poster",
        json!([{"type": "end", "reason": "logout", "at_ms": 3}]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "testbox", true).await;
    h.type_text("R");
    wait_for(&mut h, "Ship it?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "No session of alpha is running on testbox", true).await;
    assert!(!h.screen().contains("a answer"), "{}", h.screen());
    h.type_text("a");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!h.screen().contains("Your answer"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_the_queue_tells_the_hub_once_a_minute() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "d1", "done", "Merged", json!({}))
        .await;
    let before = hub.review("poster", json!({"action": "list"})).await;
    assert!(before["last_opened_ms"].is_null(), "{before}");
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    let first = loop {
        let list = hub.review("poster", json!({"action": "list"})).await;
        if let Some(at) = list["last_opened_ms"].as_u64() {
            break at;
        }
        assert!(Instant::now() < deadline, "the hub never heard QueueOpened");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    // Leaving and coming back inside the minute sends nothing more.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Inbox", false).await;
    h.type_text("R");
    wait_for(&mut h, "Inbox", true).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let list = hub.review("poster", json!({"action": "list"})).await;
    assert_eq!(list["last_opened_ms"], json!(first));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_opens_the_queue() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "p1", "problem", "Build is red", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "alpha", true).await;
    h.type_text(":");
    wait_for(&mut h, "Review queue", true).await;
    h.type_text("review");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Unseen", true).await;
    wait_for(&mut h, "Build is red", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_queue_fits_80_columns_and_a_long_title_ends_in_an_ellipsis() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post(
        "poster",
        "p1",
        "problem",
        "The nightly build failed on the second stage of the integration pipeline today",
        json!({}),
    )
    .await;
    let mut h = mount(dir.path(), 80);
    open_queue(&mut h).await;
    wait_for(&mut h, "nightly build", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("Unseen"), "{screen}");
    assert!(screen.contains("problem"), "{screen}");
    let title = screen
        .lines()
        .find(|l| l.contains("nightly build"))
        .unwrap();
    assert!(title.trim_end().ends_with('…'), "{title:?}\n{screen}");
    assert!(screen.contains("esc close"), "the hint is cut:\n{screen}");
    assert!(
        screen.lines().all(|l| l.chars().count() <= 80),
        "a line is wider than the screen:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worktrees_item_is_named_by_its_repository_as_the_board_names_it() {
    for width in [80u16, 120] {
        let hub = common::start("testbox").await;
        hub.hello_runs_commands(
            "wt",
            "/work/alpha/.claude/worktrees/agent-x1",
            "worktree-agent-x1",
        )
        .await;
        hub.review_post("wt", "k1", "done", "From the worktree", json!({}))
            .await;
        let dir = tempfile::tempdir().unwrap();
        pair_with(dir.path(), &hub).await;
        let mut h = mount(dir.path(), width);
        open_queue(&mut h).await;
        wait_for(&mut h, "From the", true).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        let facts = screen
            .lines()
            .nth(line_of(&screen, "From the") + 1)
            .unwrap();
        assert!(facts.contains("alpha"), "{facts:?}");
        assert!(!facts.contains("agent-x1"), "{facts:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_teaser_shows_the_first_unseen_item_and_a_click_opens_it() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "p1", "problem", "Build is red", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "To review", true).await;
    wait_for(&mut h, "Build is red", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("problem · alpha"), "{screen}");
    assert!(!screen.contains("more"), "{screen}");
    assert!(!screen.contains("1 to review"), "{screen}");
    h.click_text("Build is red");
    wait_for(&mut h, "second line", true).await;
    wait_for(&mut h, "Inbox", true).await;
    assert!(h.screen().contains("s seen"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_teaser_counts_the_rest_and_more_opens_the_queue() {
    let (hub, dir) = hub_with_poster().await;
    let titles = [
        "First one",
        "Second one",
        "Third one",
        "Fourth one",
        "Fifth one",
    ];
    for (i, title) in titles.iter().enumerate() {
        hub.review_post("poster", &format!("k{i}"), "problem", title, json!({}))
            .await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "+2 more", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("First one"), "{screen}");
    assert!(screen.contains("Third one"), "{screen}");
    assert!(!screen.contains("Fourth one"), "{screen}");
    h.click_text("+2 more");
    wait_for(&mut h, "Review 5", true).await;
    wait_for(&mut h, "Fifth one", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_only_open_actions_the_teaser_says_nothing_waits() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "a1", "action", "Deploy it", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Deploy it", true).await;
    h.type_text("s");
    wait_for(&mut h, "Unseen", false).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Inbox", false).await;
    wait_for(&mut h, "nothing waiting · 1 open", true).await;
    assert!(!h.screen().contains("To review"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seen_item_ends_under_earlier_as_seen() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "d1", "done", "Merged the thing", json!({}))
        .await;
    hub.review_post("poster", "d2", "done", "Still unseen", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Merged the thing", true).await;
    wait_for(&mut h, "Still unseen", true).await;
    h.type_text("s");
    wait_for(&mut h, "Earlier", true).await;
    let screen = h.screen();
    let facts = screen
        .lines()
        .nth(line_of(&screen, "Merged the thing") + 1)
        .unwrap();
    assert!(facts.contains("seen"), "{screen}");
    assert!(!facts.contains("testbox"), "{screen}");
    assert!(
        line_of(&screen, "Still unseen") < line_of(&screen, "Merged the thing"),
        "{screen}"
    );
}

#[allow(unsafe_code)]
fn set_opener(script: &Path) {
    // Each test runs in its own process under nextest, so nothing else reads the environment.
    unsafe { std::env::set_var("CLAUDE_TUI_OPENER", script) };
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_link_row_opens_with_enter() {
    use std::os::unix::fs::PermissionsExt;
    let (hub, dir) = hub_with_poster().await;
    let tools = tempfile::tempdir().unwrap();
    let out = tools.path().join("opened");
    let script = tools.path().join("opener");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$1\" > {}\n", out.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    set_opener(&script);
    hub.review_post(
        "poster",
        "l1",
        "done",
        "Has links",
        json!({"links": [
            {"label": "PR", "target": "https://example.org/pr/1"},
            {"target": "/tmp/notes.md"},
        ]}),
    )
    .await;
    let mut h = mount(dir.path(), WIDTH);
    open_queue(&mut h).await;
    wait_for(&mut h, "Has links", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "→ PR  https://example.org/pr/1", true).await;
    assert!(h.screen().contains("→ /tmp/notes.md"), "{}", h.screen());
    // A path is only text: Enter on it opens nothing.
    h.click_text("/tmp/notes.md");
    h.press(KeyCode::Enter);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!out.exists());
    h.click_text("example.org/pr/1");
    h.press(KeyCode::Enter);
    let deadline = Instant::now() + Duration::from_secs(30);
    let text = loop {
        let text = std::fs::read_to_string(&out).unwrap_or_default();
        if text.ends_with('\n') {
            break text;
        }
        assert!(Instant::now() < deadline, "the opener never ran");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(text.trim(), "https://example.org/pr/1");
}

#[tokio::test(flavor = "multi_thread")]
async fn n_starts_a_session_in_the_project_of_a_decision_nobody_can_answer() {
    let hub = common::start_with_starts("testbox", Duration::from_secs(60)).await;
    let proj = hub.root.join("proj");
    hub.hello_runs_commands("poster", &proj.display().to_string(), "dev")
        .await;
    hub.review_post("poster", "d1", "decision", "Ship it?", json!({}))
        .await;
    hub.events(
        "poster",
        json!([{"type": "end", "reason": "logout", "at_ms": 3}]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "testbox", true).await;
    h.type_text("R");
    wait_for(&mut h, "Ship it?", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "n start there", true).await;
    h.type_text("n");
    wait_for(&mut h, "Model", true).await;
    wait_for(&mut h, &format!("{}/proj", hub.root.display()), true).await;
    assert!(!h.screen().contains("Inbox"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_teaser_lists_each_item_with_its_first_line() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post("poster", "k1", "problem", "First one", json!({}))
        .await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    hub.review_post("poster", "k2", "done", "Second one", json!({}))
        .await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "Second one", true).await;
    let screen = h.screen();
    assert!(screen.contains("First one"), "{screen}");
    assert!(screen.contains("problem · alpha"), "{screen}");
    assert!(screen.contains("done · alpha"), "{screen}");
    assert!(screen.matches("first line").count() >= 2, "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hub_hears_queue_opened_once_the_teaser_shows_and_the_window_has_focus() {
    let (hub, dir) = hub_with_poster().await;
    let mut h = mount(dir.path(), WIDTH);
    wait_for(&mut h, "alpha", true).await;
    h.runtime().simulate_window_blur();
    hub.review_post("poster", "k1", "done", "Merged", json!({}))
        .await;
    wait_for(&mut h, "Merged", true).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let list = hub.review("poster", json!({"action": "list"})).await;
    assert!(
        list["last_opened_ms"].is_null(),
        "heard while the window was blurred: {list}"
    );
    h.runtime().simulate_window_focus();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        h.screen();
        let list = hub.review("poster", json!({"action": "list"})).await;
        if list["last_opened_ms"].is_u64() {
            break;
        }
        assert!(Instant::now() < deadline, "the hub never heard QueueOpened");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Prints the Review tab at 80 and 160 columns with one item open, and a decision with its form.
#[tokio::test(flavor = "multi_thread")]
async fn the_review_tab_at_80_and_160_columns_with_an_item_open_and_a_decision_form() {
    let (hub, dir) = hub_with_poster().await;
    hub.review_post(
        "poster",
        "k1",
        "problem",
        "The nightly build is red",
        json!({"text": "the second stage failed with a timeout after twenty minutes\nlook at the log",
               "links": [{"label": "Log", "target": "https://example.org/log/1"}]}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    hub.review_post(
        "poster",
        "k2",
        "decision",
        "Which way should the retry go?",
        json!({"options": ["left", "right"], "default": "right"}),
    )
    .await;
    for width in [80u16, 160] {
        let mut h = mount(dir.path(), width);
        open_queue(&mut h).await;
        wait_for(&mut h, "Which way should", true).await;
        h.press(KeyCode::Enter);
        wait_for(&mut h, "failed with a timeout", true).await;
        eprintln!("--- {width} columns, an item open");
        eprintln!("{}", h.screen());
        h.press(KeyCode::Enter);
        wait_for(&mut h, "failed with a timeout", false).await;
        h.type_text("jj");
        h.press(KeyCode::Enter);
        wait_for(&mut h, "a answer", true).await;
        h.type_text("a");
        wait_for(&mut h, "Other", true).await;
        eprintln!("--- {width} columns, a decision with its form");
        let screen = h.screen();
        eprintln!("{screen}");
        assert!(
            screen
                .lines()
                .all(|l| l.chars().count() <= usize::from(width)),
            "a line is wider than the screen:\n{screen}"
        );
    }
}
