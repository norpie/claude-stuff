//! Reads a session's title from its transcript file, a few bytes at a time.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Follows one transcript file and keeps its latest titles. A custom title (`/rename`, `--name`)
/// wins over an AI one, whichever came later.
#[derive(Debug)]
pub struct TitleReader {
    path: PathBuf,
    offset: u64,
    custom: Option<String>,
    ai: Option<String>,
}

impl TitleReader {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            offset: 0,
            custom: None,
            ai: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> Option<&str> {
        self.custom.as_deref().or(self.ai.as_deref())
    }

    /// Reads what was added since the last call and returns the current title. A partial last line
    /// waits for the next call; a file that got shorter is read again from the start.
    pub fn poll(&mut self) -> io::Result<Option<&str>> {
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.custom = None;
            self.ai = None;
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut added = Vec::new();
        file.read_to_end(&mut added)?;
        let Some(end) = added.iter().rposition(|&b| b == b'\n') else {
            return Ok(self.title());
        };
        for line in added[..end].split(|&b| b == b'\n') {
            self.read_line(line);
        }
        self.offset += end as u64 + 1;
        Ok(self.title())
    }

    fn read_line(&mut self, line: &[u8]) {
        if !line.windows(6).any(|w| w == b"-title") {
            return;
        }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
            return;
        };
        let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(String::from);
        match value.get("type").and_then(|t| t.as_str()) {
            Some("custom-title") => self.custom = text("customTitle").or(self.custom.take()),
            Some("ai-title") => self.ai = text("aiTitle").or(self.ai.take()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn append(path: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn custom_title_wins_over_ai_in_either_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        append(
            &path,
            "{\"type\":\"user\"}\n{\"type\":\"ai-title\",\"aiTitle\":\"Ai\"}\n",
        );
        let mut r = TitleReader::new(&path);
        assert_eq!(r.poll().unwrap(), Some("Ai"));
        append(
            &path,
            "{\"type\":\"custom-title\",\"customTitle\":\"Mine\"}\n",
        );
        assert_eq!(r.poll().unwrap(), Some("Mine"));
        append(&path, "{\"type\":\"ai-title\",\"aiTitle\":\"Ai 2\"}\n");
        assert_eq!(r.poll().unwrap(), Some("Mine"));
        append(
            &path,
            "{\"type\":\"custom-title\",\"customTitle\":\"Mine 2\"}\n",
        );
        assert_eq!(r.poll().unwrap(), Some("Mine 2"));
    }

    #[test]
    fn a_partial_last_line_waits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        append(&path, "{\"type\":\"ai-title\",\"aiT");
        let mut r = TitleReader::new(&path);
        assert_eq!(r.poll().unwrap(), None);
        append(&path, "itle\":\"Done\"}\n");
        assert_eq!(r.poll().unwrap(), Some("Done"));
    }

    #[test]
    fn only_new_bytes_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        append(&path, "{\"type\":\"ai-title\",\"aiTitle\":\"One\"}\n");
        let mut r = TitleReader::new(&path);
        r.poll().unwrap();
        let offset = r.offset;
        assert!(offset > 0);
        assert_eq!(r.poll().unwrap(), Some("One"));
        assert_eq!(r.offset, offset);
        append(&path, "not json -title\n{\"type\":\"ai-title\"}\n");
        assert_eq!(r.poll().unwrap(), Some("One"));
        assert!(r.offset > offset);
    }

    #[test]
    fn a_shorter_file_is_read_again_and_a_missing_one_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        assert!(TitleReader::new(&path).poll().is_err());
        append(
            &path,
            "{\"type\":\"ai-title\",\"aiTitle\":\"Long title here\"}\n",
        );
        let mut r = TitleReader::new(&path);
        r.poll().unwrap();
        std::fs::write(&path, "{\"type\":\"ai-title\",\"aiTitle\":\"B\"}\n").unwrap();
        assert_eq!(r.poll().unwrap(), Some("B"));
    }
}
