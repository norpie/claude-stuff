mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::{Value, json};
use tuidom::event::KeyCode;
use tuidom::headless::ScreenColor;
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

/// The right edge of the middle column: the screen's, or the right column's left edge.
fn middle_end(width: u16) -> i32 {
    if width >= 114 {
        i32::from(width) - 34
    } else {
        i32::from(width)
    }
}

/// The last column of the middle column at `y` drawn on another background than its right padding.
fn last_filled(h: &mut Harness, y: i32, width: u16) -> i32 {
    let end = middle_end(width);
    let page = h.cell(end - 1, y).unwrap().bg;
    (0..end)
        .rev()
        .find(|&x| h.cell(x, y).unwrap().bg != page)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_slash_menus_rows_reach_the_boxs_right_edge() {
    for width in [80u16, 120, 160] {
        let (_hub, _dir, mut h) = open_session(width).await;
        h.type_text("i");
        h.type_text("/");
        wait_for(&mut h, "/claude-api", true).await;
        let (_, box_y) = h.find_text("main · idle").unwrap();
        let edge = last_filled(&mut h, box_y, width);
        let half_row = (0..middle_end(width))
            .rev()
            .find(|&x| h.cell(x, box_y + 1).unwrap().text == "▀")
            .unwrap();
        assert_eq!(edge, half_row);
        for name in ["/ping", "/forty", "/long", "/claude-api"] {
            let (_, y) = h.find_text(name).unwrap();
            assert_eq!(
                last_filled(&mut h, y, width),
                edge,
                "{name} at {width}:\n{}",
                h.screen()
            );
        }
        // The text stops one cell short: the list's right padding, as its left lead.
        let (_, y) = h.find_text("/long").unwrap();
        assert_eq!(h.cell(edge - 1, y).unwrap().text, "…");
        assert_eq!(h.cell(edge, y).unwrap().text.trim(), "");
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
                ("enter send", ["send", "new line", "normal", "send"])
            } else {
                ("i message", ["message", "stop", "keys", "watch"])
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
async fn the_place_stays_whole_with_the_box_focused() {
    for width in [80u16, 120] {
        let hub = common::start("testbox").await;
        hub.hello_runs_commands("s1", "/work/alpha", "main").await;
        // Long lines wrap into many rows, taking the place past four digits.
        let rows: Vec<Value> = (0..90)
            .map(|i| {
                json!({"type": "row", "uuid": format!("r{i}"), "at_ms": 1_900_000_000_000_u64 + i,
                       "role": "assistant", "door": "response",
                       "blocks": [{"type": "text", "text": format!("reply {i} {}", "word ".repeat(150))}]})
            })
            .collect();
        hub.events("s1", json!(rows)).await;
        let dir = tempfile::tempdir().unwrap();
        pair_with(dir.path(), &hub).await;
        let mut h = mount(dir.path(), width);
        wait_for(&mut h, "alpha", true).await;
        let before = thread_time();
        h.press(KeyCode::Enter);
        let opened = thread_time() - before;
        eprintln!("{width} columns: opening took {opened:?} of CPU time");
        assert!(opened < Duration::from_secs(10), "{opened:?}");
        wait_for(&mut h, "word word", true).await;
        h.press(KeyCode::Char('k'));
        wait_for(&mut h, "line ", true).await;
        h.type_text("i");
        wait_for(&mut h, "enter send", true).await;
        let screen = h.screen();
        let row = footer_row(&screen);
        eprintln!("{width} columns, box focused:\n{row}");
        let total = total_of(&screen).unwrap_or_else(|| panic!("no place: {row:?}"));
        assert!(total >= 1000, "{row:?}");
        assert!(!row.contains('…'), "the place is cut: {row:?}");
        assert!(row.chars().count() <= usize::from(width), "{row:?}");
        assert!(
            row.trim_end().ends_with("normal") || row.trim_end().ends_with("send"),
            "{row:?}"
        );
        if width == 120 {
            assert!(
                row.contains("enter send") && row.contains("esc normal"),
                "{row:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sidebar_keeps_the_state_beside_a_long_branch() {
    for width in [80u16, 120] {
        let hub = common::start("testbox").await;
        hub.hello_runs_commands("s1", "/work/alpha", "worktree-a-very-long-branch-name")
            .await;
        let dir = tempfile::tempdir().unwrap();
        pair_with(dir.path(), &hub).await;
        let mut h = mount(dir.path(), width);
        wait_for(&mut h, "alpha", true).await;
        h.press(KeyCode::Enter);
        wait_for(&mut h, "Message the session", true).await;
        // The facts are the right column's: beside the transcript at 120, in the list's place at
        // 80 once `l` brings the agents there.
        let (skip, take) = if width >= 114 {
            h.type_text("l");
            (86, 34)
        } else {
            h.type_text("l");
            (0, 34)
        };
        wait_for(&mut h, "Agents", true).await;
        let screen = h.screen();
        // The facts may take two rows before they are cut: the branch, then the rest.
        let rows: Vec<String> = screen
            .lines()
            .map(|l| l.chars().skip(skip).take(take).collect::<String>())
            .collect();
        let first = rows
            .iter()
            .position(|l| l.trim().starts_with("worktree-a-"))
            .unwrap_or_else(|| panic!("{screen}"));
        let facts = format!("{} {}", rows[first].trim(), rows[first + 1].trim());
        eprintln!("{width} columns: {facts:?}");
        let facts = facts.trim();
        assert!(
            ["idle", "away", "busy", "waiting"]
                .iter()
                .any(|s| facts.ends_with(s)),
            "no state: {facts:?}\n{screen}"
        );
        assert!(facts.starts_with("worktree-a-"), "{facts:?}");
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

/// `n` replies of `lines` lines each, `reply number i` in the first.
fn replies(from: usize, n: usize, lines: usize) -> Value {
    let rows: Vec<Value> = (from..from + n)
        .map(|i| {
            let mut text = format!("reply number {i}");
            for l in 1..lines {
                text.push_str(&format!("\nmore {i}.{l}"));
            }
            json!({"type": "row", "uuid": format!("r{i}"), "at_ms": 1_900_000_000_000_u64 + i as u64, "role": "assistant",
                   "door": "response", "blocks": [{"type": "text", "text": text}]})
        })
        .collect();
    json!(rows)
}

/// A session of `n` replies, opened, at its end.
async fn long_session(n: usize, lines: usize) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    hub.events("s1", replies(0, n, lines)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), 120);
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, &format!("reply number {}", n - 1), true).await;
    (hub, dir, h)
}

/// The transcript's rows at 120 columns: the middle column's text from the gutter on, down to
/// the box.
fn pane_rows(screen: &str) -> Vec<String> {
    screen
        .lines()
        .take_while(|l| !l.contains("Message the session") && !l.contains('▀'))
        .map(|l| {
            l.chars()
                .skip(34)
                .take(50)
                .collect::<String>()
                .trim()
                .trim_end_matches(['▐', '▌', '█', '│', ' '])
                .to_string()
        })
        .collect()
}

/// The first row of the transcript with text in it.
fn top_row(screen: &str) -> String {
    pane_rows(screen)
        .into_iter()
        .find(|r| !r.is_empty())
        .unwrap_or_default()
}

fn total_of(screen: &str) -> Option<usize> {
    let row = footer_row(screen);
    let at = row.find("line ")?;
    let rest = &row[at..];
    rest[rest.find('/')? + 1..]
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_scrolls_the_transcript_and_leaves_following() {
    let (_hub, _dir, mut h) = long_session(80, 1).await;
    assert!(
        footer_row(&h.screen()).contains("following"),
        "{}",
        h.screen()
    );
    let before = h.screen();
    h.wheel(70, 8, 3);
    let after = h.screen();
    eprintln!("after a wheel up:\n{after}");
    assert_ne!(pane_rows(&before), pane_rows(&after));
    assert!(!after.contains("reply number 79"), "{after}");
    let row = footer_row(&after);
    assert!(
        !row.contains("following") && row.contains("line "),
        "{row:?}"
    );
    h.wheel(70, 8, -100);
    assert!(
        footer_row(&h.screen()).contains("following"),
        "{}",
        h.screen()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_reply_leaves_a_scrolled_up_view_alone_and_shows_at_the_end() {
    let (hub, _dir, mut h) = long_session(80, 1).await;
    h.wheel(70, 8, 5);
    let screen = h.screen();
    let top = top_row(&screen);
    hub.events("s1", replies(80, 1, 1)).await;
    wait_for(&mut h, "new below", true).await;
    assert_eq!(top_row(&h.screen()), top);
    assert!(!h.screen().contains("reply number 80"));

    h.wheel(70, 8, -200);
    assert!(footer_row(&h.screen()).contains("following"));
    hub.events("s1", replies(81, 1, 1)).await;
    wait_for(&mut h, "reply number 81", true).await;
    assert!(footer_row(&h.screen()).contains("following"));
}

#[tokio::test(flavor = "multi_thread")]
async fn k_at_the_end_leaves_following_without_moving_the_view() {
    let (_hub, _dir, mut h) = long_session(80, 1).await;
    let before = pane_rows(&h.screen());
    h.type_text("k");
    let screen = h.screen();
    assert_eq!(pane_rows(&screen), before, "{screen}");
    assert!(!footer_row(&screen).contains("following"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn k_then_a_new_reply_does_not_move_the_view() {
    let (hub, _dir, mut h) = long_session(80, 1).await;
    h.type_text("k");
    let screen = h.screen();
    assert!(total_of(&screen).is_some(), "k left following:\n{screen}");
    let rows = pane_rows(&screen);
    hub.events("s1", replies(80, 1, 1)).await;
    wait_for(&mut h, "new below", true).await;
    assert_eq!(pane_rows(&h.screen()), rows);
}

/// The two live rows the history fixture's file knows, so the oldest live row has older rows.
fn fixture_live_rows() -> Vec<Value> {
    let rows: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../claude-hub/tests/fixtures/history/live-rows.json"),
        )
        .unwrap(),
    )
    .unwrap();
    rows.into_iter()
        .filter(|r| {
            r["blocks"][0]["text"].as_str().is_some_and(|t| {
                t.starts_with("numbers.txt has") || t.starts_with("The subagent reports")
            })
        })
        .map(|mut r| {
            r["type"] = json!("row");
            r
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_history_page_arriving_above_keeps_the_top_row() {
    let hub = common::start("testbox").await;
    let transcript = hub.place_history_fixture();
    hub.hello_with_transcript(common::FIXTURE_SESSION, "/work/alpha", &transcript)
        .await;
    let mut rows = fixture_live_rows();
    rows.extend(replies(0, 60, 1).as_array().unwrap().iter().cloned());
    hub.events(common::FIXTURE_SESSION, json!(rows)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), 120);
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "reply number 59", true).await;
    assert!(!h.screen().contains("Start of the conversation"));
    h.type_text("g");
    let top = top_row(&h.screen());
    assert!(!top.is_empty() && !top.starts_with("reply"), "{top:?}");
    // The page arrives above the top row, so the view's offset grows by its rows while the row
    // on top stays the same.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !footer_row(&h.screen()).contains("line ") || footer_row(&h.screen()).contains("line 1/")
    {
        assert!(Instant::now() < deadline, "{}", h.screen());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let screen = h.screen();
    eprintln!("after the page:\n{screen}");
    assert_eq!(top_row(&screen), top);
    assert!(footer_row(&screen).contains("line "), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn item_heights_match_the_model_before_and_after_a_tool_expands() {
    let (hub, _dir, mut h) = long_session(30, 3).await;
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "t1", "at_ms": 5_000, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "tool1", "name": "Read",
                         "input": {"file_path": "/work/alpha/notes.txt"}}]},
            {"type": "row", "uuid": "t2", "at_ms": 5_001, "role": "user", "door": "tool-result",
             "blocks": [{"type": "tool_result", "tool_use_id": "tool1", "is_error": false,
                         "text": "file contents here\nand a second line"}]}
        ]),
    )
    .await;
    // The tool's result row can land after its call: wait for both, or the screens compared below
    // may straddle it.
    wait_for(&mut h, "✓ Read", true).await;
    // The model puts the end where `G` scrolls to; the wheel goes as far as the layout does.
    // Both are the same screen when every item is as tall as its rows.
    let at_the_end = |h: &mut Harness| {
        h.type_text("k");
        h.type_text("G");
        let by_model = h.screen();
        h.wheel(70, 8, 3);
        h.wheel(70, 8, -300);
        let by_layout = h.screen();
        assert_eq!(
            pane_rows(&by_model),
            pane_rows(&by_layout),
            "{by_model}\n{by_layout}"
        );
    };
    at_the_end(&mut h);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "file contents here", true).await;
    at_the_end(&mut h);
    assert!(h.screen().contains("and a second line"), "{}", h.screen());
}

/// The processor time this thread has used, which other programs' load doesn't add to. The harness
/// draws on the thread that calls it.
fn thread_time() -> Duration {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    let on_cpu = stat.split_whitespace().next().unwrap();
    Duration::from_nanos(on_cpu.parse().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_transcript_fills_and_scrolls_quickly() {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    // 300 replies of 3 lines: 900 lines and 300 gaps.
    hub.events("s1", replies(0, 300, 3)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path(), 120);
    wait_for(&mut h, "alpha", true).await;
    let start = Instant::now();
    h.press(KeyCode::Enter);
    let pressed = start.elapsed();
    while !h.screen().contains("reply number 299") {
        assert!(start.elapsed() < Duration::from_secs(30), "{}", h.screen());
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let fill = start.elapsed();
    let mut worst = Duration::ZERO;
    for _ in 0..10 {
        let before = thread_time();
        h.wheel(70, 8, 1);
        h.screen();
        worst = worst.max(thread_time() - before);
    }
    eprintln!(
        "900 lines: Enter returned after {pressed:?}, the last row was on screen after {fill:?}, worst wheel tick {worst:?}"
    );
    assert!(worst < Duration::from_millis(100), "{worst:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_prompt_box_lines_up_with_the_cards_above_it() {
    for width in [80u16, 120] {
        let (_hub, _dir, mut h) = open_session(width).await;
        let screen = h.screen();
        let (you, _) = h.find_text("You").unwrap();
        let (place, _) = h.find_text("Message the session").unwrap();
        let (fact, _) = h.find_text("main · idle").unwrap();
        let (_, you_y) = h.find_text("You").unwrap();
        let (_, place_y) = h.find_text("Message the session").unwrap();
        let bar = |h: &mut Harness, y: i32| (0..40).find(|&x| h.cell(x, y).unwrap().text == "┃");
        let (card_bar, prompt_bar) = (bar(&mut h, you_y), bar(&mut h, place_y));
        eprintln!(
            "{width} columns: card bar {card_bar:?}, You {you}, prompt bar {prompt_bar:?}, placeholder {place}, footer fact {fact}\n{screen}"
        );
        assert_eq!(card_bar, prompt_bar, "bars:\n{screen}");
        assert_eq!(you, place, "You and the placeholder:\n{screen}");
        assert_eq!(you, fact, "You and the footer's first fact:\n{screen}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn at_60_columns_the_footer_keeps_whole_hints_and_cuts_the_place() {
    let (_hub, _dir, mut h) = open_session(60).await;
    h.type_text("i");
    wait_for(&mut h, "enter send", true).await;
    let screen = h.screen();
    let row = footer_row(&screen);
    eprintln!("{row}");
    assert!(row.chars().count() <= 60, "{row:?}\n{screen}");
    assert!(
        ["send", "new line", "normal"]
            .iter()
            .any(|l| row.trim_end().ends_with(l)),
        "a hint cut short: {row:?}"
    );
    assert!(row.contains('\u{2026}'), "the place is not cut: {row:?}");
    assert_first_fact_whole(&row);
}

/// The footer's first fact (`line 3/40`, `following`) is whole; only what follows it is cut.
fn assert_first_fact_whole(row: &str) {
    let before = row.split('\u{2026}').next().unwrap_or_default();
    let kept = before.split(" · ").next().unwrap_or_default().trim();
    assert!(
        kept.ends_with(|c: char| c.is_ascii_digit()) || kept.ends_with("following"),
        "the first fact is cut: {row:?}"
    );
}

/// The views that fill the screen and keep `esc back` at the left of their footer.
const FULL_VIEWS: [&str; 7] = [
    "git",
    "usage",
    "projects",
    "hubs",
    "keys",
    "locks",
    "pair-refused",
];

/// What a footer shows when it isn't the full row: any of these hints.
const FOOTER_HINTS: [&str; 7] = [
    "ctrl+p commands",
    "enter open",
    "i message",
    "enter send",
    "esc back",
    "esc close",
    " pick",
];

/// Whether a line is a table's header rule: a long run of `─` and nothing else.
fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.chars().count() > 10 && t.chars().all(|c| c == '─')
}

/// The rules every render keeps:
/// - the last row is not blank and holds a hint (`FOOTER_HINTS`); a full view's starts with `esc back`;
/// - no box corners anywhere;
/// - `│` and `─` appear only on a table's rows: the header row above a rule, the rule, and the
///   rows under it up to the next blank line. The usage chart's own marker (`│` on a line with
///   `▒` or `█`) is the one other place they show.
fn check_rules(name: &str, screen: &str, width: u16) {
    let lines: Vec<&str> = screen.lines().collect();
    let last = lines.last().copied().unwrap_or_default();
    assert!(
        FOOTER_HINTS.iter().any(|h| last.contains(h)),
        "{name} at {width}: the last row holds no hint: {last:?}\n{screen}"
    );
    if FULL_VIEWS.contains(&name) {
        assert!(
            last.trim_start().starts_with("esc back"),
            "{name} at {width}: the last row doesn't start with esc back: {last:?}\n{screen}"
        );
    }
    let mut in_table = vec![false; lines.len()];
    for (i, line) in lines.iter().enumerate() {
        if is_rule(line) {
            if i > 0 {
                in_table[i - 1] = true;
            }
            let mut j = i;
            while j < lines.len() && (j == i || !lines[j].trim().is_empty()) {
                in_table[j] = true;
                j += 1;
            }
        }
    }
    for (i, line) in lines.iter().enumerate() {
        if let Some(c) = line.chars().find(|c| "┌┐└┘╭╮╰╯".contains(*c)) {
            panic!("{name} at {width}: a box corner {c:?} on row {i}: {line:?}\n{screen}");
        }
        let chart = line.contains('▒') || line.contains('█');
        if (line.contains('│') || line.contains('─')) && !in_table[i] && !chart {
            panic!("{name} at {width}: a line outside a table on row {i}: {line:?}\n{screen}");
        }
    }
}

/// Checks that each of `texts` sits centered, within one column, between columns `from` and
/// `to` of the screen. A text is found on the first row (above the last) that has it at or
/// right of `from`.
fn check_centered(name: &str, screen: &str, texts: &[&str], from: usize, to: usize) {
    let lines: Vec<&str> = screen.lines().collect();
    for text in texts {
        let row = lines[..lines.len() - 1]
            .iter()
            .find(|l| {
                let cut: String = l.chars().skip(from).collect();
                cut.contains(text)
            })
            .unwrap_or_else(|| panic!("{name}: no row with {text:?}\n{screen}"));
        let cut: String = row.chars().skip(from).take(to - from).collect();
        let before = cut.chars().take_while(|c| *c == ' ').count();
        let shown = cut.trim().chars().count();
        let after = (to - from).saturating_sub(before + shown);
        assert!(
            before.abs_diff(after) <= 1,
            "{name}: {text:?} sits off center ({before} left, {after} right of {from}..{to}):\n{screen}"
        );
    }
}

/// The styles of a screen, a line per row: `first..end fg/bg flags` for each run of one style.
fn styles(h: &mut Harness, width: u16, height: u16) -> String {
    // `Harness::cell` settles the screen each time, which thousands of cells make slow.
    h.screen();
    let hex = |c: Option<ScreenColor>| {
        c.map_or("-".to_string(), |c| {
            format!("{:02x}{:02x}{:02x}", c.r, c.g, c.b)
        })
    };
    let mut out = String::new();
    for y in 0..i32::from(height) {
        let mut runs: Vec<(i32, i32, String)> = Vec::new();
        for x in 0..i32::from(width) {
            let c = h.runtime().cell(x, y).unwrap();
            let flags: String = [
                (c.bold, 'b'),
                (c.italic, 'i'),
                (c.underline, 'u'),
                (c.strikethrough, 's'),
                (c.dim, 'd'),
            ]
            .into_iter()
            .filter_map(|(on, flag)| on.then_some(flag))
            .collect();
            // The colour of a blank's text can't be seen.
            let fg = if c.text.trim().is_empty() {
                "_".to_string()
            } else {
                hex(c.fg)
            };
            let style = format!("{fg}/{} {flags}", hex(c.bg));
            match runs.last_mut() {
                Some((_, end, last)) if *last == style => *end = x + 1,
                _ => runs.push((x, x + 1, style)),
            }
        }
        let row: Vec<String> = runs
            .iter()
            .map(|(from, end, style)| format!("{from}..{end} {}", style.trim_end()))
            .collect();
        out.push_str(&format!("{y}: {}\n", row.join(" | ")));
    }
    out
}

/// The renders of every view, written to `$LOOK_RENDERS/<nn-name>-<width>.txt` when it is set, with
/// the styles in a `.style` file beside each.
struct Shots {
    dir: Option<std::path::PathBuf>,
    width: u16,
    height: u16,
    taken: usize,
}

impl Shots {
    fn new(width: u16, height: u16, first: usize) -> Shots {
        let dir = std::env::var_os("LOOK_RENDERS").map(std::path::PathBuf::from);
        if let Some(dir) = &dir {
            std::fs::create_dir_all(dir).unwrap();
        }
        Shots {
            dir,
            width,
            height,
            taken: first,
        }
    }

    /// Waits for `needle`, lets the screen settle, and saves it as the next numbered render.
    async fn take(&mut self, h: &mut Harness, name: &str, needle: &str) {
        let screen = self.save(h, name, needle).await;
        check_rules(name, &screen, self.width);
    }

    /// `take` without the rules: markdown draws lines of its own.
    async fn save(&mut self, h: &mut Harness, name: &str, needle: &str) -> String {
        wait_for(h, needle, true).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let screen = h.screen();
        assert!(screen.contains(needle), "{name}:\n{screen}");
        self.taken += 1;
        eprintln!("{name} at {} columns:\n{screen}", self.width);
        if let Some(dir) = &self.dir {
            let file = format!("{:02}-{name}-{}.txt", self.taken, self.width);
            std::fs::write(dir.join(&file), format!("{screen}\n")).unwrap();
            let styles = styles(h, self.width, self.height);
            std::fs::write(dir.join(file.replace(".txt", ".style")), styles).unwrap();
        }
        screen
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@x")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@x")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repo named `alpha...` with two commits and an uncommitted change.
fn temp_repo() -> tempfile::TempDir {
    let dir = tempfile::Builder::new().prefix("alpha").tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-q", "-b", "main"]);
    std::fs::write(p.join("a.txt"), "one\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "first commit"]);
    std::fs::write(p.join("a.txt"), "one\ntwo\n").unwrap();
    git(p, &["commit", "-q", "-am", "second commit"]);
    std::fs::write(p.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    dir
}

fn colour_question() -> Value {
    json!([{"question": "Which colour?", "header": "Colour", "multi_select": false,
            "multiSelect": false,
            "options": [{"label": "Red", "description": "warm"}, {"label": "Blue"}]}])
}

/// The sidebar's width; the empty states center in the rest of the screen.
const LEFT: usize = 30;

async fn renders_at(width: u16, height: u16) {
    let repo = temp_repo();
    let name = repo
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let (hub, transcript) = common::start_with_usage("testbox").await;
    hub.hello_runs_commands("poster", "/work/poster", "main")
        .await;
    // The board orders idle sessions by their last hello's millisecond.
    tokio::time::sleep(Duration::from_millis(20)).await;
    hub.hello_with_transcript("s1", repo.path().to_str().unwrap(), &transcript)
        .await;
    hub.say("s1", "u1", None, "user", "pick something").await;
    hub.say("s1", "a1", None, "assistant", "Here is a short answer.")
        .await;
    hub.say("s1", "u2", None, "user", "and another thing").await;
    hub.events(
        "s1",
        json!([{"type": "row", "uuid": "r-ask", "agent_id": null, "at_ms": 2,
                "role": "assistant", "door": "response",
                "blocks": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion",
                            "input": {"questions": colour_question()}}]}]),
    )
    .await;
    hub.review_post("poster", "p1", "problem", "Build is red", json!({}))
        .await;
    hub.review_post(
        "poster",
        "d1",
        "decision",
        "Which way?",
        json!({"options": ["left", "right"], "default": "right"}),
    )
    .await;
    hub.notify("poster", "Heads up", "the build is red\nsee the log")
        .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(width, height, move || ui::root(path));
    let mut shots = Shots::new(width, height, 0);

    shots.take(&mut h, "home", &name).await;
    let screen = h.screen();
    check_centered(
        "home",
        &screen,
        &["No session open"],
        LEFT,
        usize::from(width),
    );
    for _ in 0..4 {
        let screen = h.screen();
        let lines: Vec<&str> = screen.lines().collect();
        let on_ours = lines
            .iter()
            .position(|l| l.starts_with("  ┃"))
            .is_some_and(|i| lines[i - 1].contains(&name));
        if on_ours {
            break;
        }
        h.type_text("j");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    h.press(KeyCode::Enter);
    shots.take(&mut h, "session", "Message the session").await;
    h.type_text("L");
    shots.take(&mut h, "git", "second commit").await;
    h.press(KeyCode::Esc);
    h.type_text("U");
    shots.take(&mut h, "usage", "Weekly · all models").await;
    h.press(KeyCode::Esc);
    h.type_text("P");
    shots.take(&mut h, "projects", "Projects").await;
    h.press(KeyCode::Esc);
    h.type_text("H");
    shots.take(&mut h, "hubs", "Hubs").await;
    h.press(KeyCode::Esc);
    h.type_text("?");
    shots.take(&mut h, "keys", "Global").await;
    h.press(KeyCode::Esc);
    h.type_text("K");
    shots.take(&mut h, "locks", "Locks").await;
    let screen = h.screen();
    check_centered(
        "locks",
        &screen,
        &["No paired hub reports its locks"],
        0,
        usize::from(width),
    );
    h.press(KeyCode::Esc);

    h.press_with(KeyCode::Char('p'), tuidom::event::KeyModifiers::CONTROL);
    shots.take(&mut h, "palette", "Type a command").await;
    h.type_text("New session");
    h.press(KeyCode::Enter);
    shots.take(&mut h, "start", "New session").await;
    h.press(KeyCode::Esc);

    h.type_text("R");
    shots.take(&mut h, "drawer-review", "Build is red").await;
    h.type_text("l");
    shots.take(&mut h, "drawer-notifications", "Heads up").await;
    h.type_text("h");
    h.press(KeyCode::Esc);

    let held = hub.ask("s1", "q1", colour_question());
    shots.take(&mut h, "card", "1-3 pick").await;
    h.type_text("A");
    shots
        .take(&mut h, "drawer-questions", "Which colour?")
        .await;
    h.press(KeyCode::Esc);
    h.type_text("a");
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.type_text("1");
    shots.take(&mut h, "card-answered", "normal").await;
    drop(held);

    for _ in 0..2 {
        h.press(KeyCode::Esc);
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    h.type_text("R");
    wait_for(&mut h, "Which way?", true).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.type_text("jj");
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.press(KeyCode::Enter);
    shots.take(&mut h, "drawer-decision", " pick").await;

    let empty = tempfile::tempdir().unwrap();
    let path = empty.path().to_path_buf();
    let mut h = Harness::new(width, height, move || ui::root(path));
    shots.take(&mut h, "empty", "No hub paired").await;
    let screen = h.screen();
    check_centered(
        "empty",
        &screen,
        &["No hub paired", "claude-tui pair"],
        LEFT,
        usize::from(width),
    );
    h.type_text("H");
    h.type_text("p");
    wait_for(&mut h, "Pair a hub", true).await;
    h.type_text("not a code");
    h.press(KeyCode::Enter);
    shots
        .take(&mut h, "pair-refused", "not a claude-hub pairing code")
        .await;

    let hub = common::start_with_two_roots("testbox").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(width, height, move || ui::root(path));
    wait_for(&mut h, "testbox connected", true).await;
    h.type_text("n");
    shots
        .take(&mut h, "start-roots", "pick a folder root")
        .await;
    h.press(KeyCode::Enter);
    shots.take(&mut h, "start-folders", "plain").await;
    h.type_text("j");
    h.press(KeyCode::Enter);
    shots.take(&mut h, "start-form", "Model").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn renders_every_view() {
    renders_at(80, 30).await;
    renders_at(160, 45).await;
}

/// The parts of a session that `renders_at` leaves out: markdown, tools, agents, the `/` menu
/// and a confirmation.
async fn session_parts_at(width: u16, height: u16) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    hub.slash_commands(
        "s1",
        &[("ping", "Pings", false), ("claude-api", "Build apps", true)],
    )
    .await;
    hub.say("s1", "u1", None, "user", "show me everything")
        .await;
    hub.say(
        "s1",
        "m1",
        None,
        "assistant",
        "# A heading\n\nSome **bold**, *italic* and `code` with a [link](https://example.com).\n\n\
         - one\n- two\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |",
    )
    .await;
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "c1", "name": "Bash",
                         "input": {"command": "ls", "description": "Lists files"}}]},
            {"type": "row", "uuid": "t2", "at_ms": 4, "role": "user", "door": "tool-result",
             "blocks": [{"type": "tool_result", "tool_use_id": "c1", "is_error": false,
                         "text": "a.txt"}]},
            {"type": "agent", "id": "a1", "agent_type": "Explore",
             "description": "busy one", "status": "running"},
            {"type": "agent", "id": "a2", "agent_type": "Plan",
             "description": "idle one", "status": "running"},
            {"type": "agent", "id": "a3", "agent_type": "Read",
             "description": "done fine", "status": "completed"},
            {"type": "turn_start", "agent_id": "a1", "at_ms": 9},
            {"type": "turn_start", "at_ms": 9}
        ]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(width, height, move || ui::root(path));
    let mut shots = Shots::new(width, height, 50);
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    shots.save(&mut h, "transcript", "quoted").await;
    h.type_text("i");
    h.type_text("a draft");
    shots.save(&mut h, "box-focused", "a draft").await;
    for _ in 0.."a draft".len() {
        h.press(KeyCode::Backspace);
    }
    h.type_text("/");
    shots.save(&mut h, "slash-menu", "/claude-api").await;
    for _ in 0..3 {
        h.press(KeyCode::Esc);
    }
    h.type_text("E");
    shots.save(&mut h, "confirm-end", "alpha").await;
    h.press(KeyCode::Esc);
}

#[tokio::test(flavor = "multi_thread")]
async fn renders_the_parts_of_a_session() {
    session_parts_at(80, 30).await;
    session_parts_at(160, 45).await;
}
