mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

const HEIGHT: u16 = 30;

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

async fn open_session(width: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    hub.slash_commands(
        "s1",
        &[
            ("ping", "Pings", false),
            ("forty", "0123456789 0123456789 0123456789 012345", false),
            ("long", &"abcdefghij ".repeat(30), false),
            (
                "claude-api",
                "Build apps\nTRIGGER when: code imports sdk",
                true,
            ),
        ],
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), width);
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    (hub, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_box_touches_the_footer_and_keeps_its_bar_unfocused() {
    for width in [80, 120] {
        let (_hub, _dir, mut h) = open_session(width).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        let lines: Vec<&str> = screen.lines().collect();
        let end = lines
            .iter()
            .rposition(|l| l.contains('▀'))
            .unwrap_or_else(|| panic!("no half row under the box:\n{screen}"));
        assert!(
            !lines[end + 1].trim().is_empty(),
            "a blank row between the box and the footer at {width}:\n{screen}"
        );
        let text = lines
            .iter()
            .position(|l| l.contains("Message the session"))
            .unwrap();
        assert!(
            lines[text].contains('┃'),
            "no bar before the unfocused box's text at {width}:\n{screen}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_slash_menu_lines_up_inside_the_box_and_the_screen() {
    for width in [80u16, 120] {
        let (_hub, _dir, mut h) = open_session(width).await;
        h.type_text("i");
        h.type_text("/");
        wait_for(&mut h, "/claude-api", true).await;
        let screen = h.screen();
        eprintln!("{width} columns, menu open:\n{screen}");
        let box_row = screen
            .lines()
            .rfind(|l| l.contains("┃  /"))
            .unwrap_or_else(|| panic!("{screen}"));
        let box_left = box_row.chars().position(|c| c == '┃').unwrap();
        let mut starts = Vec::new();
        for (name, first) in [
            ("/ping", "Pings"),
            ("/forty", "0123456789"),
            ("/long", "abcdefghij"),
            ("/claude-api", "Build apps"),
        ] {
            let row = screen
                .lines()
                .find(|l| l.contains(name))
                .unwrap_or_else(|| panic!("no {name}:\n{screen}"));
            let chars: Vec<char> = row.chars().collect();
            assert!(chars.len() <= usize::from(width), "{row:?}");
            let label = row.find(name).unwrap();
            assert_eq!(
                row[..label].chars().count(),
                box_left + 1,
                "the list is not at the box's left edge: {row:?}"
            );
            let at = row
                .find(first)
                .unwrap_or_else(|| panic!("no {first:?} in {row:?}"));
            starts.push(row[..at].chars().count());
            if name == "/long" {
                assert!(row.trim_end().ends_with('…'), "{row:?}");
            }
        }
        assert!(
            starts.windows(2).all(|w| w[0] == w[1]),
            "{starts:?}\n{screen}"
        );
        assert!(!screen.contains("TRIGGER"), "{screen}");
    }
}

/// The footer's row: the one under the box's half row.
fn footer_row(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    let end = lines.iter().rposition(|l| l.contains('▀')).unwrap();
    lines[end + 1].to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_footer_keeps_whole_hints_inside_the_width() {
    for width in [80u16, 120] {
        for box_focused in [false, true] {
            let (_hub, _dir, mut h) = open_session(width).await;
            let (first, last) = if box_focused {
                h.type_text("i");
                wait_for(&mut h, "enter send", true).await;
                ("enter send", ["send", "new line", "leave"])
            } else {
                ("i message", ["message", "stop", "keys"])
            };
            let screen = h.screen();
            let row = footer_row(&screen);
            eprintln!("{width} columns, box focused {box_focused}:\n{row}");
            assert!(row.chars().count() <= usize::from(width), "{row}\n{screen}");
            assert!(
                last.iter().any(|l| row.trim_end().ends_with(l)),
                "a hint cut short: {row:?}"
            );
            let at = row
                .find(first)
                .unwrap_or_else(|| panic!("no {first:?}: {row:?}"));
            assert!(
                row[..at].ends_with("  ") && !row[..at].trim().is_empty(),
                "the left text and the hints are not two apart: {row:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_boards_footer_fits_at_80_columns() {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), 80);
    wait_for(&mut h, "alpha", true).await;
    let screen = h.screen();
    let row = screen
        .lines()
        .rfind(|l| l.contains("enter open"))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(row.trim_end().ends_with("? keys"), "{row:?}");
}
