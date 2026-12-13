mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use serde_json::json;
use tuidom::event::KeyCode;
use tuidom::terminal::{Graphics, TerminalInfo};
use tuidom_ui::testing::Harness;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 40;

/// A 4×2 PNG, 75 bytes.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x7f, 0xa8, 0x7d,
    0x63, 0x00, 0x00, 0x00, 0x12, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x19, 0x33, 0xa0, 0x0b, 0x00, 0x00, 0x0f, 0x21, 0x0f, 0xf1, 0x04, 0x37, 0xc6, 0x9f, 0x00,
    0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

const CHIP: &str = "PNG 4×2 · 75 B";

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

/// The pixel sizes of the image nodes in the document.
fn drawn(h: &mut Harness) -> Vec<(u32, u32)> {
    h.screen();
    h.document()
        .snapshot()
        .nodes
        .into_iter()
        .filter_map(|n| match n.kind {
            tuidom::NodeKindView::Image { data, .. } => Some((data.width(), data.height())),
            _ => None,
        })
        .collect()
}

#[allow(unsafe_code)]
fn set_opener(script: &Path) {
    // Each test runs in its own process under nextest, so nothing else reads the environment.
    unsafe { std::env::set_var("CLAUDE_TUI_OPENER", script) };
}

#[allow(unsafe_code)]
fn set_runtime_dir(dir: &Path) {
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", dir) };
}

/// A script that writes its argument to `out`.
fn opener(dir: &Path) -> std::path::PathBuf {
    let script = dir.join("opener");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$1\" > {}\n",
            dir.join("opened").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

async fn opened(dir: &Path) -> String {
    let out = dir.join("opened");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let text = std::fs::read_to_string(&out).unwrap_or_default();
        if text.ends_with('\n') {
            return text.trim().to_string();
        }
        assert!(Instant::now() < deadline, "the opener never ran");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A hub with session `s1` whose transcript file holds a `Read` result with an image, and the
/// screen on it. The prompt before it names a stored image.
async fn open_session() -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    let transcript = hub.dir.join("s1.jsonl");
    let lines = [
        json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "toolu_read", "name": "Read",
             "input": {"file_path": "/work/alpha/shot.png"}}]}}),
        json!({"type": "user", "message": {"content": [{
            "type": "tool_result", "tool_use_id": "toolu_read",
            "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png",
                         "data": base64(PNG)}}]}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&transcript, text).unwrap();
    hub.hello_with_transcript("s1", "/work/alpha", &transcript)
        .await;
    let stored = hub.dir.join("state").join("images");
    std::fs::create_dir_all(&stored).unwrap();
    std::fs::write(stored.join("c1-1.png"), PNG).unwrap();
    hub.events(
        "s1",
        json!([
            {"type": "row", "uuid": "u0", "at_ms": 0, "role": "user", "door": "prompt",
             "blocks": [{"type": "text",
                         "text": format!("gone\n[Image: {}]", stored.join("c9-1.png").display())}]},
            {"type": "row", "uuid": "u1", "at_ms": 1, "role": "user", "door": "prompt",
             "blocks": [{"type": "text",
                         "text": format!("what is this\n[Image: {}]", stored.join("c1-1.png").display())}]},
            {"type": "row", "uuid": "t1", "at_ms": 3, "role": "assistant", "door": "response",
             "blocks": [{"type": "tool_use", "id": "toolu_read", "name": "Read",
                         "input": {"file_path": "/work/alpha/shot.png"}}]},
            {"type": "row", "uuid": "t2", "at_ms": 4, "role": "user", "door": "tool-result",
             "blocks": [{"type": "tool_result", "tool_use_id": "toolu_read", "is_error": false,
                         "text": "", "images": [{"media_type": "image/png", "bytes": PNG.len()}]}]},
        ]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(WIDTH, HEIGHT, move || ui::root(path));
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "what is this", true).await;
    (hub, dir, h)
}

fn base64(bytes: &[u8]) -> String {
    use std::fmt::Write;
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.write_char(T[((n >> (18 - 6 * i)) & 63) as usize] as char)
                    .unwrap();
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn sixel() -> TerminalInfo {
    TerminalInfo {
        graphics: Graphics {
            sixel: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn images_show_as_chips_without_graphics() {
    let (_hub, _dir, mut h) = open_session().await;
    wait_for(&mut h, &format!("▣ c1-1.png · {CHIP}"), true).await;
    wait_for(&mut h, &format!("▣ shot.png · {CHIP}"), true).await;
    let screen = h.screen();
    assert!(!screen.contains("[Image:"), "{screen}");
    assert!(drawn(&mut h).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_with_sixel_gets_the_image_in_the_chips_place() {
    let (_hub, _dir, mut h) = open_session().await;
    wait_for(&mut h, "▣ c1-1.png", true).await;
    h.runtime().set_terminal_info(sixel());
    let deadline = Instant::now() + Duration::from_secs(30);
    // The prompt's image and the tool's load separately; wait for both.
    while drawn(&mut h).len() < 2 || h.screen().contains("▣ c1-1.png") {
        assert!(
            Instant::now() < deadline,
            "images not drawn:\n{}",
            h.screen()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(drawn(&mut h).iter().all(|d| *d == (4, 2)));
}

#[tokio::test(flavor = "multi_thread")]
async fn v_opens_the_selected_items_images() {
    let (_hub, _dir, mut h) = open_session().await;
    let tools = tempfile::tempdir().unwrap();
    set_opener(&opener(tools.path()));
    set_runtime_dir(tools.path());
    wait_for(&mut h, &format!("▣ shot.png · {CHIP}"), true).await;
    // The tool call is the last item, which is selected.
    h.type_text("v");
    let path = opened(tools.path()).await;
    assert!(path.contains("claude-tui-images"), "{path}");
    assert!(path.ends_with(".png"), "{path}");
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_on_a_chip_opens_it() {
    let (_hub, _dir, mut h) = open_session().await;
    let tools = tempfile::tempdir().unwrap();
    set_opener(&opener(tools.path()));
    set_runtime_dir(tools.path());
    wait_for(&mut h, &format!("▣ c1-1.png · {CHIP}"), true).await;
    h.click_text("▣ c1-1.png");
    let path = opened(tools.path()).await;
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
}

#[tokio::test(flavor = "multi_thread")]
async fn v_on_an_image_that_did_not_load_says_so() {
    let (_hub, _dir, mut h) = open_session().await;
    wait_for(&mut h, "▣ c9-1.png · not_found", true).await;
    h.type_text("k");
    h.type_text("k");
    h.type_text("v");
    wait_for(&mut h, "Image not loaded yet", true).await;
}

#[allow(unsafe_code)]
fn set_clipboard(command: &str) {
    // Each test runs in its own process under nextest, so nothing else reads the environment.
    unsafe { std::env::set_var("CLAUDE_TUI_CLIPBOARD_IMAGE", command) };
}

/// A command-running session `s1` (and an agent `a1` when `agent`), the screen on its transcript.
async fn open_prompt_session(agent: bool) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello_runs_commands("s1", "/work/alpha", "main").await;
    hub.say("s1", "u1", None, "user", "hello there").await;
    if agent {
        hub.events(
            "s1",
            json!([{"type": "agent", "id": "a1", "agent_type": "Explore",
                    "description": "look around", "status": "running"}]),
        )
        .await;
    }
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(WIDTH, HEIGHT, move || ui::root(path));
    wait_for(&mut h, "alpha", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    (hub, dir, h)
}

fn png_file(dir: &Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, PNG).unwrap();
    path
}

fn type_line(h: &mut Harness, text: &str) {
    h.press_with(KeyCode::Enter, tuidom::event::KeyModifiers::ALT);
    h.type_text(text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_line_attaches_its_image_and_goes_with_the_prompt() {
    let (hub, _dir, mut h) = open_prompt_session(false).await;
    let files = tempfile::tempdir().unwrap();
    let shot = png_file(files.path(), "shot.png");
    h.type_text("i");
    h.type_text("describe this");
    type_line(&mut h, &shot.display().to_string());
    wait_for(&mut h, "▣ shot.png · PNG 75 B", true).await;
    h.press(KeyCode::Enter);
    let command = {
        let commands = hub.poll_commands("s1").await;
        assert_eq!(commands.len(), 1, "{commands:?}");
        commands.into_iter().next().unwrap()
    };
    assert_eq!(command["type"], "prompt");
    let text = command["text"].as_str().unwrap();
    assert!(text.starts_with("describe this"), "{text}");
    assert!(!text.contains("shot.png"), "{text}");
    let stored = command["images"].as_array().unwrap();
    assert_eq!(stored.len(), 1, "{command}");
    assert_eq!(
        std::fs::read(stored[0].as_str().unwrap()).unwrap(),
        PNG,
        "{command}"
    );
    assert!(text.contains("[Image: "), "{text}");
    // The row the mod echoes shows the image as a chip, not the path line.
    hub.say("s1", "u2", None, "user", text).await;
    wait_for(&mut h, "· PNG 4×2 · 75 B", true).await;
    wait_for(&mut h, "▣ shot.png", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_v_attaches_the_clipboards_image_and_backspace_drops_it() {
    let (hub, _dir, mut h) = open_prompt_session(false).await;
    let files = tempfile::tempdir().unwrap();
    let shot = png_file(files.path(), "clip.png");
    set_clipboard(&format!("cat {}", shot.display()));
    h.type_text("i");
    h.press_with(KeyCode::Char('v'), tuidom::event::KeyModifiers::CONTROL);
    wait_for(&mut h, "▣ clipboard 1 · PNG 75 B", true).await;
    h.press(KeyCode::Backspace);
    wait_for(&mut h, "▣ clipboard 1", false).await;
    h.press_with(KeyCode::Char('v'), tuidom::event::KeyModifiers::CONTROL);
    wait_for(&mut h, "▣ clipboard 2 · PNG 75 B", true).await;
    // A prompt of the image alone may be sent.
    h.press(KeyCode::Enter);
    let commands = hub.poll_commands("s1").await;
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(commands[0]["images"].as_array().unwrap().len(), 1);
    assert!(
        commands[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("[Image: ")
    );
    wait_for(&mut h, "▣ clipboard 2", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_big_file_and_a_fifth_image_are_refused_with_their_reasons() {
    let (hub, _dir, mut h) = open_prompt_session(false).await;
    let files = tempfile::tempdir().unwrap();
    let big = files.path().join("big.png");
    let mut bytes = PNG.to_vec();
    bytes.resize(6 * 1024 * 1024, 0);
    std::fs::write(&big, bytes).unwrap();
    h.type_text("i");
    h.type_text("look");
    type_line(&mut h, &big.display().to_string());
    wait_for(&mut h, "▣ big.png · too big", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Not sent · big.png · too big", true).await;
    hub.poll_empty("s1").await;

    // Drop the big one: select its line and replace the text.
    let (hub, _dir, mut h) = {
        drop((hub, h));
        open_prompt_session(false).await
    };
    h.type_text("i");
    h.type_text("five");
    for n in 1..=5 {
        let p = png_file(files.path(), &format!("p{n}.png"));
        type_line(&mut h, &p.display().to_string());
    }
    wait_for(&mut h, "▣ p5.png · too many", true).await;
    assert!(h.screen().contains("▣ p4.png · PNG 75 B"), "{}", h.screen());
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Not sent · p5.png · too many", true).await;
    hub.poll_empty("s1").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_typed_first_gets_no_menu_and_is_sent_as_an_image() {
    let (hub, _dir, mut h) = open_prompt_session(false).await;
    let files = tempfile::tempdir().unwrap();
    let shot = png_file(files.path(), "first.png");
    h.type_text("i");
    h.type_text(&shot.display().to_string());
    wait_for(&mut h, "▣ first.png · PNG 75 B", true).await;
    let screen = h.screen();
    assert!(!screen.contains("Loading commands"), "{screen}");
    h.press(KeyCode::Enter);
    let commands = hub.poll_commands("s1").await;
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(commands[0]["images"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_row_shows_a_count_not_the_image_lines() {
    let (hub, _dir, mut h) = open_prompt_session(false).await;
    let files = tempfile::tempdir().unwrap();
    let shot = png_file(files.path(), "shot.png");
    h.type_text("i");
    h.type_text("describe this");
    type_line(&mut h, &shot.display().to_string());
    h.press(KeyCode::Enter);
    let commands = hub.poll_commands("s1").await;
    assert_eq!(commands.len(), 1, "{commands:?}");
    wait_for(&mut h, "describe this · 1 image", true).await;
    assert!(!h.screen().contains("[Image:"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_to_an_agent_with_an_image_is_not_sent() {
    let (hub, _dir, mut h) = open_prompt_session(true).await;
    wait_for(&mut h, "look around", true).await;
    let files = tempfile::tempdir().unwrap();
    let shot = png_file(files.path(), "shot.png");
    h.type_text("l");
    h.type_text("j");
    h.type_text("i");
    wait_for(&mut h, "Note to this agent", true).await;
    h.type_text("see this");
    type_line(&mut h, &shot.display().to_string());
    wait_for(&mut h, "▣ shot.png · PNG 75 B", true).await;
    h.press(KeyCode::Enter);
    wait_for(
        &mut h,
        "Not sent · images go to the main conversation",
        true,
    )
    .await;
    hub.poll_empty("s1").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_palette_offers_the_selected_items_images() {
    let (_hub, _dir, mut h) = open_session().await;
    wait_for(&mut h, &format!("▣ shot.png · {CHIP}"), true).await;
    h.press_with(KeyCode::Char('p'), tuidom::event::KeyModifiers::CONTROL);
    wait_for(&mut h, "Type a command", true).await;
    h.type_text("Images");
    wait_for(&mut h, "Images of the selected item", true).await;
}
