use std::fs;

use claude_notify::origin::{Origin, host_name, project_name};

#[test]
fn a_directory_inside_a_repo_is_the_repo() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("app");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(repo.join("src/deep")).unwrap();
    assert_eq!(project_name(&repo), "app");
    assert_eq!(project_name(&repo.join("src/deep")), "app");
}

#[test]
fn a_worktree_under_claude_worktrees_is_its_repo() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("claude");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let worktree = repo.join(".claude/worktrees/m3-hooks");
    fs::create_dir_all(worktree.join("crates")).unwrap();
    // A worktree has a `.git` file of its own, which must not win.
    fs::write(
        worktree.join(".git"),
        "gitdir: ../../../.git/worktrees/m3-hooks",
    )
    .unwrap();
    assert_eq!(project_name(&worktree), "claude");
    assert_eq!(project_name(&worktree.join("crates")), "claude");
}

#[test]
fn a_repo_whose_git_is_a_file_counts() {
    let tmp = tempfile::tempdir().unwrap();
    let other = tmp.path().join("linked");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join(".git"), "gitdir: /elsewhere").unwrap();
    assert_eq!(project_name(&other), "linked");
}

#[test]
fn outside_any_repo_it_is_the_directory_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("notes");
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(project_name(&dir), "notes");
}

#[test]
fn the_title_names_host_and_project() {
    let o = Origin::new("jupiter", "claude");
    assert_eq!(
        o.title("waiting for you"),
        "jupiter · claude: waiting for you"
    );
}

#[test]
fn the_host_name_is_short() {
    let h = host_name();
    assert!(!h.is_empty() && !h.contains('.'), "{h}");
}
