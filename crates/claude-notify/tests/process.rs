use claude_notify::process;

#[test]
fn ancestors_start_with_the_parent() {
    let ancestors = process::ancestors();
    let parent = process::key(std::os::unix::process::parent_id()).unwrap();
    assert_eq!(ancestors.first(), Some(&parent));
    assert!(!ancestors.contains(&process::key(std::process::id()).unwrap()));
}

#[test]
fn a_key_is_the_pid_and_its_start_time() {
    let pid = std::process::id();
    let key = process::key(pid).unwrap();
    let (p, start) = key.split_once(':').unwrap();
    assert_eq!(p, pid.to_string());
    assert!(start.parse::<u64>().unwrap() > 0);
    assert_eq!(process::key(pid), Some(key), "stable");
    assert_eq!(process::key(u32::MAX), None);
}
