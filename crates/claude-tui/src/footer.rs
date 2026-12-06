//! What a footer row keeps when the width is short: the best-ranked key hints, then as much of
//! the left facts as is left. Also a fact line fitted by rank. Pure.

use tuidom_components::Fact;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A key and what it does, as a hint draws them.
pub type Hint = (&'static str, &'static str);

/// Cells between two hints, and between the left facts and the first hint.
const GAP: usize = 2;
/// Cells of a fact separator, ` · `.
const SEPARATOR: usize = 3;
/// The hints kept however short the row is.
const ALWAYS: usize = 2;
/// A ranked fact cut shorter than this is left out instead.
const LEAST_FACT: usize = 6;

fn hint_width((key, label): &Hint) -> usize {
    key.width() + 1 + label.width()
}

fn fact_width(fact: &Fact) -> usize {
    fact.text.width()
        + fact
            .parts
            .iter()
            .map(|(text, _)| text.width())
            .sum::<usize>()
}

fn facts_width(facts: &[Fact]) -> usize {
    let widths: Vec<usize> = facts
        .iter()
        .map(fact_width)
        .filter(|&width| width > 0)
        .collect();
    widths.iter().sum::<usize>() + widths.len().saturating_sub(1) * SEPARATOR
}

/// The indexes into `hints`, in their order, of those kept. `ranks` lists every index best first;
/// a hint is kept while all the kept ones, with `min_left` cells for the left facts and the gaps,
/// fit `width`, and the first two ranked are kept regardless.
pub fn fit_hints(hints: &[Hint], ranks: &[usize], min_left: usize, width: usize) -> Vec<usize> {
    let budget = width.saturating_sub(min_left + if min_left > 0 { GAP } else { 0 });
    let mut kept = Vec::new();
    let mut used = 0;
    for (n, &i) in ranks.iter().enumerate() {
        let next = used + hint_width(&hints[i]) + if kept.is_empty() { 0 } else { GAP };
        if next <= budget || n < ALWAYS {
            kept.push(i);
            used = next;
        }
    }
    kept.sort_unstable();
    kept
}

/// The facts that fit `room`: the last ones go first, and the first is cut with `…` when it
/// alone is too wide.
pub fn fit_facts(facts: &[Fact], room: usize) -> Vec<Fact> {
    let mut facts: Vec<Fact> = facts
        .iter()
        .filter(|fact| fact_width(fact) > 0)
        .cloned()
        .collect();
    while facts.len() > 1 && facts_width(&facts) > room {
        facts.pop();
    }
    if let Some(first) = facts.first_mut()
        && fact_width(first) > room
    {
        *first = Fact::new(cut(&first.text, room)).tone(first.tone);
    }
    facts
}

/// The facts that fit `room`, in their order. `ranks` lists every index best first; the worst
/// ranked is cut with `…`, or left out when that would leave it under six cells, then the next
/// worst, until the rest fit. The best is cut, never left out.
pub fn fit_ranked(facts: &[Fact], ranks: &[usize], room: usize) -> Vec<Fact> {
    let mut kept: Vec<Option<Fact>> = facts.iter().cloned().map(Some).collect();
    let width = |kept: &[Option<Fact>]| {
        let facts: Vec<Fact> = kept.iter().flatten().cloned().collect();
        facts_width(&facts)
    };
    for (n, &i) in ranks.iter().enumerate().rev() {
        let over = width(&kept).saturating_sub(room);
        if over == 0 {
            break;
        }
        let Some(fact) = kept[i].as_ref() else {
            continue;
        };
        let left = fact_width(fact).saturating_sub(over);
        kept[i] = if n == 0 || left >= LEAST_FACT {
            Some(Fact::new(cut(&fact.text, left)).tone(fact.tone))
        } else {
            None
        };
    }
    kept.into_iter().flatten().collect()
}

/// `text` in at most `room` cells, ending in `…` when some of it went.
fn cut(text: &str, room: usize) -> String {
    if text.width() <= room {
        return text.to_string();
    }
    let Some(room) = room.checked_sub(1) else {
        return String::new();
    };
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > room {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

fn hints_width(hints: &[Hint], kept: &[usize]) -> usize {
    kept.iter().map(|&i| hint_width(&hints[i])).sum::<usize>() + kept.len().saturating_sub(1) * GAP
}

/// The footer for `width` cells: the facts that fit and the indexes of the hints kept. The first
/// fact is what the hints leave room for before the facts give way; when even the two best hints
/// would cut it, only the best one stays.
pub fn fit_footer(
    facts: &[Fact],
    hints: &[Hint],
    ranks: &[usize],
    width: usize,
) -> (Vec<Fact>, Vec<usize>) {
    let min_left = facts.iter().map(fact_width).find(|&w| w > 0).unwrap_or(0);
    let mut kept = fit_hints(hints, ranks, min_left, width);
    if min_left > 0 && kept.len() > 1 && min_left + GAP + hints_width(hints, &kept) > width {
        kept = ranks.iter().take(1).copied().collect();
    }
    let hints_total = hints_width(hints, &kept);
    let room = width.saturating_sub(hints_total + if hints_total > 0 { GAP } else { 0 });
    (fit_facts(facts, room), kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HINTS: &[Hint] = &[
        ("i", "message"),
        ("s", "stop"),
        ("tab", "pane"),
        ("esc", "board"),
        ("?", "keys"),
    ];
    const RANKS: &[usize] = &[0, 1, 4, 3, 2];

    fn texts(facts: &[Fact]) -> Vec<&str> {
        facts.iter().map(|f| f.text.as_str()).collect()
    }

    #[test]
    fn every_hint_stays_when_there_is_room() {
        assert_eq!(fit_hints(HINTS, RANKS, 9, 80), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_worst_ranked_hints_go_first() {
        // i message (9) + s stop (6) + ? keys (6) + esc board (9) + gaps 6 = 36, plus tab pane 8 + 2
        assert_eq!(fit_hints(HINTS, RANKS, 9, 9 + 2 + 36), vec![0, 1, 3, 4]);
        assert_eq!(fit_hints(HINTS, RANKS, 9, 9 + 2 + 26), vec![0, 1, 4]);
    }

    #[test]
    fn the_first_two_ranked_stay_in_no_room() {
        assert_eq!(fit_hints(HINTS, RANKS, 9, 5), vec![0, 1]);
    }

    #[test]
    fn a_narrower_hint_may_follow_one_that_did_not_fit() {
        let hints: &[Hint] = &[
            ("a", "x"),
            ("b", "y"),
            ("c", "a long label here"),
            ("d", "z"),
        ];
        assert_eq!(fit_hints(hints, &[0, 1, 2, 3], 0, 13), vec![0, 1, 3]);
    }

    #[test]
    fn the_last_facts_give_way_then_the_first_is_cut() {
        let facts = [
            Fact::new("following"),
            Fact::new("Older history unavailable"),
        ];
        assert_eq!(
            texts(&fit_facts(&facts, 80)),
            ["following", "Older history unavailable"]
        );
        assert_eq!(texts(&fit_facts(&facts, 20)), ["following"]);
        assert_eq!(texts(&fit_facts(&facts, 6)), ["follo…"]);
        assert_eq!(texts(&fit_facts(&facts, 0)), [""]);
    }

    #[test]
    fn ranked_facts_are_cut_then_left_out_worst_first() {
        let facts = [
            Fact::new("claude"),
            Fact::new("worktree-tui-s6-look"),
            Fact::new("jupiter"),
            Fact::new("watched"),
            Fact::new("waiting"),
        ];
        let ranks = [4, 3, 2, 0, 1];
        // 6 + 20 + 7 + 7 + 7 and four separators: 59
        assert_eq!(fit_ranked(&facts, &ranks, 59).len(), 5);
        assert_eq!(
            texts(&fit_ranked(&facts, &ranks, 50)),
            ["claude", "worktree-t…", "jupiter", "watched", "waiting"]
        );
        assert_eq!(
            texts(&fit_ranked(&facts, &ranks, 36)),
            ["claude", "jupiter", "watched", "waiting"]
        );
        assert_eq!(
            texts(&fit_ranked(&facts, &ranks, 20)),
            ["watched", "waiting"]
        );
        assert_eq!(texts(&fit_ranked(&facts, &ranks, 5)), ["wait…"]);
    }

    #[test]
    fn wide_glyphs_count_two_cells() {
        let facts = [Fact::new("日本語の説明")];
        assert_eq!(texts(&fit_facts(&facts, 12)), ["日本語の説明"]);
        assert_eq!(texts(&fit_facts(&facts, 11)), ["日本語の説…"]);
        assert_eq!(texts(&fit_facts(&facts, 6)), ["日本…"]);
        assert_eq!(hint_width(&("⌘", "说明")), 1 + 1 + 4);
    }

    #[test]
    fn one_hint_stays_rather_than_cutting_the_first_fact() {
        let facts = [Fact::new("line 1969/2160")];
        // line 1969/2160 (14) + gap 2 + i message (9) + gap 2 + s stop (6) = 33
        let (left, kept) = fit_footer(&facts, HINTS, RANKS, 33);
        assert_eq!((texts(&left), kept), (vec!["line 1969/2160"], vec![0, 1]));
        let (left, kept) = fit_footer(&facts, HINTS, RANKS, 32);
        assert_eq!((texts(&left), kept), (vec!["line 1969/2160"], vec![0]));
        let (left, kept) = fit_footer(&facts, HINTS, RANKS, 20);
        assert_eq!((texts(&left), kept), (vec!["line 196…"], vec![0]));
    }

    #[test]
    fn facts_and_hints_never_pass_the_width() {
        let facts = [
            Fact::new("following"),
            Fact::new("Older history unavailable (unknown_session)"),
        ];
        for width in 20..=120 {
            let (left, kept) = fit_footer(&facts, HINTS, RANKS, width);
            let hints_total = hints_width(HINTS, &kept);
            assert!(
                facts_width(&left) + GAP + hints_total <= width,
                "{width}: {:?} {kept:?}",
                texts(&left)
            );
        }
    }
}
