mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use tuidom::event::KeyCode;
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

fn saved(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .count()
}

/// The screen on a board with one paired hub, `alpha`, holding a session in `/work/one`.
async fn two_hubs(width: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let first = common::start("alpha").await;
    first.hello("s1", "/work/one", "main").await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &first.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(width, 30, move || ui::root(path));
    wait_for(&mut h, "one", true).await;
    (first, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_a_second_hub_from_the_screen_shows_its_sessions_and_writes_its_file() {
    let (_first, dir, mut h) = two_hubs(120).await;
    let second = common::start("beta").await;
    second.hello("s2", "/work/two", "main").await;
    h.type_text("H");
    wait_for(&mut h, "alpha", true).await;
    assert_eq!(saved(dir.path()), 1);
    h.type_text("p");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text(&second.payload().await);
    h.press(KeyCode::Enter);
    common::wait_toast(&mut h, "Paired with beta").await;
    wait_for(&mut h, "Pair a hub", false).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("beta"), "{screen}");
    assert_eq!(saved(dir.path()), 2);
    h.press(KeyCode::Esc);
    wait_for(&mut h, "two", true).await;
    assert!(h.screen().contains("one"));
}

/// On one thread: the pairing can't get ahead of the test before its next await.
#[tokio::test]
async fn closing_the_pairing_dialog_leaves_its_pairing_running() {
    let (_first, dir, mut h) = two_hubs(120).await;
    let second = common::start("beta").await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text(&second.payload().await);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    assert!(!h.screen().contains("Pair a hub"), "{}", h.screen());
    assert_eq!(saved(dir.path()), 1, "paired before the dialog closed");
    common::wait_toast(&mut h, "Paired with beta").await;
    assert_eq!(saved(dir.path()), 2);
}

/// On one thread, as above.
#[tokio::test]
async fn a_pairing_that_ends_late_leaves_the_next_dialog_open() {
    let (_first, dir, mut h) = two_hubs(120).await;
    let second = common::start("beta").await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text(&second.payload().await);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    h.type_text("p");
    h.type_text("a draft");
    assert_eq!(saved(dir.path()), 1, "paired before the dialog opened");
    common::wait_toast(&mut h, "Paired with beta").await;
    let screen = h.screen();
    assert!(screen.contains("Pair a hub"), "{screen}");
    assert!(screen.contains("a draft"), "{screen}");
    assert_eq!(saved(dir.path()), 2);
}

/// On one thread, as above.
#[tokio::test]
async fn a_pairing_that_fails_late_leaves_the_next_dialog_to_its_own_pairing() {
    let (_first, dir, mut h) = two_hubs(120).await;
    let second = common::start("beta").await;
    let payload = second.payload().await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text("not a code");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    h.type_text("p");
    h.type_text(&payload);
    h.press(KeyCode::Enter);
    // The bad code is refused on its task's first turn, before the hub can answer the other.
    tokio::task::yield_now().await;
    // The toast's slide in.
    h.advance(Duration::from_millis(500));
    let screen = h.screen();
    let dialog = screen.split("Pairing code").nth(1).expect(&screen);
    let dialog = dialog.split("Device name").next().unwrap();
    assert!(!dialog.contains("not a claude-hub"), "{screen}");
    assert!(screen.contains("Couldn't pair"), "{screen}");
    // Still busy, so a second Enter doesn't send the code again to be refused.
    h.press(KeyCode::Enter);
    common::wait_toast(&mut h, "Paired with beta").await;
    wait_for(&mut h, "Pair a hub", false).await;
    assert!(!h.screen().contains("refused"), "{}", h.screen());
    assert_eq!(saved(dir.path()), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_payload_shows_its_error_in_the_modal() {
    let (_first, dir, mut h) = two_hubs(120).await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text("not a code");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "not a claude-hub pairing code", true).await;
    eprintln!("{}", h.screen());
    assert!(h.screen().contains("Pair a hub"), "the modal stays");
    assert_eq!(saved(dir.path()), 1);
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Pair a hub", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_hub_drops_its_sessions_and_its_file() {
    let (_first, dir, mut h) = two_hubs(120).await;
    let second = common::start("beta").await;
    second.hello("s2", "/work/two", "main").await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text(&second.payload().await);
    h.press(KeyCode::Enter);
    common::wait_toast(&mut h, "Paired with beta").await;
    assert_eq!(saved(dir.path()), 2);
    // The toast can come before beta's row: `j` on a one-row table would leave alpha selected.
    let start = std::time::Instant::now();
    while h.screen().matches("│ connected").count() < 2 {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "{}",
            h.screen()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    // beta sorts after alpha.
    h.type_text("jx");
    wait_for(&mut h, "Remove beta?", true).await;
    eprintln!("{}", h.screen());
    // The dialog starts on Cancel, so nothing goes on a stray Enter.
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Remove beta?", false).await;
    assert_eq!(saved(dir.path()), 1);
    h.press(KeyCode::Esc);
    wait_for(&mut h, "one", true).await;
    let screen = h.screen();
    assert!(!screen.contains("two"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_screen_fits_80_and_120_columns() {
    for width in [80u16, 120] {
        let (_first, _dir, mut h) = two_hubs(width).await;
        h.type_text("H");
        wait_for(&mut h, "Addresses", true).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        for line in screen.lines() {
            assert!(line.chars().count() <= usize::from(width), "{line:?}");
        }
        let header = screen.lines().find(|l| l.contains("Addresses")).unwrap();
        assert!(header.trim_end().ends_with("Device"), "{header:?}");
        let row = screen.lines().find(|l| l.contains("alpha")).unwrap();
        let device = row.trim_end().rsplit(' ').next().unwrap();
        assert!(
            device.len() == 8 && device.chars().all(|c| c.is_ascii_hexdigit()),
            "the device column is cut: {row:?}"
        );
        h.type_text("p");
        wait_for(&mut h, "Pair a hub", true).await;
        for line in h.screen().lines() {
            assert!(line.chars().count() <= usize::from(width), "{line:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pair_modal_names_a_second_device_by_its_folder() {
    for width in [80u16, 120] {
        let (_first, dir, mut h) = two_hubs(width).await;
        h.type_text("Hp");
        wait_for(&mut h, "Pair a hub", true).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        // The default tells this device from the user's own `tui@<host>`.
        let folder = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(screen.contains(&format!(":{folder}")), "{screen}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_s_sends_the_pairing_form() {
    let (_first, dir, mut h) = two_hubs(120).await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text("not a code");
    h.press_with(KeyCode::Char('s'), tuidom::event::KeyModifiers::CONTROL);
    wait_for(&mut h, "not a claude-hub pairing code", true).await;
    assert_eq!(saved(dir.path()), 1);
}

/// Two hubs paired, the screen on the Hubs view with beta selected and its removal asked.
async fn asking_to_remove_beta() -> (common::TempHub, common::TempHub, tempfile::TempDir, Harness) {
    let (first, dir, mut h) = two_hubs(120).await;
    let second = common::start("beta").await;
    second.hello("s2", "/work/two", "main").await;
    h.type_text("Hp");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text(&second.payload().await);
    h.press(KeyCode::Enter);
    common::wait_toast(&mut h, "Paired with beta").await;
    let start = std::time::Instant::now();
    while h.screen().matches("│ connected").count() < 2 {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "{}",
            h.screen()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    h.type_text("jx");
    wait_for(&mut h, "Remove beta?", true).await;
    (first, second, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn y_removes_the_hub_and_n_leaves_it() {
    let (_first, _second, dir, mut h) = asking_to_remove_beta().await;
    h.type_text("n");
    wait_for(&mut h, "Remove beta?", false).await;
    assert_eq!(saved(dir.path()), 2);
    h.type_text("x");
    wait_for(&mut h, "Remove beta?", true).await;
    h.type_text("y");
    wait_for(&mut h, "Remove beta?", false).await;
    assert_eq!(saved(dir.path()), 1);
}
