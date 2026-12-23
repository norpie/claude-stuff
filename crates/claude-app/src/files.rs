//! File names and folders for the files of queue items.

use std::path::{Path, PathBuf};

/// A name that is safe to create in a folder: no separators, not `.` or `..`, not empty.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == '\0' {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim();
    match cleaned {
        "" | "." | ".." => "file".to_string(),
        _ => cleaned.to_string(),
    }
}

/// `dir/name`, or `dir/stem (1).ext`, `(2)`, ... for the first that doesn't exist.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// `$XDG_DOWNLOAD_DIR`, else `$HOME/Downloads`.
pub fn downloads_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DOWNLOAD_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join("Downloads")))
}

/// What the cache of queue files may hold.
pub const QUEUE_CACHE_MAX: u64 = 100 * 1000 * 1000;

/// Deletes whole `<file id>` folders of `dir`, least recently used first (by their file's mtime),
/// until the files in them total at most `max_bytes`; never the folder `keep`. A folder with no
/// file yet is one being fetched, and stays.
pub fn prune(dir: &Path, max_bytes: u64, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut total = 0;
    let mut folders = Vec::new();
    for path in entries.flatten().map(|e| e.path()) {
        let Ok(files) = std::fs::read_dir(&path) else {
            continue;
        };
        let mut size = 0;
        let mut used = None;
        for meta in files.flatten().filter_map(|f| f.metadata().ok()) {
            size += meta.len();
            used = used.max(meta.modified().ok());
        }
        total += size;
        if let Some(used) = used
            && Some(path.as_path()) != keep
        {
            folders.push((used, size, path));
        }
    }
    folders.sort();
    for (_, size, path) in folders {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_dir_all(path).is_ok() {
            total -= size;
        }
    }
}

/// Deletes the `*.part` files that unfinished fetches left in `dir`.
pub fn clear_parts(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_some_and(|e| e == "part") {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A cached file of `size` bytes, last used `age` seconds ago.
    fn cached(dir: &Path, id: &str, size: usize, age: u64) -> PathBuf {
        let folder = dir.join(id);
        std::fs::create_dir(&folder).unwrap();
        let file = std::fs::File::create(folder.join("f")).unwrap();
        file.set_len(size as u64).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
        folder
    }

    #[test]
    fn the_least_recently_used_files_go_first() {
        let dir = tempfile::tempdir().unwrap();
        let newest = cached(dir.path(), "a", 10, 10);
        let oldest = cached(dir.path(), "b", 10, 30);
        let middle = cached(dir.path(), "c", 10, 20);
        let fetching = dir.path().join("d");
        std::fs::create_dir(&fetching).unwrap();

        prune(dir.path(), 30, None);
        assert!(oldest.exists() && middle.exists() && newest.exists());
        prune(dir.path(), 25, None);
        assert!(!oldest.exists() && middle.exists() && newest.exists());
        prune(dir.path(), 10, None);
        assert!(!middle.exists() && newest.exists());
        assert!(fetching.exists());
    }

    #[test]
    fn the_kept_folder_stays_even_over_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let kept = cached(dir.path(), "a", 100, 30);
        let other = cached(dir.path(), "b", 10, 10);

        prune(dir.path(), 50, Some(&kept));
        assert!(kept.exists() && !other.exists());
    }

    #[test]
    fn left_over_parts_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let kept = cached(dir.path(), "a", 1, 0);
        std::fs::write(dir.path().join("a.0.part"), b"x").unwrap();

        clear_parts(dir.path());
        assert!(!dir.path().join("a.0.part").exists());
        assert!(kept.join("f").exists());
    }

    #[test]
    fn a_missing_folder_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none");

        clear_parts(&missing);
        prune(&missing, 0, None);
        assert!(!missing.exists());
    }

    #[test]
    fn names_lose_separators_and_dots() {
        assert_eq!(safe_name("a/b\\c.png"), "a_b_c.png");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name("."), "file");
        assert_eq!(safe_name("  "), "file");
        assert_eq!(safe_name("app.apk"), "app.apk");
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_path(dir.path(), "a.txt"), dir.path().join("a.txt"));
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "a.txt"),
            dir.path().join("a (1).txt")
        );
        std::fs::write(dir.path().join("a (1).txt"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "a.txt"),
            dir.path().join("a (2).txt")
        );
        std::fs::write(dir.path().join("noext"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "noext"),
            dir.path().join("noext (1)")
        );
    }
}
