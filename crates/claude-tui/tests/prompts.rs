mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::{Value, json};
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 160;
const HEIGHT: u16 = 36;

async fn pair_with(dir: &Path, hub: &common::TempHub) {
    drop(
        hubs::pair(dir, &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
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

/// A paired hub with a command-running session `s1` in `/work/alpha`, the screen on its
/// transcript.
async fn open_session(events: Value) -> (common::TempHub, tempfile::TempDir, Harness) {
    open_session_at(events, WIDTH).await
}

async fn open_session_at(
    events: Value,
    width: u16,
) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    if !events.is_null() {
        hub.events("s1", events).await;
    }
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount_at(dir.path(), width);
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    (hub, dir, h)
}

fn only(commands: Vec<Value>) -> Value {
    assert_eq!(commands.len(), 1, "{commands:?}");
    commands.into_iter().next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_reaches_the_mods_poll_and_shows_what_became_of_it() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("go on please");
    wait_for(&mut h, "go on please", true).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["type"], "prompt");
    assert_eq!(command["text"], "go on please");
    let id = command["command_id"].as_str().unwrap().to_string();
    assert!(id.starts_with("tui-"), "{id}");

    hub.command_result("s1", &id, "queued", None).await;
    hub.command_result("s1", &id, "done", None).await;
    wait_for(&mut h, "Started", true).await;
    // The box is empty again once the prompt is out.
    wait_for(&mut h, "Message the session", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_to_a_running_agent_carries_its_id() {
    let agent = json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                        "description": "look around", "status": "running"}]);
    let (hub, _dir, mut h) = open_session(agent).await;
    wait_for(&mut h, "look around", true).await;
    h.type_text("l");
    h.type_text("j");
    h.type_text("i");
    wait_for(&mut h, "Note to this agent", true).await;
    h.type_text("stop after this file");
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["type"], "note");
    assert_eq!(command["agent_id"], "a1");
    assert_eq!(command["text"], "stop after this file");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multi_line_prompt_arrives_with_its_newline() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("first");
    h.press_with(KeyCode::Enter, KeyModifiers::ALT);
    h.type_text("second");
    wait_for(&mut h, "second", true).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["text"], "first\nsecond");
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_leaves_the_box_and_keeps_the_draft() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("half a thought");
    h.press(KeyCode::Esc);
    // Still on the session, not the board.
    wait_for(&mut h, "Agents", true).await;
    assert!(h.screen().contains("half a thought"), "{}", h.screen());
    h.type_text("i");
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "half a thought");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_slash_menu_filters_completes_and_runs_a_command() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands(
        "s1",
        &[("ping", "Pings", false), ("dataviz", "Charts", true)],
    )
    .await;
    h.type_text("i");
    h.type_text("/");
    wait_for(&mut h, "Charts", true).await;
    // This session can't switch its model.
    assert!(!h.screen().contains("/model"), "{}", h.screen());
    assert!(!h.screen().contains("/effort"), "{}", h.screen());
    h.type_text("pi");
    wait_for(&mut h, "Pings", true).await;
    assert!(!h.screen().contains("dataviz"), "{}", h.screen());

    h.press(KeyCode::Enter);
    wait_for(&mut h, "Pings", false).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["type"], "prompt");
    assert_eq!(command["text"], "/ping");
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_completes_from_the_menu() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands("s1", &[("ping", "Pings", false)]).await;
    h.type_text("i");
    h.type_text("/p");
    wait_for(&mut h, "Pings", true).await;
    h.press(KeyCode::Enter);
    h.type_text("now");
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "/ping now");
}

#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_the_highlighted_command_while_the_menu_is_open() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands("s1", &[("ping", "Pings", false), ("pong", "Pongs", false)])
        .await;
    h.type_text("i");
    h.type_text("/p");
    wait_for(&mut h, "Pongs", true).await;
    h.press(KeyCode::Tab);
    wait_for(&mut h, "Pongs", false).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "/ping");
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_n_then_enter_completes_the_second_command() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands("s1", &[("ping", "Pings", false), ("pong", "Pongs", false)])
        .await;
    h.type_text("i");
    h.type_text("/p");
    wait_for(&mut h, "Pongs", true).await;
    h.press_with(KeyCode::Char('n'), KeyModifiers::CONTROL);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Pongs", false).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "/pong");
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_p_moves_the_highlight_up_and_leaves_the_palette_shut() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands(
        "s1",
        &[
            ("ping", "Pings", false),
            ("pong", "Pongs", false),
            ("pung", "Pungs", false),
        ],
    )
    .await;
    h.type_text("i");
    h.type_text("/p");
    wait_for(&mut h, "Pungs", true).await;
    let ctrl = |h: &mut Harness, c| h.press_with(KeyCode::Char(c), KeyModifiers::CONTROL);
    ctrl(&mut h, 'n');
    ctrl(&mut h, 'n');
    ctrl(&mut h, 'p');
    assert!(!h.screen().contains("Type a command"), "{}", h.screen());
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Pongs", false).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "/pong");
}

#[tokio::test(flavor = "multi_thread")]
async fn tab_with_the_menu_closed_leaves_the_box_for_the_next_pane() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands("s1", &[("ping", "Pings", false)]).await;
    h.type_text("i");
    h.type_text("hello");
    wait_for(&mut h, "esc normal", true).await;
    h.press(KeyCode::Tab);
    wait_for(&mut h, "esc normal", false).await;
    assert!(h.screen().contains("hello"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_word_only_in_a_description_lists_the_command() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands(
        "s1",
        &[
            ("ping", "Pings", false),
            ("deploy", "Ships to staging", false),
        ],
    )
    .await;
    h.type_text("i");
    h.type_text("/staging");
    wait_for(&mut h, "/deploy", true).await;
    assert!(!h.screen().contains("/ping"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_description_ends_inside_an_80_column_screen() {
    let (hub, _dir, mut h) = open_session_at(Value::Null, 80).await;
    let long = "x".repeat(300);
    hub.slash_commands("s1", &[("ping", long.as_str(), false)])
        .await;
    h.type_text("i");
    h.type_text("/");
    wait_for(&mut h, "/ping", true).await;
    let screen = h.screen();
    let line = screen.lines().find(|l| l.contains("/ping")).unwrap();
    assert!(line.contains("xx\u{2026}"), "{screen}");
    assert!(line.chars().count() <= 80, "{line:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_a_list_says_so() {
    let (_hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("/");
    wait_for(&mut h, "No commands (unsupported)", true).await;
}

fn busy() -> Value {
    json!([{"type": "turn_start", "at_ms": 3}])
}

#[tokio::test(flavor = "multi_thread")]
async fn s_stops_a_running_turn_and_says_when_none_runs() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("s");
    wait_for(&mut h, "Nothing running", true).await;
    hub.poll_empty("s1").await;

    hub.events("s1", busy()).await;
    wait_for(&mut h, "Queue a prompt", true).await;
    h.type_text("s");
    wait_for(&mut h, "Stop the turn?", true).await;
    assert!(
        h.screen()
            .contains("claude stops what it is doing; the session"),
        "{}",
        h.screen()
    );
    h.type_text("n");
    wait_for(&mut h, "Stop the turn?", false).await;
    hub.poll_empty("s1").await;
    h.type_text("s");
    wait_for(&mut h, "Stop the turn?", true).await;
    h.type_text("y");
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["type"], "abort");
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_asks_in_a_dialog_and_sends_slash_clear_on_y() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("C");
    wait_for(&mut h, "Clear the conversation?", true).await;
    assert!(
        h.screen()
            .contains("The session ends and a new one starts."),
        "{}",
        h.screen()
    );
    h.type_text("n");
    wait_for(&mut h, "Clear the conversation?", false).await;
    hub.poll_empty("s1").await;

    h.type_text("C");
    wait_for(&mut h, "Clear the conversation?", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Clear the conversation?", false).await;
    // Esc closed the dialog only: the session is still on screen.
    assert!(h.screen().contains("Agents"), "{}", h.screen());
    hub.poll_empty("s1").await;

    h.type_text("C");
    wait_for(&mut h, "Clear the conversation?", true).await;
    h.type_text("y");
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["type"], "prompt");
    assert_eq!(command["text"], "/clear");
}

#[tokio::test(flavor = "multi_thread")]
async fn ending_starts_on_cancel_and_sends_a_stop_when_confirmed() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("E");
    wait_for(&mut h, "End the session?", true).await;
    // Focus starts on the cancel button, so Enter sends nothing.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "End the session?", false).await;
    hub.poll_empty("s1").await;

    h.type_text("E");
    wait_for(&mut h, "End the session?", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    eprintln!("poll command: {command}");
    assert_eq!(command["type"], "stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_opens_the_same_dialog() {
    let (_hub, _dir, mut h) = open_session(Value::Null).await;
    h.press_with(KeyCode::Char('p'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Type a command", true).await;
    h.type_text("Clear");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "The session ends and a new one starts.", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn j_and_k_are_typed_in_the_box() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("jk");
    wait_for(&mut h, "jk", true).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "jk");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_to_a_hub_that_is_down_shows_why_under_the_box() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.handle.stop().await;
    wait_for(&mut h, "Machine offline", true).await;
    h.type_text("i");
    h.type_text("hello?");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Not sent", true).await;
    assert!(h.screen().contains("hello?"), "{}", h.screen());
    // The reason goes on the next edit.
    h.type_text("!");
    wait_for(&mut h, "Not sent", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_clear_o_opens_the_new_session() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    let body = json!({"session_id": "s2", "cwd": "/work/beta", "branch": "main",
                      "mod_version": "0.1.0", "started_ms": 2, "commands": true,
                      "cleared_from": "s1"});
    common::post(&hub.socket, "/mod/hello", body).await;
    wait_for(&mut h, "cleared: o opens", true).await;
    // The warning wraps in the right column instead of being cut.
    let (x, y) = h.find_text("cleared: o opens").unwrap();
    assert!(h.screen().contains("the new"), "{}", h.screen());
    assert_eq!(h.cell(x, y + 1).unwrap().text, "s", "{}", h.screen());
    h.type_text("o");
    wait_for(&mut h, "beta", true).await;
    wait_for(&mut h, "cleared: o opens", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn down_then_enter_runs_the_second_command_and_the_box_keeps_the_keyboard() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands("s1", &[("ping", "Pings", false), ("pong", "Pongs", false)])
        .await;
    h.type_text("i");
    h.type_text("/p");
    wait_for(&mut h, "Pongs", true).await;
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "/pong");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_menu_shows_only_while_the_box_has_the_keyboard() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands("s1", &[("ping", "Pings", false)]).await;
    h.type_text("i");
    h.type_text("/p");
    wait_for(&mut h, "Pings", true).await;
    // The first Esc takes the box to normal mode and closes the menu; the second leaves the box.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Pings", false).await;
    h.press(KeyCode::Esc);
    assert!(
        h.screen().contains("/p"),
        "the draft stays:\n{}",
        h.screen()
    );
    h.type_text("i");
    wait_for(&mut h, "Pings", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_menu_ranks_a_prefix_first_and_esc_closes_it() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    hub.slash_commands(
        "s1",
        &[
            ("reconfig", "Redoes it", false),
            ("context", "Shows it", false),
        ],
    )
    .await;
    h.type_text("i");
    h.type_text("/con");
    wait_for(&mut h, "Shows it", true).await;
    let screen = h.screen();
    let row = |text: &str| screen.lines().position(|l| l.contains(text)).unwrap();
    assert!(row("/context") < row("/reconfig"), "{screen}");
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Shows it", false).await;
    assert!(h.screen().contains("/con"), "{}", h.screen());
    assert!(h.screen().contains("normal"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_sends_from_normal_mode_too() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("from normal");
    wait_for(&mut h, "insert", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "normal", true).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "from normal");
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_goes_to_normal_in_the_box_and_the_next_one_leaves_it() {
    let (_hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.type_text("draft");
    wait_for(&mut h, "insert", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "normal", true).await;
    assert!(h.screen().contains("new line"), "{}", h.screen());
    h.press(KeyCode::Esc);
    wait_for(&mut h, "s stop", true).await;
    assert!(h.screen().contains("draft"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_mode_keys_do_not_type_and_i_starts_inserting() {
    let (hub, _dir, mut h) = open_session(Value::Null).await;
    h.type_text("i");
    h.press(KeyCode::Esc);
    wait_for(&mut h, "normal", true).await;
    h.type_text("zz");
    h.type_text("i");
    wait_for(&mut h, "insert", true).await;
    h.type_text("ok");
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["text"], "ok");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mode_word_shows_in_the_box_at_80_and_120_columns() {
    for width in [80u16, 120] {
        let hub = common::start("testbox").await;
        hub.hello_runs_commands("s1", "/work/alpha", "main").await;
        let dir = tempfile::tempdir().unwrap();
        pair_with(dir.path(), &hub).await;
        let path = dir.path().to_path_buf();
        let mut h = Harness::new(width, HEIGHT, move || ui::root(path));
        wait_for(&mut h, "alpha", true).await;
        h.press(KeyCode::Enter);
        wait_for(&mut h, "Message the session", true).await;
        h.type_text("i");
        wait_for(&mut h, "idle · insert", true).await;
        wait_for(&mut h, "esc normal", true).await;
        h.press(KeyCode::Esc);
        wait_for(&mut h, "idle · normal", true).await;
        wait_for(&mut h, "esc leave", true).await;
        h.type_text("v");
        wait_for(&mut h, "idle · visual", true).await;
        wait_for(&mut h, "esc normal", true).await;
        h.type_text("V");
        wait_for(&mut h, "idle · visual line", true).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_menu_switches_by_key_and_by_slash_model() {
    let hub = common::start("testbox").await;
    // A tmux socket that isn't there, so the hub's picker reaches no server.
    let tmux = format!("{},1,0", hub.socket.with_file_name("no-tmux").display());
    let body = json!({"session_id": "s1", "cwd": "/work/alpha", "branch": "main",
        "mod_version": "0.17.0", "started_ms": 1, "commands": true, "set_model": true,
        "tmux_pane": "%99999", "tmux": tmux, "model": "claude-opus-5-6", "effort": "high"});
    let (status, _) = common::post(&hub.socket, "/mod/hello", body).await;
    assert_eq!(status, 200);
    hub.say("s1", "u1", None, "user", "hello there").await;
    // While a turn runs the hub leaves the pane alone.
    hub.events("s1", busy()).await;
    hub.context("s1", 1_000, 200_000, None).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(180, HEIGHT, move || ui::root(path));
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Opus 5.6 · high", true).await;

    h.type_text("m");
    wait_for(&mut h, "Model · This session only", true).await;
    wait_for(&mut h, "waits for it to end", true).await;
    h.type_text("sonnet 5.6");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Effort · This session only", true).await;
    h.press(KeyCode::Enter);
    let command = only(hub.poll_commands("s1").await);
    assert_eq!(command["type"], "set_model");
    assert_eq!(command["model"], "claude-sonnet-5-6");
    assert!(command["effort"].is_null(), "{command}");
    wait_for(&mut h, "Switch to Sonnet 5.6 requested from", true).await;
    let id = command["command_id"].as_str().unwrap();
    hub.command_result("s1", id, "done", None).await;
    wait_for(&mut h, "Switched", true).await;

    // `/model` opens the menu instead of being sent, and Esc closes it without sending.
    h.type_text("i");
    h.type_text("/model");
    // Listed though the mod sent no commands.
    wait_for(&mut h, "Switch this session's model", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Model · This session only", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Model · This session only", false).await;
    hub.poll_empty("s1").await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn choosing_model_or_effort_in_the_slash_menu_opens_the_model_menu() {
    let hub = common::start("testbox").await;
    let tmux = format!("{},1,0", hub.socket.with_file_name("no-tmux").display());
    let body = json!({"session_id": "s1", "cwd": "/work/alpha", "branch": "main",
        "mod_version": "0.17.0", "started_ms": 1, "commands": true, "set_model": true,
        "tmux_pane": "%99999", "tmux": tmux, "model": "claude-opus-5-6", "effort": "high"});
    let (status, _) = common::post(&hub.socket, "/mod/hello", body).await;
    assert_eq!(status, 200);
    hub.say("s1", "u1", None, "user", "hello there").await;
    hub.slash_commands("s1", &[("ping", "Pings", false)]).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount_at(dir.path(), WIDTH);
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    h.type_text("i");
    for (typed, other, key) in [
        ("mo", "Switch this session's effort", KeyCode::Enter),
        ("ef", "Switch this session's model", KeyCode::Tab),
    ] {
        h.type_text("/");
        wait_for(&mut h, "Pings", true).await;
        wait_for(&mut h, "Switch this session's model", true).await;
        wait_for(&mut h, "Switch this session's effort", true).await;
        eprintln!("{}", h.screen());
        h.type_text(typed);
        wait_for(&mut h, other, false).await;
        h.press(key);
        wait_for(&mut h, "Model · This session only", true).await;
        h.press(KeyCode::Esc);
        wait_for(&mut h, "Model · This session only", false).await;
        wait_for(&mut h, "Message the session", true).await;
    }
    hub.poll_empty("s1").await;
    hub.handle.stop().await;
}
