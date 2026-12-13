//! The right column's `Running` and `Scheduled` groups: what a session still has running in the
//! background and the cron jobs it has set, as lines already cut to the column.

use claude_hub::protocol::{BackgroundTask, CronJob};
use claude_transcript::running::cron_words;
use jiff::tz::TimeZone;

use crate::session_ui::RIGHT;
use crate::ui::{cell, since};

/// The column's text width: its width less the padding on both sides.
pub const INNER: usize = RIGHT as usize - 4;
/// Entries shown in a group before `+N more`.
pub const SHOWN: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    /// Detail under an entry's first line.
    pub muted: bool,
}

fn flatten(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.trim().to_string()
}

fn line(text: &str, muted: bool) -> Line {
    Line {
        text: cell(&flatten(text), INNER).trim_end().to_string(),
        muted,
    }
}

/// `text` broken into lines of at most `INNER` cells, at spaces where it can be and inside a word
/// that is wider than a line.
fn wrap(text: &str) -> Vec<String> {
    use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let width = word.width();
        if used > 0 && used + 1 + width <= INNER {
            current.push(' ');
            current.push_str(word);
            used += 1 + width;
            continue;
        }
        if used > 0 {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        for c in word.chars() {
            let w = c.width().unwrap_or(0);
            if used + w > INNER {
                lines.push(std::mem::take(&mut current));
                used = 0;
            }
            current.push(c);
            used += w;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// The line or lines for `text`: one cut to the column, or when `full` all of it wrapped.
fn push(out: &mut Vec<Line>, text: &str, muted: bool, full: bool) {
    if full {
        let flat = flatten(text);
        let lines = wrap(&flat);
        if lines.is_empty() {
            out.push(line(text, muted));
        }
        out.extend(lines.into_iter().map(|text| Line { text, muted }));
    } else {
        out.push(line(text, muted));
    }
}

fn join(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Muted detail lines: the parts on one line joined by `·`, or one line each when they don't fit.
fn details(parts: &[String], out: &mut Vec<Line>, full: bool) {
    let joined = join(parts);
    if unicode_width::UnicodeWidthStr::width(joined.as_str()) <= INNER {
        if !joined.is_empty() {
            push(out, &joined, true, full);
        }
    } else {
        for part in parts.iter().filter(|p| !p.is_empty()) {
            push(out, part, true, full);
        }
    }
}

fn more(hidden: usize, out: &mut Vec<Line>) {
    if hidden > 0 {
        out.push(line(&format!("+{hidden} more"), true));
    }
}

/// A group's heading: `Running ▸` when something in it is cut or hidden and the group isn't open
/// in full, `Running ▾` when it is, the name alone when nothing is cut.
pub fn heading(name: &str, full: bool, cut: bool) -> String {
    if full {
        format!("{name} ▾")
    } else if cut {
        format!("{name} ▸")
    } else {
        name.to_string()
    }
}

/// Each task: its description, its kind and start, and its command when that says something else.
/// With `full`, every task and each line wrapped to the column instead of cut.
pub fn running_lines(
    tasks: &[BackgroundTask],
    tz: &TimeZone,
    now_ms: u64,
    full: bool,
) -> Vec<Line> {
    let mut out = Vec::new();
    let shown = if full { tasks.len() } else { SHOWN };
    for t in tasks.iter().take(shown) {
        let command = t.command.as_deref().map(str::trim).unwrap_or_default();
        let title = [t.description.trim(), command, t.kind.as_str()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or(t.id.as_str());
        push(&mut out, title, false, full);
        let since = t
            .started_ms
            .map(|ms| format!("since {}", since(ms, tz, now_ms)))
            .unwrap_or_default();
        details(&[t.kind.clone(), since], &mut out, full);
        if !command.is_empty() && command != t.description.trim() {
            push(&mut out, command, true, full);
        }
    }
    more(tasks.len().saturating_sub(shown), &mut out);
    out
}

/// Width of the newest task's title in the strip.
const STRIP_TITLE: usize = 24;

/// The prompt footer's one-line summary of what runs in the background: the newest task's title,
/// ` +N` for the other tasks and ` · N scheduled` for the cron jobs. None when there are neither.
pub fn strip(tasks: &[BackgroundTask], crons: &[CronJob]) -> Option<String> {
    let mut out = String::new();
    if let Some(t) = tasks.iter().max_by_key(|t| t.started_ms) {
        let command = t.command.as_deref().map(str::trim).unwrap_or_default();
        let title = [t.description.trim(), command, t.kind.trim()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or(t.id.as_str());
        let flat: String = title
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        out.push_str(cell(flat.trim(), STRIP_TITLE).trim_end());
        if tasks.len() > 1 {
            out.push_str(&format!(" +{}", tasks.len() - 1));
        }
    }
    if !crons.is_empty() {
        if !out.is_empty() {
            out.push_str(" · ");
        }
        out.push_str(&format!("{} scheduled", crons.len()));
    }
    (!out.is_empty()).then_some(out)
}

/// Each cron job: its prompt, then its schedule in words with the next run, or `once` with its
/// time. With `full`, every job and each line wrapped to the column instead of cut.
pub fn scheduled_lines(crons: &[CronJob], tz: &TimeZone, now_ms: u64, full: bool) -> Vec<Line> {
    let mut out = Vec::new();
    let shown = if full { crons.len() } else { SHOWN };
    for c in crons.iter().take(shown) {
        let words = cron_words(c);
        let title = if c.prompt.trim().is_empty() {
            &words
        } else {
            &c.prompt
        };
        push(&mut out, title, false, full);
        let parts = match (c.recurring, c.next_ms) {
            (false, Some(ms)) => vec!["once".into(), since(ms, tz, now_ms)],
            (false, None) => vec!["once".into(), words],
            (true, Some(ms)) => vec![words, format!("next {}", since(ms, tz, now_ms))],
            (true, None) => vec![words],
        };
        details(&parts, &mut out, full);
    }
    more(crons.len().saturating_sub(shown), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;
    // 2023-11-14 22:13:20 UTC
    const NOW: u64 = 1_700_000_000_000;

    fn task(id: &str, description: &str, command: Option<&str>) -> BackgroundTask {
        BackgroundTask {
            id: id.into(),
            kind: "shell".into(),
            description: description.into(),
            command: command.map(Into::into),
            started_ms: Some(NOW - 600_000),
        }
    }

    fn cron(prompt: &str, recurring: bool, next_ms: Option<u64>) -> CronJob {
        let expression = if recurring {
            ("*/2 * * * *", "Every 2 minutes")
        } else {
            ("31 01 10 12 *", "31 01 10 12 *")
        };
        CronJob {
            id: "c1".into(),
            cron: expression.0.into(),
            human: expression.1.into(),
            prompt: prompt.into(),
            recurring,
            next_ms,
        }
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn a_task_shows_its_description_kind_since_and_a_different_command() {
        let tz = TimeZone::UTC;
        let lines = running_lines(
            &[task("b1", "wait for build", Some("sleep 600"))],
            &tz,
            NOW,
            false,
        );
        assert_eq!(
            texts(&lines),
            ["wait for build", "shell · since 22:03", "sleep 600"]
        );
        assert_eq!(
            lines.iter().map(|l| l.muted).collect::<Vec<_>>(),
            [false, true, true]
        );
        let same = running_lines(
            &[task("b1", "sleep 600", Some("sleep 600"))],
            &tz,
            NOW,
            false,
        );
        assert_eq!(texts(&same), ["sleep 600", "shell · since 22:03"]);
    }

    #[test]
    fn a_task_from_another_day_says_the_day() {
        let mut t = task("b1", "old", None);
        t.started_ms = Some(NOW - 2 * DAY);
        let lines = running_lines(&[t], &TimeZone::UTC, NOW, false);
        assert_eq!(lines[1].text, "shell · since 12 Nov 22:13");
    }

    #[test]
    fn nothing_gives_no_lines_and_more_than_five_end_in_a_count() {
        let tz = TimeZone::UTC;
        assert!(running_lines(&[], &tz, NOW, false).is_empty());
        assert!(scheduled_lines(&[], &tz, NOW, false).is_empty());
        let tasks: Vec<_> = (0..8).map(|i| task(&format!("b{i}"), "t", None)).collect();
        let lines = running_lines(&tasks, &tz, NOW, false);
        assert_eq!(lines.len(), 5 * 2 + 1);
        assert_eq!(lines.last().unwrap().text, "+3 more");
        let crons: Vec<_> = (0..6).map(|_| cron("p", true, None)).collect();
        assert_eq!(
            scheduled_lines(&crons, &tz, NOW, false)
                .last()
                .unwrap()
                .text,
            "+1 more"
        );
        assert_eq!(scheduled_lines(&crons[..5], &tz, NOW, false).len(), 10);
    }

    #[test]
    fn a_recurring_job_shows_its_words_and_next_run_and_a_one_shot_its_time_once() {
        let tz = TimeZone::UTC;
        let lines = scheduled_lines(
            &[cron("check the queue", true, Some(NOW + 120_000))],
            &tz,
            NOW,
            false,
        );
        assert_eq!(
            texts(&lines),
            ["check the queue", "every 2 minutes · next 22:15"]
        );
        let once = scheduled_lines(&[cron("ship", false, Some(NOW + 60_000))], &tz, NOW, false);
        assert_eq!(texts(&once), ["ship", "once · 22:14"]);
        let nothing_next = scheduled_lines(&[cron("ship", false, None)], &tz, NOW, false);
        assert_eq!(texts(&nothing_next), ["ship", "once · 10 Dec at 01:31"]);
    }

    #[test]
    fn full_gives_every_entry_and_wraps_instead_of_cutting() {
        let tz = TimeZone::UTC;
        let tasks: Vec<_> = (0..8).map(|i| task(&format!("b{i}"), "t", None)).collect();
        let lines = running_lines(&tasks, &tz, NOW, true);
        assert_eq!(lines.len(), 8 * 2);
        assert!(lines.iter().all(|l| l.text != "+3 more"));
        let crons: Vec<_> = (0..6).map(|_| cron("p", true, None)).collect();
        assert_eq!(scheduled_lines(&crons, &tz, NOW, true).len(), 12);

        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa";
        let cut = running_lines(&[task("b1", long, None)], &tz, NOW, false);
        assert!(cut[0].text.ends_with('…'));
        let wrapped = running_lines(&[task("b1", long, None)], &tz, NOW, true);
        let title: Vec<_> = wrapped.iter().take_while(|l| !l.muted).collect();
        assert!(title.len() > 1);
        assert!(title.iter().all(|l| l.text.chars().count() <= INNER));
        let joined: Vec<_> = title.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(joined.join(" "), long);
    }

    #[test]
    fn a_word_wider_than_the_column_is_split() {
        let word = "x".repeat(INNER + 5);
        let lines = wrap(&word);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].chars().count(), INNER);
        assert_eq!(lines[1], "xxxxx");
    }

    #[test]
    fn a_heading_shows_whether_something_is_cut_or_open() {
        assert_eq!(heading("Running", false, false), "Running");
        assert_eq!(heading("Running", false, true), "Running ▸");
        assert_eq!(heading("Running", true, true), "Running ▾");
        assert_eq!(heading("Scheduled", true, false), "Scheduled ▾");
    }

    #[test]
    fn a_next_run_on_another_day_says_the_day() {
        let lines = scheduled_lines(
            &[cron("p", true, Some(NOW + DAY + 3_600_000))],
            &TimeZone::UTC,
            NOW,
            false,
        );
        // Too long for one line, so the next run goes under the words.
        assert_eq!(texts(&lines), ["p", "every 2 minutes", "next 15 Nov 23:13"]);
    }

    #[test]
    fn control_characters_become_spaces_and_wide_characters_are_cut_by_cells() {
        let tz = TimeZone::UTC;
        let lines = running_lines(
            &[task("b1", "a\nb\tc\u{1b}d", Some("x\ny"))],
            &tz,
            NOW,
            false,
        );
        assert_eq!(lines[0].text, "a b c d");
        assert_eq!(lines[2].text, "x y");
        let wide = "漢字".repeat(20);
        let lines = running_lines(&[task("b1", &wide, None)], &tz, NOW, false);
        let cut = &lines[0].text;
        let width = unicode_width::UnicodeWidthStr::width(cut.as_str());
        assert!(cut.ends_with('…'));
        assert!((INNER - 1..=INNER).contains(&width), "{cut:?}");
    }

    #[test]
    fn the_strip_names_the_newest_task_and_counts_the_rest() {
        assert_eq!(strip(&[], &[]), None);
        let mut old = task("t1", "old build", None);
        old.started_ms = Some(NOW - 900_000);
        let new = task("t2", "watch the logs of everything", None);
        assert_eq!(
            strip(&[new.clone(), old.clone()], &[]).as_deref(),
            Some("watch the logs of every… +1")
        );
        assert_eq!(
            strip(&[old, new], &[]).as_deref(),
            Some("watch the logs of every… +1")
        );
    }

    #[test]
    fn the_strip_takes_the_last_task_when_none_has_a_start() {
        let mut a = task("t1", "first", None);
        let mut b = task("t2", "second", None);
        a.started_ms = None;
        b.started_ms = None;
        assert_eq!(strip(&[a, b], &[]).as_deref(), Some("second +1"));
    }

    #[test]
    fn the_strip_falls_back_from_description_to_command_kind_and_id() {
        let by_command = task("t1", "", Some("make\ttest"));
        assert_eq!(strip(&[by_command], &[]).as_deref(), Some("make test"));
        assert_eq!(
            strip(&[task("t1", "", None)], &[]).as_deref(),
            Some("shell")
        );
        let mut bare = task("t9", "", None);
        bare.kind.clear();
        assert_eq!(strip(&[bare], &[]).as_deref(), Some("t9"));
    }

    #[test]
    fn the_strip_counts_cron_jobs() {
        let jobs = [cron("ping", true, None), cron("once", false, None)];
        assert_eq!(strip(&[], &jobs).as_deref(), Some("2 scheduled"));
        assert_eq!(
            strip(&[task("t1", "build", None)], &jobs[..1]).as_deref(),
            Some("build · 1 scheduled")
        );
    }
}
