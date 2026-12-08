//! A fact line fitted by rank, and the priorities a footer's key hints take. Pure.

use tuidom_components::Fact;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A key and what it does, as a hint draws them.
pub type Hint = (&'static str, &'static str);

/// Cells of a fact separator, ` · `.
const SEPARATOR: usize = 3;
/// A ranked fact cut shorter than this is left out instead.
const LEAST_FACT: usize = 6;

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

/// What a footer keeps of its left side while its hints give way, in cells: the first fact that
/// has any text, and a cell for the `…` `StatusBar` ends a cut left side with.
pub fn first_fact_width(facts: &[Fact]) -> u16 {
    facts
        .iter()
        .map(fact_width)
        .find(|&w| w > 0)
        .map_or(0, |w| u16::try_from(w + 1).unwrap_or(u16::MAX))
}

/// `hints` with the priority a `KeyHint` takes: the best ranked has the highest. `ranks` lists
/// every index best first.
pub fn with_priority(hints: &[Hint], ranks: &[usize]) -> Vec<(&'static str, &'static str, i32)> {
    hints
        .iter()
        .enumerate()
        .map(|(i, &(key, label))| {
            let place = ranks.iter().position(|&r| r == i).unwrap_or(ranks.len());
            (key, label, (ranks.len() - place) as i32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(facts: &[Fact]) -> Vec<&str> {
        facts.iter().map(|f| f.text.as_str()).collect()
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
    fn the_best_ranked_hint_has_the_highest_priority() {
        let hints: &[Hint] = &[("i", "message"), ("s", "stop"), ("tab", "pane")];
        let with = with_priority(hints, &[0, 2, 1]);
        assert_eq!(
            with,
            [("i", "message", 3), ("s", "stop", 1), ("tab", "pane", 2)]
        );
    }

    #[test]
    fn the_left_keeps_the_first_fact_that_has_text() {
        let facts = [Fact::new(""), Fact::new("line 1969/2160"), Fact::new("x")];
        assert_eq!(first_fact_width(&facts), 15);
        assert_eq!(first_fact_width(&[]), 0);
    }
}
