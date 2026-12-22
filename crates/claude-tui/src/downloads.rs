//! Saving a queue item's file: the chunks the hub sends are appended to `<target>.part`, which is
//! renamed to the target when the last one is in. Pure but for the files it writes.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use claude_hub::protocol::{QueueFile, QueueFileChunk};
use claude_transcript::starts::Want;

/// What taking a chunk came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Ask for this chunk next.
    Next(Want),
    /// The file is saved here.
    Done(PathBuf),
    /// The download ended with this reason; the part is removed.
    Failed(String),
}

/// A file being fetched chunk by chunk.
#[derive(Debug)]
pub struct Download {
    pub hub: String,
    pub item_id: String,
    pub index: u32,
    pub file_id: String,
    pub size: u64,
    offset: u64,
    target: PathBuf,
    part: PathBuf,
}

impl Download {
    pub fn new(
        hub: &str,
        item_id: &str,
        index: u32,
        file: &QueueFile,
        target: PathBuf,
    ) -> Download {
        Download {
            hub: hub.to_string(),
            item_id: item_id.to_string(),
            index,
            file_id: file.id.clone(),
            size: file.size,
            offset: 0,
            part: part_of(&target),
            target,
        }
    }

    /// The request for the chunk at the current offset.
    pub fn want(&self) -> Want {
        Want::QueueFile {
            item_id: self.item_id.clone(),
            index: self.index,
            offset: self.offset,
        }
    }

    /// Percent of the file saved so far.
    pub fn percent(&self) -> u8 {
        if self.size == 0 {
            return 0;
        }
        (u128::from(self.offset) * 100 / u128::from(self.size)) as u8
    }

    /// Appends the chunk the hub answered the last `want()` with.
    pub fn take(&mut self, chunk: &QueueFileChunk) -> Step {
        match self.apply(chunk) {
            Ok(step) => step,
            Err(reason) => {
                self.abandon();
                Step::Failed(reason)
            }
        }
    }

    /// Ends the download without a result: removes the part.
    pub fn abandon(&self) {
        let _ = fs::remove_file(&self.part);
    }

    fn apply(&mut self, c: &QueueFileChunk) -> Result<Step, String> {
        if let Some(reason) = &c.reason {
            return Err(refusal(reason));
        }
        if c.item_id != self.item_id || c.index != self.index || c.offset != self.offset {
            return Err("the hub answered out of step".into());
        }
        if c.file_id.as_deref() != Some(self.file_id.as_str()) {
            return Err("the file changed on the hub".into());
        }
        if c.size != self.size {
            return Err("the file's size changed".into());
        }
        let data = c.data.as_deref().ok_or("the hub sent no data")?;
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| "the hub sent bad data".to_string())?;
        let end = self.offset + bytes.len() as u64;
        if end > self.size {
            return Err("the hub sent more than the file's size".into());
        }
        if bytes.is_empty() && self.size > 0 {
            return Err("the hub sent an empty chunk before the end".into());
        }
        let mut file = if self.offset == 0 {
            fs::File::create(&self.part)
        } else {
            OpenOptions::new().append(true).open(&self.part)
        }
        .map_err(|e| format!("couldn't write {} ({e})", self.part.display()))?;
        file.write_all(&bytes)
            .map_err(|e| format!("couldn't write {} ({e})", self.part.display()))?;
        self.offset = end;
        if end < self.size {
            return Ok(Step::Next(self.want()));
        }
        drop(file);
        fs::rename(&self.part, &self.target)
            .map_err(|e| format!("couldn't save {} ({e})", self.target.display()))?;
        Ok(Step::Done(self.target.clone()))
    }
}

fn part_of(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}

/// A hub's refusal of a chunk, in words.
fn refusal(reason: &str) -> String {
    match reason {
        "unknown_item" => "the hub no longer has that item",
        "unknown_file" => "the hub no longer has that file",
        "bad_offset" => "the hub refused the chunk's offset",
        "read_failed" => "the hub couldn't read the file",
        other => other,
    }
    .to_string()
}

/// A request that got no chunk, in words.
pub fn failure(reason: &str) -> String {
    match reason {
        "no_answer" => "the hub didn't answer",
        "disconnected" => "the hub disconnected",
        other => other,
    }
    .to_string()
}

/// Where downloads go: `CLAUDE_TUI_DOWNLOADS`, else `$XDG_DOWNLOAD_DIR`, else `~/Downloads`.
pub fn download_dir() -> Option<PathBuf> {
    ["CLAUDE_TUI_DOWNLOADS", "XDG_DOWNLOAD_DIR"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads")))
}

/// A file name that is one path component.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    match trimmed {
        "" | "." | ".." => "file".to_string(),
        t => t.to_string(),
    }
}

/// `dir/name`, or `dir/stem (n).ext` for the first n from 1 that is free (neither the file nor its
/// part exists).
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let taken = |p: &Path| p.exists() || part_of(p).exists();
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (1u32..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !taken(p))
        .expect("some number is free")
}

/// `path` with the home directory written as `~`.
pub fn tilde(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(rest) = path.strip_prefix(home)
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_ID: &str = "f1";

    fn file(size: u64) -> QueueFile {
        QueueFile {
            id: FILE_ID.into(),
            name: "x.bin".into(),
            label: None,
            size,
            media_type: "application/octet-stream".into(),
        }
    }

    fn chunk(offset: u64, size: u64, data: &[u8]) -> QueueFileChunk {
        QueueFileChunk {
            item_id: "q1".into(),
            index: 1,
            offset,
            size,
            file_id: Some(FILE_ID.into()),
            data: Some(STANDARD.encode(data)),
            reason: None,
        }
    }

    fn download(dir: &Path, size: u64) -> Download {
        Download::new("h", "q1", 1, &file(size), dir.join("x.bin"))
    }

    fn at(offset: u64) -> Want {
        Want::QueueFile {
            item_id: "q1".into(),
            index: 1,
            offset,
        }
    }

    #[test]
    fn three_chunks_make_the_file_and_the_part_goes() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 9);
        assert_eq!(d.want(), at(0));
        assert_eq!(d.take(&chunk(0, 9, b"abc")), Step::Next(at(3)));
        assert_eq!(d.percent(), 33);
        assert!(dir.path().join("x.bin.part").exists());
        assert_eq!(d.take(&chunk(3, 9, b"def")), Step::Next(at(6)));
        let done = d.take(&chunk(6, 9, b"ghi"));
        assert_eq!(done, Step::Done(dir.path().join("x.bin")));
        assert_eq!(fs::read(dir.path().join("x.bin")).unwrap(), b"abcdefghi");
        assert!(!dir.path().join("x.bin.part").exists());
    }

    #[test]
    fn an_empty_file_is_saved_from_one_empty_chunk() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 0);
        assert_eq!(
            d.take(&chunk(0, 0, b"")),
            Step::Done(dir.path().join("x.bin"))
        );
        assert_eq!(fs::read(dir.path().join("x.bin")).unwrap(), b"");
    }

    #[test]
    fn a_changed_file_id_fails_and_removes_the_part() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 6);
        d.take(&chunk(0, 6, b"abc"));
        let mut c = chunk(3, 6, b"def");
        c.file_id = Some("f2".into());
        assert_eq!(
            d.take(&c),
            Step::Failed("the file changed on the hub".into())
        );
        assert!(!dir.path().join("x.bin.part").exists());
        assert!(!dir.path().join("x.bin").exists());
    }

    #[test]
    fn a_wrong_offset_fails() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 6);
        assert_eq!(
            d.take(&chunk(3, 6, b"abc")),
            Step::Failed("the hub answered out of step".into())
        );
    }

    #[test]
    fn a_changed_size_fails() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 6);
        assert_eq!(
            d.take(&chunk(0, 7, b"abc")),
            Step::Failed("the file's size changed".into())
        );
    }

    #[test]
    fn a_refusal_fails_in_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 6);
        let mut c = chunk(0, 0, b"");
        c.data = None;
        c.reason = Some("unknown_file".into());
        assert_eq!(
            d.take(&c),
            Step::Failed("the hub no longer has that file".into())
        );
    }

    #[test]
    fn an_empty_chunk_before_the_end_fails() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 6);
        assert_eq!(
            d.take(&chunk(0, 6, b"")),
            Step::Failed("the hub sent an empty chunk before the end".into())
        );
        assert!(!dir.path().join("x.bin.part").exists());
    }

    #[test]
    fn more_data_than_the_size_fails() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = download(dir.path(), 2);
        assert_eq!(
            d.take(&chunk(0, 2, b"abc")),
            Step::Failed("the hub sent more than the file's size".into())
        );
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_name("a/b\\c\0d"), "a_b_c_d");
        assert_eq!(safe_name("  x.png "), "x.png");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name("."), "file");
        assert_eq!(safe_name(".."), "file");
    }

    #[test]
    fn a_taken_name_gets_a_number_before_the_extension() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_path(dir.path(), "x.png"), dir.path().join("x.png"));
        fs::write(dir.path().join("x.png"), b"").unwrap();
        assert_eq!(
            unique_path(dir.path(), "x.png"),
            dir.path().join("x (1).png")
        );
        fs::write(dir.path().join("x (1).png"), b"").unwrap();
        assert_eq!(
            unique_path(dir.path(), "x.png"),
            dir.path().join("x (2).png")
        );
        fs::write(dir.path().join(".rc"), b"").unwrap();
        assert_eq!(unique_path(dir.path(), ".rc"), dir.path().join(".rc (1)"));
        fs::write(dir.path().join("y"), b"").unwrap();
        assert_eq!(unique_path(dir.path(), "y"), dir.path().join("y (1)"));
    }

    #[test]
    fn a_running_download_holds_its_name() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("x.png.part"), b"").unwrap();
        assert_eq!(
            unique_path(dir.path(), "x.png"),
            dir.path().join("x (1).png")
        );
    }
}
