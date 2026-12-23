mod common;

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use tuidom::event::KeyCode;
use tuidom_ui::testing::Harness;

fn git(dir: &Path, step: u64, args: &[&str]) {
    let date = format!("{} +0000", 1_600_000_000 + step * 60);
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@x")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@x")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

/// first, second, a branch with "feature work", third on main, and the merge of the branch.
fn repo_with_merge() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, 0, &["init", "-q", "-b", "main"]);
    write(p, "a.txt", "one\n");
    git(p, 1, &["add", "."]);
    git(p, 1, &["commit", "-q", "-m", "first"]);
    write(p, "a.txt", "one\ntwo\n");
    git(p, 2, &["commit", "-q", "-am", "second"]);
    git(p, 3, &["checkout", "-q", "-b", "feat"]);
    write(p, "c.txt", "feature line\n");
    git(p, 3, &["add", "."]);
    git(p, 3, &["commit", "-q", "-m", "feature work"]);
    git(p, 4, &["checkout", "-q", "main"]);
    write(p, "a.txt", "one\ntwo\nthree\n");
    git(p, 4, &["commit", "-q", "-am", "third"]);
    git(
        p,
        5,
        &["merge", "-q", "--no-ff", "-m", "Merge feat", "feat"],
    );
    dir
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

/// The session `s1` runs in `repo`; the screen is on its git view.
async fn git_screen(
    repo: &Path,
    width: u16,
    page: u32,
) -> (common::TempHub, tempfile::TempDir, Harness) {
    let hub = common::start("testbox").await;
    hub.hello("s1", repo.to_str().unwrap(), "main").await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(width, 36, move || ui::root_paged(path, page));
    wait_for(&mut h, "● main", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "Message the session", true).await;
    h.type_text("L");
    wait_for(&mut h, "Git", true).await;
    (hub, dir, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_shows_lanes_for_a_merge_and_its_branch() {
    let repo = repo_with_merge();
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    for subject in ["feature work", "third", "second", "first"] {
        assert!(screen.contains(subject), "{subject}:\n{screen}");
    }
    assert!(screen.contains("(main)"), "the branch label:\n{screen}");
    assert!(screen.contains("●─╮"), "the merge opens a lane:\n{screen}");
    let branch = screen.lines().find(|l| l.contains("feature work")).unwrap();
    assert!(
        branch.contains("│╱●"),
        "the branch joins its base:\n{screen}"
    );
    assert!(screen.contains("Ann"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_lists_its_files_and_a_file_opens_its_diff() {
    let repo = repo_with_merge();
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "c.txt", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("Ann"), "the author:\n{screen}");
    assert!(screen.contains("+1 −0"), "the counts:\n{screen}");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "+feature line", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains("@@"), "{screen}");
    // Esc steps back one level at a time.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "+feature line", false).await;
    assert!(h.screen().contains("c.txt"));
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Merge feat", true).await;
    assert!(h.screen().contains("third"));
}

fn fg(h: &mut Harness, text: &str) -> String {
    let (x, y) = h.find_text(text).unwrap_or_else(|| panic!("{text}"));
    format!("{:?}", h.cell(x, y).unwrap().fg)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_diff_has_muted_numbers_and_toned_lines() {
    let repo = repo_with_merge();
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    // third: a.txt gained a line
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "a.txt", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "+three", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    assert!(screen.contains(" two"), "context line:\n{screen}");
    let add = fg(&mut h, "+three");
    let ctx = fg(&mut h, " two");
    assert_ne!(add, ctx, "an added line is toned");
    let (x, y) = h.find_text("+three").unwrap();
    let number = h
        .cell(x - 3, y)
        .map(|c| format!("{:?}", c.fg))
        .expect("a number cell");
    assert_ne!(
        number, add,
        "the numbers are muted, not toned like the text"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_changes_tab_lists_each_section_and_opens_an_unstaged_diff() {
    let repo = repo_with_merge();
    let p = repo.path();
    write(p, "s.txt", "staged\n");
    git(p, 6, &["add", "s.txt"]);
    write(p, "a.txt", "one\ntwo\nthree\nfour\n");
    write(p, "u.txt", "loose\n");
    let (_hub, _dir, mut h) = git_screen(p, 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    h.type_text("l");
    wait_for(&mut h, "untracked", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    for needle in ["staged", "unstaged", "s.txt", "a.txt", "u.txt", "main"] {
        assert!(screen.contains(needle), "{needle}:\n{screen}");
    }
    h.type_text("j");
    h.press(KeyCode::Enter);
    wait_for(&mut h, "+four", true).await;
    h.press(KeyCode::Esc);
    wait_for(&mut h, "+four", false).await;
    assert!(h.screen().contains("untracked"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_is_not_a_repo_says_so() {
    let plain = tempfile::tempdir().unwrap();
    let (_hub, _dir, mut h) = git_screen(plain.path(), 120, 200).await;
    wait_for(&mut h, "isn't in a git repository", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_fits_80_columns() {
    let repo = repo_with_merge();
    let (_hub, _dir, mut h) = git_screen(repo.path(), 80, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    let screen = h.screen();
    eprintln!("{screen}");
    for line in screen.lines() {
        assert!(line.chars().count() <= 80, "{line:?}");
    }
    assert!(screen.contains("feature work"), "{screen}");
}

/// `n` commits on main, `commit 01` the oldest. Made by one `git fast-import`: three processes per
/// commit took over a minute on a loaded machine.
fn long_repo(n: u64) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, 0, &["init", "-q", "-b", "main"]);
    let mut stream = String::new();
    for i in 1..=n {
        let message = format!("commit {i:02}\n");
        let text = format!("{i}\n");
        stream += &format!(
            "commit refs/heads/main\ncommitter Ann <ann@x> {} +0000\ndata {}\n{message}\
             M 100644 inline a.txt\ndata {}\n{text}\n",
            1_600_000_000 + i * 60,
            message.len(),
            text.len(),
        );
    }
    let mut import = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(p)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = import.stdin.take().unwrap();
    stdin.write_all(stream.as_bytes()).unwrap();
    drop(stdin);
    assert!(import.wait().unwrap().success());
    git(p, 0, &["reset", "-q", "--hard"]);
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn the_selection_stays_in_view_while_pages_come_in() {
    let repo = long_repo(200);
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 70).await;
    wait_for(&mut h, "commit 200", true).await;
    // The first page's last row, then the next page arriving under it.
    h.type_text("G");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let screen = h.screen();
    let selected = screen.lines().find(|l| l.contains('┃')).unwrap_or_default();
    assert!(selected.contains("commit 131"), "{screen}");
    let start = Instant::now();
    while !h.screen().contains("commit 01") {
        assert!(start.elapsed() < Duration::from_secs(30), "{}", h.screen());
        h.type_text("G");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    h.type_text("G");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let screen = h.screen();
    let selected = screen.lines().find(|l| l.contains('┃')).unwrap_or_default();
    assert!(selected.contains("commit 01"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_asks_the_next_page_when_the_view_reaches_the_end() {
    let repo = long_repo(130);
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 70).await;
    wait_for(&mut h, "commit 130", true).await;
    // The wheel moves the view and not the selection. Only 70 commits are loaded at first, so
    // reaching the oldest takes the view to the end of each page, which asks for the next.
    let start = Instant::now();
    while !h.screen().contains("commit 01") {
        assert!(start.elapsed() < Duration::from_secs(30), "{}", h.screen());
        h.scroll(60, 12, -3);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!h.screen().contains("commit 130"));
}

#[tokio::test(flavor = "multi_thread")]
async fn on_a_wide_screen_the_subject_shows_what_the_fixed_width_cut() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, 0, &["init", "-q", "-b", "main"]);
    write(p, "a.txt", "one\n");
    git(p, 1, &["add", "."]);
    let subject = "a subject long enough that thirty-four cells would have cut it short ENDMARK";
    git(p, 1, &["commit", "-q", "-m", subject]);
    let (_hub, _dir, mut h) = git_screen(p, 200, 200).await;
    wait_for(&mut h, "ENDMARK", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_lanes_draw_in_two_colours() {
    let repo = repo_with_merge();
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    // The selected row draws in the selection's colours, so move off the merge's row.
    h.type_text("j");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let node = fg(&mut h, "●");
    let corner = fg(&mut h, "╮");
    assert_ne!(node, corner, "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merge_shows_its_parents_and_a_key_opens_the_second() {
    let repo = repo_with_merge();
    let (_hub, _dir, mut h) = git_screen(repo.path(), 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "merge of", true).await;
    let screen = h.screen();
    assert!(screen.contains("(main)"), "the refs:\n{screen}");
    assert!(screen.contains("1 2 parent"), "{screen}");
    // The second parent is the branch's commit.
    h.type_text("2");
    wait_for(&mut h, "feature work", true).await;
    wait_for(&mut h, "c.txt", true).await;
    assert!(!h.screen().contains("merge of"), "{}", h.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_status_change_shows_on_the_next_visit_without_a_reload() {
    let repo = repo_with_merge();
    let p = repo.path();
    let (_hub, _dir, mut h) = git_screen(p, 120, 200).await;
    wait_for(&mut h, "Merge feat", true).await;
    h.type_text("l");
    wait_for(&mut h, "Changes", true).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!h.screen().contains("fresh.txt"), "{}", h.screen());
    write(p, "fresh.txt", "new\n");
    // Out to the session and back in: the changes are asked again.
    h.press(KeyCode::Esc);
    wait_for(&mut h, "Message the session", true).await;
    h.type_text("L");
    wait_for(&mut h, "Git", true).await;
    h.type_text("l");
    wait_for(&mut h, "fresh.txt", true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_diff_line_wraps_and_w_unwraps_it() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, 0, &["init", "-q", "-b", "main"]);
    write(p, "a.txt", "one\n");
    git(p, 1, &["add", "."]);
    git(p, 1, &["commit", "-q", "-m", "first"]);
    let long = format!("{}TAILMARK", "word ".repeat(30));
    write(p, "a.txt", &format!("one\n{long}\n"));
    git(p, 2, &["commit", "-q", "-am", "second"]);
    let (_hub, _dir, mut h) = git_screen(p, 80, 200).await;
    wait_for(&mut h, "second", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "a.txt", true).await;
    h.press(KeyCode::Enter);
    wait_for(&mut h, "TAILMARK", true).await;
    assert!(h.screen().contains("w wrap"), "{}", h.screen());
    h.type_text("w");
    wait_for(&mut h, "TAILMARK", false).await;
    h.type_text("w");
    wait_for(&mut h, "TAILMARK", true).await;
}
