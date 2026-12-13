mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tuidom::event::KeyCode;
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

fn mount(dir: &Path) -> Harness {
    mount_at(dir, HEIGHT)
}

fn mount_at(dir: &Path, height: u16) -> Harness {
    let dir = dir.to_path_buf();
    Harness::new(WIDTH, height, move || ui::root(dir))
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

/// The reply of a held ask, bounded.
async fn reply_of(held: JoinHandle<Value>) -> Value {
    tokio::time::timeout(Duration::from_secs(30), held)
        .await
        .expect("the held ask never settled")
        .unwrap()
}

fn colour() -> Value {
    json!([{"question": "Which colour?", "header": "Colour", "multi_select": false,
            "options": [{"label": "Red", "description": "warm"}, {"label": "Blue"}]}])
}

fn letters() -> Value {
    json!([{"question": "Which letters?", "header": "Letters", "multi_select": true,
            "options": [{"label": "A"}, {"label": "B"}, {"label": "C"}]}])
}

/// A paired temp hub with a session `s1` that has said a few things and a question `q1` held
/// open by a mod's ask; the screen is on the board once it shows the open question.
async fn board_with_question(
    questions: Value,
) -> (
    common::TempHub,
    tempfile::TempDir,
    Harness,
    JoinHandle<Value>,
) {
    board_with_question_at(questions, HEIGHT).await
}

async fn board_with_question_at(
    questions: Value,
    height: u16,
) -> (
    common::TempHub,
    tempfile::TempDir,
    Harness,
    JoinHandle<Value>,
) {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "pick something").await;
    // The `AskUserQuestion` call row the transcript keeps the question's item under.
    let call_questions: Vec<Value> = questions
        .as_array()
        .unwrap()
        .iter()
        .map(|q| {
            let mut q = q.clone();
            q["multiSelect"] = q["multi_select"].clone();
            q
        })
        .collect();
    hub.events(
        "s1",
        json!([{"type": "row", "uuid": "r-ask", "agent_id": null, "at_ms": 2,
                "role": "assistant", "door": "response",
                "blocks": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion",
                            "input": {"questions": call_questions}}]}]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount_at(dir.path(), height);
    wait_for(&mut h, "alpha", true).await;
    let held = hub.ask("s1", "q1", questions);
    wait_for(&mut h, "1 open question", true).await;
    (hub, dir, h, held)
}

/// From the board through the inbox to the answer modal on the question.
async fn open_panel(h: &mut Harness) {
    h.type_text("i");
    wait_for(h, "Inbox", true).await;
    h.press(KeyCode::Enter);
    wait_for(h, "Open: Enter to answer", true).await;
    h.press(KeyCode::Enter);
    wait_for(h, "Send answer", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_question_shows_in_the_count_the_inbox_and_its_transcript() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    assert!(h.screen().contains("1 open question"), "{}", h.screen());

    h.type_text("i");
    wait_for(&mut h, "Colour: Which colour?", true).await;
    let screen = h.screen();
    assert!(screen.contains("testbox"), "{screen}");
    assert!(screen.contains("alpha"), "{screen}");
    assert!(screen.contains("main"), "{screen}");

    // Enter opens the question in its session, selected and on screen.
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Open: Enter to answer", true).await;
    let screen = h.screen();
    assert!(screen.contains("Which colour?"), "{screen}");
    assert!(screen.contains("• Red — warm"), "{screen}");
    assert!(screen.contains("┃"), "the question is selected:\n{screen}");

    // Esc leaves the session for the board, whose count is still there.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    assert!(h.screen().contains("1 open question"));
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_select_answer_reaches_the_mod_and_closes_the_question() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    let screen = h.screen();
    assert!(screen.contains("( ) Red  warm"), "{screen}");
    assert!(screen.contains("( ) Other"), "{screen}");

    h.type_text(" ");
    wait_for(&mut h, "(•) Red", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);

    let reply = reply_of(held).await;
    assert_eq!(reply["status"], "answered", "{reply}");
    assert_eq!(reply["answers"], json!({"Which colour?": "Red"}));
    wait_for(&mut h, "Send answer", false).await;
    wait_for(&mut h, "→ Red", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    wait_for(&mut h, "open question", false).await;
    h.type_text("i");
    wait_for(&mut h, "No open questions", true).await;
    assert!(h.screen().contains("0 open questions"), "{}", h.screen());
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multi_select_answer_joins_the_picked_labels() {
    let (hub, _dir, mut h, held) = board_with_question(letters()).await;
    open_panel(&mut h).await;
    let screen = h.screen();
    assert!(screen.contains("Choose any"), "{screen}");
    assert!(screen.contains("[ ] A"), "{screen}");
    assert!(
        screen.contains("Letters"),
        "the header titles the modal:\n{screen}"
    );

    // A and C, not B.
    h.type_text(" ");
    h.type_text("jj");
    h.type_text(" ");
    wait_for(&mut h, "[✓] C", true).await;
    // Other, Cancel, then Tab to Send.
    h.type_text("jj");
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);

    let reply = reply_of(held).await;
    assert_eq!(
        reply["answers"],
        json!({"Which letters?": "A, C"}),
        "{reply}"
    );
    wait_for(&mut h, "→ A, C", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_text_is_the_answer() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    // Down moves focus and the pick together: Blue, then Other, which shows its input.
    h.press(KeyCode::Down);
    h.press(KeyCode::Down);
    wait_for(&mut h, "(•) Other", true).await;
    h.press(KeyCode::Tab);
    h.type_text("Green");
    wait_for(&mut h, "Green", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);

    let reply = reply_of(held).await;
    assert_eq!(
        reply["answers"],
        json!({"Which colour?": "Green"}),
        "{reply}"
    );
    wait_for(&mut h, "→ Green", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_incomplete_answer_is_not_sent() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    // Blue, Other, Cancel, then Tab to Send: j moves focus only.
    h.type_text("jjj");
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Answer every question", true).await;
    // The form keeps what was picked when it is closed and opened again.
    h.type_text("kkk");
    h.type_text(" ");
    wait_for(&mut h, "(•) Red", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Send answer", false).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "(•) Red", true).await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_answered_in_the_terminal_leaves_the_inbox_and_closes_the_modal() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    hub.answered_in_terminal("s1", "q1", json!({"Which colour?": "Blue"}))
        .await;
    wait_for(&mut h, "Send answer", false).await;
    wait_for(&mut h, "Answered in terminal", true).await;
    wait_for(&mut h, "→ Blue", true).await;
    let reply = reply_of(held).await;
    assert_eq!(reply["status"], "closed", "{reply}");
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    wait_for(&mut h, "open question", false).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_asked_by_an_agent_opens_in_the_agents_conversation() {
    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    hub.events(
        "s1",
        json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                "description": "look around", "status": "running"}]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    pair_with(dir.path(), &hub).await;
    let mut h = mount(dir.path());
    wait_for(&mut h, "alpha", true).await;
    let body = json!({"session_id": "s1", "question_id": "qa", "agent_id": "a1",
                      "questions": colour()});
    let socket = hub.socket.clone();
    let held = tokio::spawn(async move {
        let mut last = Value::Null;
        for _ in 0..100 {
            let (_, reply) = tokio::time::timeout(
                Duration::from_secs(10),
                common::post(&socket, "/mod/ask", body.clone()),
            )
            .await
            .expect("a held /mod/ask never returned");
            if reply["status"] != "open" {
                return reply;
            }
            last = reply;
        }
        last
    });
    wait_for(&mut h, "1 open question", true).await;
    h.type_text("i");
    wait_for(&mut h, "Explore", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Open: Enter to answer", true).await;
    assert!(h.screen().contains("Explore  look"), "{}", h.screen());
    hub.answered_in_terminal("s1", "qa", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tab_j_and_k_move_focus_between_the_options_the_input_and_the_button() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    // Focus starts on Red. j, j: Blue, Other (focus only, nothing picked).
    h.type_text("jj");
    assert!(!h.screen().contains("(•)"), "{}", h.screen());
    h.type_text(" ");
    wait_for(&mut h, "(•) Other", true).await;
    wait_for(&mut h, "Other answer", true).await;
    // Tab goes to the input, where typing is its own.
    h.press(KeyCode::Tab);
    h.type_text("jk");
    wait_for(&mut h, "jk", true).await;
    // Tab goes to the button; k goes back up to the input.
    h.press(KeyCode::Tab);
    h.type_text("k");
    h.type_text("z");
    wait_for(&mut h, "jkz", true).await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_cannot_go_is_a_toast_and_the_modal_stays() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    h.type_text(" ");
    wait_for(&mut h, "(•) Red", true).await;
    hub.handle.stop().await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Machine offline", true).await;
    assert!(h.screen().contains("Send answer"), "{}", h.screen());
    held.abort();
}

/// Like `open_panel` on a screen too short to show the question's hint line.
async fn open_panel_short(h: &mut Harness) {
    h.type_text("i");
    wait_for(h, "Inbox", true).await;
    h.press(KeyCode::Enter);
    wait_for(h, "Agents", true).await;
    h.press(KeyCode::Enter);
    wait_for(h, "Send answer", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tall_form_scrolls_and_the_button_stays_reachable_on_a_short_screen() {
    let options: Vec<Value> = (1..=12)
        .map(|i| json!({"label": format!("Opt{i:02}")}))
        .collect();
    let questions = json!([{"question": "Which one?", "header": "Pick", "multi_select": false,
                            "options": options}]);
    let (hub, _dir, mut h, held) = board_with_question_at(questions, 16).await;
    open_panel_short(&mut h).await;
    assert!(!h.screen().contains("Opt12"), "{}", h.screen());
    h.type_text(" ");
    wait_for(&mut h, "(•) Opt01", true).await;
    h.press(KeyCode::Tab);
    wait_for(&mut h, "Send answer", true).await;
    h.press(KeyCode::Tab);
    h.press(KeyCode::Enter);
    let reply = reply_of(held).await;
    assert_eq!(reply["answers"], json!({"Which one?": "Opt01"}), "{reply}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_focus_below_the_fold_scrolls_the_option_into_view() {
    let options: Vec<Value> = (1..=12)
        .map(|i| json!({"label": format!("Opt{i:02}")}))
        .collect();
    let questions = json!([{"question": "Which one?", "header": "Pick", "multi_select": true,
                            "options": options}]);
    let (hub, _dir, mut h, held) = board_with_question_at(questions, 16).await;
    open_panel_short(&mut h).await;
    assert!(!h.screen().contains("Opt12"), "{}", h.screen());
    for _ in 0..11 {
        h.press(KeyCode::Tab);
    }
    wait_for(&mut h, "Opt12", true).await;
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_question_shows_its_header_once() {
    let (hub, _dir, mut h, _held) = board_with_question(colour()).await;
    open_panel(&mut h).await;
    let screen = h.screen();
    // The transcript behind the modal has its own copy, marked with a bar.
    let in_modal = screen
        .lines()
        .filter(|l| l.contains("Colour") && !l.contains('┃'));
    assert_eq!(in_modal.count(), 1, "{screen}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_option_preview_shows_under_the_choices() {
    let questions = json!([{"question": "Which layout?", "header": "Layout", "multi_select": false,
        "options": [{"label": "Wide", "preview": "+----+\n|    |"}, {"label": "Tall"}]}]);
    let (hub, _dir, mut h, _held) = board_with_question(questions).await;
    open_panel(&mut h).await;
    let screen = h.screen();
    assert!(screen.contains("+----+"), "{screen}");
    assert!(screen.contains("|    |"), "{screen}");
    hub.handle.stop().await;
}
