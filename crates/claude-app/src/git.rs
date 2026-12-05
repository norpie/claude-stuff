//! The git page's pure parts: the lanes of the log's graph and a diff split into typed lines.

use claude_hub::protocol::{GitCommit, GitDiffRef, GitHead, GitRefLabel};
use serde::Serialize;

/// One line of a graph row. `up` runs from a column on the row's top edge to one at its middle
/// (the node's, or the same column for a passing lane); `down` from a column at the middle (the
/// node's, or a passing lane's own) to one on the bottom edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Seg {
    pub from: u16,
    pub to: u16,
    pub color: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphRow {
    pub oid: String,
    /// The first 8 hex digits.
    pub short: String,
    pub parents: Vec<String>,
    pub author: String,
    pub time_ms: u64,
    pub subject: String,
    pub refs: Vec<GitRefLabel>,
    pub col: u16,
    pub color: u16,
    pub up: Vec<Seg>,
    pub down: Vec<Seg>,
    /// The highest column the row touches, plus one.
    pub width: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Lane {
    oid: String,
    color: u16,
}

/// The lane state of an open log: what each column waits for. Feed it the pages in order.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    lanes: Vec<Option<Lane>>,
    next_color: u16,
}

impl Graph {
    pub fn add(&mut self, commits: &[GitCommit]) -> Vec<GraphRow> {
        commits.iter().map(|c| self.row(c)).collect()
    }

    fn new_color(&mut self) -> u16 {
        let c = self.next_color;
        self.next_color = self.next_color.wrapping_add(1);
        c
    }

    fn free_slot(&mut self) -> usize {
        match self.lanes.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.lanes.push(None);
                self.lanes.len() - 1
            }
        }
    }

    fn row(&mut self, c: &GitCommit) -> GraphRow {
        let waiting: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| l.as_ref().is_some_and(|l| l.oid == c.oid))
            .map(|(i, _)| i)
            .collect();
        let (col, color) = match waiting.first() {
            Some(&j) => (j, self.lanes[j].as_ref().map_or(0, |l| l.color)),
            None => {
                let slot = self.free_slot();
                (slot, self.new_color())
            }
        };

        let mut up = Vec::new();
        for (j, lane) in self.lanes.iter().enumerate() {
            if let Some(lane) = lane {
                let to = if waiting.contains(&j) { col } else { j };
                up.push(Seg {
                    from: j as u16,
                    to: to as u16,
                    color: lane.color,
                });
            }
        }
        for &j in &waiting {
            self.lanes[j] = None;
        }

        let mut down: Vec<Seg> = self
            .lanes
            .iter()
            .enumerate()
            .filter_map(|(j, l)| {
                l.as_ref().map(|l| Seg {
                    from: j as u16,
                    to: j as u16,
                    color: l.color,
                })
            })
            .collect();

        let mut parents: Vec<&String> = Vec::new();
        for p in &c.parents {
            if !parents.contains(&p) {
                parents.push(p);
            }
        }
        for (i, p) in parents.iter().enumerate() {
            let awaited = self
                .lanes
                .iter()
                .position(|l| l.as_ref().is_some_and(|l| l.oid == **p));
            // A first parent already awaited further right is pulled into this column, so a
            // branch's first-parent line stays straight and the other lane bends into it.
            if let (0, Some(k)) = (i, awaited.filter(|&k| k > col)) {
                let lane = self.lanes[k].take();
                let k_color = lane.as_ref().map_or(color, |l| l.color);
                if let Some(s) = down.iter_mut().find(|s| s.from == k as u16) {
                    s.to = col as u16;
                    s.color = k_color;
                }
                self.lanes[col] = Some(Lane {
                    oid: (*p).clone(),
                    color,
                });
                down.push(Seg {
                    from: col as u16,
                    to: col as u16,
                    color,
                });
            } else if let Some(k) = awaited {
                let seg_color = if i == 0 {
                    color
                } else {
                    self.lanes[k].as_ref().map_or(color, |l| l.color)
                };
                down.push(Seg {
                    from: col as u16,
                    to: k as u16,
                    color: seg_color,
                });
            } else if i == 0 {
                while self.lanes.len() <= col {
                    self.lanes.push(None);
                }
                self.lanes[col] = Some(Lane {
                    oid: (*p).clone(),
                    color,
                });
                down.push(Seg {
                    from: col as u16,
                    to: col as u16,
                    color,
                });
            } else {
                while self.lanes.len() <= col {
                    self.lanes.push(None);
                }
                let slot = self.free_slot();
                let lane_color = self.new_color();
                self.lanes[slot] = Some(Lane {
                    oid: (*p).clone(),
                    color: lane_color,
                });
                down.push(Seg {
                    from: col as u16,
                    to: slot as u16,
                    color: lane_color,
                });
            }
        }
        // Squeeze out the free columns: each lane moves left over the gaps, and the row's lower
        // half draws the shift as a diagonal.
        let mut moved_to = vec![0u16; self.lanes.len()];
        let mut next = 0;
        for (i, lane) in self.lanes.iter().enumerate() {
            if lane.is_some() {
                moved_to[i] = next;
                next += 1;
            }
        }
        for s in &mut down {
            if self.lanes.get(s.to as usize).is_some_and(Option::is_some) {
                s.to = moved_to[s.to as usize];
            }
        }
        self.lanes.retain(Option::is_some);

        let width = up
            .iter()
            .chain(&down)
            .flat_map(|s| [s.from, s.to])
            .chain([col as u16])
            .max()
            .unwrap_or(0)
            + 1;
        GraphRow {
            oid: c.oid.clone(),
            short: c.oid.chars().take(8).collect(),
            parents: c.parents.clone(),
            author: c.author.clone(),
            time_ms: c.time_ms,
            subject: c.subject.clone(),
            refs: c.refs.clone(),
            col: col as u16,
            color,
            up,
            down,
            width,
        }
    }
}

/// A page of the open log as the page gets it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GitLogView {
    pub hub_id: String,
    /// The hub's machine, to name in a refusal.
    pub machine: String,
    pub session_id: String,
    pub agent_id: Option<String>,
    pub folder: Option<String>,
    pub head: Option<GitHead>,
    /// The new rows; the first is commit number `from` of the log.
    pub rows: Vec<GraphRow>,
    pub from: u32,
    pub more: bool,
    /// The page's list was started over: drop what it holds and take `rows` as the log.
    pub reset: bool,
    /// The hub's refusal (`no_repo`, ...); no rows then.
    pub reason: Option<String>,
}

/// A file's diff as the page gets it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GitDiffView {
    pub diff: GitDiffRef,
    pub lines: Vec<DiffLine>,
    /// The diff's full line count when known.
    pub total: u32,
    pub cut: bool,
    pub binary: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Hunk,
    Add,
    Del,
    Ctx,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub kind: DiffKind,
    /// Without the leading `+`, `-` or space.
    pub text: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
}

fn hunk_start(header: &str) -> Option<(u32, u32)> {
    let mut parts = header.split_whitespace().skip(1);
    let num = |s: &str, sign: char| -> Option<u32> {
        s.strip_prefix(sign)?.split(',').next()?.parse().ok()
    };
    let old = num(parts.next()?, '-')?;
    let new = num(parts.next()?, '+')?;
    Some((old, new))
}

/// Splits a unified diff into lines. Lines before the first `@@` header (the file header) are
/// `Ctx` without numbers; inside a hunk the numbers count from the header's starts.
pub fn parse_diff(text: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let mut counters: Option<(u32, u32)> = None;
    let line = |kind, text: &str, old, new| DiffLine {
        kind,
        text: text.to_string(),
        old,
        new,
    };
    for raw in text.lines() {
        if raw.starts_with("@@") {
            counters = hunk_start(raw);
            out.push(line(DiffKind::Hunk, raw, None, None));
            continue;
        }
        let Some((old, new)) = counters.as_mut() else {
            out.push(line(DiffKind::Ctx, raw, None, None));
            continue;
        };
        if let Some(rest) = raw.strip_prefix('+') {
            out.push(line(DiffKind::Add, rest, None, Some(*new)));
            *new += 1;
        } else if let Some(rest) = raw.strip_prefix('-') {
            out.push(line(DiffKind::Del, rest, Some(*old), None));
            *old += 1;
        } else if let Some(rest) = raw.strip_prefix('\\') {
            out.push(line(DiffKind::Note, rest.trim_start(), None, None));
        } else {
            let rest = raw.strip_prefix(' ').unwrap_or(raw);
            out.push(line(DiffKind::Ctx, rest, Some(*old), Some(*new)));
            *old += 1;
            *new += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(oid: &str, parents: &[&str]) -> GitCommit {
        GitCommit {
            oid: format!("{oid:0<12}"),
            parents: parents.iter().map(|p| format!("{p:0<12}")).collect(),
            author: "a".into(),
            email: String::new(),
            time_ms: 0,
            subject: oid.into(),
            refs: Vec::new(),
        }
    }

    fn seg(from: u16, to: u16, color: u16) -> Seg {
        Seg { from, to, color }
    }

    fn rows(cs: &[GitCommit]) -> Vec<GraphRow> {
        Graph::default().add(cs)
    }

    #[test]
    fn straight_line() {
        let r = rows(&[commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])]);
        assert_eq!(r[0].up, vec![]);
        assert_eq!(r[0].down, vec![seg(0, 0, 0)]);
        assert_eq!(r[1].up, vec![seg(0, 0, 0)]);
        assert_eq!(r[1].down, vec![seg(0, 0, 0)]);
        assert_eq!(r[2].up, vec![seg(0, 0, 0)]);
        assert_eq!(r[2].down, vec![]);
        assert!(r.iter().all(|x| x.width == 1 && x.col == 0));
        assert_eq!(r[0].short, "c0000000");
    }

    #[test]
    fn branch_joins_at_its_fork_point() {
        let r = rows(&[commit("x", &["a"]), commit("y", &["a"]), commit("a", &[])]);
        assert_eq!(r[0].down, vec![seg(0, 0, 0)]);
        assert_eq!(r[1].col, 1);
        assert_eq!(r[1].color, 1);
        assert_eq!(r[1].up, vec![seg(0, 0, 0)]);
        assert_eq!(r[1].down, vec![seg(0, 0, 0), seg(1, 0, 1)]);
        assert_eq!(r[1].width, 2);
        assert_eq!(r[2].col, 0);
        assert_eq!(r[2].up, vec![seg(0, 0, 0)]);
        assert_eq!(r[2].down, vec![]);
    }

    #[test]
    fn merge_opens_and_closes_a_lane() {
        let r = rows(&[
            commit("m", &["b", "f"]),
            commit("b", &["a"]),
            commit("f", &["a"]),
            commit("a", &[]),
        ]);
        assert_eq!(r[0].down, vec![seg(0, 0, 0), seg(0, 1, 1)]);
        assert_eq!(r[0].width, 2);
        assert_eq!(r[1].col, 0);
        assert_eq!(r[1].up, vec![seg(0, 0, 0), seg(1, 1, 1)]);
        assert_eq!(r[1].down, vec![seg(1, 1, 1), seg(0, 0, 0)]);
        assert_eq!(r[2].col, 1);
        assert_eq!(r[2].color, 1);
        assert_eq!(r[2].down, vec![seg(0, 0, 0), seg(1, 0, 1)]);
        assert_eq!(r[3].col, 0);
        assert_eq!(r[3].up, vec![seg(0, 0, 0)]);
        assert_eq!(r[3].down, vec![]);
    }

    #[test]
    fn two_lanes_waiting_for_one_commit() {
        // x and y are both tips whose first parent is z, but y's first parent is already
        // awaited, so a second lane for z only arises through a second parent:
        // m (a, z) then n (z) leaves lane 1 for z and n's line joins it.
        let r = rows(&[
            commit("m", &["a", "z"]),
            commit("k", &["z2"]),
            commit("z2", &["z"]),
            commit("a", &[]),
            commit("z", &[]),
        ]);
        assert_eq!(r[4].col, 0);
        assert_eq!(r[4].up, vec![seg(0, 0, 1)]);
    }

    #[test]
    fn a_new_tip_joins_an_awaited_lane() {
        let r = rows(&[
            commit("m", &["a", "b"]),
            commit("n", &["b"]),
            commit("a", &[]),
            commit("b", &[]),
        ]);
        assert_eq!(r[1].col, 2);
        assert_eq!(r[1].down, vec![seg(0, 0, 0), seg(1, 1, 1), seg(2, 1, 2)]);
        assert_eq!(r[2].down, vec![seg(1, 0, 1)]);
        assert_eq!(r[3].col, 0);
        assert_eq!(r[3].up, vec![seg(0, 0, 1)]);
    }

    #[test]
    fn root_frees_its_column() {
        let r = rows(&[commit("a", &[]), commit("b", &[])]);
        assert_eq!(r[0].down, vec![]);
        assert_eq!(r[1].col, 0);
        assert_eq!(r[1].color, 1);
    }

    #[test]
    fn a_gap_is_closed_up_and_a_new_tip_goes_after_the_last_lane() {
        let r = rows(&[
            commit("p", &["pp"]),
            commit("q", &["qq"]),
            commit("pp", &[]),
            commit("t", &["tt"]),
            commit("qq", &[]),
        ]);
        assert_eq!(r[1].col, 1);
        assert_eq!(r[2].col, 0);
        assert_eq!(r[2].down, vec![seg(1, 0, 1)]);
        assert_eq!(r[3].col, 1);
        assert_eq!(r[3].up, vec![seg(0, 0, 1)]);
        assert_eq!(r[3].width, 2);
    }

    #[test]
    fn a_branch_ending_left_of_a_long_line_shifts_it_to_column_zero() {
        let r = rows(&[
            commit("x", &["xx"]),
            commit("y", &["yy"]),
            commit("xx", &[]),
            commit("yy", &["y2"]),
            commit("y2", &[]),
        ]);
        assert_eq!(r[2].col, 0);
        assert_eq!(r[2].down, vec![seg(1, 0, 1)]);
        assert_eq!(r[3].col, 0);
        assert_eq!(r[3].color, 1);
        assert_eq!(r[3].up, vec![seg(0, 0, 1)]);
        assert_eq!(r[3].down, vec![seg(0, 0, 1)]);
        assert_eq!((r[4].col, r[4].width), (0, 1));
    }

    fn merge_then_shift() -> Vec<GitCommit> {
        vec![
            commit("m", &["b", "f"]),
            commit("t", &["tt"]),
            commit("f", &[]),
            commit("b", &[]),
            commit("tt", &[]),
        ]
    }

    #[test]
    fn a_closing_second_parent_lane_shifts_the_lanes_right_of_it() {
        let r = rows(&merge_then_shift());
        assert_eq!(r[1].col, 2);
        assert_eq!(r[2].col, 1);
        assert_eq!(r[2].down, vec![seg(0, 0, 0), seg(2, 1, 2)]);
        assert_eq!(r[3].col, 0);
        assert_eq!(r[3].down, vec![seg(1, 0, 2)]);
        assert_eq!(r[4].col, 0);
        assert_eq!(r[4].color, 2);
        assert_eq!(r[4].up, vec![seg(0, 0, 2)]);
    }

    #[test]
    fn a_page_boundary_right_after_a_shift_changes_nothing() {
        let cs = merge_then_shift();
        let whole = rows(&cs);
        for cut in 1..cs.len() {
            let mut g = Graph::default();
            let mut paged = g.add(&cs[..cut]);
            paged.extend(g.add(&cs[cut..]));
            assert_eq!(paged, whole, "cut at {cut}");
        }
    }

    #[test]
    fn octopus_merge() {
        let r = rows(&[commit("m", &["a", "b", "c"])]);
        assert_eq!(r[0].down, vec![seg(0, 0, 0), seg(0, 1, 1), seg(0, 2, 2)]);
        assert_eq!(r[0].width, 3);
    }

    #[test]
    fn duplicate_parents_count_once() {
        let r = rows(&[commit("m", &["a", "a"])]);
        assert_eq!(r[0].down, vec![seg(0, 0, 0)]);
    }

    #[test]
    fn freed_first_parent_column_is_reused_by_the_second_parent() {
        let r = rows(&[
            commit("x", &["a"]),
            commit("m", &["a", "f"]),
            commit("a", &[]),
            commit("f", &[]),
        ]);
        assert_eq!(r[1].col, 1);
        assert_eq!(r[1].down, vec![seg(0, 0, 0), seg(1, 0, 1), seg(1, 1, 2)]);
    }

    #[test]
    fn a_merge_keeps_its_first_parent_in_its_column() {
        // The fork point b is already awaited by fx's lane to the right: m's line goes straight
        // down and fx's lane bends into it.
        let r = rows(&[
            commit("h", &["m"]),
            commit("fx", &["b"]),
            commit("m", &["b", "f"]),
            commit("f", &["b"]),
            commit("b", &[]),
        ]);
        assert_eq!(r[2].col, 0);
        assert_eq!(r[2].down, vec![seg(1, 0, 1), seg(0, 0, 0), seg(0, 1, 2)]);
        assert_eq!(r[3].col, 1);
        assert_eq!(r[3].down, vec![seg(0, 0, 0), seg(1, 0, 2)]);
        assert_eq!(r[4].col, 0);
        assert_eq!(r[4].color, 0);
    }

    #[test]
    fn page_boundary_through_a_merge() {
        let cs = [
            commit("m", &["b", "f"]),
            commit("b", &["a"]),
            commit("f", &["a"]),
            commit("a", &[]),
        ];
        let whole = rows(&cs);
        for cut in 1..cs.len() {
            let mut g = Graph::default();
            let mut paged = g.add(&cs[..cut]);
            paged.extend(g.add(&cs[cut..]));
            assert_eq!(paged, whole, "cut at {cut}");
        }
    }

    #[test]
    fn unseen_parent_leaves_its_lane_open() {
        let mut g = Graph::default();
        let r = g.add(&[commit("a", &["gone"])]);
        assert_eq!(r[0].down, vec![seg(0, 0, 0)]);
        let r = g.add(&[commit("b", &[])]);
        assert_eq!(r[0].col, 1);
        assert_eq!(r[0].up, vec![seg(0, 0, 0)]);
    }

    #[test]
    fn diff_numbers_across_hunks() {
        let text = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n\
@@ -1,3 +1,4 @@ fn x\n a\n-b\n+B\n+B2\n c\n@@ -10,2 +11,2 @@\n x\n-y\n+z\n\\ No newline at end of file\n";
        let d = parse_diff(text);
        assert_eq!(d[0].kind, DiffKind::Ctx);
        assert_eq!(d[0].old, None);
        assert_eq!(d[3].text, "+++ b/f");
        assert_eq!(d[4].kind, DiffKind::Hunk);
        let l = |i: usize| (d[i].kind, d[i].text.as_str(), d[i].old, d[i].new);
        assert_eq!(l(5), (DiffKind::Ctx, "a", Some(1), Some(1)));
        assert_eq!(l(6), (DiffKind::Del, "b", Some(2), None));
        assert_eq!(l(7), (DiffKind::Add, "B", None, Some(2)));
        assert_eq!(l(8), (DiffKind::Add, "B2", None, Some(3)));
        assert_eq!(l(9), (DiffKind::Ctx, "c", Some(3), Some(4)));
        assert_eq!(d[10].kind, DiffKind::Hunk);
        assert_eq!(l(11), (DiffKind::Ctx, "x", Some(10), Some(11)));
        assert_eq!(l(12), (DiffKind::Del, "y", Some(11), None));
        assert_eq!(l(13), (DiffKind::Add, "z", None, Some(12)));
        assert_eq!(
            l(14),
            (DiffKind::Note, "No newline at end of file", None, None)
        );
        assert_eq!(d.len(), 15);
    }

    #[test]
    fn hunk_header_without_counts() {
        let d = parse_diff("@@ -1 +1 @@\n-a\n+b\n");
        assert_eq!(d[1].old, Some(1));
        assert_eq!(d[2].new, Some(1));
    }
}
