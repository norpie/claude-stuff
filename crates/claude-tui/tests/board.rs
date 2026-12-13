mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 16;

async fn pair_with(dir: &Path, hub: &common::TempHub) {
    drop(
        hubs::pair(dir, &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
}

fn mount(dir: &Path) -> Harness {
    mount_at(dir, WIDTH, HEIGHT)
}

fn mount_at(dir: &Path, width: u16, height: u16) -> Harness {
    let dir = dir.to_path_buf();
    Harness::new(width, height, move || ui::root(dir))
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

/// Opens the selected session with Enter and waits for its box.
async fn open_selected(h: &mut Harness) {
    h.press(KeyCode::Enter);
    wait_for(h, "Message the session", true).await;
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
    assert!(screen.contains("▾ alpha  1"), "{screen}");
    let row = screen.lines().find(|l| l.contains("feature")).unwrap();
    assert!(
        !row.contains("testbox"),
        "one hub: no machine after the name: {row}"
    );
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
    open_selected(&mut h).await;

    hub.events(
        "s1",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    wait_for(&mut h, "look around", true).await;
    let screen = h.screen();
    let agent = screen.lines().find(|l| l.contains("look around")).unwrap();
    assert!(agent.contains("Explore"), "{agent}");

    hub.events("s1", json!([{"type": "end", "at_ms": 5}])).await;
    wait_for(&mut h, "▾ alpha", false).await;
    assert!(
        h.screen().contains("0 sessions · 1 ended"),
        "{}",
        h.screen()
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_hubs_both_show_with_their_machines() {
    let (one, two) = (common::start("mars").await, common::start("jupiter").await);
    one.hello("m1", "/work/alpha", "main").await;
    two.hello("j1", "/work/beta", "dev").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &one).await;
    pair_with(dir.path(), &two).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "beta", true).await;
    wait_for(&mut h, "alpha", true).await;
    wait_for(&mut h, "mars connected", true).await;
    wait_for(&mut h, "jupiter connected", true).await;
    let screen = h.screen();
    let line = |text: &str| screen.lines().find(|l| l.contains(text)).unwrap();
    let column = |text: &str| line(text).chars().take(30).collect::<String>();
    assert!(column("main").trim_end().ends_with('M'), "{screen}");
    assert!(column("dev").trim_end().ends_with('J'), "{screen}");
    assert!(
        line("mars connected").trim_start().starts_with("M "),
        "{screen}"
    );
    assert!(
        line("jupiter connected").trim_start().starts_with("J "),
        "{screen}"
    );
    assert!(screen.contains("2 sessions"), "{screen}");
    one.handle.stop().await;
    two.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_hub_shows_unreachable_while_the_other_stays_live() {
    let (one, two) = (common::start("mars").await, common::start("jupiter").await);
    one.hello("m1", "/work/alpha", "main").await;
    two.hello("j1", "/work/beta", "dev").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &one).await;
    pair_with(dir.path(), &two).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    wait_for(&mut h, "beta", true).await;
    wait_for(&mut h, "mars connected", true).await;

    one.handle.stop().await;
    wait_for(&mut h, "mars unreachable", true).await;
    // The first error is short; later retries bring a long one, which must not push the list down.
    wait_for(&mut h, "the hub", false).await;
    wait_for(&mut h, "since ", true).await;
    let screen = h.screen();
    assert!(screen.contains("jupiter connected"), "{screen}");
    let stale = screen.lines().find(|l| l.contains("main")).unwrap();
    assert!(stale.contains('○'), "a stale session has a ring: {stale}");
    let live = screen.lines().find(|l| l.contains("dev")).unwrap();
    assert!(!live.contains('○'), "{live}");

    two.hello("j1", "/work/beta", "second-branch").await;
    wait_for(&mut h, "second-branch", true).await;
    two.handle.stop().await;
}

/// Three sessions of one project, named by their branch: the list is `alpha`, `aaa`, `bbb`, `ccc`.
async fn three_in_one_project() -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    // The newest comes first on the board.
    hub.hello("s3", "/work/alpha", "ccc").await;
    hub.hello("s2", "/work/alpha", "bbb").await;
    hub.hello("s1", "/work/alpha", "aaa").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "ccc", true).await;
    (hub, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn j_and_k_move_the_selection() {
    let (hub, _dir, mut h) = three_in_one_project().await;
    assert!(
        selected_row(&mut h).unwrap().contains("aaa"),
        "the first session is selected to start with"
    );
    h.type_text("j");
    assert!(selected_row(&mut h).unwrap().contains("bbb"));
    h.type_text("j");
    h.type_text("j");
    assert!(
        selected_row(&mut h).unwrap().contains("ccc"),
        "stops at the last line"
    );
    h.type_text("k");
    assert!(selected_row(&mut h).unwrap().contains("bbb"));
    h.type_text("g");
    assert!(
        selected_row(&mut h).unwrap().contains("▾ alpha"),
        "g goes to the first line, the heading"
    );
    h.type_text("G");
    assert!(selected_row(&mut h).unwrap().contains("ccc"));
    h.press(KeyCode::Up);
    assert!(selected_row(&mut h).unwrap().contains("bbb"));
    h.type_text("g");
    h.type_text("k");
    assert!(
        selected_row(&mut h).unwrap().contains("▾ alpha"),
        "k on the first row leaves focus on the list"
    );
    h.type_text("j");
    assert!(selected_row(&mut h).unwrap().contains("aaa"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_and_help_open_and_the_empty_screen_says_so() {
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
    assert!(
        h.screen().contains("the next open question"),
        "{}",
        h.screen()
    );
    h.press(KeyCode::Esc);
    assert!(!h.screen().contains("the next open question"));

    h.type_text(":");
    let screen = h.screen();
    for heading in ["Suggested", "Views", "New session"] {
        assert!(screen.contains(heading), "{screen}");
    }
    // The hints are spelled as typed.
    h.type_text("Quit");
    let screen = h.screen();
    let line = screen.lines().rfind(|l| l.contains("Quit")).unwrap_or("");
    assert!(line.trim_end().ends_with('q'), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_selection_stays_on_its_session_when_a_line_is_added_above() {
    let hub = common::start("testbox").await;
    hub.hello("s2", "/work/gamma", "gg").await;
    hub.hello("s1", "/work/beta", "bb").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "gg", true).await;
    h.type_text("j");
    h.type_text("j");
    assert!(selected_row(&mut h).unwrap().contains("gg"));

    // A project that sorts above both takes the first lines; the selection stays on gg.
    hub.hello("s3", "/work/alpha", "aa").await;
    wait_for(&mut h, "aa", true).await;
    let row = selected_row(&mut h).unwrap();
    assert!(row.contains("gg"), "{row}\n{}", h.screen());
    h.type_text("k");
    h.type_text("k");
    assert!(selected_row(&mut h).unwrap().contains("bb"));
    h.type_text("k");
    h.type_text("k");
    assert!(selected_row(&mut h).unwrap().contains("aa"));

    // When the selected line goes away the selection falls to the line now at its index.
    hub.events("s3", json!([{"type": "end", "at_ms": 5}])).await;
    wait_for(&mut h, "aa", false).await;
    assert!(selected_row(&mut h).unwrap().contains("bb"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_taller_than_the_screen_scrolls_to_keep_the_selection_in_view() {
    let hub = common::start("testbox").await;
    for i in (0..30).rev() {
        hub.hello(&format!("s{i:02}"), "/work/proj", &format!("p{i:02}"))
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
    wait_for(&mut h, "▾ proj", true).await;
    assert!(selected_row(&mut h).unwrap().contains("▾ proj"));

    // Past the fold one row at a time: the heading, then fifteen sessions.
    for _ in 0..15 {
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
    open_selected(&mut h).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_dot_an_agent_row_and_the_footer_show() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.hello("s2", "/work/beta", "dev").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut h = mount(dir.path());
    wait_for(&mut h, "dev", true).await;
    let questions = json!([{"question": "Which?", "header": "Pick",
        "options": [{"label": "a", "description": ""}, {"label": "b", "description": ""}],
        "multi_select": false}]);
    let _held = hub.ask("s1", "q1", questions);
    wait_for(&mut h, "1 open question", true).await;

    let dot_colour = |h: &mut Harness, name: &str| {
        let (x, y) = h.find_text(name).expect("the row is on screen");
        h.cell(x - 2, y).expect("the dot's cell").fg
    };
    let waiting = dot_colour(&mut h, "main");
    let idle = dot_colour(&mut h, "dev");
    assert_ne!(
        waiting,
        idle,
        "waiting and idle dots differ:\n{}",
        h.screen()
    );

    // The agent shows in the open session's right column, indented under the main row.
    h.type_text("j");
    h.type_text("j");
    h.type_text("j");
    open_selected(&mut h).await;
    hub.events(
        "s2",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    wait_for(&mut h, "look around", true).await;
    let screen = h.screen();
    assert!(screen.contains("1 open question"), "{screen}");
    let last = screen.lines().rev().find(|l| !l.trim().is_empty()).unwrap();
    assert!(last.contains("i message"), "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_empty_middle_has_its_hints_at_80_columns() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    for width in [80u16, 120] {
        let mut h = mount_at(dir.path(), width, 24);
        wait_for(&mut h, "No session open", true).await;
        let screen = h.screen();
        assert!(
            screen.contains("enter on a session opens it here"),
            "{screen}"
        );
        let row = screen
            .lines()
            .rfind(|l| l.contains("enter open"))
            .unwrap_or_else(|| panic!("{screen}"));
        assert!(row.trim_end().ends_with("? keys"), "{width}: {row:?}");
    }
    hub.handle.stop().await;
}

/// The columns' left edges on the first row that has the left column's title.
fn three_columns(screen: &str) -> bool {
    let title = screen.lines().find(|l| l.contains("claude-tui")).unwrap();
    // The session's name is the right column's first line, on the title's row.
    title.find("alpha").is_some_and(|at| at > 80)
}

#[tokio::test(flavor = "multi_thread")]
async fn three_columns_at_120_and_two_at_80() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;

    let mut wide = mount_at(dir.path(), 120, 24);
    wait_for(&mut wide, "alpha", true).await;
    open_selected(&mut wide).await;
    wait_for(&mut wide, "Agents", true).await;
    let screen = wide.screen();
    eprintln!("120 columns:\n{screen}");
    assert!(three_columns(&screen), "{screen}");
    assert!(screen.contains("▾ alpha"), "the list stays: {screen}");
    assert!(screen.contains("hello there"), "{screen}");

    let mut narrow = mount_at(dir.path(), 80, 24);
    wait_for(&mut narrow, "alpha", true).await;
    open_selected(&mut narrow).await;
    wait_for(&mut narrow, "hello there", true).await;
    let screen = narrow.screen();
    eprintln!("80 columns:\n{screen}");
    assert!(screen.contains("▾ alpha"), "{screen}");
    assert!(
        !screen.contains("Agents"),
        "the right column folds: {screen}"
    );

    // `l` from the transcript shows the agents in the list's place; Esc brings the list back.
    narrow.type_text("l");
    wait_for(&mut narrow, "Agents", true).await;
    assert!(!narrow.screen().contains("▾ alpha"), "{}", narrow.screen());
    narrow.press(KeyCode::Esc);
    wait_for(&mut narrow, "▾ alpha", true).await;
    assert!(!narrow.screen().contains("Agents"), "{}", narrow.screen());
    // The session is still open: its transcript shows.
    assert!(
        narrow.screen().contains("hello there"),
        "{}",
        narrow.screen()
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn h_and_tab_take_the_agents_back_to_the_list_at_80_columns() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount_at(dir.path(), 80, 24);
    wait_for(&mut h, "alpha", true).await;
    open_selected(&mut h).await;
    h.type_text("l");
    wait_for(&mut h, "Agents", true).await;
    h.type_text("h");
    wait_for(&mut h, "▾ alpha", true).await;
    // From the list `l` goes to the transcript, and `l` again to the agents.
    h.type_text("l");
    h.type_text("l");
    wait_for(&mut h, "Agents", true).await;
    // Tab leaves the agents for the next pane, and the list takes its place again.
    h.press(KeyCode::Tab);
    wait_for(&mut h, "▾ alpha", true).await;
    assert!(!h.screen().contains("Agents"), "{}", h.screen());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_from_the_transcript_focuses_the_list_and_keeps_the_session_open() {
    let hub = common::start("testbox").await;
    hub.hello("s2", "/work/alpha", "bbb").await;
    hub.hello("s1", "/work/alpha", "aaa").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "bbb", true).await;
    open_selected(&mut h).await;
    wait_for(&mut h, "hello there", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "esc list", false).await;
    assert!(h.screen().contains("enter open"), "{}", h.screen());
    assert!(h.screen().contains("hello there"), "{}", h.screen());
    // j now moves the list, not the transcript, and Enter opens the other session here.
    h.type_text("j");
    let list_row = h
        .screen()
        .lines()
        .map(|l| l.chars().take(30).collect::<String>())
        .find(|l| l.trim_start().starts_with('┃'))
        .unwrap();
    assert!(list_row.contains("bbb"), "{list_row}\n{}", h.screen());
    hub.say("s2", "u2", None, "user", "other session").await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "other session", true).await;
    assert!(!h.screen().contains("hello there"), "{}", h.screen());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_on_a_heading_folds_its_sessions_and_a_click_on_a_session_opens_it() {
    let hub = common::start("testbox").await;
    hub.hello("s2", "/work/beta", "bbb").await;
    hub.hello("s1", "/work/alpha", "aaa").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    for width in [80u16, 120] {
        let mut h = mount_at(dir.path(), width, 24);
        wait_for(&mut h, "bbb", true).await;
        h.type_text("g");
        assert!(selected_row(&mut h).unwrap().contains("▾ alpha"));
        h.press(KeyCode::Enter);
        wait_for(&mut h, "▸ alpha  1", true).await;
        assert!(!h.screen().contains("aaa"), "{}", h.screen());
        assert!(h.screen().contains("bbb"), "{}", h.screen());
        h.press(KeyCode::Enter);
        wait_for(&mut h, "▾ alpha  1", true).await;
        assert!(h.screen().contains("aaa"), "{}", h.screen());

        h.click_text("aaa");
        wait_for(&mut h, "hello there", true).await;
        // A click on a heading folds it.
        h.click_text("▾ beta");
        wait_for(&mut h, "▸ beta  1", true).await;
    }
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_other_screens_open_from_the_transcript_and_esc_comes_back() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    for width in [80u16, 120] {
        let mut h = mount_at(dir.path(), width, 24);
        wait_for(&mut h, "alpha", true).await;
        open_selected(&mut h).await;
        wait_for(&mut h, "hello there", true).await;
        for (key, title) in [
            ("R", "Review queue"),
            ("N", "Notifications"),
            ("U", "Usage"),
            ("H", "Hubs"),
            ("P", "Projects"),
        ] {
            h.type_text(key);
            wait_for(&mut h, title, true).await;
            h.press(KeyCode::Esc);
            wait_for(&mut h, "hello there", true).await;
            assert!(!h.screen().contains(title), "{key}: {}", h.screen());
        }
        h.type_text("n");
        wait_for(&mut h, "New session", true).await;
        h.press(KeyCode::Esc);
        wait_for(&mut h, "hello there", true).await;
    }
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_with_only_agents_busy_has_a_grey_spinner_and_its_own_turn_a_purple_one() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.hello("s2", "/work/beta", "dev").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "dev", true).await;
    hub.events("s1", json!([{"type": "turn_start", "at_ms": 2}]))
        .await;
    hub.events(
        "s2",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"},
               {"type": "turn_start", "agent_id": "a1", "at_ms": 2}]),
    )
    .await;
    let mark = |h: &mut Harness, name: &str| {
        let (x, y) = h.find_text(name).expect("the row is on screen");
        let c = h.cell(x - 2, y).expect("the mark's cell");
        (c.text.clone(), format!("{:?}", c.fg))
    };
    let braille =
        |s: &str| !s.is_empty() && s.chars().all(|c| ('\u{2800}'..='\u{28ff}').contains(&c));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let own = mark(&mut h, "main");
        let agents = mark(&mut h, "dev");
        if braille(&own.0) && braille(&agents.0) {
            assert_ne!(own.1, agents.1, "{}", h.screen());
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no spinners:\n{}",
            h.screen()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_name_keeps_nearly_the_whole_row_and_each_machines_tag_has_its_colour() {
    let (one, two) = (common::start("mars").await, common::start("jupiter").await);
    let long = "abcdefghijklmnopqrstuvwxyz";
    one.hello("m1", "/work/alpha", long).await;
    two.hello("j1", "/work/alpha", long).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &one).await;
    pair_with(dir.path(), &two).await;
    for width in [80u16, 120] {
        let mut h = Harness::new(width, 30, {
            let dir = dir.path().to_path_buf();
            move || ui::root(dir)
        });
        wait_for(&mut h, "mars connected", true).await;
        wait_for(&mut h, "jupiter connected", true).await;
        wait_for(&mut h, "alpha  2", true).await;
        let screen = h.screen();
        let rows: Vec<&str> = screen.lines().filter(|l| l.contains("abcdefgh")).collect();
        assert_eq!(rows.len(), 2, "{screen}");
        for row in &rows {
            let name: String = row
                .chars()
                .skip_while(|c| *c != 'a')
                .take_while(|c| c.is_alphabetic() || *c == '…')
                .collect();
            assert!(name.chars().count() >= 19, "{name:?} at {width}:\n{screen}");
        }
        let tag_fg = |h: &mut Harness, letter: &str| {
            let (x, y) = h
                .find_text(&format!("{letter} "))
                .unwrap_or_else(|| panic!("no tag {letter}:\n{}", h.screen()));
            format!("{:?}", h.cell(x, y).unwrap().fg)
        };
        let (m, j) = (tag_fg(&mut h, "M"), tag_fg(&mut h, "J"));
        assert_ne!(m, j, "{screen}");
    }
    one.handle.stop().await;
    two.handle.stop().await;
}

/// The index of the first screen line containing `needle`.
fn line_of(screen: &str, needle: &str) -> usize {
    screen
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} isn't on the screen:\n{screen}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_line_sits_under_its_session_row() {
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
    wait_for(&mut h, "Explore  look", true).await;
    let screen = h.screen();
    let session = line_of(&screen, "main");
    assert_eq!(line_of(&screen, "Explore  look"), session + 1, "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_question_counts_under_its_session_until_it_is_answered() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    let held = hub.ask(
        "s1",
        "q1",
        json!([{"question": "Which?", "header": "Pick", "multi_select": false,
                "options": [{"label": "Red"}, {"label": "Blue"}]}]),
    );
    wait_for(&mut h, "1 question", true).await;
    let screen = h.screen();
    assert_eq!(
        line_of(&screen, "1 question"),
        line_of(&screen, "main") + 1,
        "{screen}"
    );
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    held.await.unwrap();
    wait_for(&mut h, "1 question", false).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_session_waits_under_a_folded_heading_that_enter_opens() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "▾ alpha", true).await;
    hub.events("s1", json!([{"type": "end", "at_ms": 5}])).await;
    wait_for(&mut h, "▸ Ended or away  1", true).await;
    assert!(!h.screen().contains("▾ alpha"), "{}", h.screen());
    assert!(!h.screen().contains("alpha · ended"), "{}", h.screen());
    h.press(KeyCode::Enter);
    wait_for(&mut h, "▾ Ended or away  1", true).await;
    wait_for(&mut h, "alpha · ended", true).await;
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "No session open", false).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_of_an_unreachable_hub_come_after_the_reachable_ones() {
    let (one, two) = (common::start("mars").await, common::start("jupiter").await);
    // The second hello is the newer, so it leads while its hub is up.
    two.hello("j1", "/work/beta", "dev").await;
    one.hello("m1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &one).await;
    pair_with(dir.path(), &two).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "mars connected", true).await;
    wait_for(&mut h, "jupiter connected", true).await;
    wait_for(&mut h, "main", true).await;
    wait_for(&mut h, "dev", true).await;
    let screen = h.screen();
    assert!(
        line_of(&screen, "main") < line_of(&screen, "dev"),
        "{screen}"
    );

    one.handle.stop().await;
    wait_for(&mut h, "mars unreachable", true).await;
    wait_for(&mut h, "the hub", false).await;
    wait_for(&mut h, "since ", true).await;
    let screen = h.screen();
    assert!(
        line_of(&screen, "dev") < line_of(&screen, "main"),
        "{screen}"
    );
    assert!(screen.contains("unreachable"), "{screen}");
    two.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_failed_stays_on_the_board_with_its_word() {
    let hub = common::start_with_starts("testbox", Duration::from_millis(500)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "testbox connected", true).await;
    h.type_text("n");
    wait_for(&mut h, "proj/  dev", true).await;
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "No word from the session yet", true).await;
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    wait_for(&mut h, "no word yet", true).await;
    assert!(h.screen().contains("plain"), "{}", h.screen());
}
