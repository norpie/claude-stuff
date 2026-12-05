//! The app's own settings, kept in `settings.json` beside the other stores: the quiet hours for
//! review notifications, and the count of what they held back.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::notifications::{Post, count_post};

/// A window of the day in which review notifications wait. Times are local, `HH:MM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    pub on: bool,
    pub start: String,
    pub end: String,
}

impl Default for Quiet {
    fn default() -> Self {
        Quiet {
            on: true,
            start: "23:00".into(),
            end: "08:00".into(),
        }
    }
}

/// `HH:MM` as minutes since midnight; `None` for anything else.
pub fn parse_time(text: &str) -> Option<u32> {
    let (h, m) = text.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !(h.bytes().chain(m.bytes())).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Quiet {
    /// A setting with both times checked.
    pub fn new(on: bool, start: &str, end: &str) -> Result<Quiet, String> {
        for (name, time) in [("start", start), ("end", end)] {
            if parse_time(time).is_none() {
                return Err(format!("the {name} time \"{time}\" isn't HH:MM"));
            }
        }
        Ok(Quiet {
            on,
            start: start.into(),
            end: end.into(),
        })
    }

    /// Whether the minute of the day (0 to 1439) is inside the window: from `start` up to, not
    /// including, `end`, wrapping past midnight when `end` is earlier. Never when off, when
    /// `start == end`, or when a time can't be read.
    pub fn contains(&self, minute: u32) -> bool {
        if !self.on {
            return false;
        }
        let (Some(start), Some(end)) = (parse_time(&self.start), parse_time(&self.end)) else {
            return false;
        };
        match start.cmp(&end) {
            std::cmp::Ordering::Equal => false,
            std::cmp::Ordering::Less => (start..end).contains(&minute),
            std::cmp::Ordering::Greater => minute >= start || minute < end,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub quiet: Quiet,
}

impl Settings {
    /// A missing or unreadable file gives the defaults.
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes through a temporary file in the same folder, so a crash leaves the old file or the
    /// new one.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)
    }
}

/// Review notifications held back by the quiet hours. Kept in `held.json` beside the settings, so
/// a restart during the night keeps the count.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Held {
    count: usize,
    inside: bool,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Held {
    /// A missing or unreadable file is the default. Changes are saved to `path`.
    pub fn load(path: &Path) -> Held {
        let mut held: Held = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        held.path = Some(path.to_path_buf());
        held
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let tmp = path.with_extension("json.tmp");
        let written = serde_json::to_vec(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, path));
        if let Err(e) = written {
            crate::keepalive::log(&format!("saving {}: {e}", path.display()));
        }
    }

    /// A review notification arrived at `minute`: true (and counted) when the quiet hours hold it.
    pub fn hold(&mut self, quiet: &Quiet, minute: u32) -> bool {
        if !quiet.contains(minute) {
            return false;
        }
        self.count += 1;
        self.inside = true;
        self.save();
        true
    }

    /// The once-a-minute check. The first tick outside the window after one inside returns the
    /// post that counts `unseen` items, when something was held and `unseen > 0`; either way the
    /// held count is reset. `unseen` is `None` while no hub's queue has arrived: the state is left
    /// alone, so a restart after the window doesn't spend the count on an empty queue.
    pub fn tick(&mut self, quiet: &Quiet, minute: u32, unseen: Option<usize>) -> Option<Post> {
        let unseen = unseen?;
        if quiet.contains(minute) {
            if !self.inside {
                self.inside = true;
                self.save();
            }
            return None;
        }
        if !self.inside {
            return None;
        }
        self.inside = false;
        let held = std::mem::take(&mut self.count);
        self.save();
        (held > 0 && unseen > 0).then(|| count_post(unseen))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet(on: bool, start: &str, end: &str) -> Quiet {
        Quiet::new(on, start, end).unwrap()
    }

    fn at(h: u32, m: u32) -> u32 {
        h * 60 + m
    }

    #[test]
    fn a_window_inside_a_day() {
        let q = quiet(true, "13:00", "14:30");
        assert!(q.contains(at(13, 0)));
        assert!(q.contains(at(14, 29)));
        assert!(!q.contains(at(14, 30)));
        assert!(!q.contains(at(12, 59)));
        assert!(!q.contains(0));
    }

    #[test]
    fn a_window_wrapping_midnight() {
        let q = Quiet::default();
        assert!(q.contains(at(23, 0)));
        assert!(q.contains(at(23, 59)));
        assert!(q.contains(0));
        assert!(q.contains(at(7, 59)));
        assert!(!q.contains(at(8, 0)));
        assert!(!q.contains(at(12, 0)));
        assert!(!q.contains(at(22, 59)));
    }

    #[test]
    fn off_and_empty_windows_never_hold() {
        assert!(!quiet(false, "23:00", "08:00").contains(0));
        let same = quiet(true, "10:00", "10:00");
        assert!((0..1440).all(|m| !same.contains(m)));
    }

    #[test]
    fn bad_times_are_refused() {
        for bad in [
            "", "8:00", "24:00", "12:60", "12-00", "ab:cd", "12:0", "+1:00",
        ] {
            assert!(Quiet::new(true, bad, "08:00").is_err(), "{bad}");
            assert!(Quiet::new(true, "08:00", bad).is_err(), "{bad}");
        }
        assert!(Quiet::new(true, "00:00", "23:59").is_ok());
        let unreadable = Quiet {
            on: true,
            start: "xx".into(),
            end: "08:00".into(),
        };
        assert!(!unreadable.contains(0));
    }

    #[test]
    fn a_missing_file_gives_the_defaults_and_saving_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(Settings::default().quiet.on);
        std::fs::write(&path, b"{nope").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        let set = Settings {
            quiet: quiet(false, "01:15", "02:45"),
        };
        set.save(&path).unwrap();
        assert_eq!(Settings::load(&path), set);
        std::fs::write(&path, b"{}").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    #[test]
    fn holding_counts_only_inside() {
        let q = quiet(true, "22:00", "06:00");
        let mut held = Held::default();
        assert!(!held.hold(&q, at(12, 0)));
        assert!(held.hold(&q, at(23, 0)));
        assert!(held.hold(&q, at(3, 0)));
        assert_eq!(held.count, 2);
    }

    #[test]
    fn the_count_posts_once_at_the_end() {
        let q = quiet(true, "22:00", "06:00");
        let mut held = Held::default();
        assert!(held.hold(&q, at(23, 0)));
        assert!(held.tick(&q, at(5, 59), Some(4)).is_none());
        let post = held.tick(&q, at(6, 0), Some(4)).unwrap();
        assert_eq!(post.tag, "queue/quiet");
        assert_eq!(post.kind, "review");
        assert_eq!(post.title, "4 items to review");
        assert_eq!(post.link, "claude-app://queue");
        assert!(held.tick(&q, at(6, 1), Some(4)).is_none());
        assert_eq!(held.count, 0);
        assert_eq!(count_post(1).title, "1 item to review");
    }

    #[test]
    fn no_count_without_held_or_unseen() {
        let q = quiet(true, "22:00", "06:00");
        let mut held = Held::default();
        assert!(held.tick(&q, at(23, 0), Some(3)).is_none());
        assert!(held.tick(&q, at(6, 0), Some(3)).is_none());

        assert!(held.hold(&q, at(23, 0)));
        assert!(held.tick(&q, at(6, 0), Some(0)).is_none());
        assert_eq!(held.count, 0);
        assert!(held.tick(&q, at(6, 1), Some(3)).is_none());
    }

    #[test]
    fn the_count_survives_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("held.json");
        let q = quiet(true, "22:00", "06:00");
        let mut held = Held::load(&path);
        assert!(held.hold(&q, at(23, 0)));
        assert!(held.hold(&q, at(1, 0)));
        let mut held = Held::load(&path);
        assert_eq!((held.count, held.inside), (2, true));
        assert!(held.tick(&q, at(6, 0), Some(2)).is_some());
        let held = Held::load(&path);
        assert_eq!((held.count, held.inside), (0, false));
        std::fs::write(&path, b"{nope").unwrap();
        assert_eq!(Held::load(&path).count, 0);
    }

    #[test]
    fn a_tick_without_a_queue_changes_nothing() {
        let q = quiet(true, "22:00", "06:00");
        let mut held = Held::default();
        assert!(held.hold(&q, at(23, 0)));
        assert!(held.tick(&q, at(6, 0), None).is_none());
        assert_eq!((held.count, held.inside), (1, true));
        assert!(held.tick(&q, at(6, 1), Some(3)).is_some());
    }

    #[test]
    fn turning_the_hours_off_ends_them() {
        let q = quiet(true, "22:00", "06:00");
        let mut held = Held::default();
        assert!(held.hold(&q, at(23, 0)));
        let off = quiet(false, "22:00", "06:00");
        assert!(held.tick(&off, at(23, 1), Some(2)).is_some());
    }
}
