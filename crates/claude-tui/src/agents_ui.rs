//! The right column's agents tree: `main` the root, the live agents nested under their nearest
//! live parent, and one `N done` node holding the finished ones.

use tuidom_components::{LabelTone, TreeMark, TreeNode};

use crate::sessions::TreeRow;
use crate::ui::cell;

/// The id of the session's own conversation in the tree.
pub const MAIN: &str = "main";
/// The id of the node that holds the finished agents.
pub const DONE: &str = "done";

/// The node an agent's conversation is shown by: `main` for the session's own.
pub fn node_id(agent: Option<&str>) -> String {
    agent.unwrap_or(MAIN).to_string()
}

/// The conversation a node shows: `Some(None)` for `main`, `Some(Some(id))` for an agent and
/// `None` for the `N done` node, which shows none.
pub fn agent_of(node: &str) -> Option<Option<String>> {
    match node {
        MAIN => Some(None),
        DONE => None,
        id => Some(Some(id.to_string())),
    }
}

fn mark(busy: bool, tone: LabelTone) -> TreeMark {
    if busy {
        TreeMark::Spinner
    } else {
        TreeMark::text("●", tone)
    }
}

fn label_of(row: &TreeRow) -> String {
    match row.agent_id {
        None => "main".to_string(),
        Some(_) => format!("{}  {}", row.agent_type, row.description),
    }
}

/// The tree: `rows` is the session's tree in order; `waiting` is a session waiting on the user;
/// `width` is the column's inner width, which labels are cut to with `…`. Empty when there are no
/// rows.
pub fn nodes(rows: &[TreeRow], waiting: bool, width: usize) -> Vec<TreeNode> {
    let mut nodes = shape(rows, waiting);
    cut_labels(&mut nodes, width, 0);
    nodes
}

/// A row is the list's bar, two cells a level, the fold marker and the mark, each with its space.
fn cut_labels(nodes: &mut [TreeNode], width: usize, depth: usize) {
    let room = width.saturating_sub(1 + 2 * depth + 2 + 2).max(1);
    for node in nodes {
        node.label = cell(&node.label, room).trim_end().to_string();
        cut_labels(&mut node.children, width, depth + 1);
    }
}

fn shape(rows: &[TreeRow], waiting: bool) -> Vec<TreeNode> {
    if rows.is_empty() {
        return Vec::new();
    }
    let live_below = |at: usize| {
        rows.iter()
            .skip(at + 1)
            .take_while(|r| r.depth > rows[at].depth)
            .any(|r| !r.ended)
    };
    let any_live = rows.iter().skip(1).any(|r| !r.ended);

    // Live nodes in order, `live[0]` being main, and for each the live node it nests under.
    let mut live: Vec<TreeNode> = Vec::new();
    let mut parent_of: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut done: Vec<TreeNode> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        while stack.last().is_some_and(|(d, _)| *d >= row.depth) {
            stack.pop();
        }
        let id = node_id(row.agent_id.as_deref());
        if row.ended && row.agent_id.is_some() {
            let tone = if row.failed {
                LabelTone::Destructive
            } else {
                LabelTone::Success
            };
            done.push(
                TreeNode::new(id, label_of(row))
                    .tone(LabelTone::Muted)
                    .mark(mark(false, tone)),
            );
            continue;
        }
        let dot = if row.agent_id.is_none() {
            if row.ended {
                LabelTone::Muted
            } else if waiting {
                LabelTone::Warning
            } else if any_live {
                LabelTone::Accent
            } else {
                LabelTone::Muted
            }
        } else if live_below(at) {
            LabelTone::Accent
        } else {
            LabelTone::Muted
        };
        let tone = if row.ended {
            LabelTone::Muted
        } else {
            LabelTone::Default
        };
        parent_of.push(stack.last().map_or(0, |(_, i)| *i));
        stack.push((row.depth, live.len()));
        live.push(
            TreeNode::new(id, label_of(row))
                .tone(tone)
                .mark(mark(row.busy, dot)),
        );
    }
    if !done.is_empty() {
        let node = TreeNode::new(DONE, format!("{} done", done.len()))
            .tone(LabelTone::Muted)
            .with_children(done);
        live.push(node);
        parent_of.push(0);
    }
    for i in (1..live.len()).rev() {
        let node = live.remove(i);
        let parent = parent_of[i];
        live[parent].children.insert(0, node);
    }
    live
}

/// The ids of the nodes that have children and open on their own when they first appear: all but
/// the `N done` node.
pub fn opening(nodes: &[TreeNode]) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo: Vec<&TreeNode> = nodes.iter().collect();
    while let Some(node) = todo.pop() {
        if !node.children.is_empty() && node.id != DONE {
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
        let tree = nodes(&sample(), false, 40);
        assert_eq!(ids(&tree), ["main"]);
        let main = &tree[0];
        assert_eq!(ids(&main.children), ["a", "b", "done"]);
        let done = &main.children[2];
        assert_eq!(done.label, "2 done");
        assert_eq!(ids(&done.children), ["c", "d"]);
        assert_eq!(
            done.children[0].mark,
            TreeMark::text("●", LabelTone::Success)
        );
        assert_eq!(
            done.children[1].mark,
            TreeMark::text("●", LabelTone::Destructive)
        );
        assert_eq!(done.children[0].tone, LabelTone::Muted);
    }

    #[test]
    fn marks_follow_what_each_is_doing() {
        let tree = nodes(&sample(), false, 40);
        let main = &tree[0];
        // Agents are live and no turn runs in main: the accent dot, not the warning one.
        assert_eq!(main.mark, TreeMark::text("●", LabelTone::Accent));
        assert_eq!(main.children[0].mark, TreeMark::Spinner);
        assert_eq!(main.children[1].mark, TreeMark::text("●", LabelTone::Muted));
        let alone = nodes(&sample()[..1], false, 40);
        assert_eq!(alone[0].mark, TreeMark::text("●", LabelTone::Muted));
        let waiting = nodes(&sample()[..1], true, 40);
        assert_eq!(waiting[0].mark, TreeMark::text("●", LabelTone::Warning));
        let busy = nodes(&[row(None, 0, true, false, false)], false, 40);
        assert_eq!(busy[0].mark, TreeMark::Spinner);
    }

    #[test]
    fn live_agents_nest_under_their_nearest_live_parent() {
        let rows = vec![
            row(None, 0, false, false, false),
            row(Some("a"), 1, false, false, false),
            row(Some("b"), 2, false, true, false),
            row(Some("c"), 3, true, false, false),
        ];
        let tree = nodes(&rows, false, 40);
        let a = &tree[0].children[0];
        assert_eq!(a.id, "a");
        // `a` waits on its live child `c`, which sits under it because `b` is done.
        assert_eq!(a.mark, TreeMark::text("●", LabelTone::Accent));
        assert_eq!(ids(&a.children), ["c"]);
        assert_eq!(a.children[0].mark, TreeMark::Spinner);
        assert_eq!(ids(&tree[0].children), ["a", "done"]);
    }

    #[test]
    fn nodes_with_children_open_on_their_own_except_the_done_node() {
        let tree = nodes(&sample(), false, 40);
        let mut open = opening(&tree);
        open.sort();
        assert_eq!(open, ["main"]);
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
    fn labels_are_cut_to_the_room_left_at_their_depth() {
        // `Explore  look` is 13 cells; at depth 1 a 20-cell column leaves 20 - 7 = 13.
        let tree = nodes(&sample(), false, 20);
        assert_eq!(tree[0].children[0].label, "Explore  look");
        let tree = nodes(&sample(), false, 18);
        assert_eq!(tree[0].children[0].label, "Explore  l…");
    }
}
