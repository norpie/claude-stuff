mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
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

/// A paired start-capable hub and the screen on its (empty) board.
async fn board(hello_timeout: Duration) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start_with_starts("testbox", hello_timeout).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "testbox connected", true).await;
    (hub, dir, h)
}

/// On the folder list of the hub's only root.
async fn browse(h: &mut Harness) {
    h.type_text("n");
    wait_for(h, "proj/  dev", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_is_made_and_a_session_started_there_opens_when_ready() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    assert!(h.screen().contains("plain"), "{}", h.screen());

    // A name the hub refuses is shown on the input and the dialog stays; a good one makes the
    // folder and lists it.
    h.type_text("N");
    h.type_text("bad/name");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Couldn't make bad/name: Use one plain name", true).await;
    assert!(h.screen().contains("new folder in"), "{}", h.screen());
    h.press(KeyCode::Esc);
    wait_for(&mut h, "new folder in", false).await;
    h.type_text("N");
    h.type_text("fresh");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "new folder in", false).await;
    wait_for(&mut h, "fresh", true).await;
    assert!(hub.root.join("fresh").is_dir());

    // fresh, plain, proj: Enter on proj opens its form, with a model.
    h.type_text("jj");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Model", true).await;
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    // Model, agent, Start; the agent list opens on Enter.
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "helper  (project)", true).await;
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "helper  (project) ▾", true).await;
    wait_for(&mut h, "Helps.", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "New session", false).await;
    wait_for(&mut h, "proj  starting", true).await;
    let id = hub.started_session_id().await;
    assert!(
        hub.tmux_log()
            .iter()
            .any(|l| l.contains(&format!("--session-id {id} --model haiku --agent helper"))),
        "{:?}",
        hub.tmux_log()
    );

    hub.hello_started(&id, &hub.root.join("proj")).await;
    wait_for(&mut h, "Message the session", true).await;
    assert!(h.screen().contains("proj"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_never_says_hello_shows_why_it_failed() {
    let (_hub, _dir, mut h) = board(Duration::from_millis(500)).await;
    browse(&mut h).await;
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "New session", false).await;
    common::wait_toast(&mut h, "Start failed").await;
    wait_for(&mut h, "no word yet", true).await;
    // The progress steps and the worded reason stay in the starts of the modal.
    h.type_text("n");
    wait_for(&mut h, "No word from the session yet", true).await;
    let screen = h.screen();
    assert!(screen.contains("✓ Opened a tmux window"), "{screen}");
    assert!(screen.contains("› Waiting for Claude to start"), "{screen}");
    assert!(screen.contains("· Opening the transcript"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_past_session_is_resumed_from_the_project_list_and_opens_on_its_hello() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    let proj = hub.root.join("proj");
    hub.past_session("res-1", &proj, "Earlier work", 60);
    h.type_text("P");
    wait_for(&mut h, "1 sessions", true).await;
    assert!(h.screen().contains("1 project"), "{}", h.screen());
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Earlier work", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "New session", false).await;
    wait_for(&mut h, "starting", true).await;
    let id = hub.started_session_id().await;
    assert_eq!(id, "res-1");
    assert!(
        hub.tmux_log().iter().any(|l| l.contains("--resume res-1")),
        "{:?}",
        hub.tmux_log()
    );

    hub.hello_started("res-1", &proj).await;
    wait_for(&mut h, "Message the session", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn m_picks_the_model_a_past_session_is_resumed_with() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    let proj = hub.root.join("proj");
    hub.past_session("res-2", &proj, "Earlier work", 60);
    h.type_text("P");
    wait_for(&mut h, "1 sessions", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Earlier work", true).await;
    wait_for(&mut h, "model default", true).await;
    h.type_text("m");
    wait_for(&mut h, "model opus", true).await;
    h.type_text("m");
    wait_for(&mut h, "model haiku", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "New session", false).await;
    wait_for(&mut h, "starting", true).await;
    let id = hub.started_session_id().await;
    assert_eq!(id, "res-2");
    assert!(
        hub.tmux_log()
            .iter()
            .any(|l| l.contains("--resume res-2") && l.contains("--model haiku")),
        "{:?}",
        hub.tmux_log()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_past_session_opens_instead_of_resuming() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    let proj = hub.root.join("proj");
    hub.past_session("live-1", &proj, "Still going", 60);
    hub.hello_started("live-1", &proj).await;
    wait_for(&mut h, "proj", true).await;
    h.type_text("P");
    wait_for(&mut h, "1 live", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Still going", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    assert!(hub.tmux_log().is_empty(), "{:?}", hub.tmux_log());
}

#[tokio::test(flavor = "multi_thread")]
async fn j_and_k_move_focus_from_the_model_to_the_agent_and_back() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    // j goes down from the model bar to the agent field; Enter opens its list, Esc closes it.
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "✓", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "✓", false).await;
    assert!(h.screen().contains("Model"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_folder_dialog_is_cancelled_with_escape_and_the_screen_keeps_its_keys() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("N");
    wait_for(&mut h, "new folder in", true).await;
    h.type_text("q");
    h.press(KeyCode::Esc);
    wait_for(&mut h, "new folder in", false).await;
    // q went to the field, not the screen, and the list has the keys again.
    assert!(h.screen().contains("proj/  dev"), "{}", h.screen());
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Model", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_s_starts_from_the_model_bar() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    h.press_with(KeyCode::Char('s'), KeyModifiers::CONTROL);
    wait_for(&mut h, "New session", false).await;
    wait_for(&mut h, "starting", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_folder_input_shows_a_long_name_whole() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("N");
    wait_for(&mut h, "new folder in", true).await;
    h.type_text("twenty_chars_name_ab");
    wait_for(&mut h, "twenty_chars_name_ab", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_button_keeps_its_own_width() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    let screen = h.screen();
    let line = screen
        .lines()
        .find(|l| l.trim() == "Start")
        .unwrap_or_else(|| panic!("no Start line:\n{screen}"));
    let model = screen
        .lines()
        .find_map(|l| l.find("Model"))
        .unwrap_or_else(|| panic!("no Model line:\n{screen}"));
    assert!(line.find("Start").unwrap() <= model + 4, "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn l_and_right_open_a_folder_and_h_closes_it() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    std::fs::create_dir(hub.root.join("plain").join("inner")).unwrap();
    browse(&mut h).await;
    h.type_text("l");
    wait_for(&mut h, "inner", true).await;
    h.type_text("h");
    wait_for(&mut h, "inner", false).await;
    h.press(KeyCode::Right);
    wait_for(&mut h, "inner", true).await;
    // Enter on the folder inside picks it, with its path under the root.
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Model", true).await;
    wait_for(&mut h, "plain/inner", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn backspace_at_the_root_leaves_the_root_in_place() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.press(KeyCode::Backspace);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let screen = h.screen();
    assert!(screen.contains("proj/  dev"), "{screen}");
    assert!(!screen.contains("outside the root"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn n_makes_the_folder_beside_the_selected_one_and_names_where() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    std::fs::create_dir(hub.root.join("plain").join("inner")).unwrap();
    browse(&mut h).await;
    // A top-level row: the folder goes in the root, which the dialog names.
    h.type_text("N");
    let root_name = hub.root.file_name().unwrap().to_string_lossy().into_owned();
    wait_for(&mut h, &format!("new folder in {root_name}"), true).await;
    h.type_text("top");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "new folder in", false).await;
    assert!(hub.root.join("top").is_dir());

    // A child of an open folder: the folder goes in that folder, which stays open.
    h.type_text("gl");
    wait_for(&mut h, "inner", true).await;
    h.type_text("j");
    h.type_text("N");
    wait_for(&mut h, "new folder in plain", true).await;
    h.type_text("kid");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "new folder in", false).await;
    wait_for(&mut h, "kid", true).await;
    assert!(hub.root.join("plain").join("kid").is_dir());
    assert!(h.screen().contains("inner"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_made_folder_is_selected_even_as_the_first_row() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("N");
    wait_for(&mut h, "new folder in", true).await;
    h.type_text("aaa");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "new folder in", false).await;
    // The line above the tree is the selected folder's path.
    let path = hub.root.join("aaa").to_string_lossy().into_owned();
    wait_for(&mut h, &path, true).await;
    wait_for(&mut h, "aaa/", true).await;
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    wait_for(&mut h, &path, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn s_starts_in_the_selected_folder() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    h.type_text("j");
    h.type_text("s");
    wait_for(&mut h, "Model", true).await;
    wait_for(&mut h, "proj", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn r_reloads_the_folders_from_the_hub() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    browse(&mut h).await;
    std::fs::create_dir(hub.root.join("later")).unwrap();
    assert!(!h.screen().contains("later"), "{}", h.screen());
    h.type_text("r");
    wait_for(&mut h, "later", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn end_plus_stops_the_session_and_starts_a_new_one_in_its_folder() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    let cwd = hub.root.join("proj");
    hub.hello_runs_commands("s1", &cwd.display().to_string(), "dev")
        .await;
    wait_for(&mut h, "proj", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    h.type_text("E");
    wait_for(&mut h, "End the session?", true).await;
    wait_for(&mut h, "a new session in proj.", true).await;
    h.type_text("+");
    wait_for(&mut h, "End the session?", false).await;
    let commands = hub.poll_commands("s1").await;
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(commands[0]["type"], "stop");
    let id = hub.started_session_id().await;
    assert!(
        hub.tmux_log().iter().any(|l| l.contains(&id)),
        "{:?}",
        hub.tmux_log()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn n_opens_the_modal_over_the_list_and_esc_steps_back_then_closes() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    let cwd = hub.root.join("proj");
    hub.hello("s1", &cwd.display().to_string(), "dev").await;
    wait_for(&mut h, "proj", true).await;
    h.type_text("n");
    wait_for(&mut h, "proj/  dev", true).await;
    assert!(h.screen().contains("New session"), "{}", h.screen());
    h.type_text("s");
    wait_for(&mut h, "start here", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "start here", false).await;
    wait_for(&mut h, "proj/  dev", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "New session", false).await;
    // The list has its keys again: Enter opens the session.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn n_over_a_full_view_keeps_the_view_and_esc_returns_to_it() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    h.type_text("H");
    wait_for(&mut h, "Hubs", true).await;
    h.type_text("n");
    wait_for(&mut h, "New session", true).await;
    assert!(h.screen().contains("Hubs"), "{}", h.screen());
    h.press(KeyCode::Esc);
    wait_for(&mut h, "New session", false).await;
    assert!(h.screen().contains("Hubs"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_opens_the_new_session_modal() {
    let (_hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    h.press_with(KeyCode::Char('p'), KeyModifiers::CONTROL);
    wait_for(&mut h, "Type a command", true).await;
    h.type_text("New session");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "proj/  dev", true).await;
    assert!(h.screen().contains("New session"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn n_on_a_project_opens_the_form_at_its_folder_and_esc_goes_back_to_projects() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    hub.past_session("res-3", &hub.root.join("proj"), "Earlier work", 60);
    h.type_text("P");
    wait_for(&mut h, "1 sessions", true).await;
    h.type_text("n");
    wait_for(&mut h, "start here", true).await;
    wait_for(&mut h, "Model", true).await;
    assert!(
        h.screen().contains(&format!("{}/proj", hub.root.display())),
        "{}",
        h.screen()
    );
    h.press(KeyCode::Esc);
    wait_for(&mut h, "start here", false).await;
    wait_for(&mut h, "proj/  dev", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "New session", false).await;
    assert!(h.screen().contains("1 sessions"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_from_over_projects_lands_home_with_the_starting_row() {
    let (hub, _dir, mut h) = board(Duration::from_secs(60)).await;
    hub.past_session("res-4", &hub.root.join("proj"), "Earlier work", 60);
    h.type_text("P");
    wait_for(&mut h, "1 sessions", true).await;
    h.type_text("n");
    wait_for(&mut h, "Model", true).await;
    h.press_with(KeyCode::Char('s'), KeyModifiers::CONTROL);
    wait_for(&mut h, "New session", false).await;
    wait_for(&mut h, "starting", true).await;
    assert!(!h.screen().contains("1 sessions"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn with_two_roots_esc_from_the_folders_goes_to_the_roots() {
    let hub = common::start_with_two_roots("testbox").await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "testbox connected", true).await;
    h.type_text("n");
    wait_for(&mut h, "pick a folder root", true).await;
    wait_for(&mut h, "/second", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "folders", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "pick a folder root", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "New session", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_modal_is_the_screen_less_four_when_that_is_narrower_than_76() {
    let hub = common::start_with_starts("testbox", Duration::from_secs(60)).await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    for (columns, expected) in [(60u16, 56), (120, 76)] {
        let path = dir.path().to_path_buf();
        let mut h = Harness::new(columns, HEIGHT, move || ui::root(path));
        wait_for(&mut h, "testbox connected", true).await;
        h.type_text("n");
        wait_for(&mut h, "testbox · folders", true).await;
        let (x, y) = h.find_text("New session").unwrap();
        let panel = h.cell(x, y).unwrap().bg;
        assert!(panel.is_some());
        let mut width = 0;
        for at in 0..i32::from(columns) {
            if h.cell(at, y).unwrap().bg == panel {
                width += 1;
            }
        }
        assert_eq!(width, expected, "{columns} columns:\n{}", h.screen());
    }
}
