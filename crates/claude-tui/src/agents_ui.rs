//! The right column's agents list: `main`, the live agents indented by their live depth, and one
//! `N done` row that opens to the finished ones.

use crate::sessions::TreeRow;
use crate::ui::cell;

/// What identifies a row across updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentKey {
    Main,
    Agent(String),
    Done,
}

impl AgentKey {
    /// The agent a row shows the conversation of: none for `main`, and for the `N done` row.
    pub fn agent_id(&self) -> Option<String> {
        match self {
            AgentKey::Agent(id) => Some(id.clone()),
            _ => None,
        }
    }

    pub fn of(agent: Option<&str>) -> AgentKey {
        agent.map_or(AgentKey::Main, |id| AgentKey::Agent(id.to_string()))
    }
}

/// The mark in front of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMark {
    /// A turn is running: tuidom's braille spinner.
    Spinner,
    /// A `●` in a theme colour.
    Dot(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEntry {
    Row {
        key: AgentKey,
        label: String,
        indent: usize,
        mark: AgentMark,
        ended: bool,
    },
    /// `▸ 2 done`, `▾ 2 done` while open.
    Done { count: usize, open: bool },
}

impl AgentEntry {
    pub fn key(&self) -> AgentKey {
        match self {
            AgentEntry::Row { key, .. } => key.clone(),
            AgentEntry::Done { .. } => AgentKey::Done,
        }
    }
}

const MUTED: &str = "--muted-foreground";
const WAITING: &str = "--warning";
const DONE: &str = "--success";
const FAILED: &str = "--destructive";

/// The room a row's label has: the column's inner width less the list's bar, the indent and the
/// mark with its space.
fn room(indent: usize, width: usize) -> usize {
    width.saturating_sub(1 + 2 + 2 + indent).max(1)
}

fn label_of(row: &TreeRow, indent: usize, width: usize) -> String {
    let text = match row.agent_id {
        None => "main".to_string(),
        Some(_) => format!("{}  {}", row.agent_type, row.description),
    };
    cell(&text, room(indent, width)).trim_end().to_string()
}

/// The rows of the list. `rows` is the session's tree in order; `waiting` is a session waiting on
/// the user. `width` is the column's inner width.
pub fn entries(rows: &[TreeRow], done_open: bool, waiting: bool, width: usize) -> Vec<AgentEntry> {
    let live_below = |at: usize| {
        rows.iter()
            .skip(at + 1)
            .take_while(|r| r.depth > rows[at].depth)
            .any(|r| !r.ended)
    };
    let any_live = rows.iter().skip(1).any(|r| !r.ended);
    let mut out = Vec::new();
    // For each depth, the indent its children take: that of the nearest live row above.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut done = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        while stack.last().is_some_and(|(d, _)| *d >= row.depth) {
            stack.pop();
        }
        let parent = stack.last().map_or(0, |(_, indent)| *indent);
        if row.ended && row.agent_id.is_some() {
            done.push((at, row));
            continue;
        }
        let indent = if row.agent_id.is_none() {
            0
        } else {
            parent + 1
        };
        stack.push((row.depth, indent));
        let mark = if row.busy {
            AgentMark::Spinner
        } else if row.agent_id.is_none() {
            if row.ended {
                AgentMark::Dot(MUTED)
            } else if waiting || any_live {
                AgentMark::Dot(WAITING)
            } else {
                AgentMark::Dot(MUTED)
            }
        } else if live_below(at) {
            AgentMark::Dot(WAITING)
        } else {
            AgentMark::Dot(MUTED)
        };
        out.push(AgentEntry::Row {
            key: if row.agent_id.is_none() {
                AgentKey::Main
            } else {
                AgentKey::Agent(row.agent_id.clone().unwrap_or_default())
            },
            label: label_of(row, indent, width),
            indent,
            mark,
            ended: row.ended,
        });
    }
    if !done.is_empty() {
        out.push(AgentEntry::Done {
            count: done.len(),
            open: done_open,
        });
        if done_open {
            for (_, row) in done {
                out.push(AgentEntry::Row {
                    key: AgentKey::Agent(row.agent_id.clone().unwrap_or_default()),
                    label: label_of(row, 1, width),
                    indent: 1,
                    mark: AgentMark::Dot(if row.failed { FAILED } else { DONE }),
                    ended: true,
                });
            }
        }
    }
    out
}

/// The `N done` row's text.
pub fn done_text(count: usize, open: bool) -> String {
    format!("{} {count} done", if open { '▾' } else { '▸' })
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

    #[test]
    fn done_agents_fold_into_one_row() {
        let closed = entries(&sample(), false, false, 26);
        assert_eq!(closed.len(), 4);
        assert_eq!(
            closed[3],
            AgentEntry::Done {
                count: 2,
                open: false
            }
        );
        let open = entries(&sample(), true, false, 26);
        assert_eq!(open.len(), 6);
        assert!(matches!(
            &open[5],
            AgentEntry::Row { key: AgentKey::Agent(id), mark: AgentMark::Dot("--destructive"), .. }
                if id == "d"
        ));
        assert!(matches!(
            &open[4],
            AgentEntry::Row {
                mark: AgentMark::Dot("--success"),
                ..
            }
        ));
    }

    #[test]
    fn marks_follow_what_each_is_doing() {
        let rows = entries(&sample(), false, false, 26);
        let mark = |i: usize| match &rows[i] {
            AgentEntry::Row { mark, .. } => *mark,
            _ => panic!(),
        };
        // Agents are live and no turn runs in main: warning.
        assert_eq!(mark(0), AgentMark::Dot("--warning"));
        assert_eq!(mark(1), AgentMark::Spinner);
        assert_eq!(mark(2), AgentMark::Dot("--muted-foreground"));
        let alone = entries(&sample()[..1], false, false, 26);
        assert!(matches!(
            &alone[0],
            AgentEntry::Row {
                mark: AgentMark::Dot("--muted-foreground"),
                ..
            }
        ));
        let waiting = entries(&sample()[..1], false, true, 26);
        assert!(matches!(
            &waiting[0],
            AgentEntry::Row {
                mark: AgentMark::Dot("--warning"),
                ..
            }
        ));
        let busy = entries(&[row(None, 0, true, false, false)], false, false, 26);
        assert!(matches!(
            &busy[0],
            AgentEntry::Row {
                mark: AgentMark::Spinner,
                ..
            }
        ));
    }

    #[test]
    fn an_agent_with_a_live_child_waits_on_it_and_indents_by_live_depth() {
        let rows = vec![
            row(None, 0, false, false, false),
            row(Some("a"), 1, false, false, false),
            row(Some("b"), 2, false, true, false),
            row(Some("c"), 3, true, false, false),
        ];
        let e = entries(&rows, false, false, 26);
        let at = |i: usize| match &e[i] {
            AgentEntry::Row { indent, mark, .. } => (*indent, *mark),
            _ => panic!(),
        };
        assert_eq!(at(1), (1, AgentMark::Dot("--warning")));
        // `b` is done, so `c` sits under `a`'s indent plus one.
        assert_eq!(at(2), (2, AgentMark::Spinner));
    }
}
