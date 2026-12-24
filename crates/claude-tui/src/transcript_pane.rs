//! The selection and the rows of one conversation's rendered items, for a pane that tuidom
//! scrolls. Pure.
//!
//! The items' lines are laid end to end with a blank row between items, as the pane's `gap: 1 0`
//! lays them out, so a row number here is a row of the pane's content. The pane's scroll offset
//! is the first row on screen. It lives in the document, not here: each move takes the offset and
//! the pane's height and gives the offset to scroll to.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use claude_transcript::transcript::{Item, SpeakerKind, ToolState};
use jiff::tz::TimeZone;

use crate::images::Mode;
use crate::render::{self, Line, RowImage};

/// Cells the selection gutter takes before each line.
pub const GUTTER: usize = 2;

/// An item's lines, to be drawn as one keyed child of the pane. `version` changes whenever the
/// lines do, so an unchanged item keeps its nodes.
#[derive(Clone)]
pub struct Row {
    pub id: String,
    pub version: u64,
    pub lines: Arc<Vec<Line>>,
    /// The image slots among the lines.
    pub images: Arc<Vec<RowImage>>,
    /// The cell of a running tool's glyph on the first line, which is drawn as a `Spinner`.
    pub spin_at: Option<usize>,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.version == other.version
    }
}

/// A place in the content that survives items being added above it: `rows_in` rows into the
/// item `id` (the item's length for the blank row after it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub id: String,
    pub rows_in: usize,
}

/// What an entry stands for.
#[derive(Clone, PartialEq)]
enum Kind {
    Plain,
    /// A tool call listed under an open run.
    Call,
    /// Two or more tool calls with nothing between them: one row, its calls after it while open.
    Run {
        open: bool,
        tools: Vec<Item>,
    },
}

struct Entry {
    item: Item,
    kind: Kind,
    width: usize,
    expanded: bool,
    version: u64,
    lines: Arc<Vec<Line>>,
    images: Arc<Vec<RowImage>>,
    mode: Mode,
}

enum Slot {
    One(Item),
    Run(String, Vec<Item>),
}

/// Groups runs of two or more consecutive tool calls.
fn slots(items: Vec<Item>) -> Vec<Slot> {
    fn flush(run: &mut Vec<Item>, out: &mut Vec<Slot>) {
        match run.len() {
            0 => {}
            1 => out.extend(run.pop().map(Slot::One)),
            _ => {
                let id = format!("run:{}", run[0].id());
                out.push(Slot::Run(id, std::mem::take(run)));
            }
        }
    }
    let mut out = Vec::new();
    let mut run = Vec::new();
    for item in items {
        if matches!(item, Item::Tool { .. }) {
            run.push(item);
        } else {
            flush(&mut run, &mut out);
            out.push(Slot::One(item));
        }
    }
    flush(&mut run, &mut out);
    out
}

/// An item that opens and closes: a tool call, a message from someone else, or a row with a
/// report.
fn foldable(item: &Item) -> bool {
    match item {
        Item::Tool { .. } => true,
        Item::Prompt { from, .. } => from.is_some(),
        Item::Report { text, .. } => text.is_some(),
        Item::Agent { report, .. } => report.is_some(),
        _ => false,
    }
}

/// The conversation Enter opens from an item: `Some(Some(agent))` an agent's, `Some(None)` the
/// main one, `None` when the item leads nowhere.
pub fn opens(item: &Item) -> Option<Option<String>> {
    let from = |from: &Option<claude_transcript::transcript::Speaker>| {
        let from = from.as_ref()?;
        match from.kind {
            SpeakerKind::Agent => from.agent_id.clone().map(Some),
            SpeakerKind::Lead => Some(None),
            SpeakerKind::Session => None,
        }
    };
    match item {
        Item::Agent { agent_id, .. } => agent_id.clone().map(Some),
        Item::Report {
            agent_id, from: f, ..
        } => agent_id.clone().map(Some).or_else(|| from(f)),
        Item::Prompt { from: f, .. } => from(f),
        _ => None,
    }
}

/// The view's closures run on tuidom's threads, so a pane must be `Send`.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Pane>();
};

/// The cell of the glyph a `Spinner` takes the place of on an entry's first line.
fn spin_of(e: &Entry) -> Option<usize> {
    let running = |t: &Item| {
        matches!(
            t,
            Item::Tool {
                state: ToolState::Running,
                ..
            }
        )
    };
    match &e.kind {
        Kind::Plain => running(&e.item).then_some(render::INDENT),
        Kind::Call => running(&e.item).then_some(render::INDENT + 2),
        Kind::Run { open, tools } => {
            (!*open && tools.iter().any(running)).then_some(render::INDENT + 2)
        }
    }
}

pub struct Pane {
    tz: TimeZone,
    width: usize,
    entries: Vec<Entry>,
    /// The first row of each entry.
    starts: Vec<usize>,
    index: HashMap<String, usize>,
    total: usize,
    expanded: HashSet<String>,
    /// The user's choice for a run, by its id; a run with none is open only while it is last.
    run_open: HashMap<String, bool>,
    /// The run each tool call belongs to, open or not.
    parent: HashMap<String, String>,
    selected: Option<String>,
    /// Where the selected item was in the list, for when it disappears.
    selected_at: usize,
    at_start: bool,
    last_item: Option<String>,
    item_count: usize,
    versions: u64,
    mode: Mode,
}

impl Pane {
    pub fn new(tz: TimeZone) -> Pane {
        Pane {
            tz,
            width: 80,
            entries: Vec::new(),
            starts: Vec::new(),
            index: HashMap::new(),
            total: 0,
            expanded: HashSet::new(),
            run_open: HashMap::new(),
            parent: HashMap::new(),
            selected: None,
            selected_at: 0,
            at_start: false,
            last_item: None,
            item_count: 0,
            versions: 0,
            mode: Mode::Chip,
        }
    }

    /// Empties the pane for another conversation. The versions go on, as two conversations can
    /// share item ids and a row is redrawn only when its id or version differs.
    pub fn restart(&mut self) {
        let versions = self.versions;
        *self = Pane {
            versions,
            ..Pane::new(self.tz.clone())
        };
    }

    /// The conversation's first item is the first loaded: there is nothing older to ask for.
    pub fn set_at_start(&mut self, at_start: bool) {
        self.at_start = at_start;
    }

    /// The pane's width, gutter included. The next `set_items` rewraps what it changes.
    pub fn set_width(&mut self, width: usize) {
        self.width = width.max(GUTTER + 1);
    }

    fn next_version(&mut self) -> u64 {
        self.versions += 1;
        self.versions
    }

    /// How images are shown: a chip row each, or `IMAGE_ROWS` for the image. Rewraps every item.
    pub fn set_image_mode(&mut self, mode: Mode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        let mut entries = std::mem::take(&mut self.entries);
        for e in &mut entries {
            let (lines, images) = self.lines_of(&e.item, &e.kind, e.expanded);
            e.lines = lines;
            e.images = images;
            e.mode = mode;
            e.version = self.next_version();
        }
        self.entries = entries;
        self.layout();
    }

    fn lines_of(
        &self,
        item: &Item,
        kind: &Kind,
        expanded: bool,
    ) -> (Arc<Vec<Line>>, Arc<Vec<RowImage>>) {
        let width = self.width - GUTTER;
        let laid = match kind {
            Kind::Plain => render::item_laid(item, width, expanded, &self.tz, self.mode),
            Kind::Call => render::call_laid(item, width, expanded, &self.tz, self.mode),
            Kind::Run { open, tools } => render::Laid {
                lines: render::run_lines(tools, *open, width),
                images: Vec::new(),
            },
        };
        let mut lines = laid.lines;
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        (Arc::new(lines), Arc::new(laid.images))
    }

    /// Replaces the items. Those unchanged since the last call keep their lines. `following`
    /// says the view is at the end, where the last item stays selected as new ones come; `offset`
    /// is the view's first row, for choosing a selection when there is none.
    pub fn set_items(&mut self, items: Vec<Item>, following: bool, offset: usize) {
        let was_last = match (&self.selected, self.entries.last()) {
            (Some(s), Some(last)) => last.item.id() == s,
            (None, _) => true,
            _ => false,
        };
        self.last_item = items.last().map(|i| i.id().to_string());
        self.item_count = items.len();
        let text_width = self.width - GUTTER;
        let mut old: HashMap<String, Entry> = std::mem::take(&mut self.entries)
            .into_iter()
            .map(|e| (e.item.id().to_string(), e))
            .collect();
        let slots = slots(items);
        let count = slots.len();
        let mut parent = HashMap::new();
        let mut entries = Vec::with_capacity(count);
        for (at, slot) in slots.into_iter().enumerate() {
            match slot {
                Slot::One(item) => {
                    let expanded = foldable(&item) && self.expanded.contains(item.id());
                    entries.push(self.entry(&mut old, item, Kind::Plain, expanded, text_width));
                }
                Slot::Run(id, tools) => {
                    for tool in &tools {
                        parent.insert(tool.id().to_string(), id.clone());
                    }
                    let open = self.run_open.get(&id).copied().unwrap_or(at + 1 == count);
                    let head = Item::Notice {
                        id,
                        at_ms: 0,
                        text: String::new(),
                    };
                    let kind = Kind::Run {
                        open,
                        tools: tools.clone(),
                    };
                    entries.push(self.entry(&mut old, head, kind, false, text_width));
                    if open {
                        for tool in tools {
                            let expanded = self.expanded.contains(tool.id());
                            entries.push(self.entry(
                                &mut old,
                                tool,
                                Kind::Call,
                                expanded,
                                text_width,
                            ));
                        }
                    }
                }
            }
        }
        self.parent = parent;
        self.entries = entries;
        self.layout();
        self.fix_selection(following && was_last, offset);
    }

    /// The entry for `item`, from `old` when nothing about it changed.
    fn entry(
        &mut self,
        old: &mut HashMap<String, Entry>,
        item: Item,
        kind: Kind,
        expanded: bool,
        width: usize,
    ) -> Entry {
        match old.remove(item.id()) {
            Some(e)
                if e.width == width
                    && e.mode == self.mode
                    && e.expanded == expanded
                    && e.kind == kind
                    && e.item == item =>
            {
                e
            }
            _ => {
                let (lines, images) = self.lines_of(&item, &kind, expanded);
                Entry {
                    lines,
                    images,
                    mode: self.mode,
                    version: self.next_version(),
                    width,
                    expanded,
                    kind,
                    item,
                }
            }
        }
    }

    /// The items the entries were made from, as `set_items` takes them.
    fn current_items(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for e in &self.entries {
            match &e.kind {
                Kind::Plain => out.push(e.item.clone()),
                Kind::Run { tools, .. } => out.extend(tools.iter().cloned()),
                Kind::Call => {}
            }
        }
        out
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

    fn fix_selection(&mut self, select_last: bool, offset: usize) {
        if self.entries.is_empty() {
            self.selected = None;
            self.selected_at = 0;
            return;
        }
        let last = self.entries.len() - 1;
        if select_last {
            self.select(last);
            return;
        }
        // A selected call whose run closed is selected as the run.
        if let Some(sel) = &self.selected
            && !self.index.contains_key(sel)
            && let Some(run) = self.parent.get(sel).filter(|r| self.index.contains_key(*r))
        {
            let i = self.index[run];
            self.select(i);
            return;
        }
        match self.selected.as_ref().and_then(|s| self.index.get(s)) {
            Some(&i) => self.selected_at = i,
            None if self.selected.is_none() => {
                self.select(self.locate(offset).0.min(last));
            }
            None => self.select(self.selected_at.min(last)),
        }
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(self.entries[i].item.id().to_string());
        self.selected_at = i;
    }

    /// The entry holding `row` and the row's place in it (the entry's length for the blank row
    /// after it).
    fn locate(&self, row: usize) -> (usize, usize) {
        if self.entries.is_empty() {
            return (0, 0);
        }
        let i = self.starts.partition_point(|&s| s <= row).max(1) - 1;
        (i, (row - self.starts[i]).min(self.entries[i].lines.len()))
    }

    /// The rows of content, gaps included.
    pub fn total_lines(&self) -> usize {
        self.total
    }

    /// The last offset, where the end of the content is the end of the view.
    pub fn max_offset(&self, height: usize) -> usize {
        self.total.saturating_sub(height)
    }

    /// The items, to draw.
    pub fn rows(&self) -> Vec<Row> {
        self.entries
            .iter()
            .map(|e| Row {
                id: e.item.id().to_string(),
                version: e.version,
                lines: e.lines.clone(),
                images: e.images.clone(),
                spin_at: spin_of(e),
            })
            .collect()
    }

    /// The id of the last item fed, which a run of tool calls hides in its entry.
    pub fn last_item_id(&self) -> Option<&str> {
        self.last_item.as_deref()
    }

    pub fn item_count(&self) -> usize {
        self.item_count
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

    /// The view's first row is within a screen of the first one and older rows may exist.
    pub fn wants_older(&self, offset: usize, height: usize) -> bool {
        !self.at_start && offset <= height
    }

    /// Where `offset` is, in terms that survive items being added or dropped above it.
    pub fn anchor_at(&self, offset: usize) -> Option<Anchor> {
        if self.entries.is_empty() {
            return None;
        }
        let (i, rows_in) = self.locate(offset);
        Some(Anchor {
            id: self.entries[i].item.id().to_string(),
            rows_in,
        })
    }

    /// The offset an anchor is at now; None when its item is gone, and the caller keeps the
    /// nearest row it has.
    pub fn offset_of(&self, anchor: &Anchor) -> Option<usize> {
        let &i = self.index.get(&anchor.id)?;
        Some(self.starts[i] + anchor.rows_in.min(self.entries[i].lines.len()))
    }

    fn selected_index(&self) -> Option<usize> {
        self.selected
            .as_ref()
            .and_then(|s| self.index.get(s))
            .copied()
    }

    fn end_of(&self, i: usize) -> usize {
        self.starts[i] + self.entries[i].lines.len()
    }

    /// The offset that brings as much of entry `i` as fits on screen, if its edge nearest `below`
    /// isn't; else `offset`.
    fn show(&self, i: usize, below: bool, offset: usize, height: usize) -> usize {
        let (start, end) = (self.starts[i], self.end_of(i));
        let len = end - start;
        let to = if below && end > offset + height {
            if len <= height { end - height } else { start }
        } else if !below && start < offset {
            if len <= height { start } else { end - height }
        } else {
            offset
        };
        to.min(self.max_offset(height))
    }

    /// `j`: down a row while the selected item runs past the bottom, else on to the next item.
    pub fn down(&mut self, offset: usize, height: usize) -> usize {
        let Some(i) = self.selected_index() else {
            return offset;
        };
        let max = self.max_offset(height);
        if self.end_of(i) > offset + height {
            (offset + 1).min(max)
        } else if i + 1 < self.entries.len() {
            self.select(i + 1);
            self.show(i + 1, true, offset, height)
        } else {
            max
        }
    }

    /// `k`: up a row while the selected item runs past the top, else on to the previous item.
    pub fn up(&mut self, offset: usize, height: usize) -> usize {
        let Some(i) = self.selected_index() else {
            return offset;
        };
        if self.starts[i] < offset {
            offset - 1
        } else if i > 0 {
            self.select(i - 1);
            self.show(i - 1, false, offset, height)
        } else {
            offset
        }
    }

    /// Selects the item `id` and returns the offset that puts its start at the top (its end, if
    /// it is taller than the view, stays below). None when there is no such item.
    pub fn select_id(&mut self, id: &str, height: usize) -> Option<usize> {
        let &i = self.index.get(id)?;
        self.select(i);
        Some(self.starts[i].min(self.max_offset(height)))
    }

    /// The offset that brings the selected item on screen, as much of it as fits.
    pub fn reveal_selected(&self, offset: usize, height: usize) -> usize {
        let Some(i) = self.selected_index() else {
            return offset;
        };
        if self.end_of(i) > offset + height {
            self.show(i, true, offset, height)
        } else if self.starts[i] < offset {
            self.show(i, false, offset, height)
        } else {
            offset
        }
    }

    /// `g`: the first item at the top.
    pub fn first(&mut self) -> usize {
        if !self.entries.is_empty() {
            self.select(0);
        }
        0
    }

    /// `G`: the last item, at the end.
    pub fn last(&mut self, height: usize) -> usize {
        if !self.entries.is_empty() {
            self.select(self.entries.len() - 1);
        }
        self.max_offset(height)
    }

    pub fn half_down(&mut self, offset: usize, height: usize) -> usize {
        let to = (offset + (height / 2).max(1)).min(self.max_offset(height));
        self.select_in_view(to, height, true);
        to
    }

    pub fn half_up(&mut self, offset: usize, height: usize) -> usize {
        let to = offset
            .saturating_sub((height / 2).max(1))
            .min(self.max_offset(height));
        self.select_in_view(to, height, false);
        to
    }

    /// Keeps the selection on screen: when it isn't, it goes to the first item in view after a
    /// move down and the last after one up.
    fn select_in_view(&mut self, offset: usize, height: usize, down: bool) {
        let Some(i) = self.selected_index() else {
            return;
        };
        let bottom = offset + height;
        if self.starts[i] < bottom && self.end_of(i) > offset {
            return;
        }
        let pick = if down {
            let (at, off) = self.locate(offset);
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

    /// Selects the item `id` where it is, without moving the view.
    pub fn select_item(&mut self, id: &str) -> bool {
        match self.index.get(id) {
            Some(&i) => {
                self.select(i);
                true
            }
            None => false,
        }
    }

    /// Opens or folds the selected run, tool call, message or report; other items ignore it.
    pub fn toggle(&mut self) {
        let Some(i) = self.selected_index() else {
            return;
        };
        if let Kind::Run { open, .. } = &self.entries[i].kind {
            let id = self.entries[i].item.id().to_string();
            self.run_open.insert(id, !*open);
            let items = self.current_items();
            let following = false;
            self.set_items(items, following, 0);
            return;
        }
        if !foldable(&self.entries[i].item) {
            return;
        }
        let id = self.entries[i].item.id().to_string();
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        let expanded = self.expanded.contains(self.entries[i].item.id());
        let lines = self.lines_of(&self.entries[i].item, &self.entries[i].kind, expanded);
        let version = self.next_version();
        let entry = &mut self.entries[i];
        entry.expanded = expanded;
        (entry.lines, entry.images) = lines;
        entry.version = version;
        self.layout();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use claude_transcript::transcript::{Speaker, ToolState};

    use super::*;

    fn speaker(kind: SpeakerKind, agent_id: Option<&str>) -> Option<Speaker> {
        Some(Speaker {
            kind,
            agent_id: agent_id.map(Into::into),
            agent_type: None,
            description: None,
            name: None,
        })
    }

    fn prompt_from(from: Option<Speaker>) -> Item {
        Item::Prompt {
            id: "p".into(),
            at_ms: 0,
            text: "hi".into(),
            from,
            via: None,
        }
    }

    fn report(agent_id: Option<&str>, from: Option<Speaker>) -> Item {
        Item::Report {
            id: "r".into(),
            at_ms: 0,
            agent_id: agent_id.map(Into::into),
            from,
            summary: String::new(),
            status: "completed".into(),
            text: None,
        }
    }

    #[test]
    fn the_last_item_is_the_last_one_fed_even_inside_a_run() {
        let mut p = Pane::new(TimeZone::UTC);
        assert_eq!(p.last_item_id(), None);
        p.set_items(vec![note("a", 1), tool("t1"), tool("t2")], true, 0);
        assert_eq!(p.last_item_id(), Some("t2"));
        assert_eq!(p.item_count(), 3);
    }

    #[test]
    fn enter_opens_the_conversation_an_item_is_from() {
        let agent = |agent_id: Option<&str>| Item::Agent {
            id: "a".into(),
            at_ms: 0,
            agent_type: "Explore".into(),
            description: "d".into(),
            agent_id: agent_id.map(Into::into),
            background: false,
            report: None,
            state: ToolState::Running,
        };
        assert_eq!(opens(&agent(Some("a1"))), Some(Some("a1".to_string())));
        assert_eq!(opens(&agent(None)), None);
        let from_agent = speaker(SpeakerKind::Agent, Some("a2"));
        assert_eq!(
            opens(&prompt_from(from_agent.clone())),
            Some(Some("a2".to_string()))
        );
        assert_eq!(opens(&prompt_from(speaker(SpeakerKind::Agent, None))), None);
        assert_eq!(
            opens(&prompt_from(speaker(SpeakerKind::Lead, None))),
            Some(None)
        );
        assert_eq!(
            opens(&prompt_from(speaker(SpeakerKind::Session, None))),
            None
        );
        assert_eq!(opens(&prompt_from(None)), None);
        assert_eq!(
            opens(&report(Some("a1"), from_agent.clone())),
            Some(Some("a1".to_string()))
        );
        assert_eq!(
            opens(&report(None, from_agent)),
            Some(Some("a2".to_string()))
        );
        assert_eq!(opens(&report(None, None)), None);
        assert_eq!(opens(&note("n", 1)), None);
    }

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

    fn notes(n: usize, lines: usize) -> Vec<Item> {
        (0..n).map(|i| note(&format!("n{i}"), lines)).collect()
    }

    /// A pane with the view's offset and height beside it, as the session keeps them.
    struct View {
        pane: Pane,
        off: usize,
        height: usize,
        /// Whether the view follows the end, as the session's signal says: `k`, `g` and `Ctrl-u`
        /// leave it, `G` joins it, `j` and `Ctrl-d` join it on landing at the end.
        follow: bool,
    }

    impl View {
        fn new(items: Vec<Item>, height: usize) -> View {
            let mut pane = Pane::new(TimeZone::UTC);
            pane.set_width(42);
            pane.set_items(items, true, 0);
            let off = pane.max_offset(height);
            View {
                pane,
                off,
                height,
                follow: true,
            }
        }

        fn following(&self) -> bool {
            self.follow
        }

        fn at_end(&self) -> bool {
            self.off >= self.pane.max_offset(self.height)
        }

        /// What the engine does for a following view when the content changes.
        fn set_items(&mut self, items: Vec<Item>) {
            let following = self.following();
            let anchor = self.pane.anchor_at(self.off);
            self.pane.set_items(items, following, self.off);
            if following {
                self.off = self.pane.max_offset(self.height);
            } else if let Some(at) = anchor.and_then(|a| self.pane.offset_of(&a)) {
                self.off = at.min(self.pane.max_offset(self.height));
            }
        }

        fn down(&mut self) {
            self.off = self.pane.down(self.off, self.height);
            self.follow = self.at_end();
        }
        fn up(&mut self) {
            self.off = self.pane.up(self.off, self.height);
            self.follow = false;
        }
        fn first(&mut self) {
            self.off = self.pane.first();
            self.follow = false;
        }
        fn last(&mut self) {
            self.off = self.pane.last(self.height);
            self.follow = true;
        }
        fn half_down(&mut self) {
            self.off = self.pane.half_down(self.off, self.height);
            self.follow = self.at_end();
        }
        fn half_up(&mut self) {
            self.off = self.pane.half_up(self.off, self.height);
            self.follow = false;
        }
        fn sel(&self) -> Option<&str> {
            self.pane.selected_id()
        }

        /// The text of the rows on screen.
        fn screen(&self) -> Vec<String> {
            (self.off..(self.off + self.height).min(self.pane.total_lines()))
                .map(|row| {
                    let (i, at) = self.pane.locate(row);
                    self.pane.entries[i]
                        .lines
                        .get(at)
                        .map(|l| l.iter().map(|s| s.text.as_str()).collect::<String>())
                        .unwrap_or_default()
                })
                .collect()
        }

        fn selected_on_screen(&self) -> bool {
            let i = self.pane.selected_index().unwrap();
            self.pane.starts[i] < self.off + self.height && self.pane.end_of(i) > self.off
        }
    }

    #[test]
    fn it_starts_at_the_end_on_the_last_item() {
        let v = View::new(notes(5, 2), 6);
        // 5 items of 2 lines and 4 blanks: 14 rows.
        assert_eq!(v.pane.total_lines(), 14);
        assert!(v.following());
        assert_eq!(v.off, 8);
        assert_eq!(v.sel(), Some("n4"));
        let t = v.screen();
        assert_eq!(t.len(), 6);
        assert_eq!(t[5], " n4 line 1");
        assert_eq!(t[3], "");
    }

    #[test]
    fn short_content_has_no_room_to_scroll() {
        let v = View::new(notes(2, 1), 10);
        assert_eq!(v.pane.max_offset(10), 0);
        assert_eq!(v.off, 0);
        assert!(v.following());
        assert_eq!(v.pane.rows().len(), 2);
    }

    #[test]
    fn new_items_keep_the_last_line_on_screen_while_following() {
        let mut v = View::new(notes(5, 2), 6);
        let mut items = notes(5, 2);
        items.push(note("n5", 3));
        v.set_items(items);
        assert!(v.following());
        assert_eq!(v.off, v.pane.total_lines() - 6);
        assert_eq!(v.sel(), Some("n5"));
        assert_eq!(v.screen().last().unwrap(), " n5 line 2");
    }

    #[test]
    fn the_selection_stays_when_it_wasnt_on_the_last_item() {
        let mut v = View::new(notes(5, 1), 20);
        v.up();
        assert_eq!(v.sel(), Some("n3"));
        v.set_items(notes(6, 1));
        assert_eq!(v.sel(), Some("n3"));
    }

    #[test]
    fn k_and_j_move_by_item_when_it_fits_the_view() {
        let mut v = View::new(notes(10, 2), 6);
        v.up();
        assert_eq!(v.sel(), Some("n8"));
        for _ in 0..3 {
            v.up();
        }
        assert_eq!(v.sel(), Some("n5"));
        assert!(!v.following());
        // n5 starts at row 15; the view shows it.
        assert!(v.off <= 15 && 15 < v.off + 6);
        v.down();
        assert_eq!(v.sel(), Some("n6"));
    }

    #[test]
    fn an_item_taller_than_the_view_scrolls_a_row_at_a_time() {
        let mut v = View::new(vec![note("a", 1), note("big", 10), note("z", 1)], 4);
        v.first();
        assert_eq!(v.sel(), Some("a"));
        v.down();
        assert_eq!(v.sel(), Some("big"));
        // Its start is on screen.
        assert_eq!(v.off, 2);
        let top = v.off;
        v.down();
        assert_eq!(v.sel(), Some("big"));
        assert_eq!(v.off, top + 1);
        while v.sel() == Some("big") {
            v.down();
        }
        assert_eq!(v.sel(), Some("z"));
        assert!(v.following());
        // Going back up enters it at its end and scrolls up a row at a time.
        v.up();
        assert_eq!(v.sel(), Some("big"));
        assert_eq!(v.off, 8);
        v.up();
        assert_eq!(v.off, 7);
    }

    #[test]
    fn up_leaves_the_end_and_down_to_the_last_row_returns() {
        let mut v = View::new(notes(3, 5), 6);
        assert!(v.following());
        v.up();
        v.up();
        assert!(!v.following());
        v.down();
        v.down();
        assert!(v.following());
        assert_eq!(v.off, v.pane.total_lines() - 6);
    }

    #[test]
    fn k_then_a_new_item_leaves_the_view_alone() {
        let mut v = View::new(notes(10, 2), 6);
        v.up();
        assert!(!v.following());
        let before = v.screen();
        let mut items = notes(10, 2);
        items.push(note("n10", 2));
        v.set_items(items);
        assert_eq!(v.screen(), before);
        assert!(!v.following());
    }

    #[test]
    fn select_id_picks_the_item_and_puts_it_at_the_top() {
        let mut v = View::new(notes(10, 2), 6);
        v.off = v.pane.select_id("n3", 6).unwrap();
        v.follow = false;
        assert_eq!(v.sel(), Some("n3"));
        assert!(!v.following());
        assert_eq!(v.off, 9);
        assert_eq!(v.pane.select_id("missing", 6), None);
        assert_eq!(v.sel(), Some("n3"));
        // Near the end the view can't scroll further: the item is still on screen.
        v.off = v.pane.select_id("n9", 6).unwrap();
        assert_eq!(v.off, v.pane.total_lines() - 6);
        assert_eq!(v.screen().last().unwrap(), " n9 line 1");
    }

    #[test]
    fn reveal_selected_brings_the_item_back_when_the_view_shrinks() {
        let mut v = View::new(notes(10, 3), 12);
        v.off = v.pane.select_id("n5", 12).unwrap();
        v.height = 4;
        v.off = v.pane.reveal_selected(v.off, 4);
        let start = 5 * 4;
        assert!(start >= v.off && start < v.off + 4, "offset {}", v.off);
    }

    #[test]
    fn g_and_capital_g() {
        let mut v = View::new(notes(20, 2), 6);
        v.first();
        assert_eq!((v.sel(), v.off, v.following()), (Some("n0"), 0, false));
        v.last();
        assert_eq!((v.sel(), v.following()), (Some("n19"), true));
        assert_eq!(v.off, v.pane.total_lines() - 6);
    }

    #[test]
    fn half_pages_scroll_and_pull_the_selection_onto_the_view() {
        let mut v = View::new(notes(20, 2), 8);
        v.first();
        v.half_down();
        assert_eq!(v.off, 4);
        assert!(v.selected_on_screen());
        for _ in 0..20 {
            v.half_down();
        }
        assert!(v.following());
        v.half_up();
        assert!(!v.following());
        assert!(v.selected_on_screen());
    }

    #[test]
    fn toggle_expands_a_tool_and_ignores_others() {
        let mut v = View::new(vec![note("a", 1), tool("t")], 20);
        v.up();
        assert_eq!(v.sel(), Some("a"));
        v.pane.toggle();
        assert!(!v.pane.is_expanded("a"));
        v.down();
        assert_eq!(v.sel(), Some("t"));
        let before = v.pane.total_lines();
        let version = v.pane.rows()[1].version;
        let other = v.pane.rows()[0].version;
        v.pane.toggle();
        assert!(v.pane.is_expanded("t"));
        assert!(v.pane.total_lines() > before);
        assert_ne!(v.pane.rows()[1].version, version);
        assert_eq!(v.pane.rows()[0].version, other);
        v.pane.toggle();
        assert!(!v.pane.is_expanded("t"));
        assert_eq!(v.pane.total_lines(), before);
    }

    #[test]
    fn every_row_has_as_many_lines_as_the_model_counts() {
        let v = View::new(vec![note("a", 3), tool("t"), note("z", 2)], 20);
        let rows = v.pane.rows();
        let lines: usize = rows.iter().map(|r| r.lines.len()).sum();
        assert_eq!(v.pane.total_lines(), lines + rows.len() - 1);
    }

    #[test]
    fn items_prepended_leave_the_anchor_on_the_same_screen_row() {
        let mut v = View::new(notes(10, 2), 6);
        v.first();
        v.down();
        v.down();
        v.down();
        assert!(!v.following());
        let before = v.screen();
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
        assert_eq!(v.screen(), before);
    }

    #[test]
    fn items_dropped_from_the_front_leave_the_anchor_alone() {
        let mut v = View::new(notes(10, 2), 6);
        v.first();
        for _ in 0..4 {
            v.down();
        }
        let before = v.screen();
        v.set_items(notes(10, 2).into_iter().skip(2).collect());
        assert_eq!(v.screen(), before);
        assert!(!v.following());
    }

    #[test]
    fn a_vanished_anchor_has_no_offset() {
        let mut v = View::new(notes(10, 2), 6);
        v.first();
        for _ in 0..4 {
            v.down();
        }
        let anchor = v.pane.anchor_at(v.off).unwrap();
        assert_eq!(v.pane.offset_of(&anchor), Some(v.off));
        let mut items = notes(10, 2);
        items.retain(|i| i.id() != anchor.id);
        v.pane.set_items(items, false, v.off);
        assert_eq!(v.pane.offset_of(&anchor), None);
        assert!(v.pane.selected_id().is_some());
    }

    #[test]
    fn the_anchor_at_a_gap_row_is_past_the_items_last_line() {
        let v = View::new(notes(3, 2), 20);
        let anchor = v.pane.anchor_at(2).unwrap();
        assert_eq!(
            anchor,
            Anchor {
                id: "n0".into(),
                rows_in: 2
            }
        );
        assert_eq!(v.pane.offset_of(&anchor), Some(2));
        assert_eq!(Pane::new(TimeZone::UTC).anchor_at(0), None);
    }

    #[test]
    fn the_selected_item_vanishing_selects_the_nearest() {
        let mut v = View::new(notes(5, 1), 20);
        v.up();
        v.up();
        assert_eq!(v.sel(), Some("n2"));
        let items: Vec<Item> = notes(5, 1).into_iter().filter(|i| i.id() != "n2").collect();
        v.set_items(items);
        assert_eq!(v.sel(), Some("n3"));
    }

    #[test]
    fn it_asks_for_older_rows_near_the_top() {
        let mut v = View::new(notes(30, 2), 6);
        assert!(!v.pane.wants_older(v.off, 6));
        v.first();
        assert!(v.pane.wants_older(v.off, 6));
        v.pane.set_at_start(true);
        assert!(!v.pane.wants_older(v.off, 6));
        v.pane.set_at_start(false);
        v.half_down();
        v.half_down();
        assert!(v.pane.wants_older(v.off, 6));
        v.half_down();
        assert!(!v.pane.wants_older(v.off, 6));
    }

    #[test]
    fn a_resize_rewraps_and_keeps_the_selection() {
        let long = Item::Notice {
            id: "long".into(),
            at_ms: 0,
            text: "word ".repeat(30),
        };
        let items = vec![note("a", 3), long, note("z", 3)];
        let mut v = View::new(items.clone(), 6);
        let wide = v.pane.total_lines();
        let version = v.pane.rows()[0].version;
        v.pane.set_width(22);
        v.pane.set_items(items.clone(), true, 0);
        assert!(v.pane.total_lines() > wide);
        assert_ne!(v.pane.rows()[0].version, version);
        v.pane.set_width(42);
        v.pane.set_items(items, true, 0);
        assert_eq!(v.pane.total_lines(), wide);
        assert_eq!(v.sel(), Some("z"));
    }

    /// This thread's processor time, which other work on the machine doesn't add to.
    fn thread_time() -> Duration {
        let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
        Duration::from_nanos(stat.split(' ').next().unwrap().parse().unwrap())
    }

    #[test]
    fn a_big_conversation_updates_quickly() {
        let items = notes(5000, 3);
        let mut v = View::new(items.clone(), 40);
        v.up();
        let mut more = items;
        more.push(note("new", 3));
        let before = thread_time();
        v.set_items(more);
        let rows = v.pane.rows();
        let took = thread_time() - before;
        println!("5,000 items: set_items and rows took {took:?} of CPU time");
        assert_eq!(rows.len(), 5001);
        assert!(took.as_millis() < 100, "{took:?}");
    }

    fn ids(pane: &Pane) -> Vec<String> {
        pane.rows().iter().map(|r| r.id.clone()).collect()
    }

    fn pane() -> Pane {
        let mut pane = Pane::new(TimeZone::UTC);
        pane.set_width(60);
        pane
    }

    #[test]
    fn a_trailing_run_is_open_until_a_reply_follows_it() {
        let mut p = pane();
        p.set_items(vec![note("n", 1), tool("t1")], true, 0);
        assert_eq!(ids(&p), ["n", "t1"]);
        p.set_items(vec![note("n", 1), tool("t1"), tool("t2")], true, 0);
        assert_eq!(ids(&p), ["n", "run:t1", "t1", "t2"]);
        p.set_items(
            vec![note("n", 1), tool("t1"), tool("t2"), note("m", 1)],
            true,
            0,
        );
        assert_eq!(ids(&p), ["n", "run:t1", "m"]);
    }

    #[test]
    fn a_selected_call_moves_to_its_run_when_the_run_closes() {
        let mut p = pane();
        p.set_items(vec![tool("t1"), tool("t2")], true, 0);
        assert!(p.select_item("t2"));
        p.set_items(vec![tool("t1"), tool("t2"), note("m", 1)], false, 0);
        assert_eq!(p.selected_id(), Some("run:t1"));
    }

    #[test]
    fn a_run_opens_and_closes_and_the_choice_is_kept() {
        let mut p = pane();
        let items = vec![tool("t1"), tool("t2"), note("m", 1)];
        p.set_items(items.clone(), false, 0);
        assert!(p.select_item("run:t1"));
        p.toggle();
        assert_eq!(ids(&p), ["run:t1", "t1", "t2", "m"]);
        // A call opens by itself inside the run.
        assert!(p.select_item("t2"));
        p.toggle();
        assert!(p.is_expanded("t2"));
        // The choice stays when the items come again.
        p.set_items(items, false, 0);
        assert_eq!(ids(&p), ["run:t1", "t1", "t2", "m"]);
        assert!(p.select_item("run:t1"));
        p.toggle();
        assert_eq!(ids(&p), ["run:t1", "m"]);
    }

    fn agent_row(report: Option<&str>) -> Item {
        Item::Agent {
            id: "a".into(),
            at_ms: 0,
            agent_type: "Explore".into(),
            description: "d".into(),
            agent_id: Some("a1".into()),
            background: false,
            report: report.map(Into::into),
            state: ToolState::Ok,
        }
    }

    fn report_saying(said: Option<&str>) -> Item {
        let mut item = report(Some("a1"), None);
        if let Item::Report { text, .. } = &mut item {
            *text = said.map(Into::into);
        }
        item
    }

    #[test]
    fn a_leads_prompt_and_reports_are_closed_until_toggled() {
        let items = [
            prompt_from(speaker(SpeakerKind::Lead, None)),
            report_saying(Some("all of it")),
            agent_row(Some("all of it")),
        ];
        for item in items {
            let id = item.id().to_string();
            let mut p = pane();
            p.set_items(vec![item], true, 0);
            assert!(p.select_item(&id));
            let closed = p.total_lines();
            assert!(!p.is_expanded(&id), "{id}");
            p.toggle();
            assert!(p.is_expanded(&id), "{id}");
            assert!(p.total_lines() > closed, "{id}");
            p.toggle();
            assert_eq!(p.total_lines(), closed, "{id}");
        }
    }

    #[test]
    fn rows_without_a_report_do_not_fold() {
        for item in [report_saying(None), agent_row(None)] {
            let id = item.id().to_string();
            let mut p = pane();
            p.set_items(vec![item], true, 0);
            assert!(p.select_item(&id));
            p.toggle();
            assert!(!p.is_expanded(&id), "{id}");
        }
    }

    fn image_prompt() -> Item {
        Item::Prompt {
            id: "p".into(),
            at_ms: 0,
            text: "look\n[Image: /tmp/a.png]\n[Image: /tmp/b.png]".into(),
            from: None,
            via: None,
        }
    }

    fn picture_tool(id: &str) -> Item {
        let Item::Tool {
            id,
            at_ms,
            name,
            target,
            input,
            output,
            state,
            truncated,
            ..
        } = tool(id)
        else {
            unreachable!()
        };
        Item::Tool {
            id,
            at_ms,
            name,
            target,
            input,
            output,
            state,
            truncated,
            images: vec![claude_transcript::transcript::ToolImage {
                index: 0,
                label: "shot".into(),
            }],
        }
    }

    fn text(row: &Row) -> Vec<String> {
        row.lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect()
    }

    #[test]
    fn a_prompts_image_lines_become_slots() {
        let mut p = pane();
        p.set_items(vec![image_prompt()], true, 0);
        let row = &p.rows()[0];
        assert!(text(row).iter().all(|l| !l.contains("[Image")));
        assert!(text(row).iter().any(|l| l.contains("look")));
        // header, text, 2 slots, and a fill row above and below
        let chip_total = p.total_lines();
        assert_eq!(row.images.len(), 2);
        assert_eq!(row.images[0].rows, 1);
        assert_eq!(row.images[0].label, "a.png");
        assert_eq!(row.images[1].at, row.images[0].at + 1);
        let before = row.version;

        p.set_image_mode(Mode::Inline);
        let row = &p.rows()[0];
        assert_eq!(row.images[0].rows, crate::images::IMAGE_ROWS);
        assert_eq!(
            row.images[1].at,
            row.images[0].at + crate::images::IMAGE_ROWS
        );
        assert_eq!(
            p.total_lines(),
            chip_total + 2 * (crate::images::IMAGE_ROWS - 1)
        );
        assert_ne!(row.version, before);
    }

    #[test]
    fn a_prompt_of_images_alone_has_no_blank_text_row() {
        let mut p = pane();
        let Item::Prompt { id, at_ms, .. } = image_prompt() else {
            unreachable!()
        };
        let only = Item::Prompt {
            id,
            at_ms,
            text: "[Image: /tmp/a.png]".into(),
            from: None,
            via: None,
        };
        p.set_items(vec![only], true, 0);
        let row = &p.rows()[0];
        // fill, header, the slot, fill
        assert_eq!(row.lines.len(), 4, "{:?}", text(row));
        assert_eq!(row.images[0].at, 2);
    }

    #[test]
    fn card_placeholders_keep_the_card_fill() {
        let mut p = pane();
        p.set_items(vec![image_prompt()], true, 0);
        let row = &p.rows()[0];
        let at = row.images[0].at;
        assert!(
            row.lines[at].iter().all(|s| s.style.background.is_some()),
            "{:?}",
            row.lines[at]
        );
        assert_eq!(row.lines.last().map(|l| l.is_empty()), Some(false));
    }

    #[test]
    fn a_tools_images_follow_its_first_line() {
        let mut p = pane();
        p.set_items(vec![picture_tool("t")], true, 0);
        let row = &p.rows()[0];
        assert_eq!(row.images.len(), 1);
        assert_eq!(row.images[0].at, 1);
        assert_eq!(row.lines.len(), 2);
        assert!(p.select_item("t"));
        p.toggle();
        let row = &p.rows()[0];
        assert_eq!(row.images[0].at, 1);
        assert!(text(row)[2].contains("Output"));
    }

    #[test]
    fn a_call_in_a_run_reports_its_slot_after_the_indent() {
        let mut p = pane();
        p.set_items(vec![picture_tool("a"), tool("b")], true, 0);
        let rows = p.rows();
        assert_eq!(ids(&p), ["run:a", "a", "b"]);
        assert!(rows[0].images.is_empty());
        assert_eq!(rows[1].images[0].at, 1);
        assert_eq!(text(&rows[1]).len(), 2);
    }

    #[test]
    fn selection_moves_count_image_rows() {
        let mut p = pane();
        p.set_items(
            vec![note("a", 1), picture_tool("t"), note("z", 1)],
            false,
            0,
        );
        p.set_image_mode(Mode::Inline);
        assert_eq!(
            p.total_lines(),
            1 + 1 + (1 + crate::images::IMAGE_ROWS) + 1 + 1
        );
        assert!(p.select_item("t"));
        // The call is taller than the view, so `down` scrolls through its image rows first.
        let mut off = p.down(2, 4);
        assert_eq!(p.selected_id(), Some("t"));
        let mut steps = 1;
        while p.selected_id() == Some("t") && steps < 40 {
            off = p.down(off, 4);
            steps += 1;
        }
        assert_eq!(p.selected_id(), Some("z"));
        assert!(steps > crate::images::IMAGE_ROWS / 2, "{steps}");
    }

    #[test]
    fn the_same_mode_changes_nothing() {
        let mut p = pane();
        p.set_items(vec![image_prompt()], true, 0);
        let v = p.rows()[0].version;
        p.set_image_mode(Mode::Chip);
        assert_eq!(p.rows()[0].version, v);
    }
}
