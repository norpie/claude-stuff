//! Files attached to queue items: copied into a private folder when the item is posted, so they
//! outlive the poster's checkout, and read back in chunks for the clients.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::images::encode_base64;
use crate::protocol::{FILE_CHUNK, FileRequest, QueueFile, QueueFileChunk, QueueItem};

pub const MAX_FILES: usize = 10;
pub const MAX_FILE: u64 = 200 * 1000 * 1000;
/// The copies of every item together.
pub const MAX_FILES_TOTAL: u64 = 1000 * 1000 * 1000;
const MAX_LABEL: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileError {
    TooManyFiles,
    NotFound,
    NotAFile,
    TooBig,
    QueueFull,
    CopyFailed,
}

impl FileError {
    pub fn as_str(self) -> &'static str {
        match self {
            FileError::TooManyFiles => "too_many_files",
            FileError::NotFound => "file_not_found",
            FileError::NotAFile => "not_a_file",
            FileError::TooBig => "file_too_big",
            FileError::QueueFull => "queue_full",
            FileError::CopyFailed => "copy_failed",
        }
    }
}

pub fn default_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("queue-files")
}

pub fn media_type(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "apk" => "application/vnd.android.package-archive",
        "pdf" => "application/pdf",
        "txt" | "md" | "log" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Copies each requested file into `dir` (0700, files 0600) and returns what to store. `budget` is
/// what the queue can still take. Relative paths are taken against `cwd`. On an error nothing is
/// left behind.
pub fn copy_in(
    dir: &Path,
    cwd: &Path,
    requests: &[FileRequest],
    budget: u64,
) -> Result<Vec<QueueFile>, FileError> {
    if requests.len() > MAX_FILES {
        return Err(FileError::TooManyFiles);
    }
    let mut done: Vec<QueueFile> = Vec::new();
    let mut left = budget;
    for request in requests {
        match copy_one(dir, cwd, request, left) {
            Ok(file) => {
                left -= file.size;
                done.push(file);
            }
            Err(e) => {
                delete(dir, done.iter().map(|f| f.id.as_str()));
                return Err(e);
            }
        }
    }
    Ok(done)
}

fn copy_one(
    dir: &Path,
    cwd: &Path,
    request: &FileRequest,
    left: u64,
) -> Result<QueueFile, FileError> {
    let source = cwd.join(&request.path);
    let meta = std::fs::metadata(&source).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => FileError::NotFound,
        _ => FileError::CopyFailed,
    })?;
    if !meta.is_file() {
        return Err(FileError::NotAFile);
    }
    if meta.len() > MAX_FILE {
        return Err(FileError::TooBig);
    }
    if meta.len() > left {
        return Err(FileError::QueueFull);
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|_| FileError::CopyFailed)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|_| FileError::CopyFailed)?;
    let id = super::devices::random_hex(8).map_err(|_| FileError::CopyFailed)?;
    let target = dir.join(&id);
    let result = write_copy(&source, &target, left);
    let size = match result {
        Ok(size) => size,
        Err(e) => {
            let _ = std::fs::remove_file(&target);
            return Err(e);
        }
    };
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let label = request
        .label
        .as_deref()
        .map(|l| l.trim().chars().take(MAX_LABEL).collect::<String>())
        .filter(|l| !l.is_empty());
    Ok(QueueFile {
        id,
        media_type: media_type(&name).to_string(),
        name,
        label,
        size,
    })
}

/// Copies at most `MAX_FILE` and `left` bytes, so a file that grows while it is read can't pass
/// the limits.
fn write_copy(source: &Path, target: &Path, left: u64) -> Result<u64, FileError> {
    let input = std::fs::File::open(source).map_err(|_| FileError::CopyFailed)?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(target)
        .map_err(|_| FileError::CopyFailed)?;
    let cap = MAX_FILE.min(left);
    let copied =
        std::io::copy(&mut input.take(cap + 1), &mut output).map_err(|_| FileError::CopyFailed)?;
    output.flush().map_err(|_| FileError::CopyFailed)?;
    if copied > cap {
        return Err(if cap == MAX_FILE {
            FileError::TooBig
        } else {
            FileError::QueueFull
        });
    }
    Ok(copied)
}

/// Deletes the copies with these ids; a missing one is fine.
pub fn delete<'a>(dir: &Path, ids: impl IntoIterator<Item = &'a str>) {
    for id in ids {
        if id.chars().all(|c| c.is_ascii_alphanumeric()) && !id.is_empty() {
            let _ = std::fs::remove_file(dir.join(id));
        }
    }
}

/// Deletes every file in `dir` that `keep` doesn't name; returns how many.
pub fn cleanup(dir: &Path, keep: &HashSet<String>) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !keep.contains(name.to_string_lossy().as_ref())
            && std::fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// The chunk of `file` at `offset`, or a chunk with a reason.
pub fn read_chunk(
    dir: &Path,
    item_id: &str,
    index: u32,
    file: &QueueFile,
    offset: u64,
) -> QueueFileChunk {
    let mut chunk = QueueFileChunk {
        item_id: item_id.to_string(),
        index,
        offset,
        size: file.size,
        file_id: Some(file.id.clone()),
        data: None,
        reason: None,
    };
    if offset > file.size || (offset == file.size && file.size > 0) {
        chunk.reason = Some("bad_offset".to_string());
        return chunk;
    }
    let len = (file.size - offset).min(FILE_CHUNK as u64) as usize;
    let mut buf = vec![0u8; len];
    let read = std::fs::File::open(dir.join(&file.id)).and_then(|mut f| {
        f.seek(SeekFrom::Start(offset))?;
        f.read_exact(&mut buf)
    });
    match read {
        Ok(()) => chunk.data = Some(encode_base64(&buf)),
        Err(_) => chunk.reason = Some("read_failed".to_string()),
    }
    chunk
}

/// The answer to `ClientMsg::QueueFile` for `item` (`None` when the queue has no such item).
pub fn chunk_for(
    dir: &Path,
    item_id: &str,
    item: Option<&QueueItem>,
    index: u32,
    offset: u64,
) -> QueueFileChunk {
    let Some(item) = item else {
        return unknown_chunk(item_id, index, offset, "unknown_item");
    };
    match item.files.get(index as usize) {
        Some(file) => read_chunk(dir, item_id, index, file, offset),
        None => unknown_chunk(item_id, index, offset, "unknown_file"),
    }
}

fn unknown_chunk(item_id: &str, index: u32, offset: u64, reason: &str) -> QueueFileChunk {
    QueueFileChunk {
        item_id: item_id.to_string(),
        index,
        offset,
        size: 0,
        file_id: None,
        data: None,
        reason: Some(reason.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::images::decode_base64;

    fn request(path: &str) -> FileRequest {
        FileRequest {
            path: path.to_string(),
            label: None,
        }
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
    }

    #[test]
    fn copies_with_private_modes_and_matching_bytes() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let dir = store.path().join("queue-files");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(src.path().join("Shot.PNG"), b"png bytes").unwrap();
        let req = FileRequest {
            path: "Shot.PNG".into(),
            label: Some("  the shot ".into()),
        };
        let files = copy_in(&dir, src.path(), &[req], MAX_FILES_TOTAL).unwrap();
        assert_eq!(files.len(), 1);
        let f = &files[0];
        assert_eq!((f.name.as_str(), f.size), ("Shot.PNG", 9));
        assert_eq!(f.media_type, "image/png");
        assert_eq!(f.label.as_deref(), Some("the shot"));
        assert_eq!(f.id.len(), 16);
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(&f.id)), 0o600);
        assert_eq!(std::fs::read(dir.join(&f.id)).unwrap(), b"png bytes");
    }

    #[test]
    fn media_types_by_extension() {
        assert_eq!(media_type("a.jpeg"), "image/jpeg");
        assert_eq!(
            media_type("a.apk"),
            "application/vnd.android.package-archive"
        );
        assert_eq!(media_type("a.md"), "text/plain");
        assert_eq!(media_type("a.pdf"), "application/pdf");
        assert_eq!(media_type("noext"), "application/octet-stream");
    }

    #[test]
    fn refuses_and_leaves_nothing() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let dir = store.path().join("q");
        std::fs::write(src.path().join("ok"), b"ok").unwrap();
        std::fs::create_dir(src.path().join("sub")).unwrap();
        let go = |reqs: &[FileRequest], budget| copy_in(&dir, src.path(), reqs, budget);

        let err = |r: Result<Vec<QueueFile>, FileError>| r.unwrap_err();
        assert_eq!(
            err(go(&[request("ok"), request("missing")], MAX_FILES_TOTAL)),
            FileError::NotFound
        );
        assert_eq!(
            err(go(&[request("ok"), request("sub")], MAX_FILES_TOTAL)),
            FileError::NotAFile
        );
        let many: Vec<FileRequest> = (0..=MAX_FILES).map(|_| request("ok")).collect();
        assert_eq!(err(go(&many, MAX_FILES_TOTAL)), FileError::TooManyFiles);
        assert_eq!(
            err(go(&[request("ok"), request("ok")], 3)),
            FileError::QueueFull
        );
        assert_eq!(count(&dir), 0);
    }

    #[test]
    fn refuses_a_file_over_the_limit() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let big = std::fs::File::create(src.path().join("big")).unwrap();
        big.set_len(MAX_FILE + 1).unwrap();
        let r = copy_in(store.path(), src.path(), &[request("big")], MAX_FILES_TOTAL);
        assert_eq!(r.unwrap_err(), FileError::TooBig);
        assert_eq!(count(store.path()), 0);
    }

    #[test]
    fn follows_symlinks_and_takes_absolute_paths() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("real"), b"x").unwrap();
        std::os::unix::fs::symlink(src.path().join("real"), src.path().join("link")).unwrap();
        let abs = src.path().join("link");
        let files = copy_in(
            store.path(),
            Path::new("/elsewhere"),
            &[request(abs.to_str().unwrap())],
            MAX_FILES_TOTAL,
        )
        .unwrap();
        assert_eq!(files[0].name, "link");
    }

    #[test]
    fn delete_and_cleanup_remove_copies() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a"), b"a").unwrap();
        let reqs = [request("a"), request("a"), request("a")];
        let files = copy_in(store.path(), src.path(), &reqs, MAX_FILES_TOTAL).unwrap();
        assert_eq!(count(store.path()), 3);
        delete(store.path(), [files[0].id.as_str()]);
        assert_eq!(count(store.path()), 2);
        let keep: HashSet<String> = [files[1].id.clone()].into();
        assert_eq!(cleanup(store.path(), &keep), 1);
        assert!(store.path().join(&files[1].id).exists());
        assert_eq!(count(store.path()), 1);
    }

    fn big_file(len: usize) -> (tempfile::TempDir, QueueFile, Vec<u8>) {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        std::fs::write(src.path().join("f.bin"), &bytes).unwrap();
        let files = copy_in(
            store.path(),
            src.path(),
            &[request("f.bin")],
            MAX_FILES_TOTAL,
        )
        .unwrap();
        (store, files[0].clone(), bytes)
    }

    #[test]
    fn chunks_read_at_start_middle_end_and_refuse_past_it() {
        let len = FILE_CHUNK * 2 + FILE_CHUNK / 2;
        let (store, file, bytes) = big_file(len);
        let dir = store.path();
        let get = |offset| read_chunk(dir, "q1", 0, &file, offset);

        let first = get(0);
        assert_eq!(
            (first.size, first.file_id.as_deref()),
            (len as u64, Some(file.id.as_str()))
        );
        assert_eq!(
            decode_base64(first.data.as_ref().unwrap()).unwrap(),
            bytes[..FILE_CHUNK]
        );

        let mid = get(FILE_CHUNK as u64 + 7);
        assert_eq!(
            decode_base64(mid.data.as_ref().unwrap()).unwrap(),
            bytes[FILE_CHUNK + 7..FILE_CHUNK * 2 + 7]
        );

        let last = get(2 * FILE_CHUNK as u64);
        assert_eq!(
            decode_base64(last.data.as_ref().unwrap()).unwrap(),
            bytes[2 * FILE_CHUNK..]
        );

        for offset in [len as u64, len as u64 + 1] {
            let past = get(offset);
            assert_eq!(past.reason.as_deref(), Some("bad_offset"));
            assert!(past.data.is_none());
        }
    }

    #[test]
    fn an_empty_file_has_one_empty_chunk() {
        let (store, file, _) = big_file(0);
        let dir = store.path();
        let chunk = read_chunk(dir, "q1", 0, &file, 0);
        assert_eq!(chunk.data.as_deref(), Some(""));
        assert_eq!(
            read_chunk(dir, "q1", 0, &file, 1).reason.as_deref(),
            Some("bad_offset")
        );
    }

    #[test]
    fn a_missing_copy_is_read_failed() {
        let (store, file, _) = big_file(10);
        let dir = store.path();
        std::fs::remove_file(dir.join(&file.id)).unwrap();
        let chunk = read_chunk(dir, "q1", 0, &file, 0);
        assert_eq!(chunk.reason.as_deref(), Some("read_failed"));
    }

    #[test]
    fn chunk_for_names_an_unknown_item_or_index() {
        let (store, file, _) = big_file(10);
        let dir = store.path();
        let project = crate::protocol::QueueProject {
            id: "p".into(),
            name: "p".into(),
            path: "/w".into(),
        };
        let post = crate::server::queue::Post {
            key: "k".into(),
            kind: crate::protocol::QueueKind::Problem,
            title: "t".into(),
            text: String::new(),
            links: Vec::new(),
            files: vec![file],
            default: None,
            options: Vec::new(),
        };
        let (item, _) = crate::server::queue::Queue::default()
            .post(project, "s", "m", post, 1)
            .unwrap();
        let ok = chunk_for(dir, "q1", Some(&item), 0, 0);
        assert!(ok.data.is_some());
        let bad = chunk_for(dir, "q1", Some(&item), 1, 0);
        assert_eq!(bad.reason.as_deref(), Some("unknown_file"));
        let none = chunk_for(dir, "q9", None, 0, 0);
        assert_eq!(none.reason.as_deref(), Some("unknown_item"));
    }
}
