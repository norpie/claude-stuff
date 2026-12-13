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
    let (hub, dir, mut h) = session_board(&questions, height).await;
    let held = hub.ask("s1", "q1", questions);
    wait_for(&mut h, "1 open question", true).await;
    (hub, dir, h, held)
}

/// A paired hub with a session `s1` that has said a few things and whose transcript has the
/// `AskUserQuestion` call row for `questions`, on the board; nothing is asked yet.
async fn session_board(
    questions: &Value,
    height: u16,
) -> (common::TempHub, tempfile::TempDir, Harness) {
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
    (hub, dir, h)
}

/// The hint line of a one-question card with two options and Other.
const PICK: &str = "1-3 pick";

/// From the board through the inbox to the card on the question, which has the keys.
async fn open_card(h: &mut Harness, hint: &str) {
    h.type_text("A");
    wait_for(h, "Inbox", true).await;
    h.press(KeyCode::Enter);
    wait_for(h, hint, true).await;
}

/// Opens the session `s1` from the board and puts `draft` in its prompt box.
async fn session_with_draft(h: &mut Harness, draft: &str) {
    h.press(KeyCode::Enter);
    wait_for(h, "Message the session", true).await;
    h.type_text("i");
    h.type_text(draft);
    wait_for(h, draft, true).await;
}

fn two_questions() -> Value {
    json!([
        {"question": "Which model?", "header": "Model", "multi_select": false,
         "options": [{"label": "a"}, {"label": "b"}]},
        {"question": "Which scope?", "header": "Scope", "multi_select": false,
         "options": [{"label": "c"}, {"label": "d"}]}
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_question_shows_in_the_count_the_inbox_and_its_transcript() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    assert!(h.screen().contains("1 open question"), "{}", h.screen());

    h.type_text("A");
    wait_for(&mut h, "Colour: Which colour?", true).await;
    let screen = h.screen();
    assert!(screen.contains("testbox"), "{screen}");
    assert!(screen.contains("alpha"), "{screen}");
    assert!(screen.contains("main"), "{screen}");

    // Enter opens the question in its session, with its card.
    h.press(KeyCode::Enter);
    wait_for(&mut h, PICK, true).await;
    let screen = h.screen();
    assert!(screen.contains("answering below"), "{screen}");
    assert!(screen.contains("• Red — warm"), "{screen}");
    assert!(screen.contains("1 Red  warm"), "{screen}");
    assert!(!screen.contains("Message the session"), "{screen}");

    // Esc leaves the session for the board, whose count is still there.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    assert!(h.screen().contains("1 open question"));
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_replaces_the_box_and_takes_the_keys_the_box_had() {
    let (hub, _dir, mut h) = session_board(&colour(), HEIGHT).await;
    wait_for(&mut h, "alpha", true).await;
    session_with_draft(&mut h, "draft").await;
    let held = hub.ask("s1", "q1", colour());
    wait_for(&mut h, PICK, true).await;
    let screen = h.screen();
    assert!(!screen.contains("Message the session"), "{screen}");
    assert!(!screen.contains("draft"), "{screen}");

    // The card has the keys: a digit picks.
    h.type_text("1");
    let reply = reply_of(held).await;
    assert_eq!(reply["answers"], json!({"Which colour?": "Red"}), "{reply}");

    // The box is back with its draft, and the keys went back to it in normal mode: `i` types.
    wait_for(&mut h, PICK, false).await;
    wait_for(&mut h, "draft", true).await;
    wait_for(&mut h, "normal", true).await;
    h.type_text("A");
    h.type_text("x");
    wait_for(&mut h, "draftx", true).await;
    hub.handle.stop().await;
}

/// After a digit sends the answer the box has the keys in normal mode, so the list is one Esc
/// away (not the three of insert, normal, out).
#[tokio::test(flavor = "multi_thread")]
async fn after_an_answer_one_esc_reaches_the_list() {
    let (hub, _dir, mut h) = session_board(&colour(), HEIGHT).await;
    wait_for(&mut h, "alpha", true).await;
    session_with_draft(&mut h, "draft").await;
    let held = hub.ask("s1", "q1", colour());
    wait_for(&mut h, PICK, true).await;
    h.type_text("1");
    reply_of(held).await;
    wait_for(&mut h, PICK, false).await;
    wait_for(&mut h, "normal", true).await;
    let mut escapes = 0;
    while !h.screen().contains("i message") {
        assert!(escapes < 2, "more than two Esc:\n{}", h.screen());
        h.press(KeyCode::Esc);
        escapes += 1;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    eprintln!("Esc presses to the list: {escapes}");
    assert!(escapes <= 2, "{escapes}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_from_the_list_shows_the_session_with_the_card_focused() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    h.type_text("a");
    wait_for(&mut h, PICK, true).await;
    h.type_text("2");
    let reply = reply_of(held).await;
    assert_eq!(
        reply["answers"],
        json!({"Which colour?": "Blue"}),
        "{reply}"
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_digit_picks_a_single_select_answer_and_sends_it() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_card(&mut h, PICK).await;
    h.type_text("1");

    let reply = reply_of(held).await;
    assert_eq!(reply["status"], "answered", "{reply}");
    assert_eq!(reply["answers"], json!({"Which colour?": "Red"}));
    wait_for(&mut h, PICK, false).await;
    wait_for(&mut h, "→ Red", true).await;
    // The box has the keys again: Esc leaves it, then the transcript.
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    wait_for(&mut h, "enter open", true).await;
    wait_for(&mut h, "open question", false).await;
    h.type_text("A");
    wait_for(&mut h, "No open questions", true).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn j_and_enter_pick_the_highlighted_option() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_card(&mut h, PICK).await;
    h.type_text("j");
    wait_for(&mut h, "▸ 2 Blue", true).await;
    h.press(KeyCode::Enter);
    let reply = reply_of(held).await;
    assert_eq!(
        reply["answers"],
        json!({"Which colour?": "Blue"}),
        "{reply}"
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multi_select_answer_joins_the_picked_labels() {
    let (hub, _dir, mut h, held) = board_with_question(letters()).await;
    open_card(&mut h, "1-4 toggle").await;
    assert!(h.screen().contains("[ ] 1 A"), "{}", h.screen());

    // A by digit, C by moving and Space; B stays off.
    h.type_text("1");
    wait_for(&mut h, "[x] 1 A", true).await;
    h.type_text("jj");
    h.type_text(" ");
    wait_for(&mut h, "[x] 3 C", true).await;
    assert!(h.screen().contains("[ ] 2 B"), "{}", h.screen());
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
    open_card(&mut h, PICK).await;
    h.type_text("3");
    wait_for(&mut h, "type the answer", true).await;
    h.type_text("Green");
    wait_for(&mut h, "Green", true).await;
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
async fn escape_in_the_other_field_goes_back_to_the_options() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_card(&mut h, PICK).await;
    h.type_text("3");
    wait_for(&mut h, "type the answer", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "type the answer", false).await;
    assert!(h.screen().contains(PICK), "{}", h.screen());
    // The card has the keys again.
    h.type_text("2");
    let reply = reply_of(held).await;
    assert_eq!(
        reply["answers"],
        json!({"Which colour?": "Blue"}),
        "{reply}"
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_questions_walk_to_submit_and_nothing_is_sent_before() {
    let (hub, _dir, mut h, held) = board_with_question(two_questions()).await;
    open_card(&mut h, PICK).await;
    assert!(
        h.screen().contains("[Model] · Scope · Submit"),
        "{}",
        h.screen()
    );
    h.type_text("1");
    wait_for(&mut h, "Which scope?", true).await;
    assert!(
        h.screen().contains("Model ✓ · [Scope] · Submit"),
        "{}",
        h.screen()
    );
    h.type_text("2");
    wait_for(&mut h, "Model  a", true).await;
    assert!(h.screen().contains("Scope  d"), "{}", h.screen());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!held.is_finished(), "nothing is sent before Submit");

    h.press(KeyCode::Enter);
    let reply = reply_of(held).await;
    assert_eq!(
        reply["answers"],
        json!({"Which model?": "a", "Which scope?": "d"}),
        "{reply}"
    );
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tab_from_the_last_page_leaves_the_card() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_card(&mut h, PICK).await;
    h.press(KeyCode::Tab);
    // The card no longer has the keys, so a digit picks nothing.
    h.type_text("1");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!held.is_finished());
    hub.answered_in_terminal("s1", "q1", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_asked_by_an_agent_shows_on_the_card_in_the_main_conversation() {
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
    h.type_text("A");
    wait_for(&mut h, "Explore", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Explore asks", true).await;
    hub.answered_in_terminal("s1", "qa", json!({})).await;
    reply_of(held).await;
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_settled_elsewhere_removes_the_card_and_says_so() {
    let (hub, _dir, mut h) = session_board(&colour(), HEIGHT).await;
    wait_for(&mut h, "alpha", true).await;
    session_with_draft(&mut h, "draft").await;
    let held = hub.ask("s1", "q1", colour());
    wait_for(&mut h, PICK, true).await;

    hub.answered_in_terminal("s1", "q1", json!({"Which colour?": "Blue"}))
        .await;
    wait_for(&mut h, PICK, false).await;
    wait_for(&mut h, "→ Blue", true).await;
    wait_for(&mut h, "draft", true).await;
    // The footer's note, besides the transcript row's own word.
    let screen = h.screen();
    let said = screen
        .lines()
        .filter(|l| l.contains("Answered in terminal"))
        .count();
    assert!(said >= 2, "{screen}");
    let reply = reply_of(held).await;
    assert_eq!(reply["status"], "closed", "{reply}");
    hub.handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_cannot_go_says_so_on_the_card_and_keeps_the_pick() {
    let (hub, _dir, mut h, held) = board_with_question(colour()).await;
    open_card(&mut h, PICK).await;
    hub.handle.stop().await;
    h.type_text("1");
    wait_for(&mut h, "Machine offline", true).await;
    let screen = h.screen();
    assert!(screen.contains(PICK), "{screen}");
    assert!(screen.contains("● 1 Red"), "{screen}");
    held.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_option_preview_shows_under_the_choices() {
    let questions = json!([{"question": "Which layout?", "header": "Layout", "multi_select": false,
        "options": [{"label": "Wide", "preview": "+----+\n|    |"}, {"label": "Tall"}]}]);
    let (hub, _dir, mut h, _held) = board_with_question(questions).await;
    open_card(&mut h, PICK).await;
    let screen = h.screen();
    assert!(screen.contains("+----+"), "{screen}");
    assert!(screen.contains("|    |"), "{screen}");
    hub.handle.stop().await;
}
