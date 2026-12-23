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
    mount_at(dir, WIDTH)
}

fn mount_at(dir: &Path, width: u16) -> Harness {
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

/// A paired temp hub with one session `s1` in `/work/alpha` that has a prompt and a reply, and the
/// screen on the board with it.
async fn board_with_session() -> (common::TempHub, tempfile::TempDir, Harness) {
    board_with_session_at(WIDTH).await
}

async fn board_with_session_at(width: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "please fix the board")
        .await;
    hub.say("s1", "u2", None, "assistant", "the board is fixed")
        .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount_at(dir.path(), width);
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
    assert!(screen.contains("● main"), "{screen}");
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
async fn a_summary_in_the_thinking_is_shown() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([{"type": "row", "uuid": "k1", "at_ms": 3, "role": "assistant", "door": "response",
                "blocks": [{"type": "thinking", "summary": "The fix holds."}]}]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "The fix holds. · summary", true).await;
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
    assert!(!screen.contains("Loading earlier"), "{screen}");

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
async fn the_agents_list_walks_to_a_child_and_back() {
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
    h.press(KeyCode::Down);
    wait_for(&mut h, "agent found it", true).await;
    h.press(KeyCode::Up);
    wait_for(&mut h, "the board is fixed", true).await;
    // Up on the first row doesn't hide the agents.
    h.press(KeyCode::Up);
    assert!(h.screen().contains("Explore  look"), "{}", h.screen());
    // Enter on a row hands the keyboard to the transcript.
    h.press(KeyCode::Down);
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
    wait_for(&mut h, "answering below", true).await;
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
        fill(&mut h, x - 1, y),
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

    let focused = bar_colour(&mut h, "answering below").expect("a bar on the question");
    h.type_text("h");
    let unfocused = bar_colour(&mut h, "answering below").expect("a bar on the question");
    assert_ne!(focused, unfocused, "the bar changes with the pane's focus");
    hub.handle.stop().await;
}

/// A session with a busy agent, an idle one and two done, one of them failed.
async fn session_with_agents() -> (common::TempHub, tempfile::TempDir, Harness) {
    session_with_agents_at(WIDTH).await
}

async fn session_with_agents_at(width: u16) -> (common::TempHub, tempfile::TempDir, Harness) {
    let (hub, dir, mut h) = board_with_session_at(width).await;
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "a1", "agent_type": "Explore",
             "description": "busy one", "status": "running"},
            {"type": "agent", "id": "a2", "agent_type": "Plan",
             "description": "idle one", "status": "running"},
            {"type": "agent", "id": "a3", "agent_type": "Read",
             "description": "done fine", "status": "completed"},
            {"type": "agent", "id": "a4", "agent_type": "Bash",
             "description": "done badly", "status": "failed"},
            {"type": "turn_start", "agent_id": "a1", "at_ms": 9}
        ]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the board is fixed", true).await;
    wait_for(&mut h, "▸ 2 done", true).await;
    (hub, dir, h)
}

const BRAILLE: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏⠁⠂⠄⡀⢀⠠⠐⠈";

#[tokio::test(flavor = "multi_thread")]
async fn the_agents_list_marks_each_agent_and_folds_the_finished_into_one_row() {
    let (hub, _dir, mut h) = session_with_agents().await;
    let screen = h.screen();
    eprintln!("closed:\n{screen}");
    assert!(!screen.contains("done fine"), "{screen}");
    let main = screen.lines().find(|l| l.contains("● main")).unwrap();
    assert!(main.contains("agents"), "{screen}");
    // A busy agent has a braille frame before its name; an idle one a muted dot.
    let (x, y) = h.find_text("Explore  busy one").unwrap();
    let mark = h.cell(x - 2, y).unwrap().text;
    assert!(
        mark.chars().all(|c| BRAILLE.contains(c)) && !mark.trim().is_empty(),
        "{mark:?}\n{screen}"
    );
    let (x, y) = h.find_text("Plan  idle one").unwrap();
    assert_eq!(h.cell(x - 2, y).unwrap().text, "●", "{screen}");
    // Main waits on its live agents: the warning dot.
    let (mx, my) = h.find_text("● main").unwrap();
    assert_ne!(
        h.cell(mx, my).unwrap().fg,
        h.cell(x - 2, y).unwrap().fg,
        "{screen}"
    );

    // `l` takes the agents; Enter on the done row opens it.
    h.type_text("l");
    h.type_text("jjj");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "▾ 2 done", true).await;
    wait_for(&mut h, "Bash  done b", true).await;
    let screen = h.screen();
    eprintln!("open:\n{screen}");
    let row = screen.lines().find(|l| l.contains("Bash  done b")).unwrap();
    assert!(row.contains("failed"), "{screen}");
    let (ox, oy) = h.find_text("Read  done fine").unwrap();
    let (fx, fy) = h.find_text("Bash  done b").unwrap();
    let ok = h.cell(ox - 2, oy).unwrap();
    let failed = h.cell(fx - 2, fy).unwrap();
    assert_eq!((ok.text.as_str(), failed.text.as_str()), ("●", "●"));
    assert_ne!(ok.fg, failed.fg, "{screen}");
    // The selection stays on the done row, and the keyboard stays in the list.
    assert!(h.screen().contains("▾ 2 done"));
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Bash  done b", false).await;
    // A click opens it too.
    h.click_text("▸ 2 done");
    wait_for(&mut h, "Bash  done b", true).await;
    h.click_text("▾ 2 done");
    wait_for(&mut h, "Bash  done b", false).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agents_rows_stay_put_between_main_and_an_agent() {
    let (hub, _dir, mut h) = session_with_agents().await;
    let rows_of = |h: &mut Harness| {
        ["Agents", "Explore  busy one", "Plan  idle one", "▸ 2 done"]
            .map(|t| h.find_text(t).unwrap_or_else(|| panic!("no {t}")).1)
    };
    let before = rows_of(&mut h);
    h.type_text("l");
    h.type_text("j");
    wait_for(&mut h, "the board is fixed", false).await;
    let after = rows_of(&mut h);
    assert_eq!(before, after, "{}", h.screen());
    // Enter on an agent hands the keyboard to its transcript.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "s stop", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agents_fit_at_120_columns_closed_and_open() {
    let (hub, _dir, mut h) = session_with_agents_at(120).await;
    eprintln!("120 columns, done closed:\n{}", h.screen());
    h.type_text("l");
    h.type_text("jjj");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Bash  done b", true).await;
    let screen = h.screen();
    eprintln!("120 columns, done open:\n{screen}");
    let row = screen.lines().find(|l| l.contains("Bash  done b")).unwrap();
    assert!(row.contains("failed"), "{screen}");
    assert!(screen.lines().all(|l| l.chars().count() <= 120), "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_conversation_shows_the_snake_under_the_box_and_an_idle_one_the_word() {
    for width in [80u16, 120] {
        let (hub, _dir, mut h) = board_with_session_at(width).await;
        h.press(KeyCode::Enter);
        wait_for(&mut h, "Message the session", true).await;
        wait_for(&mut h, "main · idle · normal", true).await;
        assert!(!h.screen().contains('⬝'), "{}", h.screen());
        hub.events("s1", json!([{"type": "turn_start", "at_ms": 10}]))
            .await;
        wait_for(&mut h, "⬝", true).await;
        let screen = h.screen();
        eprintln!("{width} columns, busy:\n{screen}");
        assert!(!screen.contains("idle · normal"), "{screen}");
        let line = screen.lines().find(|l| l.contains('⬝')).unwrap();
        assert!(
            line.contains("main ·") && line.contains("· normal"),
            "{line:?}"
        );
        hub.events("s1", json!([{"type": "turn_end", "at_ms": 11}]))
            .await;
        wait_for(&mut h, "main · idle · normal", true).await;
        assert!(!h.screen().contains('⬝'), "{}", h.screen());
        hub.handle.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_tool_line_has_a_spinner_that_a_result_takes_away() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([{"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant", "door": "response",
                "blocks": [{"type": "tool_use", "id": "tool1", "name": "Read",
                            "input": {"file_path": "/work/alpha/notes.txt"}}]}]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "notes.txt", true).await;
    let screen = h.screen();
    eprintln!("a running tool:\n{screen}");
    assert!(!screen.contains('◌'), "{screen}");
    let (x, y) = h.find_text("Read").unwrap();
    let frame = h.cell(x - 2, y).unwrap().text;
    assert!(
        !frame.trim().is_empty() && frame.chars().all(|c| BRAILLE.contains(c)),
        "{frame:?}\n{screen}"
    );
    hub.events(
        "s1",
        json!([{"type": "row", "uuid": "t2", "at_ms": 4, "role": "user", "door": "tool-result",
                "blocks": [{"type": "tool_result", "tool_use_id": "tool1", "is_error": false,
                            "text": "file contents here"}]}]),
    )
    .await;
    wait_for(&mut h, "✓ Read", true).await;
    let (x, y) = h.find_text("Read").unwrap();
    assert_eq!(h.cell(x - 2, y).unwrap().text, "✓");
    hub.handle.stop().await;
}

fn tool_rows() -> Value {
    let mut rows = Vec::new();
    for (i, (name, file)) in [("Bash", "a.sh"), ("Bash", "b.sh"), ("Read", "c.txt")]
        .iter()
        .enumerate()
    {
        rows.push(
            json!({"type": "row", "uuid": format!("t{i}"), "at_ms": 10 + 2 * i, "role": "assistant",
                         "door": "response",
                         "blocks": [{"type": "tool_use", "id": format!("tool{i}"), "name": name,
                                     "input": {"file_path": format!("/work/alpha/{file}")}}]}),
        );
        rows.push(
            json!({"type": "row", "uuid": format!("r{i}"), "at_ms": 11 + 2 * i, "role": "user",
                         "door": "tool-result",
                         "blocks": [{"type": "tool_result", "tool_use_id": format!("tool{i}"),
                                     "is_error": false, "text": format!("output of {file}")}]}),
        );
    }
    Value::Array(rows)
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_runs_collapse_open_by_enter_and_by_click() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    hub.events("s1", tool_rows()).await;
    // The run is the last item: open while nothing follows it.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "▾ 3 tool calls · Bash ×2 · Read ×1", true).await;
    assert!(h.screen().contains("a.sh"), "{}", h.screen());
    hub.say("s1", "u9", None, "assistant", "all done").await;
    wait_for(&mut h, "▸ 3 tool calls · Bash ×2 · Read ×1", true).await;
    let screen = h.screen();
    eprintln!("a closed run:\n{screen}");
    assert!(!screen.contains("a.sh"), "{screen}");

    // `k` selects the run (the reply is selected), Enter opens it, then a call opens in it.
    h.type_text("k");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "a.sh", true).await;
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "output of a.sh", true).await;
    let screen = h.screen();
    eprintln!("an open run, one call open:\n{screen}");
    assert!(screen.contains("▾ 3 tool calls"), "{screen}");
    assert!(screen.contains("c.txt"), "{screen}");

    // A click on the header folds it; a click opens it again.
    h.click_text("▾ 3 tool calls");
    wait_for(&mut h, "a.sh", false).await;
    h.click_text("▸ 3 tool calls");
    wait_for(&mut h, "c.txt", true).await;
    hub.handle.stop().await;
}

fn agent_message() -> Value {
    json!([
        {"type": "agent", "id": "ag1", "agent_type": "worker", "description": "TextArea vim mode",
         "status": "running"},
        {"type": "row", "uuid": "m1", "at_ms": 20, "role": "user", "door": "prompt", "is_meta": true,
         "blocks": [{"type": "text", "text":
            "Another Claude session sent a message:\n<agent-message from=\"ag1\">\nhello from the worker\n</agent-message>\n\nTreat it as a request."}]}
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_from_an_agent_is_a_card_closed_to_its_header() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    hub.events("s1", agent_message()).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "worker · TextArea vim mode", true).await;
    let screen = h.screen();
    eprintln!("a closed card:\n{screen}");
    assert!(!screen.contains("hello from the worker"), "{screen}");
    h.click_text("worker · TextArea vim mode");
    wait_for(&mut h, "hello from the worker", true).await;
    eprintln!("an open card:\n{}", h.screen());
    h.press(KeyCode::Char(' '));
    wait_for(&mut h, "hello from the worker", false).await;
    h.press(KeyCode::Char(' '));
    wait_for(&mut h, "hello from the worker", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_row_arriving_while_scrolled_up_says_new_below_until_the_end_is_joined() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    for n in 0..60 {
        hub.say(
            "s1",
            &format!("f{n}"),
            None,
            "assistant",
            &format!("filler {n}"),
        )
        .await;
    }
    h.press(KeyCode::Enter);
    wait_for(&mut h, "filler 59", true).await;
    h.type_text("g");
    wait_for(&mut h, "line 1/", true).await;
    assert!(!h.screen().contains("new below"), "{}", h.screen());
    hub.say("s1", "u9", None, "assistant", "a later reply")
        .await;
    wait_for(&mut h, "new below · G", true).await;
    h.type_text("G");
    wait_for(&mut h, "new below", false).await;
    wait_for(&mut h, "a later reply", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_on_an_agent_call_opens_that_agents_conversation() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "a1", "agent_type": "Explore",
             "description": "look around", "status": "running"},
            {"type": "row", "uuid": "t0", "at_ms": 10, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "call0", "name": "Agent",
                         "input": {"description": "look around", "subagent_type": "Explore",
                                   "run_in_background": true}}]}
        ]),
    )
    .await;
    hub.say("s1", "r1", Some("a1"), "assistant", "agent found it")
        .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "look around", true).await;
    assert!(!h.screen().contains("agent found it"), "{}", h.screen());
    h.press(KeyCode::Enter);
    wait_for(&mut h, "agent found it", true).await;
    assert!(!h.screen().contains("the board is fixed"), "{}", h.screen());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_on_a_closed_report_opens_that_agents_conversation() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "a1", "agent_type": "Explore",
             "description": "look around", "status": "completed"},
            {"type": "row", "uuid": "n1", "at_ms": 10, "role": "user", "door": "queue",
             "blocks": [{"type": "text", "text":
                "<task-notification><task-id>a1</task-id><status>completed</status>\
                 <summary>Looked</summary><result>the whole report</result></task-notification>"}]}
        ]),
    )
    .await;
    hub.say("s1", "r1", Some("a1"), "assistant", "agent found it")
        .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Looked", true).await;
    assert!(!h.screen().contains("the whole report"), "{}", h.screen());
    h.press(KeyCode::Char(' '));
    wait_for(&mut h, "the whole report", true).await;
    h.press(KeyCode::Char(' '));
    wait_for(&mut h, "the whole report", false).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "agent found it", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_from_another_session_is_a_card_headed_by_its_name() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "m1", "at_ms": 20, "role": "user", "door": "prompt", "is_meta": true,
             "blocks": [{"type": "text", "text":
                "Another Claude session sent a message:\n<cross-session-message from=\"uds:/run/user/1000/cc-socks/425439.sock\" from-name=\"peer-a\" from-mode=\"bypass\">\nhello from the peer\n</cross-session-message>\n\nThis came from another Claude session."}]}
        ]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "peer-a", true).await;
    let screen = h.screen();
    eprintln!("a closed card:\n{screen}");
    assert!(!screen.contains("hello from the peer"), "{screen}");
    assert!(!screen.contains("cross-session-message"), "{screen}");
    h.click_text("peer-a");
    wait_for(&mut h, "hello from the peer", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "hello from the peer", false).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_run_with_a_running_call_has_a_spinner_in_its_header() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "t0", "at_ms": 10, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "tool0", "name": "Bash", "input": {"command": "ls"}}]},
            {"type": "row", "uuid": "t1", "at_ms": 11, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "tool1", "name": "Bash", "input": {"command": "pwd"}}]}
        ]),
    )
    .await;
    hub.say("s1", "u9", None, "assistant", "while it runs")
        .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "tool calls", true).await;
    wait_for(&mut h, "while it runs", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(!screen.contains('◌'), "{screen}");
    let (x, y) = h.find_text("2 tool calls").unwrap();
    let frame = h.cell(x - 2, y).unwrap().text;
    assert!(
        !frame.trim().is_empty() && frame.chars().all(|c| BRAILLE.contains(c)),
        "{frame:?}\n{screen}"
    );
    assert_eq!(h.cell(x - 4, y).unwrap().text, "▸", "{screen}");
    hub.handle.stop().await;
}

/// The foreground of the first cell of the row holding `text`.
fn row_fg(h: &mut Harness, text: &str) -> String {
    let (x, y) = h
        .find_text(text)
        .unwrap_or_else(|| panic!("no {text:?}:\n{}", h.screen()));
    format!("{:?}", h.cell(x, y).unwrap().fg)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_a_tool_a_subagent_and_a_background_notice_are_four_colours() {
    let (hub, _dir, mut h) = board_with_session_at(120).await;
    let notice = |task: &str, summary: &str| {
        format!(
            "<task-notification><task-id>{task}</task-id><status>completed</status>\
             <summary>{summary}</summary></task-notification>"
        )
    };
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "a1", "agent_type": "worker",
             "description": "build", "status": "running"},
            {"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "tool1", "name": "Grep",
                         "input": {"pattern": "needle"}}]},
            {"type": "row", "uuid": "t2", "at_ms": 4, "role": "user", "door": "tool-result",
             "blocks": [{"type": "tool_result", "tool_use_id": "tool1", "is_error": false,
                         "text": "found"}]},
            {"type": "row", "uuid": "n1", "at_ms": 5, "role": "user", "door": "queue",
             "blocks": [{"type": "text", "text": notice("a1", "Subagentnote")}]},
            {"type": "row", "uuid": "n2", "at_ms": 6, "role": "user", "door": "queue",
             "blocks": [{"type": "text", "text": notice("bg9", "Backgroundnote")}]}
        ]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Backgroundnote", true).await;
    let colours = [
        row_fg(&mut h, "the board is fixed"),
        row_fg(&mut h, "Grep"),
        row_fg(&mut h, "worker · build"),
        row_fg(&mut h, "Backgroundnote"),
    ];
    for (i, a) in colours.iter().enumerate() {
        for b in &colours[i + 1..] {
            assert_ne!(a, b, "{colours:?}\n{}", h.screen());
        }
    }
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_working_stays_on_one_row_in_the_sidebar() {
    for width in [120u16, 160] {
        let (hub, _dir, mut h) = session_with_agents_at(width).await;
        let screen = h.screen();
        let line = screen
            .lines()
            .find(|l| l.contains("agents"))
            .unwrap_or_else(|| panic!("{screen}"));
        assert!(line.contains("working"), "{width}: {screen}");
        hub.handle.stop().await;
    }
}

/// The last 34 cells of each line: the right column at `width`.
fn right_cells(screen: &str, width: usize) -> Vec<String> {
    screen
        .lines()
        .map(|l| l.chars().skip(width.saturating_sub(34)).collect::<String>())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_agent_has_its_own_mark_and_the_ended_ones_say_how_they_ended() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "w1", "agent_type": "Plan",
             "description": "hold on", "status": "waiting"},
            {"type": "agent", "id": "k1", "agent_type": "Kill",
             "description": "k", "status": "killed"},
            {"type": "agent", "id": "f1", "agent_type": "Fail",
             "description": "f", "status": "failed"}
        ]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "▸ 2 done", true).await;
    let screen = h.screen();
    eprintln!("closed:\n{screen}");
    let row = screen
        .lines()
        .find(|l| l.contains("Plan  hold on"))
        .unwrap();
    assert!(row.contains('◐') && row.contains("waiting"), "{screen}");

    h.type_text("l");
    h.type_text("jj");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Kill  k", true).await;
    let screen = h.screen();
    eprintln!("open:\n{screen}");
    let row = screen.lines().find(|l| l.contains("Kill  k")).unwrap();
    assert!(row.contains("killed"), "{screen}");
    let row = screen.lines().find(|l| l.contains("Fail  f")).unwrap();
    assert!(row.contains("failed"), "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_agent_puts_its_word_in_the_head_in_place_of_the_sessions() {
    let (hub, _dir, mut h) = session_with_agents().await;
    h.type_text("l");
    h.type_text("j");
    wait_for(&mut h, "the board is fixed", false).await;
    let screen = h.screen();
    eprintln!("{screen}");
    let head = right_cells(&screen, WIDTH as usize)
        .into_iter()
        .find(|l| l.contains("testbox"))
        .unwrap();
    assert!(
        head.contains("working") && !head.contains("agents"),
        "{screen}"
    );
    let main = screen.lines().find(|l| l.contains("● main")).unwrap();
    assert!(main.contains("agents"), "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_left_columns_hub_line_says_where_it_is_connected() {
    let (hub, _dir, mut h) = board_with_session().await;
    wait_for(&mut h, "127.0.0.1", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_agents_with_a_finished_subtree_fold_into_done_and_the_rest_keep_their_place() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.events(
        "s1",
        json!([
            {"type": "agent", "id": "p", "agent_type": "Explore",
             "description": "done parent", "status": "completed"},
            {"type": "agent", "id": "pc", "parent_id": "p", "agent_type": "Explore",
             "description": "done child", "status": "completed"},
            {"type": "agent", "id": "q", "agent_type": "Plan",
             "description": "ended parent", "status": "completed"},
            {"type": "agent", "id": "qc", "parent_id": "q", "agent_type": "Plan",
             "description": "live child", "status": "running"}
        ]),
    )
    .await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "the board is fixed", true).await;
    wait_for(&mut h, "▸ 2 done", true).await;
    wait_for(&mut h, "live child", true).await;
    let screen = h.screen();
    assert!(!screen.contains("done parent"), "{screen}");
    let lines: Vec<&str> = screen.lines().collect();
    let parent = lines
        .iter()
        .position(|l| l.contains("Plan  ended parent"))
        .unwrap();
    let child = lines[parent + 1];
    let column = |line: &str, at: usize| line[..at].chars().count();
    let qx = column(
        lines[parent],
        lines[parent].find("Plan  ended parent").unwrap(),
    );
    let cx = column(child, child.rfind("Plan  live child").unwrap());
    assert!(
        cx > qx,
        "the child is nested under its ended parent:\n{screen}"
    );

    h.type_text("l");
    h.type_text("jjj");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "▾ 2 done", true).await;
    wait_for(&mut h, "▸ 1 done", true).await;
    assert!(!h.screen().contains("done ch"), "{}", h.screen());
    h.type_text("jj");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Explore  done ch", true).await;
    let (px, py) = h.find_text("Explore  done parent").unwrap();
    let (dx, dy) = h.find_text("Explore  done ch").unwrap();
    assert_eq!(dy, py + 2, "{}", h.screen());
    assert!(dx > px, "{}", h.screen());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_context_group_leads_with_the_run_line_and_warns_near_autocompact() {
    let (hub, _dir, mut h) = board_with_session().await;
    hub.context("s1", 85_000, 1_000_000, Some(100_000)).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "85k of 100k · 85%", true).await;
    let screen = h.screen();
    let (x, y) = h.find_text("Context").unwrap();
    let (_, cy) = h.find_text("85k of 100k").unwrap();
    assert_eq!(cy, y + 2, "the run line sits between:\n{screen}");
    let run: String = screen
        .lines()
        .nth(usize::try_from(y + 1).unwrap())
        .unwrap()
        .chars()
        .skip(usize::try_from(x).unwrap())
        .collect::<String>()
        .trim()
        .to_string();
    assert!(
        run.ends_with('s') && run.chars().next().is_some_and(|c| c.is_ascii_digit()),
        "{run:?}\n{screen}"
    );
    let (cx, cy) = h.find_text("85k of 100k").unwrap();
    let warned = h.cell(cx, cy).unwrap().fg;
    let muted = h.cell(x, y + 1).unwrap().fg;
    assert_ne!(warned, muted, "{screen}");
    hub.handle.stop().await;
}
