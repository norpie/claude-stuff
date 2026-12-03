//! One hub's sessions as the board shows them, kept up to date from the hub's messages, and the
//! views the page renders. Transcript rows are not kept: the board doesn't show them.

use std::collections::{BTreeMap, BTreeSet};

use claude_hub::protocol::{Agent, Event, ServerMsg, SessionInfo};
use serde::Serialize;

/// How many finished agents a session keeps on show, besides the running ones.
const FINISHED_SHOWN: usize = 3;

#[derive(Debug, Clone)]
struct Session {
    info: SessionInfo,
    agents: BTreeMap<String, Agent>,
    /// Busy flags of agents (not the main conversation) from `Turn` events.
    agent_busy: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default)]
pub struct HubBoard {
    sessions: BTreeMap<String, Session>,
}

impl HubBoard {
    /// Applies a message from the hub; returns whether anything the board shows changed.
    pub fn apply(&mut self, msg: &ServerMsg) -> bool {
        match msg {
            ServerMsg::Snapshot { sessions, .. } => {
                self.sessions = sessions
                    .iter()
                    .map(|s| {
                        let session = Session {
                            info: s.info.clone(),
                            agents: s
                                .agents
                                .iter()
                                .map(|a| (a.info.id.clone(), a.clone()))
                                .collect(),
                            agent_busy: BTreeMap::new(),
                        };
                        (s.info.session_id.clone(), session)
                    })
                    .collect();
                true
            }
            ServerMsg::Event { event, .. } => self.apply_event(event),
            _ => false,
        }
    }

    fn apply_event(&mut self, event: &Event) -> bool {
        match event {
            Event::SessionUpdated(info) => {
                self.sessions
                    .entry(info.session_id.clone())
                    .and_modify(|s| s.info = info.clone())
                    .or_insert_with(|| Session {
                        info: info.clone(),
                        agents: BTreeMap::new(),
                        agent_busy: BTreeMap::new(),
                    });
                true
            }
            Event::SessionRemoved { session_id } => self.sessions.remove(session_id).is_some(),
            Event::AgentUpdated { session_id, agent } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    if agent.ended_ms.is_some() {
                        s.agent_busy.remove(&agent.info.id);
                    }
                    s.agents.insert(agent.info.id.clone(), agent.clone());
                    true
                }
                None => false,
            },
            Event::Turn {
                session_id,
                agent_id,
                busy,
                ..
            } => match self.sessions.get_mut(session_id) {
                Some(s) => match agent_id {
                    Some(id) => s.agent_busy.insert(id.clone(), *busy) != Some(*busy),
                    None => std::mem::replace(&mut s.info.busy, *busy) != *busy,
                },
                None => false,
            },
            _ => false,
        }
    }

    pub fn views(&self, hub: &HubKey<'_>) -> Vec<SessionView> {
        self.sessions.values().map(|s| s.view(hub)).collect()
    }
}

/// What a session's view needs to know about its hub.
pub struct HubKey<'a> {
    pub hub_id: &'a str,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionView {
    pub hub_id: String,
    pub session_id: String,
    pub machine: String,
    pub project: String,
    pub branch: Option<String>,
    pub name: Option<String>,
    /// The session talks to its hub and hasn't ended.
    pub connected: bool,
    pub busy: bool,
    pub ended: bool,
    /// The app is connected to the session's hub, so what it shows is current.
    pub live: bool,
    pub first_seen_ms: u64,
    /// When it ended or was last heard from, for ordering the ones no longer running.
    pub last_ms: u64,
    pub agents: Vec<AgentView>,
    /// Finished agents not on show.
    pub finished_hidden: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentView {
    pub id: String,
    pub agent_type: String,
    pub description: String,
    pub running: bool,
    pub busy: bool,
    /// The final status (`completed`, `failed`, `killed`) or the report's, once it ended.
    pub status: String,
    pub children: Vec<AgentView>,
}

impl Session {
    fn view(&self, hub: &HubKey<'_>) -> SessionView {
        let info = &self.info;
        let (agents, finished_hidden) = self.agent_tree();
        SessionView {
            hub_id: hub.hub_id.to_string(),
            session_id: info.session_id.clone(),
            machine: info.machine.clone(),
            project: project_name(info.repo_root.as_deref(), &info.cwd),
            branch: info.branch.clone(),
            name: info.name.clone(),
            connected: info.connected && info.ended.is_none(),
            busy: info.busy && info.ended.is_none(),
            ended: info.ended.is_some(),
            live: hub.connected,
            first_seen_ms: info.first_seen_ms,
            last_ms: info
                .ended
                .as_ref()
                .map_or(info.last_hello_ms, |e| e.at_ms.max(info.last_hello_ms)),
            agents,
            finished_hidden,
        }
    }

    /// Running agents and the last few finished, each under its parent when the parent is on
    /// show too. An agent whose parent isn't known or shown sits at the top.
    fn agent_tree(&self) -> (Vec<AgentView>, usize) {
        let mut finished: Vec<&Agent> = self
            .agents
            .values()
            .filter(|a| a.ended_ms.is_some())
            .collect();
        finished.sort_by_key(|a| std::cmp::Reverse(a.ended_ms));
        let hidden = finished.len().saturating_sub(FINISHED_SHOWN);
        let mut shown: Vec<&Agent> = self
            .agents
            .values()
            .filter(|a| a.ended_ms.is_none())
            .chain(finished.into_iter().take(FINISHED_SHOWN))
            .collect();
        shown.sort_by_key(|a| (a.info.started_ms.unwrap_or(a.first_seen_ms), &a.info.id));

        let ids: Vec<&str> = shown.iter().map(|a| a.info.id.as_str()).collect();
        let parent_of = |a: &Agent| {
            a.info
                .parent_id
                .as_deref()
                .filter(|p| *p != a.info.id && ids.contains(p))
                .map(str::to_string)
        };
        let mut children: BTreeMap<String, Vec<&Agent>> = BTreeMap::new();
        let mut roots = Vec::new();
        for a in &shown {
            match parent_of(a) {
                Some(p) => children.entry(p).or_default().push(a),
                None => roots.push(*a),
            }
        }
        let mut seen = BTreeSet::new();
        let mut tree: Vec<AgentView> = roots
            .into_iter()
            .map(|a| self.agent_view(a, &children, &mut seen))
            .collect();
        // Agents whose parents form a cycle are reached from no root; they go at the top.
        for a in &shown {
            if !seen.contains(a.info.id.as_str()) {
                tree.push(self.agent_view(a, &children, &mut seen));
            }
        }
        (tree, hidden)
    }

    fn agent_view<'a>(
        &self,
        agent: &'a Agent,
        children: &BTreeMap<String, Vec<&'a Agent>>,
        seen: &mut BTreeSet<&'a str>,
    ) -> AgentView {
        let info = &agent.info;
        seen.insert(info.id.as_str());
        let running = agent.ended_ms.is_none();
        let mut kids = Vec::new();
        for child in children.get(&info.id).into_iter().flatten() {
            if !seen.contains(child.info.id.as_str()) {
                kids.push(self.agent_view(child, children, seen));
            }
        }
        AgentView {
            id: info.id.clone(),
            agent_type: info.agent_type.clone(),
            description: info.description.clone(),
            running,
            busy: running && self.agent_busy.get(&info.id).copied().unwrap_or(false),
            status: if running {
                info.status.clone()
            } else {
                agent
                    .report_status
                    .clone()
                    .unwrap_or_else(|| info.status.clone())
            },
            children: kids,
        }
    }
}

/// The repository's folder name, or the working directory's. A Claude Code worktree
/// (`<repo>/.claude/worktrees/<name>`) counts as its repository.
pub fn project_name(repo_root: Option<&str>, cwd: &str) -> String {
    let path = repo_root.filter(|r| !r.is_empty()).unwrap_or(cwd);
    let path = path
        .split_once("/.claude/worktrees/")
        .map_or(path, |(repo, _)| repo);
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if name.is_empty() {
        path.to_string()
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_hub::protocol::{AgentInfo, Ended, HubInfo, SessionState};

    fn info(id: &str) -> SessionInfo {
        SessionInfo {
            session_id: id.into(),
            machine: "jupiter".into(),
            cwd: "/home/u/repos/claude/crates".into(),
            repo_root: Some("/home/u/repos/claude".into()),
            repo_remote: None,
            branch: Some("main".into()),
            tmux_pane: None,
            tmux: None,
            name: Some("Fix the board".into()),
            model: None,
            agent_type: None,
            first_seen_ms: 10,
            last_hello_ms: 20,
            hellos: 1,
            connected: true,
            busy: false,
            ended: None,
        }
    }

    fn agent(id: &str, parent: Option<&str>, started: u64, ended: Option<u64>) -> Agent {
        Agent {
            info: AgentInfo {
                id: id.into(),
                parent_id: parent.map(str::to_string),
                agent_type: "Explore".into(),
                description: format!("agent {id}"),
                name: None,
                status: if ended.is_some() {
                    "completed".into()
                } else {
                    "running".into()
                },
                label: None,
                model: None,
                started_ms: Some(started),
            },
            first_seen_ms: started,
            ended_ms: ended,
            report_status: None,
        }
    }

    fn snapshot(sessions: Vec<SessionState>) -> ServerMsg {
        ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "jupiter".into(),
                hub_id: "h".into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "0".into(),
            },
            seq: 1,
            sessions,
        }
    }

    fn event(event: Event) -> ServerMsg {
        ServerMsg::Event { seq: 2, event }
    }

    const HUB: HubKey<'static> = HubKey {
        hub_id: "h",
        connected: true,
    };

    #[test]
    fn project_names() {
        assert_eq!(project_name(Some("/home/u/repos/claude"), "/x"), "claude");
        assert_eq!(
            project_name(Some("/home/u/repos/claude/.claude/worktrees/agent-1"), "/x"),
            "claude"
        );
        assert_eq!(project_name(None, "/home/u/notes/"), "notes");
        assert_eq!(project_name(Some(""), "/home/u/notes"), "notes");
        assert_eq!(project_name(None, "/"), "/");
    }

    #[test]
    fn snapshot_then_events() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: vec![agent("a1", None, 30, None)],
            rows: Vec::new(),
            questions: Vec::new(),
        };
        assert!(board.apply(&snapshot(vec![state])));
        let v = &board.views(&HUB)[0];
        assert_eq!(v.project, "claude");
        assert_eq!(v.branch.as_deref(), Some("main"));
        assert!(v.connected && !v.busy && v.live);
        assert_eq!(v.agents.len(), 1);
        assert!(v.agents[0].running);

        assert!(board.apply(&event(Event::Turn {
            session_id: "s1".into(),
            agent_id: None,
            busy: true,
            reason: None,
        })));
        assert!(board.views(&HUB)[0].busy);
        // The same state again changes nothing.
        assert!(!board.apply(&event(Event::Turn {
            session_id: "s1".into(),
            agent_id: None,
            busy: true,
            reason: None,
        })));

        assert!(board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: agent("a1", None, 30, Some(40)),
        })));
        let a = &board.views(&HUB)[0].agents[0];
        assert!(!a.running);
        assert_eq!(a.status, "completed");

        let mut ended = info("s1");
        ended.connected = false;
        ended.ended = Some(Ended {
            reason: Some("exit".into()),
            at_ms: 50,
        });
        assert!(board.apply(&event(Event::SessionUpdated(ended))));
        let v = &board.views(&HUB)[0];
        assert!(v.ended && !v.connected);
        assert_eq!(v.last_ms, 50);

        assert!(board.apply(&event(Event::SessionRemoved {
            session_id: "s1".into()
        })));
        assert!(board.views(&HUB).is_empty());
    }

    #[test]
    fn rows_and_unknown_sessions_change_nothing() {
        let mut board = HubBoard::default();
        board.apply(&snapshot(vec![]));
        assert!(!board.apply(&event(Event::AgentUpdated {
            session_id: "nope".into(),
            agent: agent("a1", None, 1, None),
        })));
        assert!(!board.apply(&event(Event::Gap {
            session_id: "nope".into(),
            dropped: 3,
        })));
        assert!(!board.apply(&ServerMsg::Resumed {
            from_seq: 1,
            seq: 1
        }));
    }

    #[test]
    fn agents_nest_under_their_parent_and_old_ones_fold() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: vec![
                agent("p", None, 10, None),
                agent("c1", Some("p"), 11, None),
                agent("c2", Some("p"), 12, Some(20)),
                agent("orphan", Some("gone"), 13, None),
                agent("old1", None, 1, Some(2)),
                agent("old2", None, 1, Some(3)),
                agent("old3", None, 1, Some(4)),
            ],
            rows: Vec::new(),
            questions: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        // Shown: the running p, c1, orphan and the last three finished (c2, old3, old2).
        assert_eq!(v.finished_hidden, 1);
        let top: Vec<&str> = v.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(top, ["old2", "old3", "p", "orphan"]);
        let p = v.agents.iter().find(|a| a.id == "p").unwrap();
        let kids: Vec<&str> = p.children.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(kids, ["c1", "c2"]);

        board.apply(&event(Event::Turn {
            session_id: "s1".into(),
            agent_id: Some("c1".into()),
            busy: true,
            reason: None,
        }));
        let v = &board.views(&HUB)[0];
        let p = v.agents.iter().find(|a| a.id == "p").unwrap();
        assert!(p.children[0].busy);
    }

    #[test]
    fn a_parent_cycle_doesnt_hang() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: vec![
                agent("a", Some("b"), 1, None),
                agent("b", Some("a"), 2, None),
            ],
            rows: Vec::new(),
            questions: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        // Both have a parent on show, so neither is a root; they still show, once each.
        let v = &board.views(&HUB)[0];
        assert_eq!(v.agents.len(), 1);
        assert_eq!(v.agents[0].id, "a");
        assert_eq!(v.agents[0].children[0].id, "b");
        assert!(v.agents[0].children[0].children.is_empty());
    }
}
