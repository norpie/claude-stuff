//! The state of the queue files and viewer images being saved, and when the page and the notification are
//! told of it. No I/O and no Tauri: the caller passes the time in.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::notifier::Saved;

const APK: &str = "application/vnd.android.package-archive";

/// The page is told of new bytes at most this often.
const VIEW_EVERY: Duration = Duration::from_millis(100);
/// A file that arrives sooner than this goes straight to its finished notification.
const NOTICE_AFTER: Duration = Duration::from_millis(700);
/// Per active download: Android drops an app's updates past 5 a second, the final one included.
const NOTICE_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Key {
    pub hub_id: String,
    pub item_id: String,
    pub file_id: String,
}

impl Key {
    /// The key of an image saved from the viewer, which belongs to no hub or item and has no
    /// row on the page.
    pub fn image(n: u64) -> Self {
        Key {
            hub_id: String::new(),
            item_id: String::new(),
            file_id: n.to_string(),
        }
    }

    pub fn is_listed(&self) -> bool {
        !self.hub_id.is_empty()
    }

    pub fn tag(&self) -> String {
        format!("download/{}/{}/{}", self.hub_id, self.item_id, self.file_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Saving,
    Done,
    Failed,
}

impl State {
    fn is_active(self) -> bool {
        matches!(self, State::Running | State::Saving)
    }
}

/// A download as the page gets it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DownloadView {
    #[serde(flatten)]
    pub key: Key,
    pub got: u64,
    pub size: u64,
    pub state: State,
    pub note: Option<String>,
}

/// A download's notification, for the Android side to draw.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notice {
    pub tag: String,
    pub title: String,
    pub text: String,
    /// `progress`, `done` or `failed`.
    pub state: &'static str,
    /// None for an end, and for a progress bar with no figure (saving).
    pub percent: Option<u8>,
    /// The saved file and its type, for a tap on a finished one.
    pub uri: Option<String>,
    pub mime: Option<String>,
    pub link: Option<String>,
    /// The first notification since the start, which undoes an earlier swipe.
    pub first: bool,
}

struct Download {
    name: String,
    size: u64,
    got: u64,
    state: State,
    note: Option<String>,
    started: Instant,
    viewed: Option<Instant>,
    /// When the last progress notification was due, and the percent it drew.
    noticed: Option<(Instant, Option<u8>)>,
}

impl Download {
    fn view(&self, key: &Key) -> DownloadView {
        DownloadView {
            key: key.clone(),
            got: self.got,
            size: self.size,
            state: self.state,
            note: self.note.clone(),
        }
    }

    fn notice(&self, key: &Key, state: &'static str, text: String) -> Notice {
        Notice {
            tag: key.tag(),
            title: self.name.clone(),
            text,
            state,
            percent: None,
            uri: None,
            mime: None,
            link: key
                .is_listed()
                .then(|| format!("claude-app://queue/{}/{}", key.hub_id, key.item_id)),
            first: false,
        }
    }
}

/// Every download since the app started.
#[derive(Default)]
pub struct Downloads {
    all: Mutex<HashMap<Key, Download>>,
}

impl Downloads {
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, Download>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when that file is running or saving already.
    pub fn start(&self, key: Key, name: String, size: u64, now: Instant) -> bool {
        let mut all = self.lock();
        if all.get(&key).is_some_and(|d| d.state.is_active()) {
            return false;
        }
        let download = Download {
            name,
            size,
            got: 0,
            state: State::Running,
            note: None,
            started: now,
            viewed: None,
            noticed: None,
        };
        all.insert(key, download);
        true
    }

    /// Records the bytes written; a view comes back when the page is due one.
    pub fn got(&self, key: &Key, bytes: u64, now: Instant) -> Option<DownloadView> {
        let mut all = self.lock();
        let d = all.get_mut(key)?;
        d.got = bytes;
        if d.viewed.is_some_and(|at| now - at < VIEW_EVERY) {
            return None;
        }
        d.viewed = Some(now);
        Some(d.view(key))
    }

    pub fn saving(&self, key: &Key) -> Option<DownloadView> {
        let mut all = self.lock();
        let d = all.get_mut(key)?;
        // A file taken from the cache reports no bytes.
        d.got = d.size;
        d.state = State::Saving;
        Some(d.view(key))
    }

    /// `result` is what the page says of the end: a success or the reason for a failure.
    pub fn finish(&self, key: &Key, result: Result<String, String>) -> Option<DownloadView> {
        let mut all = self.lock();
        let d = all.get_mut(key)?;
        match result {
            Ok(note) => {
                d.got = d.size;
                d.state = State::Done;
                d.note = Some(note);
            }
            Err(reason) => {
                d.state = State::Failed;
                d.note = Some(reason);
            }
        }
        Some(d.view(key))
    }

    pub fn view(&self, key: &Key) -> Option<DownloadView> {
        self.lock().get(key).map(|d| d.view(key))
    }

    pub fn views(&self) -> Vec<DownloadView> {
        self.lock()
            .iter()
            .filter(|(key, _)| key.is_listed())
            .map(|(key, d)| d.view(key))
            .collect()
    }

    /// The progress notification due now, if any.
    pub fn notice(&self, key: &Key, now: Instant) -> Option<Notice> {
        let mut all = self.lock();
        let active = all.values().filter(|d| d.state.is_active()).count();
        let every = NOTICE_EVERY * u32::try_from(active).unwrap_or(u32::MAX);
        let d = all.get_mut(key)?;
        if !d.state.is_active() || now - d.started < NOTICE_AFTER {
            return None;
        }
        let drawn = (d.state == State::Running).then(|| percent(d.got, d.size));
        if let Some((at, last)) = d.noticed
            && (last == drawn || now - at < every)
        {
            return None;
        }
        let first = d.noticed.is_none();
        d.noticed = Some((now, drawn));
        let text = if d.state == State::Running {
            format!("{} of {}", human_size(d.got), human_size(d.size))
        } else {
            "Saving…".to_string()
        };
        Some(Notice {
            percent: drawn,
            first,
            ..d.notice(key, "progress", text)
        })
    }

    /// The notification for a download that has finished; a tap opens `saved` as `mime`, and its
    /// name is the title.
    pub fn end_notice(&self, key: &Key, saved: Option<Saved>, mime: &str) -> Option<Notice> {
        let all = self.lock();
        let d = all.get(key)?;
        match d.state {
            State::Done => {
                let text = if mime == APK {
                    "Saved to Downloads. Tap to install."
                } else {
                    "Saved to Downloads"
                };
                let mut notice = d.notice(key, "done", text.to_string());
                notice.mime = Some(mime.to_string());
                if let Some(saved) = saved {
                    notice.title = saved.name;
                    notice.uri = Some(saved.uri);
                }
                Some(notice)
            }
            State::Failed => {
                let reason = d.note.as_deref().unwrap_or_default();
                Some(d.notice(key, "failed", format!("Download failed: {reason}")))
            }
            State::Running | State::Saving => None,
        }
    }
}

/// Floored, so 100 means every byte is there.
fn percent(got: u64, size: u64) -> u8 {
    if size == 0 {
        return 100;
    }
    let p = u128::from(got.min(size)) * 100 / u128::from(size);
    u8::try_from(p).unwrap_or(100)
}

/// Worded as `humanSize` in `ui/queue.js`.
fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u64 = 1000;

    fn key(file: &str) -> Key {
        Key {
            hub_id: "h".into(),
            item_id: "i".into(),
            file_id: file.into(),
        }
    }

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn started(files: &[&str]) -> (Downloads, Instant) {
        let downloads = Downloads::default();
        let now = Instant::now();
        for file in files {
            assert!(downloads.start(key(file), format!("{file}.bin"), SIZE, now));
        }
        (downloads, now)
    }

    #[test]
    fn no_notice_before_700_ms() {
        let (d, t) = started(&["a"]);
        d.got(&key("a"), 100, t);
        assert_eq!(d.notice(&key("a"), at(t, 699)), None);
        let n = d.notice(&key("a"), at(t, 700)).unwrap();
        assert_eq!((n.state, n.percent, n.first), ("progress", Some(10), true));
        assert_eq!(n.tag, "download/h/i/a");
        assert_eq!(n.title, "a.bin");
        assert_eq!(n.text, "100 B of 1000 B");
        assert_eq!(n.link.as_deref(), Some("claude-app://queue/h/i"));
    }

    #[test]
    fn notices_are_500_ms_apart_and_only_for_a_new_percent() {
        let (d, t) = started(&["a"]);
        d.got(&key("a"), 100, t);
        d.notice(&key("a"), at(t, 700)).unwrap();
        assert_eq!(d.notice(&key("a"), at(t, 2000)), None);
        d.got(&key("a"), 200, at(t, 2000));
        let n = d.notice(&key("a"), at(t, 2000)).unwrap();
        assert_eq!((n.percent, n.first), (Some(20), false));
        d.got(&key("a"), 300, at(t, 2100));
        assert_eq!(d.notice(&key("a"), at(t, 2499)), None);
        assert_eq!(d.notice(&key("a"), at(t, 2500)).unwrap().percent, Some(30));
    }

    #[test]
    fn saving_is_drawn_once_without_a_percent() {
        let (d, t) = started(&["a"]);
        d.got(&key("a"), SIZE, t);
        assert_eq!(d.notice(&key("a"), at(t, 700)).unwrap().percent, Some(100));
        d.saving(&key("a"));
        let n = d.notice(&key("a"), at(t, 1200)).unwrap();
        assert_eq!((n.percent, n.text.as_str()), (None, "Saving…"));
        assert_eq!(d.notice(&key("a"), at(t, 5000)), None);
    }

    #[test]
    fn two_at_once_are_each_drawn_once_a_second() {
        let (d, t) = started(&["a", "b"]);
        assert!(d.notice(&key("a"), at(t, 700)).is_some());
        assert!(d.notice(&key("b"), at(t, 700)).is_some());
        d.got(&key("a"), 500, at(t, 800));
        assert_eq!(d.notice(&key("a"), at(t, 1699)), None);
        assert!(d.notice(&key("a"), at(t, 1700)).is_some());
        d.finish(&key("b"), Ok("Saved".into()));
        d.got(&key("a"), 600, at(t, 1800));
        assert!(d.notice(&key("a"), at(t, 2200)).is_some());
    }

    #[test]
    fn percent_is_floored() {
        assert_eq!(percent(0, SIZE), 0);
        assert_eq!(percent(999, SIZE), 99);
        assert_eq!(percent(SIZE - 1, SIZE), 99);
        assert_eq!(percent(u64::MAX - 1, u64::MAX), 99);
        assert_eq!(percent(SIZE, SIZE), 100);
        assert_eq!(percent(SIZE + 1, SIZE), 100);
        assert_eq!(percent(0, 0), 100);
    }

    #[test]
    fn sizes_are_worded_as_the_page_does() {
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1025), "2 KB");
        assert_eq!(human_size(47 * 1024 * 1024 + 102_400), "47.1 MB");
    }

    #[test]
    fn a_second_start_waits_for_the_end() {
        let (d, t) = started(&["a"]);
        assert!(!d.start(key("a"), "a.bin".into(), SIZE, t));
        d.saving(&key("a"));
        assert!(!d.start(key("a"), "a.bin".into(), SIZE, t));
        d.finish(&key("a"), Ok("Saved".into()));
        assert!(d.start(key("a"), "a.bin".into(), SIZE, at(t, 1000)));
        let view = d.view(&key("a")).unwrap();
        assert_eq!((view.got, view.state, view.note), (0, State::Running, None));
        assert_eq!(d.notice(&key("a"), at(t, 1500)), None);
        assert!(d.notice(&key("a"), at(t, 1700)).unwrap().first);
    }

    #[test]
    fn the_page_is_told_at_most_every_100_ms() {
        let (d, t) = started(&["a"]);
        assert_eq!(d.got(&key("a"), 1, t).unwrap().got, 1);
        assert_eq!(d.got(&key("a"), 2, at(t, 99)), None);
        assert_eq!(d.views()[0].got, 2);
        assert_eq!(d.got(&key("a"), 3, at(t, 100)).unwrap().got, 3);
    }

    #[test]
    fn a_failure_keeps_its_reason_and_ends_the_progress() {
        let (d, t) = started(&["a"]);
        d.got(&key("a"), 400, t);
        assert_eq!(d.end_notice(&key("a"), None, APK), None);
        let view = d.finish(&key("a"), Err("h is offline".into())).unwrap();
        assert_eq!((view.got, view.state), (400, State::Failed));
        assert_eq!(view.note.as_deref(), Some("h is offline"));
        assert_eq!(d.notice(&key("a"), at(t, 700)), None);
        let n = d.end_notice(&key("a"), None, APK).unwrap();
        assert_eq!(n.state, "failed");
        assert_eq!(n.text, "Download failed: h is offline");
        assert!(d.start(key("a"), "a.bin".into(), SIZE, at(t, 1000)));
    }

    #[test]
    fn a_viewer_image_has_a_notice_without_a_link_and_no_row() {
        let (d, t) = started(&["a"]);
        let image = Key::image(1);
        assert!(d.start(image.clone(), "x.png".into(), SIZE, t));
        assert_eq!(d.views().len(), 1);
        let n = d.notice(&image, at(t, 700)).unwrap();
        assert_eq!((n.tag.as_str(), n.link), ("download///1", None));
        // It counts for the pacing of the others.
        d.notice(&key("a"), at(t, 700)).unwrap();
        d.got(&key("a"), 500, at(t, 800));
        assert_eq!(d.notice(&key("a"), at(t, 1699)), None);
    }

    #[test]
    fn a_finished_download_is_named_as_it_was_saved() {
        let (d, _) = started(&["a"]);
        let view = d.finish(&key("a"), Ok("Saved".into())).unwrap();
        assert_eq!((view.got, view.state), (SIZE, State::Done));
        let saved = Saved {
            uri: "content://x".into(),
            name: "a (1).apk".into(),
        };
        let n = d.end_notice(&key("a"), Some(saved), APK).unwrap();
        assert_eq!(n.title, "a (1).apk");
        assert_eq!(n.text, "Saved to Downloads. Tap to install.");
        assert_eq!(n.uri.as_deref(), Some("content://x"));
        assert_eq!(n.mime.as_deref(), Some(APK));
        let other = d.end_notice(&key("a"), None, "text/plain").unwrap();
        assert_eq!(other.text, "Saved to Downloads");
    }
}
