//! Folders under the configured roots: resolving a client's path, listing, creating, the git state
//! and the agents a session in a folder can run as. Nothing here reaches outside a root.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::protocol::{AgentChoice, FolderEntry};

/// Longest description an agent choice carries.
const DESCRIPTION_MAX: usize = 300;

/// `~` or `~/...` under `home`; an absolute path as it is. `None` for a relative path, or `~`
/// with no home.
pub fn expand_home(path: &str, home: Option<&Path>) -> Option<PathBuf> {
    let expanded = if path == "~" {
        home?.to_path_buf()
    } else if let Some(rest) = path.strip_prefix("~/") {
        home?.join(rest)
    } else {
        PathBuf::from(path)
    };
    expanded.is_absolute().then_some(expanded)
}

/// A name a path may hold as one of its components.
fn plain_component(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\0'])
}

/// A name a new folder may take: one plain component, not hidden, at most 255 bytes.
pub fn new_folder_name_ok(name: &str) -> bool {
    plain_component(name) && !name.starts_with('.') && name.len() <= 255
}

/// The folder `path` (`/`-separated, empty for the root) names under `root`, canonical. Refused
/// unless every component is a plain name and each step, symlinks followed, stays under the root,
/// so nothing is looked up outside it.
pub fn resolve(root: &Path, path: &str) -> Result<PathBuf, &'static str> {
    let root = root.canonicalize().map_err(io_reason)?;
    let parts: Vec<&str> = if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').collect()
    };
    if !parts.iter().all(|p| plain_component(p)) {
        return Err("bad_path");
    }
    let mut found = root.clone();
    for part in parts {
        found = found.join(part).canonicalize().map_err(io_reason)?;
        if !found.starts_with(&root) {
            return Err("bad_path");
        }
    }
    if !found.is_dir() {
        return Err("not_a_folder");
    }
    Ok(found)
}

fn io_reason(e: std::io::Error) -> &'static str {
    match e.kind() {
        ErrorKind::NotFound => "not_found",
        ErrorKind::NotADirectory => "not_a_folder",
        _ => "read_failed",
    }
}

/// Makes `name` in `parent` (already resolved). Never replaces anything there.
pub fn create(parent: &Path, name: &str) -> Result<PathBuf, &'static str> {
    if !new_folder_name_ok(name) {
        return Err("bad_name");
    }
    let path = parent.join(name);
    match std::fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err("exists"),
        Err(e) => {
            eprintln!("can't create {}: {e}", path.display());
            Err("create_failed")
        }
    }
}

/// The folders in `dir`, hidden ones left out, sorted; a symlink counts when it leads to a folder
/// under `root` (canonical).
pub fn list(dir: &Path, root: &Path) -> std::io::Result<Vec<FolderEntry>> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let folder = kind.is_dir()
            || (kind.is_symlink()
                && path
                    .canonicalize()
                    .is_ok_and(|t| t.starts_with(root) && t.is_dir()));
        if !folder {
            continue;
        }
        let (git, branch) = git_state(&path);
        folders.push(FolderEntry { name, git, branch });
    }
    folders.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(folders)
}

/// Whether `dir` has a `.git` (a folder, or a worktree's `gitdir:` file), and its branch: the one
/// `HEAD` names, or the commit's first 12 hex digits when detached.
pub fn git_state(dir: &Path) -> (bool, Option<String>) {
    let dot = dir.join(".git");
    let git_dir = if dot.is_dir() {
        dot
    } else if dot.is_file() {
        let Some(target) = std::fs::read_to_string(&dot).ok().and_then(|text| {
            text.lines()
                .find_map(|l| l.strip_prefix("gitdir:"))
                .map(|t| dir.join(t.trim()))
        }) else {
            return (true, None);
        };
        target
    } else {
        return (false, None);
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).unwrap_or_default();
    let head = head.trim();
    let branch = if let Some(name) = head.strip_prefix("ref: refs/heads/") {
        Some(name.to_string())
    } else if let Some(other) = head.strip_prefix("ref: ") {
        Some(other.to_string())
    } else if head.len() >= 12 && head.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(head[..12].to_string())
    } else {
        None
    };
    (true, branch)
}

/// The agents a session in `folder` can run as: `.claude/agents/*.md` in the folder and each
/// parent up to `root` (both canonical), nearest first, then `user_dir`'s. The first of a name wins.
pub fn agents(folder: &Path, root: &Path, user_dir: Option<&Path>) -> Vec<AgentChoice> {
    let mut dirs: Vec<(PathBuf, &str)> = folder
        .ancestors()
        .take_while(|d| d.starts_with(root))
        .map(|d| (d.join(".claude").join("agents"), "project"))
        .collect();
    dirs.extend(user_dir.map(|d| (d.to_path_buf(), "user")));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (dir, source) in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file())
            .collect();
        files.sort();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let (name, description) = front_matter(&text);
            let Some(name) = name.or_else(|| {
                file.file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            }) else {
                continue;
            };
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            out.push(AgentChoice {
                name,
                description: shorten(description.unwrap_or_default()),
                source: source.to_string(),
            });
        }
    }
    out
}

fn shorten(text: String) -> String {
    match text.char_indices().nth(DESCRIPTION_MAX) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text,
    }
}

/// `name` and `description` from a Markdown file's front matter. Takes a plain, quoted or folded
/// (`>`, `|`) value, the last joined into one line.
fn front_matter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines().peekable();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut description) = (None, None);
    while let Some(line) = lines.next() {
        if line.trim() == "---" {
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.starts_with(char::is_whitespace) {
            continue;
        }
        let value = value.trim();
        let value = if matches!(value, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
            let mut parts = Vec::new();
            while let Some(next) = lines.peek() {
                if next.starts_with(char::is_whitespace) || next.trim().is_empty() {
                    let part = next.trim();
                    if !part.is_empty() {
                        parts.push(part);
                    }
                    lines.next();
                } else {
                    break;
                }
            }
            parts.join(" ")
        } else {
            unquote(value).to_string()
        };
        match key.trim() {
            "name" => name = Some(value),
            "description" => description = Some(value),
            _ => {}
        }
    }
    (name, description)
}

fn unquote(value: &str) -> &str {
    for q in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(q) && value.ends_with(q) {
            return &value[1..value.len() - 1];
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tree() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::create_dir_all(root.join("Repo/.git")).unwrap();
        std::fs::write(root.join("Repo/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        std::fs::create_dir_all(dir.path().join("outside")).unwrap();
        symlink(dir.path().join("outside"), root.join("out")).unwrap();
        symlink(root.join("a"), root.join("in")).unwrap();
        let root = root.canonicalize().unwrap();
        (dir, root)
    }

    #[test]
    fn home_is_expanded_and_relative_paths_are_refused() {
        let home = Path::new("/home/u");
        assert_eq!(
            expand_home("~/repos", Some(home)),
            Some(PathBuf::from("/home/u/repos"))
        );
        assert_eq!(expand_home("~", Some(home)), Some(PathBuf::from("/home/u")));
        assert_eq!(expand_home("/srv/x", None), Some(PathBuf::from("/srv/x")));
        assert_eq!(expand_home("repos", Some(home)), None);
        assert_eq!(expand_home("~/repos", None), None);
        assert_eq!(expand_home("~other/x", Some(home)), None);
    }

    #[test]
    fn paths_resolve_only_to_folders_under_the_root() {
        let (_dir, root) = tree();
        assert_eq!(resolve(&root, ""), Ok(root.clone()));
        assert_eq!(resolve(&root, "a/b"), Ok(root.join("a/b")));
        assert_eq!(resolve(&root, "in/b"), Ok(root.join("a/b")));
        assert_eq!(resolve(&root, ".hidden"), Ok(root.join(".hidden")));
        for bad in [
            "..",
            "../outside",
            "a/../..",
            "a/./b",
            "./a",
            "/etc",
            "a//b",
            "a/",
            "out",
            "out/x",
        ] {
            assert_eq!(resolve(&root, bad), Err("bad_path"), "{bad}");
        }
        assert_eq!(resolve(&root, "nope"), Err("not_found"));
        assert_eq!(resolve(&root, "file.txt"), Err("not_a_folder"));
        assert_eq!(resolve(&root, "file.txt/x"), Err("not_a_folder"));
        assert_eq!(resolve(&root.join("missing"), ""), Err("not_found"));
    }

    #[test]
    fn a_listing_has_folders_and_inside_links_with_their_git_state() {
        let (_dir, root) = tree();
        let got = list(&root, &root).unwrap();
        let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a", "in", "Repo"]);
        assert!(!got[0].git);
        assert!(got[2].git);
        assert_eq!(got[2].branch.as_deref(), Some("main"));
    }

    #[test]
    fn git_state_reads_detached_heads_and_worktree_files() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("r");
        std::fs::create_dir_all(repo.join(".git/worktrees/w")).unwrap();
        std::fs::write(
            repo.join(".git/HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        assert_eq!(git_state(&repo), (true, Some("0123456789ab".into())));
        std::fs::write(
            repo.join(".git/worktrees/w/HEAD"),
            "ref: refs/heads/feature/x\n",
        )
        .unwrap();
        let wt = dir.path().join("w");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: ../r/.git/worktrees/w\n").unwrap();
        assert_eq!(git_state(&wt), (true, Some("feature/x".into())));
        assert_eq!(git_state(dir.path()), (false, None));
    }

    #[test]
    fn new_folders_take_plain_names_and_never_replace_anything() {
        let (_dir, root) = tree();
        assert_eq!(create(&root, "new"), Ok(root.join("new")));
        assert!(root.join("new").is_dir());
        assert_eq!(create(&root, "new"), Err("exists"));
        assert_eq!(create(&root, "file.txt"), Err("exists"));
        assert_eq!(std::fs::read(root.join("file.txt")).unwrap(), b"x");
        assert_eq!(create(&root, "out"), Err("exists"));
        let long = "x".repeat(256);
        for bad in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            ".hidden2",
            "x\0y",
            long.as_str(),
        ] {
            assert_eq!(create(&root, bad), Err("bad_name"), "{bad:?}");
        }
        assert!(!root.join("x").exists());
        assert!(!root.parent().unwrap().join("x").exists());
    }

    #[test]
    fn agents_come_from_the_folder_up_to_the_root_then_the_user() {
        let (dir, root) = tree();
        let write = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            root.join("a/b/.claude/agents/near.md"),
            "---\nname: near\ndescription: \"Near one\"\n---\nbody\n",
        );
        write(
            root.join("a/.claude/agents/folded.md"),
            "---\nname: folded\ndescription: >-\n  First line\n  second line.\nmodel: opus\n---\n",
        );
        write(
            root.join("a/.claude/agents/near.md"),
            "---\nname: near\ndescription: shadowed\n---\n",
        );
        write(root.join(".claude/agents/plain.md"), "no front matter\n");
        write(
            dir.path().join(".claude/agents/above-root.md"),
            "---\nname: above\n---\n",
        );
        let user = dir.path().join("user-agents");
        write(
            user.join("mine.md"),
            "---\nname: mine\ndescription: 'Mine'\n---\n",
        );
        write(user.join("folded.md"), "---\nname: folded\n---\n");
        write(user.join("notes.txt"), "not an agent");

        let got = agents(&root.join("a/b"), &root, Some(&user));
        let summary: Vec<(&str, &str, &str)> = got
            .iter()
            .map(|a| (a.name.as_str(), a.description.as_str(), a.source.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                ("near", "Near one", "project"),
                ("folded", "First line second line.", "project"),
                ("plain", "", "project"),
                ("mine", "Mine", "user"),
            ]
        );
        assert!(agents(&root, &root, None).iter().all(|a| a.name == "plain"));
    }

    #[test]
    fn long_descriptions_are_cut() {
        let cut = shorten("é".repeat(400));
        assert_eq!(cut.chars().count(), DESCRIPTION_MAX + 1);
        assert!(cut.ends_with('…'));
    }
}
