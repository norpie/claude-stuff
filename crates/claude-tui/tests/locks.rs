mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

use common::{Sleepers, local_ago, write_lock_record};

const STARTED: &str = "2026-12-14 10:00:00";

async fn mount(hub: &common::TempHub, width: u16, height: u16) -> (tempfile::TempDir, Harness) {
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let h = Harness::new(width, height, move || ui::root(path));
    (dir, h)
}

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

/// The first row of the screen that holds `needle`.
fn row_with(h: &mut Harness, needle: &str) -> String {
    let screen = h.screen();
    screen
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no row with {needle:?}:\n{screen}"))
        .to_string()
}

fn record(locks: &Path, name: &str, pid: u32, session: &str, command: &str, extra: &[&str]) {
    write_lock_record(locks, name, pid, session, STARTED, command, extra);
}

/// A queue ticket as `workflow-lock` writes it: the six common lines, the time and the kind.
#[allow(clippy::too_many_arguments)]
fn ticket(
    locks: &Path,
    base: &str,
    class: u8,
    seq: u32,
    pid: u32,
    session: &str,
    command: &str,
    kind: &str,
) {
    record(
        locks,
        &format!("{base}.{class}{seq:012}.ticket"),
        pid,
        session,
        command,
        &[&local_ago(60), kind],
    );
}

/// A hub with locks and a mounted TUI on its view of them; `K` opens it.
async fn open_view(
    width: u16,
    height: u16,
) -> (
    common::TempHub,
    std::path::PathBuf,
    std::path::PathBuf,
    tempfile::TempDir,
    Harness,
) {
    let (hub, locks, sessions) = common::start_with_locks("testbox").await;
    let (dir, mut h) = mount(&hub, width, height).await;
    h.type_text("K");
    wait_for(&mut h, "Locks and landings", true).await;
    (hub, locks, sessions, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_shows_in_the_view_and_on_the_side_line() {
    let (_hub, locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    wait_for(&mut h, "No locks held and no landings running", true).await;
    let mut kids = Sleepers::new();
    let pid = kids.spawn();
    record(
        &locks,
        &format!("machine.lock.{pid}.holder"),
        pid,
        "worker one",
        "--build cargo test",
        &[&local_ago(5)],
    );
    wait_for(&mut h, "cargo test", true).await;
    let row = row_with(&mut h, "cargo test");
    for needle in ["build", "claude", "worker one"] {
        assert!(row.contains(needle), "{needle}: {row}");
    }
    let screen = h.screen();
    assert!(screen.contains("machine"), "{screen}");
    assert!(screen.contains("testbox"), "{screen}");
    assert!(screen.contains("1 held"), "{screen}");
    assert!(!screen.contains("--build"), "{screen}");
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Locks and landings", false).await;
    wait_for(&mut h, "Locks  build", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_waiter_is_queued_and_then_holds() {
    let (_hub, locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    let mut kids = Sleepers::new();
    let (a, b) = (kids.spawn(), kids.spawn());
    record(
        &locks,
        &format!("machine.lock.{a}.holder"),
        a,
        "w1",
        "--build cargo first",
        &[&local_ago(30)],
    );
    record(
        &locks,
        &format!("machine.lock.{b}.waiter"),
        b,
        "w2",
        "--build cargo second",
        &[&local_ago(10)],
    );
    wait_for(&mut h, "queued", true).await;
    let row = row_with(&mut h, "cargo second");
    assert!(row.contains("queued"), "{row}");
    assert!(
        row_with(&mut h, "cargo first").contains("build"),
        "{}",
        h.screen()
    );
    wait_for(&mut h, "1 queued", true).await;

    record(
        &locks,
        &format!("machine.lock.{b}.holder"),
        b,
        "w2",
        "--build cargo second",
        &[&local_ago(1)],
    );
    std::fs::remove_file(locks.join(format!("machine.lock.{b}.waiter"))).unwrap();
    std::fs::remove_file(locks.join(format!("machine.lock.{a}.holder"))).unwrap();
    wait_for(&mut h, "queued", false).await;
    wait_for(&mut h, "cargo first", false).await;
    let row = row_with(&mut h, "cargo second");
    assert!(row.contains("build"), "{row}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticketed_waiter_moves_up_when_the_ticket_ahead_goes() {
    let (_hub, locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    let mut kids = Sleepers::new();
    let (a, b) = (kids.spawn(), kids.spawn());
    ticket(
        &locks,
        "machine",
        1,
        1,
        a,
        "w1",
        "--quiet cargo ahead",
        "alone",
    );
    ticket(
        &locks,
        "machine",
        1,
        2,
        b,
        "w2",
        "--quiet cargo behind",
        "alone",
    );
    wait_for(&mut h, "cargo behind", true).await;
    assert!(
        row_with(&mut h, "cargo behind").contains("2nd"),
        "{}",
        h.screen()
    );
    assert!(
        row_with(&mut h, "cargo ahead").contains("1st"),
        "{}",
        h.screen()
    );
    std::fs::remove_file(locks.join(format!("machine.1{:012}.ticket", 1))).unwrap();
    wait_for(&mut h, "cargo ahead", false).await;
    assert!(
        row_with(&mut h, "cargo behind").contains("1st"),
        "{}",
        h.screen()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hold_past_its_limit_is_marked_and_a_long_build_is_not() {
    let (_hub, locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    let mut kids = Sleepers::new();
    let (a, b) = (kids.spawn(), kids.spawn());
    record(
        &locks,
        &format!("need-note20.lock.{a}.holder"),
        a,
        "w1",
        "--need note20 sleepx",
        &[&local_ago(12 * 60 + 10)],
    );
    record(
        &locks,
        &format!("machine.lock.{b}.holder"),
        b,
        "w2",
        "--build buildy",
        &[&local_ago(12 * 60 + 10)],
    );
    wait_for(&mut h, "sleepx", true).await;
    wait_for(&mut h, "buildy", true).await;
    let long = row_with(&mut h, "sleepx");
    assert!(long.contains("!12m"), "{long}");
    let build = row_with(&mut h, "buildy");
    assert!(build.contains("12m") && !build.contains('!'), "{build}");
    let screen = h.screen();
    assert!(screen.contains("1 long"), "{screen}");
    assert!(screen.contains("note20"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_landing_shows_its_step_as_it_changes() {
    let (_hub, locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    let mut kids = Sleepers::new();
    let pid = kids.spawn();
    let land = |step: &str| {
        record(
            &locks,
            &format!("land.{pid}.run"),
            pid,
            "lead",
            "workflow-land worktree-x",
            &[&local_ago(70), "worktree-x", step],
        );
    };
    land("rebasing");
    wait_for(&mut h, "rebasing", true).await;
    let row = row_with(&mut h, "rebasing");
    assert!(row.contains("worktree-x") && row.contains("1m"), "{row}");
    assert!(h.screen().contains("Landings"));
    assert!(h.screen().contains("1 landing"));
    land("checking");
    wait_for(&mut h, "checking", true).await;
    wait_for(&mut h, "rebasing", false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_on_a_row_with_a_session_opens_it() {
    let (hub, locks, sessions) = common::start_with_locks("testbox").await;
    hub.hello("sess-link", "/work/alpha", "main").await;
    std::fs::write(
        sessions.join(format!("{}.json", std::process::id())),
        r#"{"sessionId":"sess-link"}"#,
    )
    .unwrap();
    let mut kids = Sleepers::new();
    let pid = kids.spawn();
    record(
        &locks,
        &format!("machine.lock.{pid}.holder"),
        pid,
        "unrelated",
        "--quiet cargo linked",
        &[&local_ago(20)],
    );
    let (_dir, mut h) = mount(&hub, 120, 30).await;
    wait_for(&mut h, "alpha", true).await;
    h.type_text("K");
    wait_for(&mut h, "cargo linked", true).await;
    h.press(KeyCode::Down);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Locks and landings", false).await;
    let screen = h.screen();
    assert!(screen.contains("alpha"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_held_or_landing_says_so() {
    let (_hub, _locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    wait_for(&mut h, "No locks held and no landings running", true).await;
    assert!(h.screen().contains("none held"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_without_locks_is_not_tracked() {
    let hub = common::start("testbox").await;
    let (_dir, mut h) = mount(&hub, 120, 30).await;
    wait_for(&mut h, "not tracked", true).await;
    h.type_text("K");
    wait_for(&mut h, "No paired hub reports its locks", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_held_time_ticks_without_a_new_record() {
    let (_hub, locks, _sessions, _dir, mut h) = open_view(120, 30).await;
    let mut kids = Sleepers::new();
    let pid = kids.spawn();
    record(
        &locks,
        &format!("machine.lock.{pid}.holder"),
        pid,
        "w1",
        "--quiet cargo tick",
        &[&local_ago(0)],
    );
    wait_for(&mut h, "cargo tick", true).await;
    let first = row_with(&mut h, "cargo tick");
    let started = Instant::now();
    loop {
        if row_with(&mut h, "cargo tick") != first {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the row didn't change within 3 s: {first}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The view with every kind of row, written to `$LOCKS_RENDERS/locks-<width>.txt` when set.
#[tokio::test(flavor = "multi_thread")]
async fn the_view_renders_at_two_widths() {
    let dir = std::env::var_os("LOCKS_RENDERS").map(std::path::PathBuf::from);
    if let Some(dir) = &dir {
        std::fs::create_dir_all(dir).unwrap();
    }
    for (width, height) in [(80u16, 30u16), (160, 45)] {
        let (_hub, locks, _sessions, _dir, mut h) = open_view(width, height).await;
        let mut kids = Sleepers::new();
        let p: Vec<u32> = (0..7).map(|_| kids.spawn()).collect();
        let machine = |n: usize, kind: &str, command: &str, repo: &str, age: i64| {
            record(
                &locks,
                &format!("machine.lock.{}.{kind}", p[n]),
                p[n],
                repo,
                command,
                &[&local_ago(age)],
            );
        };
        machine(0, "holder", "--build cargo nextest run", "worker-a", 250);
        ticket(
            &locks,
            "machine",
            1,
            1,
            p[1],
            "worker-b",
            "--quiet cargo bench",
            "alone",
        );
        ticket(
            &locks,
            "machine",
            1,
            2,
            p[2],
            "worker-c",
            "--quiet cargo clippy",
            "alone",
        );
        machine(6, "waiter", "--quiet cargo old", "worker-g", 100);
        ticket(
            &locks,
            "need-note20",
            0,
            3,
            p[5],
            "worker-f",
            "--first --need note20 adb shell",
            "need",
        );
        record(
            &locks,
            &format!("need-note20.lock.{}.holder", p[3]),
            p[3],
            "worker-d",
            "--need note20 adb install app.apk",
            &[&local_ago(12 * 60 + 10)],
        );
        std::fs::write(locks.join("need-db.lock"), "").unwrap();
        record(
            &locks,
            &format!("land.{}.run", p[4]),
            p[4],
            "lead",
            "workflow-land worktree-x",
            &[&local_ago(70), "worktree-x", "rebasing"],
        );
        wait_for(&mut h, "rebasing", true).await;
        wait_for(&mut h, "2nd", true).await;
        wait_for(&mut h, "adb shell", true).await;
        wait_for(&mut h, "adb install", true).await;
        wait_for(&mut h, "free", true).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let screen = h.screen();
        eprintln!("{width} columns:\n{screen}");
        assert!(screen.contains("!12m"), "{screen}");
        assert!(screen.contains("1st"), "{screen}");
        assert!(screen.contains("2nd"), "{screen}");
        assert!(screen.contains("--first"), "{screen}");
        assert!(screen.contains("3 queued"), "{screen}");
        assert!(screen.contains("not in order"), "{screen}");
        assert!(!screen.contains("no fixed order"), "{screen}");
        assert!(screen.contains("db"), "{screen}");
        if let Some(dir) = &dir {
            std::fs::write(
                dir.join(format!("locks-{width}.txt")),
                format!("{screen}\n"),
            )
            .unwrap();
        }
    }
}
