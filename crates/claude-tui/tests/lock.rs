use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use claude_tui::hubs;

#[test]
fn a_second_lock_on_the_same_dir_fails_while_the_first_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let first = hubs::lock_dir(dir.path()).unwrap();
    let err = hubs::lock_dir(dir.path()).unwrap_err().to_string();
    assert!(err.contains("another claude-tui is using"), "{err}");
    drop(first);
    // Under `cargo test` the tests share a process, and a child another test forks shares the
    // lock's open file until it execs, so the lock can outlive `drop` for that moment.
    let deadline = Instant::now() + Duration::from_secs(5);
    while let Err(e) = hubs::lock_dir(dir.path()) {
        assert!(Instant::now() < deadline, "still held after drop: {e}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_lock_creates_the_dir() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("a").join("b");
    let _lock = hubs::lock_dir(&inner).unwrap();
    assert!(inner.join(".lock").exists());
}

#[test]
fn the_binary_refuses_a_dir_another_holds() {
    let dir = tempfile::tempdir().unwrap();
    let _held = hubs::lock_dir(dir.path()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-tui"))
        .arg("--dir")
        .arg(dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("claude-tui didn't exit on a held dir");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(!status.success(), "{stderr}");
    assert!(stderr.contains("another claude-tui is using"), "{stderr}");
    assert!(
        stderr.contains("pair a second device into another --dir"),
        "{stderr}"
    );
}

#[test]
fn hubs_lists_without_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let _held = hubs::lock_dir(dir.path()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_claude-tui"))
        .arg("--dir")
        .arg(dir.path())
        .arg("hubs")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("no hub paired"));
}
