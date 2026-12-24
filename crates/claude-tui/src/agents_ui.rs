//! The right column's agents tree: `main` the root, the live agents nested under their nearest
//! live parent, and under each level one `N done` node holding the finished ones.

use tuidom_components::{LabelTone, TreeMark, TreeNode};

use unicode_width::UnicodeWidthStr;

use crate::board::State;
use crate::sessions::TreeRow;
use crate::ui::{cell, state_word};

/// The id of the session's own conversation in the tree.
pub const MAIN: &str = "main";
/// The id of the node that holds main's finished agents; under an agent it is `done/<agent id>`.
pub const DONE: &str = "done";

/// Whether a node is an `N done` node, which shows no conversation.
pub fn is_done(node: &str) -> bool {
    node == DONE || node.starts_with("done/")
}

/// The node an agent's conversation is shown by: `main` for the session's own.
pub fn node_id(agent: Option<&str>) -> String {
    agent.unwrap_or(MAIN).to_string()
}

/// The conversation a node shows: `Some(None)` for `main`, `Some(Some(id))` for an agent and
/// `None` for an `N done` node, which shows none.
pub fn agent_of(node: &str) -> Option<Option<String>> {
    match node {
        _ if is_done(node) => None,
        MAIN => Some(None),
        id => Some(Some(id.to_string())),
    }
}

fn mark(busy: bool, tone: LabelTone) -> TreeMark {
    if busy {
        TreeMark::Spinner(LabelTone::Accent)
    } else {
        TreeMark::text("●", tone)
    }
}

/// What a row is doing, in one word: the same everywhere the tree, the footer and the header
/// name it. `main` is the head's state.
pub fn word(row: &TreeRow, main: State) -> String {
    if row.agent_id.is_none() {
        return if row.ended {
            "ended".to_string()
        } else if row.busy {
            "working".to_string()
        } else if main == State::Waiting {
            "waiting".to_string()
        } else {
            state_word(main).to_string()
        };
    }
    let word = if row.ended {
        if !row.failed {
            "done"
        } else if row.status == "killed" {
            "killed"
        } else {
            "failed"
        }
    } else if row.busy {
        "working"
    } else if row.status == "waiting" {
        "waiting"
    } else {
        "idle"
    };
    word.to_string()
}

/// An agent's word on its node, only where the mark doesn't already say it.
fn detail_of(row: &TreeRow, main: State) -> String {
    let word = word(row, main);
    match (row.agent_id.is_some(), word.as_str()) {
        (false, _) | (true, "waiting" | "failed" | "killed") => word,
        _ => String::new(),
    }
}

fn label_of(row: &TreeRow) -> String {
    match row.agent_id {
        None => "main".to_string(),
        Some(_) => format!("{}  {}", row.agent_type, row.description),
    }
}

/// The tree: `rows` is the session's tree in order; `main` is the head's state; `width` is the
/// column's inner width, which labels are cut to with `…` to leave room for each state word. Empty
/// when there are no rows.
pub fn nodes(rows: &[TreeRow], main: State, width: usize) -> Vec<TreeNode> {
    let mut nodes = shape(rows, main);
    cut_labels(&mut nodes, width, 0);
    nodes
}

/// A row is the list's bar, two cells a level, the fold marker and the mark, each with its space.
fn cut_labels(nodes: &mut [TreeNode], width: usize, depth: usize) {
    for node in nodes {
        let detail = match node.detail.width() {
            0 => 0,
            w => 2 + w,
        };
        let room = width.saturating_sub(1 + 2 * depth + 2 + 2 + detail).max(1);
        node.label = cell(&node.label, room).trim_end().to_string();
        cut_labels(&mut node.children, width, depth + 1);
    }
}

/// The tree's rows, with each row's children.
struct Rows<'a> {
    rows: &'a [TreeRow],
    kids: Vec<Vec<usize>>,
    main: State,
    any_live: bool,
}

impl Rows<'_> {
    /// The rows under `at`, itself included.
    fn subtree(&self, at: usize) -> Vec<usize> {
        let mut out = vec![at];
        for &k in &self.kids[at] {
            out.extend(self.subtree(k));
        }
        out
    }

    /// 0 when the row or a descendant has a turn running, 1 when one is still running, 2 when all
    /// have finished.
    fn rank(&self, at: usize) -> u8 {
        let sub = self.subtree(at);
        if sub.iter().any(|&i| self.rows[i].busy) {
            0
        } else if sub.iter().any(|&i| !self.rows[i].ended) {
            1
        } else {
            2
        }
    }

    /// The nodes for `kids` of the node `owner`: working ones, then waiting ones, each in their
    /// order, then one `N done` node (`N` counting them and their descendants) for the finished.
    fn level(&self, kids: &[usize], owner: &str) -> Vec<TreeNode> {
        let mut ranked: Vec<(u8, usize)> = kids.iter().map(|&k| (self.rank(k), k)).collect();
        ranked.sort_by_key(|&(rank, _)| rank);
        let mut out = Vec::new();
        let mut done = Vec::new();
        let mut count = 0;
        for (rank, k) in ranked {
            if rank == 2 {
                count += self.subtree(k).len();
                done.push(self.node(k));
            } else {
                out.push(self.node(k));
            }
        }
        if !done.is_empty() {
            let id = if owner == MAIN {
                DONE.to_string()
            } else {
                format!("{DONE}/{owner}")
            };
            out.push(
                TreeNode::new(id, format!("{count} done"))
                    .tone(LabelTone::Muted)
                    .with_children(done),
            );
        }
        out
    }

    /// The node for `at` with its subtree. A finished agent keeps its place, with a muted label
    /// and its done or failed mark.
    fn node(&self, at: usize) -> TreeNode {
        let row = &self.rows[at];
        let id = node_id(row.agent_id.as_deref());
        let kids = self.level(&self.kids[at], &id);
        if row.ended && row.agent_id.is_some() {
            let tone = if row.failed {
                LabelTone::Destructive
            } else {
                LabelTone::Success
            };
            return TreeNode::new(id, label_of(row))
                .tone(LabelTone::Muted)
                .mark(mark(false, tone))
                .detail(detail_of(row, self.main))
                .with_children(kids);
        }
        let live_below = self
            .subtree(at)
            .iter()
            .skip(1)
            .any(|&i| !self.rows[i].ended);
        let main = self.main;
        let dot = if row.agent_id.is_none() {
            if row.ended {
                LabelTone::Muted
            } else if main == State::Waiting {
                LabelTone::Warning
            } else if self.any_live || matches!(main, State::Agents | State::Tasks) {
                LabelTone::Accent
            } else {
                LabelTone::Muted
            }
        } else if live_below {
            LabelTone::Accent
        } else {
            LabelTone::Muted
        };
        let tone = if row.ended {
            LabelTone::Muted
        } else {
            LabelTone::Default
        };
        let mark = if !row.busy && row.agent_id.is_some() && row.status == "waiting" {
            TreeMark::text("◐", LabelTone::Accent)
        } else {
            mark(row.busy, dot)
        };
        TreeNode::new(id, label_of(row))
            .tone(tone)
            .mark(mark)
            .detail(detail_of(row, main))
            .with_children(kids)
    }
}

/// `main` with its agents nested under their parents, each level ordered and folded by `Rows::level`.
fn shape(rows: &[TreeRow], main: State) -> Vec<TreeNode> {
    if rows.is_empty() {
        return Vec::new();
    }
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        while stack.last().is_some_and(|&p| rows[p].depth >= row.depth) {
            stack.pop();
        }
        if let Some(&parent) = stack.last() {
            kids[parent].push(at);
        }
        stack.push(at);
    }
    let tree = Rows {
        rows,
        kids,
        main,
        any_live: rows.iter().skip(1).any(|r| !r.ended),
    };
    let root = tree.node(0);
    vec![root]
}

/// The ids of the nodes that have children and open on their own when they first appear: all but
/// the `N done` nodes, so what is nested in them shows once they are opened.
pub fn opening(nodes: &[TreeNode]) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo: Vec<&TreeNode> = nodes.iter().collect();
    while let Some(node) = todo.pop() {
        if !node.children.is_empty() && !is_done(&node.id) {
            out.push(node.id.clone());
        }
        todo.extend(node.children.iter());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: Option<&str>, depth: usize, busy: bool, ended: bool, failed: bool) -> TreeRow {
        TreeRow {
            agent_id: id.map(str::to_string),
            agent_type: id.map_or("main", |_| "Explore").to_string(),
            description: "look".to_string(),
            depth,
            busy,
            ended,
            failed,
            status: String::new(),
        }
    }

    fn sample() -> Vec<TreeRow> {
        vec![
            row(None, 0, false, false, false),
            row(Some("a"), 1, true, false, false),
            row(Some("b"), 1, false, false, false),
            row(Some("c"), 1, false, true, false),
            row(Some("d"), 2, false, true, true),
        ]
    }

    fn ids(nodes: &[TreeNode]) -> Vec<&str> {
        nodes.iter().map(|n| n.id.as_str()).collect()
    }

    #[test]
    fn done_agents_fold_into_one_node_under_main() {
        let tree = nodes(&sample(), State::Agents, 40);
        assert_eq!(ids(&tree), ["main"]);
        let main = &tree[0];
        assert_eq!(ids(&main.children), ["a", "b", "done"]);
        let done = &main.children[2];
        assert_eq!(done.label, "2 done");
        assert_eq!(ids(&done.children), ["c"]);
        let c = &done.children[0];
        assert_eq!(c.mark, TreeMark::text("●", LabelTone::Success));
        assert_eq!(c.tone, LabelTone::Muted);
        assert_eq!(ids(&c.children), ["done/c"]);
        assert_eq!(c.children[0].label, "1 done");
        assert_eq!(ids(&c.children[0].children), ["d"]);
        assert_eq!(
            c.children[0].children[0].mark,
            TreeMark::text("●", LabelTone::Destructive)
        );
    }

    #[test]
    fn a_nested_level_folds_with_its_own_id_and_count() {
        let rows = vec![
            row(None, 0, false, false, false),
            row(Some("w"), 1, false, false, false),
            row(Some("x"), 2, false, true, false),
            row(Some("y"), 3, false, true, false),
            row(Some("z"), 2, false, true, true),
            row(Some("l"), 2, false, false, false),
        ];
        let tree = nodes(&rows, State::Agents, 40);
        let w = &tree[0].children[0];
        assert_eq!(ids(&w.children), ["l", "done/w"]);
        let done = &w.children[1];
        assert_eq!(done.label, "3 done");
        assert_eq!(ids(&done.children), ["x", "z"]);
        assert_eq!(ids(&done.children[0].children), ["done/x"]);
        assert!(is_done("done") && is_done("done/w") && !is_done("w") && !is_done("main"));
        assert_eq!(agent_of("done/w"), None);
        let mut open = opening(&tree);
        open.sort();
        assert_eq!(open, ["main", "w", "x"]);
    }

    #[test]
    fn each_level_lists_working_then_waiting_then_done() {
        let rows = vec![
            row(None, 0, false, false, false),
            row(Some("idle"), 1, false, false, false),
            row(Some("gone"), 1, false, true, false),
            row(Some("work"), 1, true, false, false),
            row(Some("p"), 1, false, true, false),
            row(Some("pc"), 2, true, false, false),
            row(Some("idle2"), 1, false, false, false),
        ];
        let tree = nodes(&rows, State::Agents, 40);
        assert_eq!(
            ids(&tree[0].children),
            ["work", "p", "idle", "idle2", "done"]
        );
        let p = &tree[0].children[1];
        assert_eq!(ids(&p.children), ["pc"]);
        assert_eq!(tree[0].children[4].label, "1 done");
    }

    #[test]
    fn a_finished_agent_with_a_live_descendant_or_a_live_parent_stays_in_place() {
        let rows = vec![
            row(None, 0, false, false, false),
            row(Some("a"), 1, false, true, false),
            row(Some("b"), 2, true, false, false),
            row(Some("c"), 1, false, false, false),
            row(Some("d"), 2, false, true, true),
            row(Some("e"), 1, false, true, false),
            row(Some("f"), 2, false, true, false),
            row(Some("g"), 3, false, true, true),
            row(Some("h"), 1, false, true, true),
        ];
        let tree = nodes(&rows, State::Agents, 40);
        let top = &tree[0].children;
        assert_eq!(ids(top), ["a", "c", "done"]);
        let a = &top[0];
        assert_eq!(a.tone, LabelTone::Muted);
        assert_eq!(a.mark, TreeMark::text("●", LabelTone::Success));
        assert_eq!(ids(&a.children), ["b"]);
        assert_eq!(ids(&top[1].children), ["done/c"]);
        let done = &top[2];
        assert_eq!(done.label, "4 done");
        assert_eq!(ids(&done.children), ["e", "h"]);
        assert_eq!(ids(&done.children[0].children), ["done/e"]);
        assert_eq!(done.children[0].children[0].label, "2 done");
        assert_eq!(ids(&done.children[0].children[0].children), ["f"]);
    }

    #[test]
    fn marks_follow_what_each_is_doing() {
        let tree = nodes(&sample(), State::Agents, 40);
        let main = &tree[0];
        // Agents are live and no turn runs in main: the accent dot, not the warning one.
        assert_eq!(main.mark, TreeMark::text("●", LabelTone::Accent));
        assert_eq!(main.children[0].mark, TreeMark::Spinner(LabelTone::Accent));
        assert_eq!(main.children[1].mark, TreeMark::text("●", LabelTone::Muted));
        let alone = nodes(&sample()[..1], State::Idle, 40);
        assert_eq!(alone[0].mark, TreeMark::text("●", LabelTone::Muted));
        let waiting = nodes(&sample()[..1], State::Waiting, 40);
        assert_eq!(waiting[0].mark, TreeMark::text("●", LabelTone::Warning));
        let busy = nodes(&[row(None, 0, true, false, false)], State::Busy, 40);
        assert_eq!(busy[0].mark, TreeMark::Spinner(LabelTone::Accent));
    }

    #[test]
    fn agents_nest_under_their_parent_through_a_finished_one() {
        let rows = vec![
            row(None, 0, false, false, false),
            row(Some("a"), 1, false, false, false),
            row(Some("b"), 2, false, true, false),
            row(Some("c"), 3, true, false, false),
        ];
        let tree = nodes(&rows, State::Agents, 40);
        let a = &tree[0].children[0];
        assert_eq!(a.id, "a");
        // `b` is done but has the live `c` under it, so it keeps its place.
        assert_eq!(a.mark, TreeMark::text("●", LabelTone::Accent));
        assert_eq!(ids(&a.children), ["b"]);
        assert_eq!(ids(&a.children[0].children), ["c"]);
        assert_eq!(
            a.children[0].children[0].mark,
            TreeMark::Spinner(LabelTone::Accent)
        );
        assert_eq!(ids(&tree[0].children), ["a"]);
    }

    #[test]
    fn nodes_with_children_open_on_their_own_except_the_done_node() {
        let tree = nodes(&sample(), State::Agents, 40);
        let mut open = opening(&tree);
        open.sort();
        assert_eq!(open, ["c", "main"]);
    }

    #[test]
    fn a_node_names_the_conversation_it_shows() {
        assert_eq!(agent_of("main"), Some(None));
        assert_eq!(agent_of("done"), None);
        assert_eq!(agent_of("a1"), Some(Some("a1".to_string())));
        assert_eq!(node_id(None), "main");
        assert_eq!(node_id(Some("a1")), "a1");
    }

    #[test]
    fn labels_are_cut_to_the_room_left_after_the_state_word() {
        // `Explore  look` is 13 cells and `waiting` takes 2 + 7; at depth 1 a 29-cell column leaves 13.
        let rows = vec![
            row(None, 0, false, false, false),
            with_status(row(Some("a"), 1, false, false, false), "waiting"),
        ];
        let tree = nodes(&rows, State::Idle, 29);
        assert_eq!(tree[0].children[0].label, "Explore  look");
        let tree = nodes(&rows, State::Idle, 27);
        assert_eq!(tree[0].children[0].label, "Explore  l…");
        // A busy agent has no detail, so its label keeps the room.
        let tree = nodes(&sample(), State::Agents, 20);
        assert_eq!(tree[0].children[0].label, "Explore  look");
        assert_eq!(tree[0].children[0].detail, "");
    }

    fn with_status(mut r: TreeRow, status: &str) -> TreeRow {
        r.status = status.to_string();
        r
    }

    #[test]
    fn an_agent_reads_by_what_it_is_doing() {
        let m = State::Idle;
        let live = |busy, status| {
            word(
                &with_status(row(Some("a"), 1, busy, false, false), status),
                m,
            )
        };
        assert_eq!(live(true, "running"), "working");
        assert_eq!(live(false, "running"), "idle");
        assert_eq!(live(false, "waiting"), "waiting");
        let ended = |failed, status| {
            word(
                &with_status(row(Some("a"), 1, false, true, failed), status),
                m,
            )
        };
        assert_eq!(ended(false, "completed"), "done");
        assert_eq!(ended(true, "killed"), "killed");
        assert_eq!(ended(true, "failed"), "failed");
    }

    #[test]
    fn main_reads_by_the_head_state() {
        let main = row(None, 0, false, false, false);
        assert_eq!(word(&main, State::Agents), "agents \u{200d}working");
        assert_eq!(word(&main, State::Tasks), "tasks \u{200d}running");
        assert_eq!(word(&main, State::Waiting), "waiting");
        assert_eq!(word(&main, State::Idle), "idle");
        assert_eq!(
            word(&row(None, 0, true, false, false), State::Busy),
            "working"
        );
        assert_eq!(
            word(&row(None, 0, false, true, false), State::Ended),
            "ended"
        );
    }

    #[test]
    fn a_waiting_agent_gets_its_own_mark() {
        let rows = vec![
            row(None, 0, false, false, false),
            with_status(row(Some("a"), 1, false, false, false), "waiting"),
            with_status(row(Some("k"), 1, false, true, true), "killed"),
            with_status(row(Some("f"), 1, false, true, true), "failed"),
        ];
        let tree = nodes(&rows, State::Idle, 40);
        let a = &tree[0].children[0];
        assert_eq!(a.mark, TreeMark::text("◐", LabelTone::Accent));
        assert_eq!(a.detail, "waiting");
        let done = &tree[0].children[1];
        assert_eq!(done.children[0].detail, "killed");
        assert_eq!(
            nodes(&sample(), State::Idle, 40)[0].children[2].children[0].detail,
            ""
        );
        assert_eq!(done.children[1].detail, "failed");
        assert_eq!(
            done.children[0].mark,
            TreeMark::text("●", LabelTone::Destructive)
        );
    }

    #[test]
    fn main_is_accented_when_an_agent_is_live() {
        let alone = nodes(&sample()[..1], State::Idle, 40);
        assert_eq!(alone[0].mark, TreeMark::text("●", LabelTone::Muted));
        let tree = nodes(&sample(), State::Idle, 40);
        assert_eq!(tree[0].mark, TreeMark::text("●", LabelTone::Accent));
    }

    #[test]
    fn main_is_accented_when_only_tasks_run() {
        let rows = &sample()[..1];
        assert_eq!(
            nodes(rows, State::Tasks, 40)[0].mark,
            TreeMark::text("●", LabelTone::Accent)
        );
        assert_eq!(
            nodes(rows, State::Tasks, 40)[0].detail,
            "tasks \u{200d}running"
        );
    }
}
