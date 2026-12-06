mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::{Value, json};
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 180;
const HEIGHT: u16 = 36;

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

/// A paired temp hub with one session `s1` in `/work/alpha` that has a prompt and a reply, and the
/// screen on the board with it.
async fn board_with_session() -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "please fix the board")
        .await;
    hub.say("s1", "u2", None, "assistant", "the board is fixed")
        .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    (hub, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_opens_a_session_and_escape_goes_to_the_list() {
    let (hub, _dir, mut h) = board_with_session().await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "please fix the board", true).await;
    wait_for(&mut h, "the board is fixed", true).await;
    let screen = h.screen();
    println!("{screen}");
    assert!(screen.contains("main · testbox · idle"), "{screen}");
    assert!(screen.contains("Agents"), "{screen}");
    assert!(screen.contains("main  idle"), "{screen}");
    assert!(screen.contains("You"), "{screen}");

    // Esc moves the keyboard to the session list; the session stays open.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    assert!(
        h.screen().contains("please fix the board"),
        "{}",
        h.screen()
    );
    assert!(h.screen().contains("▾ alpha"), "{}", h.screen());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tree_lists_agents_and_switching_changes_the_transcript() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    hub.say("s1", "r1", Some("a1"), "assistant", "agent found it")
        .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the board is fixed", true).await;
    wait_for(&mut h, "Explore  look", true).await;
    assert!(!h.screen().contains("agent found it"));

    h.type_text("l");
    h.type_text("j");
    wait_for(&mut h, "agent found it", true).await;
    assert!(!h.screen().contains("the board is fixed"), "{}", h.screen());
    h.type_text("k");
    wait_for(&mut h, "the board is fixed", true).await;
    assert!(!h.screen().contains("agent found it"));

    // Enter on an agent shows its conversation and hands the keyboard to the transcript.
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "agent found it", true).await;
    wait_for(&mut h, "s stop", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_row_appears_while_the_session_is_open() {
    let (hub, _dir, mut h) = board_with_session().await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the board is fixed", true).await;
    hub.say("s1", "u3", None, "assistant", "and now a new reply")
        .await;
    wait_for(&mut h, "and now a new reply", true).await;
    assert!(h.screen().contains("the board is fixed"));
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_line_expands_and_folds() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "tool1", "name": "Read",
                         "input": {"file_path": "/work/alpha/notes.txt"}}]},
            {"type": "row", "uuid": "t2", "at_ms": 4, "role": "user", "door": "tool-result",
             "blocks": [{"type": "tool_result", "tool_use_id": "tool1", "is_error": false,
                         "text": "file contents here"}]}
        ]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "notes.txt", true).await;
    assert!(!h.screen().contains("file contents here"), "{}", h.screen());

    // The tool line is the last item, which is selected.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "file contents here", true).await;
    assert!(h.screen().contains("Output"), "{}", h.screen());
    h.type_text(" ");
    wait_for(&mut h, "file contents here", false).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn thinking_is_hidden() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([{"type": "row", "uuid": "k1", "at_ms": 3, "role": "assistant",
                "door": "response", "blocks": [{"type": "thinking"}]}]),
    )
    .await;
    hub.say("s1", "k2", None, "assistant", "after the thinking")
        .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "after the thinking", true).await;
    let screen = h.screen();
    assert_eq!(
        screen.to_lowercase().matches("thinking").count(),
        1,
        "only the reply's own words:\n{screen}"
    );
    let lines: Vec<&str> = screen.lines().collect();
    let reply = lines
        .iter()
        .position(|l| l.contains("after the thinking"))
        .unwrap();
    let before = lines
        .iter()
        .position(|l| l.contains("the board is fixed"))
        .unwrap();
    assert_eq!(
        reply - before,
        2,
        "only a blank line between them:\n{screen}"
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn older_history_is_paged_in_when_scrolling_up() {
    let hub = common::start("testbox").await;
    let transcript = hub.place_history_fixture();
    hub.hello_with_transcript(common::FIXTURE_SESSION, "/work/alpha", &transcript)
        .await;
    // Two live rows the transcript file has too: what lies before them is history.
    let rows: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../claude-hub/tests/fixtures/history/live-rows.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let live: Vec<Value> = rows
        .into_iter()
        .filter(|r| {
            r["blocks"][0]["text"].as_str().is_some_and(|t| {
                t.starts_with("The subagent reports") || t.starts_with("numbers.txt has")
            })
        })
        .map(|mut r| {
            r["type"] = json!("row");
            r
        })
        .collect();
    assert_eq!(live.len(), 2);
    hub.events(common::FIXTURE_SESSION, json!(live)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "The subagent reports", true).await;
    wait_for(&mut h, "Start of the conversation", true).await;
    wait_for(&mut h, "Think briefly", true).await;
    // Older pages come in on their own as the top is near, so the first prompt is up there.
    h.type_text("G");
    wait_for(&mut h, "The subagent reports", true).await;
    h.type_text("g");
    wait_for(&mut h, "Think briefly", true).await;
    hub.handle.stop().await;
}

/// The fixture's two last rows as the mod would send them live.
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
async fn history_is_asked_for_only_once_the_top_is_near() {
    let hub = common::start("testbox").await;
    let transcript = hub.place_history_fixture();
    hub.hello_with_transcript(common::FIXTURE_SESSION, "/work/alpha", &transcript)
        .await;
    // The fixture's own rows first, so the oldest live row is one the hub's file knows, then many
    // more: the conversation is several screens tall.
    let mut live = fixture_live_rows();
    assert_eq!(live.len(), 2);
    for i in 0..60 {
        for (role, door, what) in [
            ("user", "prompt", "question"),
            ("assistant", "response", "reply"),
        ] {
            live.push(
                json!({"type": "row", "uuid": format!("{what}-{i}"), "at_ms": 1_900_000_000_000_u64 + i,
                "role": role, "door": door,
                "blocks": [{"type": "text", "text": format!("{what} number {i}")}]}),
            );
        }
    }
    hub.events(common::FIXTURE_SESSION, json!(live)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "reply number 59", true).await;
    let screen = h.screen();
    assert!(!screen.contains("Think briefly"), "{screen}");
    assert!(!screen.contains("Start of the conversation"), "{screen}");
    assert!(!screen.contains("Loading older"), "{screen}");

    // Scrolling up asks for the page once the top is near, and the older rows join above.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !h.screen().contains("Think briefly") {
        assert!(
            Instant::now() < deadline,
            "never reached the history:\n{}",
            h.screen()
        );
        h.press_with(KeyCode::Char('u'), KeyModifiers::CONTROL);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_for(&mut h, "Start of the conversation", true).await;
    h.type_text("G");
    wait_for(&mut h, "reply number 59", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tab_walks_the_list_the_transcript_the_box_and_the_agents() {
    let (hub, _dir, mut h) = board_with_session().await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the board is fixed", true).await;
    // The transcript has the keyboard to start with.
    wait_for(&mut h, "s stop", true).await;

    h.press(KeyCode::Tab);
    wait_for(&mut h, "new line", true).await;
    h.press(KeyCode::Tab);
    wait_for(&mut h, "enter show", true).await;
    h.press(KeyCode::Tab);
    wait_for(&mut h, "enter open", true).await;
    h.press(KeyCode::Tab);
    wait_for(&mut h, "s stop", true).await;

    // `i` takes the box; Esc takes it to normal mode (the hint says so) and a second Esc leaves
    // it for the transcript, not the list.
    h.type_text("i");
    wait_for(&mut h, "esc normal", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "normal", true).await;
    wait_for(&mut h, "esc leave", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "s stop", true).await;
    assert!(h.screen().contains("the board is fixed"), "{}", h.screen());
    // `h` and `l` move a column left and right.
    h.type_text("h");
    wait_for(&mut h, "enter open", true).await;
    h.type_text("l");
    wait_for(&mut h, "s stop", true).await;
    h.type_text("l");
    wait_for(&mut h, "enter show", true).await;
    h.type_text("h");
    wait_for(&mut h, "s stop", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_trees_right_and_left_walk_to_a_child_and_back() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    hub.say("s1", "r1", Some("a1"), "assistant", "agent found it")
        .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Explore  look", true).await;
    h.type_text("l");
    h.press(KeyCode::Right);
    wait_for(&mut h, "agent found it", true).await;
    h.press(KeyCode::Left);
    wait_for(&mut h, "the board is fixed", true).await;
    // Left on the open root doesn't hide the agents.
    h.press(KeyCode::Left);
    assert!(h.screen().contains("Explore  look"), "{}", h.screen());
    // Enter on a row hands the keyboard to the transcript.
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "s stop", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_agent_label_is_cut_before_the_transcript() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([{"type": "agent", "id": "a1", "agent_type": "general-purpose",
                "description": "Run date and report back on everything", "status": "running"}]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the board is fixed", true).await;
    wait_for(&mut h, "general-purp", true).await;
    let screen = h.screen();
    let line = screen
        .lines()
        .find(|l| l.contains("general-purpose"))
        .unwrap();
    assert!(!line.contains("everything"), "{screen}");
    hub.handle.stop().await;
}

/// A session whose transcript holds a prompt, a Markdown reply, a tool line and an open question.
async fn transcript_screen() -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "please fix the board")
        .await;
    hub.say(
        "s1",
        "u2",
        None,
        "assistant",
        "# Fixed\n\nThe board now:\n\n- scrolls\n- **keeps** the row\n\n```rust\nlet x = 1;\n```",
    )
    .await;
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "tool1", "name": "Read",
                         "input": {"file_path": "/work/alpha/notes.txt"}}]},
            {"type": "row", "uuid": "t2", "at_ms": 4, "role": "user", "door": "tool-result",
             "blocks": [{"type": "tool_result", "tool_use_id": "tool1", "is_error": false,
                         "text": "file contents here"}]},
            {"type": "row", "uuid": "q-row", "agent_id": null, "at_ms": 5, "role": "assistant",
             "door": "response",
             "blocks": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion",
                         "input": {"questions": [{"question": "Which?", "header": "Pick",
                             "options": [{"label": "a", "description": "first"},
                                         {"label": "b", "description": "second"}],
                             "multiSelect": false}]}}]}
        ]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "please fix the board", true).await;
    wait_for(&mut h, "Read", true).await;
    let questions = json!([{"question": "Which?", "header": "Pick",
        "options": [{"label": "a", "description": "first"},
                    {"label": "b", "description": "second"}],
        "multi_select": false}]);
    drop(hub.ask("s1", "q1", questions));
    wait_for(&mut h, "Open: Enter to answer", true).await;
    (hub, dir, h)
}

/// The colour of the transcript's selection bar on the row holding `text`.
fn bar_colour(h: &mut Harness, text: &str) -> Option<String> {
    let (_, y) = h.find_text(text)?;
    (0..i32::from(WIDTH))
        .rev()
        .filter_map(|x| h.cell(x, y))
        .find(|c| c.text == "┃")
        .map(|c| format!("{:?}", c.fg))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_is_a_card_a_reply_is_plain_markdown_and_the_bar_follows_focus() {
    let (hub, _dir, mut h) = transcript_screen().await;
    let (x, y) = h.find_text("please fix the board").unwrap();
    let fill = |h: &mut Harness, x: i32, y: i32| h.cell(x, y).and_then(|c| c.bg);
    assert!(
        fill(&mut h, x, y).is_some(),
        "the prompt's text is on a fill"
    );
    assert_eq!(fill(&mut h, x, y), fill(&mut h, x, y - 1), "fill row above");
    assert_eq!(fill(&mut h, x, y), fill(&mut h, x, y + 1), "fill row below");
    assert_eq!(
        fill(&mut h, x - 2, y),
        fill(&mut h, x, y),
        "text 2 cells in"
    );

    let (hx, hy) = h.find_text("Fixed").unwrap();
    assert!(h.cell(hx, hy).unwrap().bold, "the reply's heading is bold");
    assert_eq!(hx, x, "the reply lines up with the prompt's text");
    assert_ne!(
        fill(&mut h, hx, hy),
        fill(&mut h, x, y),
        "the reply is on the base"
    );

    let focused = bar_colour(&mut h, "Open: Enter to answer").expect("a bar on the question");
    h.type_text("h");
    let unfocused = bar_colour(&mut h, "Open: Enter to answer").expect("a bar on the question");
    assert_ne!(focused, unfocused, "the bar changes with the pane's focus");
    hub.handle.stop().await;
}
