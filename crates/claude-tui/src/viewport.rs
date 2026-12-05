//! The scroll and selection over one conversation's rendered items. Pure.
//!
//! The items' lines are laid end to end with a blank line between items, and the view shows
//! `height` of them from a top line. The top is either the bottom of the content (`Bottom`, which
//! follows new items) or an anchor: a line within an item, so items added above (a history page) or
//! dropped from the front don't move what is on screen.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use claude_transcript::transcript::Item;
use jiff::tz::TimeZone;
use tuidom::spans::Span;
use tuidom::style::Color;

use crate::render::{self, Line};

/// Cells the selection gutter takes before each line.
const GUTTER: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pos {
    /// The last line is the view's last row.
    Bottom,
    /// The view's first row is line `line` of the item `id`; `line` may be the blank line after it.
    Anchor { id: String, line: usize },
}

struct Entry {
    item: Item,
    width: usize,
    expanded: bool,
    lines: Arc<Vec<Line>>,
}

/// The view's closures run on tuidom's threads, so a viewport must be `Send`.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Viewport>();
};

pub struct Viewport {
    tz: TimeZone,
    width: usize,
    height: usize,
    entries: Vec<Entry>,
    /// The first line of each entry.
    starts: Vec<usize>,
    index: HashMap<String, usize>,
    total: usize,
    expanded: HashSet<String>,
    selected: Option<String>,
    /// Where the selected item was in the list, for when it disappears.
    selected_at: usize,
    pos: Pos,
    /// The top line as of the last change, for an anchor whose item is gone.
    top_hint: usize,
    at_start: bool,
}

impl Viewport {
    pub fn new(tz: TimeZone) -> Viewport {
        Viewport {
            tz,
            width: 80,
            height: 24,
            entries: Vec::new(),
            starts: Vec::new(),
            index: HashMap::new(),
            total: 0,
            expanded: HashSet::new(),
            selected: None,
            selected_at: 0,
            pos: Pos::Bottom,
            top_hint: 0,
            at_start: false,
        }
    }

    /// The conversation's first item is the first loaded: there is nothing older to ask for.
    pub fn set_at_start(&mut self, at_start: bool) {
        self.at_start = at_start;
    }

    /// The width and height of the pane the lines are drawn in.
    pub fn set_size(&mut self, width: usize, height: usize) {
        let width = width.max(GUTTER + 1);
        let height = height.max(1);
        let resized = width != self.width;
        self.width = width;
        self.height = height;
        if resized {
            let items: Vec<Item> = self.entries.drain(..).map(|e| e.item).collect();
            self.set_items(items);
        } else {
            self.settle();
        }
    }

    /// Replaces the items. Those unchanged since the last call keep their lines.
    pub fn set_items(&mut self, items: Vec<Item>) {
        let was_last = match (&self.selected, self.entries.last()) {
            (Some(s), Some(last)) => last.item.id() == s,
            (None, _) => true,
            _ => false,
        };
        let text_width = self.width - GUTTER;
        let mut old: HashMap<String, Entry> = std::mem::take(&mut self.entries)
            .into_iter()
            .map(|e| (e.item.id().to_string(), e))
            .collect();
        self.entries = items
            .into_iter()
            .map(|item| {
                let expanded =
                    matches!(item, Item::Tool { .. }) && self.expanded.contains(item.id());
                match old.remove(item.id()) {
                    Some(e)
                        if e.width == text_width && e.expanded == expanded && e.item == item =>
                    {
                        e
                    }
                    _ => {
                        let mut lines = render::item_lines(&item, text_width, expanded, &self.tz);
                        if lines.is_empty() {
                            lines.push(Vec::new());
                        }
                        Entry {
                            item,
                            width: text_width,
                            expanded,
                            lines: Arc::new(lines),
                        }
                    }
                }
            })
            .collect();
        self.layout();
        self.fix_selection(was_last);
        self.settle();
    }

    fn layout(&mut self) {
        self.starts.clear();
        self.index.clear();
        let mut at = 0;
        for (i, e) in self.entries.iter().enumerate() {
            self.starts.push(at);
            self.index.insert(e.item.id().to_string(), i);
            at += e.lines.len() + 1;
        }
        self.total = at.saturating_sub(1);
    }

    fn fix_selection(&mut self, was_last: bool) {
        if self.entries.is_empty() {
            self.selected = None;
            self.selected_at = 0;
            return;
        }
        let last = self.entries.len() - 1;
        if self.pos == Pos::Bottom && was_last {
            self.select(last);
            return;
        }
        match self.selected.as_ref().and_then(|s| self.index.get(s)) {
            Some(&i) => self.selected_at = i,
            None if self.selected.is_none() => {
                let top = self.top_line();
                self.select(self.locate(top).0.min(last));
            }
            None => self.select(self.selected_at.min(last)),
        }
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(self.entries[i].item.id().to_string());
        self.selected_at = i;
    }

    /// Fits the position to the layout: an anchor whose item is gone becomes the nearest line.
    fn settle(&mut self) {
        if let Pos::Anchor { id, line } = &self.pos {
            match self.index.get(id) {
                Some(&i) => {
                    let line = (*line).min(self.entries[i].lines.len());
                    self.pos = Pos::Anchor {
                        id: id.clone(),
                        line,
                    };
                }
                None => {
                    let top = self.top_hint.min(self.max_top());
                    self.anchor_at(top);
                }
            }
        }
        self.top_hint = self.top_line();
    }

    fn max_top(&self) -> usize {
        self.total.saturating_sub(self.height)
    }

    /// The entry holding `line` and the line's place in it (the entry's length for the blank line
    /// after it).
    fn locate(&self, line: usize) -> (usize, usize) {
        if self.entries.is_empty() {
            return (0, 0);
        }
        let i = self.starts.partition_point(|&s| s <= line).max(1) - 1;
        (i, (line - self.starts[i]).min(self.entries[i].lines.len()))
    }

    fn anchor_at(&mut self, top: usize) {
        if self.entries.is_empty() {
            self.pos = Pos::Bottom;
            return;
        }
        let (i, line) = self.locate(top);
        self.pos = Pos::Anchor {
            id: self.entries[i].item.id().to_string(),
            line,
        };
    }

    /// The first line on screen.
    pub fn top_line(&self) -> usize {
        match &self.pos {
            Pos::Bottom => self.max_top(),
            Pos::Anchor { id, line } => self
                .index
                .get(id)
                .map_or(self.top_hint, |&i| self.starts[i] + line)
                .min(self.max_top()),
        }
    }

    pub fn total_lines(&self) -> usize {
        self.total
    }

    /// Whether the view follows the end of the conversation.
    pub fn following(&self) -> bool {
        self.pos == Pos::Bottom
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn selected_item(&self) -> Option<&Item> {
        let i = *self.index.get(self.selected.as_deref()?)?;
        Some(&self.entries[i].item)
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    /// The lines on screen, each with a gutter and whether it belongs to the selected item. The
    /// selected item's bar is `--primary` while the pane has the keyboard (`focused`), else muted.
    pub fn visible(&self, focused: bool) -> Vec<(Line, bool)> {
        let top = self.top_line();
        let end = (top + self.height).min(self.total);
        let mut out = Vec::with_capacity(end.saturating_sub(top));
        for line in top..end {
            let (i, at) = self.locate(line);
            let entry = &self.entries[i];
            let selected =
                at < entry.lines.len() && self.selected.as_deref() == Some(entry.item.id());
            let mut full: Line = vec![if selected {
                Span::new(
                    "┃ ",
                    tuidom::spans::SpanStyle::default().color(Color::var(if focused {
                        "--primary"
                    } else {
                        "--muted-foreground"
                    })),
                )
            } else {
                Span::plain("  ")
            }];
            if let Some(text) = entry.lines.get(at) {
                full.extend(text.iter().cloned());
            }
            out.push((full, selected));
        }
        out
    }

    /// The top is within a screen of the first line and older rows may exist.
    pub fn wants_older(&self) -> bool {
        !self.at_start && self.top_line() <= self.height
    }

    fn set_top(&mut self, top: usize, down: bool) {
        let top = top.min(self.max_top());
        if down && top >= self.max_top() {
            self.pos = Pos::Bottom;
        } else {
            self.anchor_at(top);
        }
        self.top_hint = top;
    }

    fn end_of(&self, i: usize) -> usize {
        self.starts[i] + self.entries[i].lines.len()
    }

    /// Scrolls so as much of entry `i` as fits is on screen, if its edge nearest `from_below` isn't.
    fn show(&mut self, i: usize, below: bool) {
        let top = self.top_line();
        let (start, end) = (self.starts[i], self.end_of(i));
        let len = end - start;
        if below && end > top + self.height {
            let new = if len <= self.height {
                end - self.height
            } else {
                start
            };
            self.set_top(new, true);
        } else if !below && start < top {
            let new = if len <= self.height {
                start
            } else {
                end - self.height
            };
            self.set_top(new, false);
        }
    }

    /// `j`: down a line while the selected item runs past the bottom, else on to the next item.
    pub fn down(&mut self) {
        let Some(&i) = self.selected.as_ref().and_then(|s| self.index.get(s)) else {
            return;
        };
        let top = self.top_line();
        if self.end_of(i) > top + self.height {
            self.set_top(top + 1, true);
        } else if i + 1 < self.entries.len() {
            self.select(i + 1);
            self.show(i + 1, true);
        } else {
            self.set_top(self.max_top(), true);
        }
    }

    /// `k`: up a line while the selected item runs past the top, else on to the previous item.
    /// Either way the view stops following the end.
    pub fn up(&mut self) {
        let Some(&i) = self.selected.as_ref().and_then(|s| self.index.get(s)) else {
            return;
        };
        if self.pos == Pos::Bottom {
            self.anchor_at(self.top_line());
        }
        let top = self.top_line();
        if self.starts[i] < top {
            self.set_top(top - 1, false);
        } else if i > 0 {
            self.select(i - 1);
            self.show(i - 1, false);
        }
    }

    /// Selects the item `id` and puts its start at the top of the view (its end, if it is taller
    /// than the view, stays below). Leaves following. False when there is no such item.
    pub fn select_id(&mut self, id: &str) -> bool {
        let Some(&i) = self.index.get(id) else {
            return false;
        };
        self.select(i);
        self.set_top(self.starts[i], false);
        true
    }

    /// Scrolls so the selected item is on screen, as much of it as fits.
    pub fn reveal_selected(&mut self) {
        let Some(&i) = self.selected.as_ref().and_then(|s| self.index.get(s)) else {
            return;
        };
        let top = self.top_line();
        if self.end_of(i) > top + self.height {
            self.show(i, true);
        } else if self.starts[i] < top {
            self.show(i, false);
        }
    }

    /// `g`: the first item at the top.
    pub fn first(&mut self) {
        if !self.entries.is_empty() {
            self.select(0);
            self.set_top(0, false);
        }
    }

    /// `G`: the last item, following the end.
    pub fn last(&mut self) {
        if !self.entries.is_empty() {
            self.select(self.entries.len() - 1);
            self.pos = Pos::Bottom;
            self.top_hint = self.top_line();
        }
    }

    pub fn half_down(&mut self) {
        let by = (self.height / 2).max(1);
        self.set_top(self.top_line() + by, true);
        self.select_in_view(true);
    }

    pub fn half_up(&mut self) {
        let by = (self.height / 2).max(1);
        self.set_top(self.top_line().saturating_sub(by), false);
        self.select_in_view(false);
    }

    /// Keeps the selection on screen: when it isn't, it goes to the first item in view after a
    /// move down and the last after one up.
    fn select_in_view(&mut self, down: bool) {
        let Some(&i) = self.selected.as_ref().and_then(|s| self.index.get(s)) else {
            return;
        };
        let top = self.top_line();
        let bottom = top + self.height;
        if self.starts[i] < bottom && self.end_of(i) > top {
            return;
        }
        let pick = if down {
            let (at, off) = self.locate(top);
            if off >= self.entries[at].lines.len() {
                (at + 1).min(self.entries.len() - 1)
            } else {
                at
            }
        } else {
            self.locate((bottom - 1).min(self.total.saturating_sub(1)))
                .0
        };
        self.select(pick);
    }

    /// Opens or folds the selected tool call; other items ignore it.
    pub fn toggle(&mut self) {
        let Some(item) = self.selected_item() else {
            return;
        };
        if !matches!(item, Item::Tool { .. }) {
            return;
        }
        let id = item.id().to_string();
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        let items: Vec<Item> = self.entries.drain(..).map(|e| e.item).collect();
        self.set_items(items);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use claude_transcript::transcript::ToolState;

    use super::*;

    /// An item of `lines` lines at the test width.
    fn note(id: &str, lines: usize) -> Item {
        Item::Notice {
            id: id.into(),
            at_ms: 0,
            text: (0..lines)
                .map(|n| format!("{id} line {n}"))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    fn tool(id: &str) -> Item {
        Item::Tool {
            id: id.into(),
            at_ms: 0,
            name: "Read".into(),
            target: "a".into(),
            input: String::new(),
            output: Some("one\ntwo\nthree".into()),
            state: ToolState::Ok,
            truncated: false,
            images: vec![],
        }
    }

    fn view(items: Vec<Item>, height: usize) -> Viewport {
        let mut v = Viewport::new(TimeZone::UTC);
        v.set_size(42, height);
        v.set_items(items);
        v
    }

    fn texts(v: &Viewport) -> Vec<String> {
        v.visible(true)
            .into_iter()
            .map(|(l, _)| l.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect()
    }

    fn notes(n: usize, lines: usize) -> Vec<Item> {
        (0..n).map(|i| note(&format!("n{i}"), lines)).collect()
    }

    #[test]
    fn it_starts_at_the_bottom_on_the_last_item() {
        let v = view(notes(5, 2), 6);
        // 5 items of 2 lines and 4 blanks: 14 lines.
        assert_eq!(v.total_lines(), 14);
        assert!(v.following());
        assert_eq!(v.top_line(), 8);
        assert_eq!(v.selected_id(), Some("n4"));
        let t = texts(&v);
        assert_eq!(t.len(), 6);
        assert_eq!(t[5], "┃   n4 line 1");
        assert_eq!(t[3], "  ");
        assert_eq!(t[4], "┃   n4 line 0");
    }

    #[test]
    fn short_content_is_top_aligned_and_a_gap_is_never_selected() {
        let v = view(notes(2, 1), 10);
        assert_eq!(v.top_line(), 0);
        let rows = v.visible(true);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows.iter().map(|(_, s)| *s).collect::<Vec<_>>(),
            [false, false, true]
        );
    }

    #[test]
    fn new_items_keep_the_last_line_on_screen_while_following() {
        let mut v = view(notes(5, 2), 6);
        let mut items = notes(5, 2);
        items.push(note("n5", 3));
        v.set_items(items);
        assert!(v.following());
        assert_eq!(v.top_line(), v.total_lines() - 6);
        assert_eq!(v.selected_id(), Some("n5"));
        assert_eq!(texts(&v).last().unwrap(), "┃   n5 line 2");
    }

    #[test]
    fn the_selection_stays_when_it_wasnt_on_the_last_item() {
        let mut v = view(notes(5, 1), 20);
        v.up();
        assert_eq!(v.selected_id(), Some("n3"));
        v.set_items(notes(6, 1));
        assert_eq!(v.selected_id(), Some("n3"));
    }

    #[test]
    fn k_and_j_move_by_item_when_it_fits_the_view() {
        let mut v = view(notes(10, 2), 6);
        v.up();
        assert_eq!(v.selected_id(), Some("n8"));
        assert!(!v.following());
        for _ in 0..3 {
            v.up();
        }
        assert_eq!(v.selected_id(), Some("n5"));
        assert!(!v.following());
        // n5 starts at line 15; the view shows it.
        let top = v.top_line();
        assert!(top <= 15 && 15 < top + 6);
        v.down();
        assert_eq!(v.selected_id(), Some("n6"));
    }

    #[test]
    fn an_item_taller_than_the_view_scrolls_a_line_at_a_time() {
        let mut v = view(vec![note("a", 1), note("big", 10), note("z", 1)], 4);
        v.first();
        assert_eq!(v.selected_id(), Some("a"));
        v.down();
        assert_eq!(v.selected_id(), Some("big"));
        let top = v.top_line();
        // Its start is on screen.
        assert_eq!(top, 2);
        v.down();
        assert_eq!(v.selected_id(), Some("big"));
        assert_eq!(v.top_line(), top + 1);
        while v.selected_id() == Some("big") {
            v.down();
        }
        assert_eq!(v.selected_id(), Some("z"));
        assert!(v.following());
        // Going back up enters it at its end and scrolls up a line at a time.
        v.up();
        assert_eq!(v.selected_id(), Some("big"));
        assert_eq!(v.top_line(), 8);
        v.up();
        assert_eq!(v.top_line(), 7);
    }

    #[test]
    fn up_leaves_the_bottom_and_down_to_the_last_line_returns() {
        let mut v = view(notes(3, 5), 6);
        assert!(v.following());
        v.up();
        v.up();
        assert!(!v.following());
        v.down();
        v.down();
        assert!(v.following());
        assert_eq!(v.top_line(), v.total_lines() - 6);
    }

    #[test]
    fn k_stops_following_so_new_items_leave_the_view_alone() {
        let mut v = view(notes(10, 2), 6);
        v.up();
        assert!(!v.following());
        let before = texts(&v);
        let mut items = notes(10, 2);
        items.push(note("n10", 2));
        v.set_items(items);
        assert_eq!(texts(&v), before);
        assert!(!v.following());
    }

    #[test]
    fn select_id_picks_the_item_puts_it_at_the_top_and_stops_following() {
        let mut v = view(notes(10, 2), 6);
        assert!(v.following());
        assert!(v.select_id("n3"));
        assert_eq!(v.selected_id(), Some("n3"));
        assert!(!v.following());
        assert_eq!(v.top_line(), 9);
        assert!(!v.select_id("missing"));
        assert_eq!(v.selected_id(), Some("n3"));
        // Near the end the view can't scroll further: the item is still on screen.
        assert!(v.select_id("n9"));
        assert_eq!(v.top_line(), v.total_lines() - 6);
        assert_eq!(texts(&v).last().unwrap(), "┃   n9 line 1");
    }

    #[test]
    fn reveal_selected_brings_the_item_back_when_the_view_shrinks() {
        let mut v = view(notes(10, 3), 12);
        v.select_id("n5");
        assert!(v.visible(true).iter().any(|(_, s)| *s));
        v.set_size(42, 4);
        v.reveal_selected();
        let top = v.top_line();
        let start = 5 * 4;
        assert!(start >= top && start < top + 4, "top {top}");
    }

    #[test]
    fn g_and_capital_g() {
        let mut v = view(notes(20, 2), 6);
        v.first();
        assert_eq!(
            (v.selected_id(), v.top_line(), v.following()),
            (Some("n0"), 0, false)
        );
        v.last();
        assert_eq!((v.selected_id(), v.following()), (Some("n19"), true));
        assert_eq!(v.top_line(), v.total_lines() - 6);
    }

    #[test]
    fn half_pages_scroll_and_pull_the_selection_onto_the_view() {
        let mut v = view(notes(20, 2), 8);
        v.first();
        v.half_down();
        assert_eq!(v.top_line(), 4);
        let id = v.selected_id().unwrap().to_string();
        let top = v.top_line();
        // The selected item is in view.
        let visible = v.visible(true);
        assert!(visible.iter().any(|(_, s)| *s), "{id} at top {top}");
        for _ in 0..20 {
            v.half_down();
        }
        assert!(v.following());
        v.half_up();
        assert!(!v.following());
        assert!(v.visible(true).iter().any(|(_, s)| *s));
    }

    #[test]
    fn toggle_expands_a_tool_and_ignores_others() {
        let mut v = view(vec![note("a", 1), tool("t")], 20);
        v.up();
        assert_eq!(v.selected_id(), Some("a"));
        v.toggle();
        assert!(!v.is_expanded("a"));
        v.down();
        assert_eq!(v.selected_id(), Some("t"));
        let before = v.total_lines();
        v.toggle();
        assert!(v.is_expanded("t"));
        assert!(v.total_lines() > before);
        v.toggle();
        assert!(!v.is_expanded("t"));
        assert_eq!(v.total_lines(), before);
    }

    #[test]
    fn items_prepended_leave_the_anchor_on_the_same_screen_line() {
        let mut v = view(notes(10, 2), 6);
        v.first();
        v.down();
        v.down();
        v.down();
        assert!(!v.following());
        let before = texts(&v);
        let mut items = notes(5, 3)
            .into_iter()
            .map(|mut i| {
                if let Item::Notice { id, .. } = &mut i {
                    *id = format!("old{id}");
                }
                i
            })
            .collect::<Vec<_>>();
        items.extend(notes(10, 2));
        v.set_items(items);
        assert_eq!(texts(&v), before);
    }

    #[test]
    fn items_dropped_from_the_front_leave_the_anchor_alone() {
        let mut v = view(notes(10, 2), 6);
        v.first();
        for _ in 0..4 {
            v.down();
        }
        let before = texts(&v);
        v.set_items(notes(10, 2).into_iter().skip(2).collect());
        assert_eq!(texts(&v), before);
        assert!(!v.following());
    }

    #[test]
    fn a_vanished_anchor_falls_back_to_the_nearest_line() {
        let mut v = view(notes(10, 2), 6);
        v.first();
        for _ in 0..4 {
            v.down();
        }
        let top = v.top_line();
        let mut items = notes(10, 2);
        let gone = match &v.pos {
            Pos::Anchor { id, .. } => id.clone(),
            Pos::Bottom => unreachable!(),
        };
        items.retain(|i| i.id() != gone);
        v.set_items(items);
        assert!(v.top_line() <= top && top - v.top_line() <= 3);
        assert!(v.selected_id().is_some());
    }

    #[test]
    fn the_selected_item_vanishing_selects_the_nearest() {
        let mut v = view(notes(5, 1), 20);
        v.up();
        v.up();
        assert_eq!(v.selected_id(), Some("n2"));
        let items: Vec<Item> = notes(5, 1).into_iter().filter(|i| i.id() != "n2").collect();
        v.set_items(items);
        assert_eq!(v.selected_id(), Some("n3"));
    }

    #[test]
    fn it_asks_for_older_rows_near_the_top() {
        let mut v = view(notes(30, 2), 6);
        assert!(!v.wants_older());
        v.first();
        assert!(v.wants_older());
        v.set_at_start(true);
        assert!(!v.wants_older());
        v.set_at_start(false);
        v.half_down();
        v.half_down();
        assert!(v.wants_older());
        v.half_down();
        assert!(!v.wants_older());
    }

    #[test]
    fn a_resize_keeps_the_anchor_and_rewraps() {
        let long = Item::Notice {
            id: "long".into(),
            at_ms: 0,
            text: "word ".repeat(30),
        };
        let mut v = view(vec![note("a", 3), long, note("z", 3)], 6);
        let wide = v.total_lines();
        v.set_size(22, 6);
        assert!(v.total_lines() > wide);
        v.set_size(42, 6);
        assert_eq!(v.total_lines(), wide);
        assert!(v.following());
    }

    #[test]
    fn a_big_conversation_updates_quickly() {
        let items = notes(5000, 3);
        let mut v = view(items.clone(), 40);
        v.up();
        let mut more = items;
        more.push(note("new", 3));
        let start = Instant::now();
        v.set_items(more);
        let rows = v.visible(true);
        let took = start.elapsed();
        println!("5,000 items: set_items and visible took {took:?}");
        assert_eq!(rows.len(), 40);
        assert!(took.as_millis() < 50, "{took:?}");
    }
}
