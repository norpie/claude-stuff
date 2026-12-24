//! Every paired hub's sessions, kept up to date from the hubs' messages, and the rows the screen shows.

use std::collections::{BTreeMap, BTreeSet};

use claude_hub::client::Update;
use claude_hub::protocol::{Agent, Event, ServerMsg, SessionInfo};
use claude_transcript::orchestrator;
use claude_transcript::order::by_activity;

/// Where a hub's connection stands.
#[derive(Debug, Clone, PartialEq)]
pub enum HubStatus {
    Connecting,
    Connected {
        address: String,
    },
    /// `since_ms` is the first failure of this outage; `error` the latest.
    Down {
        since_ms: u64,
        error: String,
    },
    Refused {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct Session {
    info: SessionInfo,
    agents: BTreeMap<String, Agent>,
    /// Running agents with a turn going.
    agent_busy: BTreeSet<String>,
    open_questions: BTreeSet<String>,
}

impl Session {
    fn new(info: SessionInfo) -> Session {
        Session {
            info,
            agents: BTreeMap::new(),
            agent_busy: BTreeSet::new(),
            open_questions: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hub {
    pub machine: String,
    pub status: HubStatus,
    features: Vec<String>,
    sessions: BTreeMap<String, Session>,
}

/// What a session is doing, most telling first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The hub isn't connected, so this may be out of date.
    Stale,
    Ended,
    /// The session's own connection to the hub is gone.
    Away,
    /// An open question waits for the user.
    Waiting,
    Busy,
    /// The session's own turn is idle but an agent is running.
    Agents,
    /// The session's turn and agents are idle but a background task is still running.
    Tasks,
    Idle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    pub agent_id: String,
    pub agent_type: String,
    pub description: String,
    pub busy: bool,
    /// Ended but for being resumed.
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    pub hub_id: String,
    pub session_id: String,
    pub project: String,
    pub branch: Option<String>,
    pub machine: String,
    pub name: Option<String>,
    pub state: State,
    pub stale: bool,
    pub agents: Vec<AgentRow>,
    /// Open questions.
    pub questions: usize,
    /// When it ended, else its last hello.
    pub last_ms: u64,
    pub ended: bool,
    /// Not ended, but its own connection to the hub is gone.
    pub away: bool,
}

impl SessionRow {
    /// What the session list calls it: its name, else its branch, else the session id's first
    /// eight characters.
    pub fn label(&self) -> String {
        self.name
            .clone()
            .filter(|n| !n.is_empty())
            .or_else(|| self.branch.clone().filter(|b| !b.is_empty()))
            .unwrap_or_else(|| self.session_id.chars().take(8).collect())
    }
}

/// A hub that offers an orchestrator, and its row's session.
#[derive(Debug, Clone, PartialEq)]
pub struct OrchestratorRow {
    pub hub_id: String,
    pub machine: String,
    /// The hub is connected.
    pub connected: bool,
    /// None when no orchestrator runs.
    pub session: Option<SessionRow>,
}

/// The sessions of one project, in the order `Board::rows` gives them.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub project: String,
    pub rows: Vec<SessionRow>,
}

/// `rows` in one group per project, each at its project's first appearance, with the project's
/// later rows gathered into it even when they aren't adjacent.
pub fn group_rows(rows: Vec<SessionRow>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for row in rows {
        match groups.iter_mut().find(|g| g.project == row.project) {
            Some(g) => g.rows.push(row),
            None => groups.push(Group {
                project: row.project.clone(),
                rows: vec![row],
            }),
        }
    }
    groups
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    hubs: BTreeMap<String, Hub>,
}

impl Board {
    /// Lists a hub as connecting, under the machine name saved with its credentials. A hub
    /// already listed is left as it is.
    pub fn add_hub(&mut self, hub_id: &str, machine: &str) {
        self.hubs.entry(hub_id.to_string()).or_insert_with(|| Hub {
            machine: machine.to_string(),
            status: HubStatus::Connecting,
            features: Vec::new(),
            sessions: BTreeMap::new(),
        });
    }

    /// Drops a hub and its sessions.
    pub fn remove_hub(&mut self, hub_id: &str) {
        self.hubs.remove(hub_id);
    }

    pub fn hubs(&self) -> impl Iterator<Item = (&str, &Hub)> {
        self.hubs.iter().map(|(id, hub)| (id.as_str(), hub))
    }

    pub fn apply(&mut self, hub_id: &str, update: &Update, now_ms: u64) {
        let hub = self.hubs.entry(hub_id.to_string()).or_insert_with(|| Hub {
            machine: String::new(),
            status: HubStatus::Connecting,
            features: Vec::new(),
            sessions: BTreeMap::new(),
        });
        match update {
            Update::Connected { address } => {
                hub.status = HubStatus::Connected {
                    address: address.clone(),
                };
            }
            Update::Disconnected { error, .. } => {
                let since_ms = match &hub.status {
                    HubStatus::Down { since_ms, .. } => *since_ms,
                    _ => now_ms,
                };
                hub.status = HubStatus::Down {
                    since_ms,
                    error: error.clone(),
                };
            }
            Update::Refused { reason } => {
                hub.status = HubStatus::Refused {
                    reason: reason.clone(),
                };
            }
            Update::Message(msg) => hub.message(msg),
        }
    }

    /// Sessions that are neither ended nor away, in two tiers: those of connected hubs, then
    /// those of the others. Within a tier, those with a turn running (or waiting on a question,
    /// or with a running agent) come first, then the rest by last activity, newest first; a
    /// project's sessions follow its first one. Ties keep the hub and session id order.
    pub fn rows(&self) -> Vec<SessionRow> {
        let mut live: Vec<(u64, SessionRow)> = Vec::new();
        let mut stale: Vec<(u64, SessionRow)> = Vec::new();
        for (hub_id, hub) in &self.hubs {
            let connected = matches!(hub.status, HubStatus::Connected { .. });
            for (session_id, s) in hub.listed() {
                let row = session_row(hub_id, session_id, s, connected);
                if row.ended || row.away {
                    continue;
                }
                let tier = if connected { &mut live } else { &mut stale };
                tier.push((s.info.active_ms.unwrap_or(s.info.last_hello_ms), row));
            }
        }
        let mut rows = Vec::new();
        for tier in [live, stale] {
            rows.extend(
                by_activity(
                    tier,
                    |(_, row)| row.project.as_str(),
                    |(_, row)| {
                        matches!(
                            row.state,
                            State::Busy | State::Waiting | State::Agents | State::Tasks
                        )
                    },
                    |(active, _)| *active,
                )
                .into_iter()
                .map(|(_, row)| row),
            );
        }
        rows
    }

    /// A row for each hub that offers an orchestrator, by machine.
    pub fn orchestrators(&self) -> Vec<OrchestratorRow> {
        let mut rows: Vec<OrchestratorRow> = self
            .hubs
            .iter()
            .filter(|(_, hub)| orchestrator::offered(&hub.features))
            .map(|(hub_id, hub)| {
                let connected = matches!(hub.status, HubStatus::Connected { .. });
                let session = hub
                    .orchestrator()
                    .map(|id| session_row(hub_id, id, &hub.sessions[id], connected));
                OrchestratorRow {
                    hub_id: hub_id.clone(),
                    machine: hub.machine.clone(),
                    connected,
                    session,
                }
            })
            .collect();
        rows.sort_by(|a, b| (&a.machine, &a.hub_id).cmp(&(&b.machine, &b.hub_id)));
        rows
    }

    /// The sessions to step through and pick from: the running orchestrators, named as such,
    /// then the list's sessions by project.
    pub fn switchable(&self) -> Vec<SessionRow> {
        let mut rows: Vec<SessionRow> = self
            .orchestrators()
            .into_iter()
            .filter_map(|o| o.session)
            .map(|row| SessionRow {
                name: Some("Orchestrator".to_string()),
                ..row
            })
            .collect();
        rows.extend(self.groups().into_iter().flat_map(|g| g.rows));
        rows
    }

    /// The ended and away sessions, the most recent first.
    pub fn gone(&self) -> Vec<SessionRow> {
        let mut rows: Vec<SessionRow> = Vec::new();
        for (hub_id, hub) in &self.hubs {
            let connected = matches!(hub.status, HubStatus::Connected { .. });
            for (session_id, s) in hub.listed() {
                let row = session_row(hub_id, session_id, s, connected);
                if row.ended || row.away {
                    rows.push(row);
                }
            }
        }
        rows.sort_by_key(|r| std::cmp::Reverse(r.last_ms));
        rows
    }

    /// Sessions that haven't ended, grouped by project.
    pub fn groups(&self) -> Vec<Group> {
        group_rows(self.rows())
    }

    /// How many hubs are paired.
    pub fn hub_count(&self) -> usize {
        self.hubs.len()
    }

    /// Sessions the hubs still list that have ended.
    pub fn ended_count(&self) -> usize {
        self.hubs
            .values()
            .flat_map(Hub::listed)
            .filter(|(_, s)| s.info.ended.is_some())
            .count()
    }
}

impl Hub {
    /// The orchestrator row's session, on a hub that offers one.
    fn orchestrator(&self) -> Option<&str> {
        if !orchestrator::offered(&self.features) {
            return None;
        }
        orchestrator::running(self.sessions.values().map(|s| &s.info))
            .map(|info| info.session_id.as_str())
    }

    /// The sessions of the ordinary list, the ended and away ones included.
    fn listed(&self) -> impl Iterator<Item = (&String, &Session)> {
        let offered = orchestrator::offered(&self.features);
        let row = self.orchestrator();
        self.sessions
            .iter()
            .filter(move |(_, s)| !offered || !orchestrator::off_the_list(&s.info, row))
    }

    fn message(&mut self, msg: &ServerMsg) {
        match msg {
            ServerMsg::Welcome { hub, .. } => {
                self.machine = hub.machine.clone();
                self.features = hub.features.clone();
            }
            ServerMsg::Snapshot { hub, sessions, .. } => {
                self.machine = hub.machine.clone();
                self.features = hub.features.clone();
                self.sessions = sessions
                    .iter()
                    .map(|state| {
                        let mut s = Session::new(state.info.clone());
                        s.agents = state
                            .agents
                            .iter()
                            .map(|a| (a.info.id.clone(), a.clone()))
                            .collect();
                        s.agent_busy = state
                            .agents
                            .iter()
                            .filter(|a| a.busy && !finished(a))
                            .map(|a| a.info.id.clone())
                            .collect();
                        s.open_questions = state
                            .questions
                            .iter()
                            .map(|q| q.question_id.clone())
                            .collect();
                        (state.info.session_id.clone(), s)
                    })
                    .collect();
            }
            ServerMsg::Event { event, .. } => self.event(event),
            _ => {}
        }
    }

    fn event(&mut self, event: &Event) {
        match event {
            Event::SessionUpdated(info) => {
                self.sessions
                    .entry(info.session_id.clone())
                    .and_modify(|s| {
                        let kept = s.info.active_ms;
                        s.info = info.clone();
                        s.info.active_ms = s.info.active_ms.or(kept);
                    })
                    .or_insert_with(|| Session::new(info.clone()));
            }
            Event::SessionRemoved { session_id } => {
                self.sessions.remove(session_id);
            }
            Event::AgentUpdated { session_id, agent } => {
                if let Some(s) = self.sessions.get_mut(session_id) {
                    if finished(agent) {
                        s.agent_busy.remove(&agent.info.id);
                    } else if agent.busy {
                        s.agent_busy.insert(agent.info.id.clone());
                    }
                    s.agents.insert(agent.info.id.clone(), agent.clone());
                }
            }
            Event::Turn {
                session_id,
                agent_id,
                busy,
                at_ms,
                ..
            } => {
                if let Some(s) = self.sessions.get_mut(session_id) {
                    s.info.active_ms = at_ms.or(s.info.active_ms);
                    match agent_id {
                        Some(id) if *busy => {
                            s.agent_busy.insert(id.clone());
                        }
                        Some(id) => {
                            s.agent_busy.remove(id);
                        }
                        None => s.info.busy = *busy,
                    }
                }
            }
            Event::QuestionOpened(q) => {
                if let Some(s) = self.sessions.get_mut(&q.session_id) {
                    s.open_questions.insert(q.question_id.clone());
                }
            }
            Event::QuestionClosed {
                session_id,
                question_id,
                ..
            } => {
                if let Some(s) = self.sessions.get_mut(session_id) {
                    s.open_questions.remove(question_id);
                }
            }
            _ => {}
        }
    }
}

fn session_row(hub_id: &str, session_id: &str, s: &Session, connected: bool) -> SessionRow {
    let mut agents: Vec<&Agent> = s.agents.values().filter(|a| !finished(a)).collect();
    agents.sort_by_key(|a| (a.info.started_ms.unwrap_or(a.first_seen_ms), &a.info.id));
    agents.sort_by_key(|a| !s.agent_busy.contains(&a.info.id));
    SessionRow {
        hub_id: hub_id.to_string(),
        session_id: session_id.to_string(),
        project: project_name(s.info.repo_root.as_deref(), &s.info.cwd),
        branch: s.info.branch.clone(),
        machine: s.info.machine.clone(),
        name: s.info.name.clone(),
        state: state_of(
            &s.info,
            !s.open_questions.is_empty(),
            !s.agent_busy.is_empty(),
            connected,
        ),
        stale: !connected,
        agents: agents
            .into_iter()
            .map(|a| AgentRow {
                agent_id: a.info.id.clone(),
                agent_type: a.info.agent_type.clone(),
                description: a.info.description.clone(),
                busy: s.agent_busy.contains(&a.info.id),
                waiting: a.info.status == "waiting",
            })
            .collect(),
        questions: s.open_questions.len(),
        last_ms: s
            .info
            .ended
            .as_ref()
            .map_or(s.info.last_hello_ms, |e| e.at_ms),
        ended: s.info.ended.is_some(),
        away: s.info.ended.is_none() && !s.info.connected,
    }
}

/// An agent that has ended, unless it is only waiting to be resumed.
pub(crate) fn finished(agent: &Agent) -> bool {
    agent.ended_ms.is_some() && agent.info.status != "waiting"
}

/// A finished agent that didn't complete. Its report's status, from the mod's own event, can come
/// while the agent's listed status still says `running`, so either saying `completed` is enough.
pub(crate) fn failed(agent: &Agent) -> bool {
    finished(agent)
        && agent.info.status != "completed"
        && agent.report_status.as_deref() != Some("completed")
}

/// What a session is doing: `waiting` has an open question, `agents_busy` a running agent while
/// the session's own turn is idle.
pub(crate) fn state_of(
    info: &SessionInfo,
    waiting: bool,
    agents_busy: bool,
    hub_connected: bool,
) -> State {
    if !hub_connected {
        State::Stale
    } else if info.ended.is_some() {
        State::Ended
    } else if !info.connected {
        State::Away
    } else if waiting {
        State::Waiting
    } else if info.busy {
        State::Busy
    } else if agents_busy {
        State::Agents
    } else if !info.tasks.is_empty() {
        State::Tasks
    } else {
        State::Idle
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
    use std::time::Duration;

    use claude_hub::protocol::{
        AgentInfo, Ended, HubInfo, OpenQuestion, QuestionOutcome, SessionRole, SessionState,
    };

    use super::*;

    const HUB: &str = "hub1";

    fn info(id: &str) -> SessionInfo {
        SessionInfo {
            backend: "claude".into(),
            capabilities: Default::default(),
            limits: Vec::new(),
            role: None,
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
            context: None,
            cleared_from: None,
            effort: None,
            controls: None,
            spend: None,
            active_ms: None,
            tasks: Vec::new(),
            crons: Vec::new(),
            project: None,
        }
    }

    fn agent(id: &str, started: u64, ended: Option<u64>) -> Agent {
        Agent {
            info: AgentInfo {
                id: id.into(),
                parent_id: None,
                agent_type: "Explore".into(),
                description: format!("agent {id}"),
                name: None,
                status: if ended.is_some() {
                    "completed"
                } else {
                    "running"
                }
                .into(),
                label: None,
                model: None,
                started_ms: Some(started),
                context: None,
                usage: None,
                cwd: None,
            },
            first_seen_ms: started,
            ended_ms: ended,
            report_status: None,
            busy: false,
            spend: None,
        }
    }

    fn question(session: &str, id: &str) -> OpenQuestion {
        OpenQuestion {
            session_id: session.into(),
            question_id: id.into(),
            agent_id: None,
            questions: Vec::new(),
            asked_ms: 1,
        }
    }

    fn state(info: SessionInfo) -> SessionState {
        SessionState {
            info,
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        }
    }

    fn hub_info(machine: &str) -> HubInfo {
        HubInfo {
            machine: machine.into(),
            hub_id: HUB.into(),
            run_id: "r".into(),
            started_ms: 0,
            version: "0".into(),
            features: Vec::new(),
        }
    }

    fn snapshot(sessions: Vec<SessionState>) -> Update {
        Update::Message(ServerMsg::Snapshot {
            hub: hub_info("jupiter"),
            seq: 1,
            sessions,
            notifications: Vec::new(),
        })
    }

    fn event(event: Event) -> Update {
        Update::Message(ServerMsg::Event { seq: 2, event })
    }

    fn connected() -> Update {
        Update::Connected {
            address: "10.0.0.1:1".into(),
        }
    }

    fn down(error: &str) -> Update {
        Update::Disconnected {
            error: error.into(),
            retry_in: Duration::from_secs(1),
        }
    }

    fn live(sessions: Vec<SessionState>) -> Board {
        let mut board = Board::default();
        board.apply(HUB, &connected(), 0);
        board.apply(HUB, &snapshot(sessions), 0);
        board
    }

    fn states(board: &Board) -> Vec<State> {
        board.rows().iter().map(|r| r.state).collect()
    }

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
    fn snapshot_fills_rows() {
        let mut with_agents = state(info("s1"));
        let mut busy = agent("a1", 30, None);
        busy.busy = true;
        with_agents.agents = vec![busy, agent("a2", 20, None), agent("a3", 10, Some(15))];
        with_agents.questions = vec![question("s1", "q1")];
        let board = live(vec![with_agents]);
        let rows = board.rows();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.project, "claude");
        assert_eq!(row.branch.as_deref(), Some("main"));
        assert_eq!(row.machine, "jupiter");
        assert_eq!(row.state, State::Waiting);
        assert!(!row.stale);
        let agents: Vec<_> = row.agents.iter().map(|a| (&*a.agent_id, a.busy)).collect();
        assert_eq!(agents, [("a1", true), ("a2", false)]);
    }

    #[test]
    fn snapshot_replaces_old_sessions() {
        let mut board = live(vec![state(info("old"))]);
        board.apply(HUB, &snapshot(vec![state(info("new"))]), 5);
        let ids: Vec<_> = board.rows().into_iter().map(|r| r.session_id).collect();
        assert_eq!(ids, ["new"]);
    }

    #[test]
    fn machine_from_welcome_and_snapshot() {
        let mut board = Board::default();
        board.add_hub(HUB, "saved");
        assert_eq!(board.hubs().next().unwrap().1.machine, "saved");
        board.apply(
            HUB,
            &Update::Message(ServerMsg::Welcome {
                device_id: "d".into(),
                token: "t".into(),
                hub: hub_info("mars"),
                addresses: Vec::new(),
            }),
            0,
        );
        assert_eq!(board.hubs().next().unwrap().1.machine, "mars");
        board.apply(HUB, &snapshot(Vec::new()), 0);
        assert_eq!(board.hubs().next().unwrap().1.machine, "jupiter");
    }

    #[test]
    fn session_updated_and_removed() {
        let mut board = live(vec![state(info("s1"))]);
        let mut renamed = info("s1");
        renamed.name = Some("Other".into());
        board.apply(HUB, &event(Event::SessionUpdated(renamed)), 1);
        let mut second = info("s2");
        second.first_seen_ms = 11;
        board.apply(HUB, &event(Event::SessionUpdated(second)), 1);
        let names: Vec<_> = board.rows().into_iter().map(|r| r.name).collect();
        assert_eq!(names, [Some("Other".into()), Some("Fix the board".into())]);
        board.apply(
            HUB,
            &event(Event::SessionRemoved {
                session_id: "s1".into(),
            }),
            1,
        );
        assert_eq!(board.rows().len(), 1);
    }

    #[test]
    fn ended_sessions_are_counted_not_listed() {
        let mut gone = info("s2");
        gone.ended = Some(Ended {
            reason: None,
            at_ms: 50,
        });
        let board = live(vec![state(info("s1")), state(gone)]);
        assert_eq!(board.rows().len(), 1);
        assert_eq!(board.ended_count(), 1);
    }

    fn offering(sessions: Vec<SessionState>) -> Update {
        let mut hub = hub_info("jupiter");
        hub.features = vec!["orchestrator".into()];
        Update::Message(ServerMsg::Snapshot {
            hub,
            seq: 1,
            sessions,
            notifications: Vec::new(),
        })
    }

    fn orchestrator_info(id: &str, first_seen_ms: u64) -> SessionInfo {
        SessionInfo {
            role: Some(SessionRole::Orchestrator),
            first_seen_ms,
            ..info(id)
        }
    }

    fn marked_board(features: fn(Vec<SessionState>) -> Update) -> Board {
        let mut ended = orchestrator_info("old", 1);
        ended.ended = Some(Ended {
            reason: None,
            at_ms: 50,
        });
        let mut away = orchestrator_info("away", 2);
        away.connected = false;
        let mut board = Board::default();
        board.apply(HUB, &connected(), 0);
        let sessions = [
            ended,
            away,
            orchestrator_info("orch", 3),
            orchestrator_info("second", 4),
            info("plain"),
        ];
        board.apply(HUB, &features(sessions.map(state).to_vec()), 0);
        board
    }

    fn row_ids(rows: &[SessionRow]) -> Vec<&str> {
        let mut ids: Vec<&str> = rows.iter().map(|r| r.session_id.as_str()).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn the_orchestrator_is_kept_out_of_the_list_and_its_counts() {
        let board = marked_board(offering);
        let rows = board.orchestrators();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].machine.as_str(), rows[0].connected),
            ("jupiter", true)
        );
        assert_eq!(rows[0].session.as_ref().unwrap().session_id, "orch");
        assert_eq!(row_ids(&board.rows()), ["plain", "second"]);
        assert!(board.gone().is_empty());
        assert_eq!(board.ended_count(), 0);
        let switchable = board.switchable();
        assert_eq!(switchable[0].session_id, "orch");
        assert_eq!(switchable[0].label(), "Orchestrator");
        assert_eq!(switchable.len(), 3);
    }

    #[test]
    fn a_hub_without_the_feature_has_no_row_and_lists_a_marked_session_as_usual() {
        let board = marked_board(snapshot);
        assert!(board.orchestrators().is_empty());
        assert_eq!(row_ids(&board.rows()), ["orch", "plain", "second"]);
        assert_eq!(row_ids(&board.gone()), ["away", "old"]);
        assert_eq!(board.ended_count(), 1);
    }

    #[test]
    fn agent_events() {
        let mut board = live(vec![state(info("s1"))]);
        let updated = |a: Agent| {
            event(Event::AgentUpdated {
                session_id: "s1".into(),
                agent: a,
            })
        };
        board.apply(HUB, &updated(agent("a1", 30, None)), 1);
        assert_eq!(board.rows()[0].agents.len(), 1);
        assert!(!board.rows()[0].agents[0].busy);

        let mut busy = agent("a1", 30, None);
        busy.busy = true;
        board.apply(HUB, &updated(busy), 1);
        assert!(board.rows()[0].agents[0].busy);

        board.apply(HUB, &updated(agent("a1", 30, Some(40))), 1);
        assert!(board.rows()[0].agents.is_empty());
    }

    #[test]
    fn waiting_agent_stays_listed() {
        let mut board = live(vec![state(info("s1"))]);
        let mut waiting = agent("a1", 30, Some(40));
        waiting.info.status = "waiting".into();
        board.apply(
            HUB,
            &event(Event::AgentUpdated {
                session_id: "s1".into(),
                agent: waiting,
            }),
            1,
        );
        assert_eq!(board.rows()[0].agents.len(), 1);
    }

    #[test]
    fn turn_events() {
        let mut board = live(vec![state(info("s1"))]);
        let turn = |agent_id: Option<&str>, busy| {
            event(Event::Turn {
                session_id: "s1".into(),
                agent_id: agent_id.map(str::to_string),
                busy,
                reason: None,
                at_ms: None,
            })
        };
        board.apply(HUB, &turn(None, true), 1);
        assert_eq!(states(&board), [State::Busy]);
        board.apply(HUB, &turn(None, false), 1);
        assert_eq!(states(&board), [State::Idle]);

        board.apply(
            HUB,
            &event(Event::AgentUpdated {
                session_id: "s1".into(),
                agent: agent("a1", 30, None),
            }),
            1,
        );
        board.apply(HUB, &turn(Some("a1"), true), 1);
        assert_eq!(states(&board), [State::Agents]);
        board.apply(HUB, &turn(None, true), 1);
        assert_eq!(states(&board), [State::Busy]);
        board.apply(HUB, &turn(None, false), 1);
        assert_eq!(states(&board), [State::Agents]);
        assert!(board.rows()[0].agents[0].busy);
        board.apply(HUB, &turn(Some("a1"), false), 1);
        assert_eq!(states(&board), [State::Idle]);
    }

    fn a_task() -> claude_hub::protocol::BackgroundTask {
        claude_hub::protocol::BackgroundTask {
            id: "b1".into(),
            kind: "shell".into(),
            description: "sleep".into(),
            command: None,
            started_ms: None,
        }
    }

    #[test]
    fn tasks_rank_after_busy_waiting_and_agents_and_before_idle() {
        let state_with = |f: &dyn Fn(&mut SessionInfo)| {
            let mut i = info("s1");
            i.tasks = vec![a_task()];
            f(&mut i);
            state_of(&i, false, false, true)
        };
        assert_eq!(state_with(&|_| {}), State::Tasks);
        assert_eq!(state_with(&|i| i.busy = true), State::Busy);
        assert_eq!(state_of(&info("s1"), false, false, true), State::Idle);
        let mut i = info("s1");
        i.tasks = vec![a_task()];
        assert_eq!(state_of(&i, true, false, true), State::Waiting);
        assert_eq!(state_of(&i, false, true, true), State::Agents);
        // Crons alone leave it idle.
        let mut i = info("s1");
        i.crons = vec![claude_hub::protocol::CronJob {
            id: "c1".into(),
            cron: "* * * * *".into(),
            human: String::new(),
            prompt: String::new(),
            recurring: true,
            next_ms: None,
        }];
        assert_eq!(state_of(&i, false, false, true), State::Idle);
        // Ended, disconnected or stale never shows it, whatever the lists say.
        let ended = state_with(&|i| {
            i.ended = Some(claude_hub::protocol::Ended {
                reason: None,
                at_ms: 1,
            })
        });
        assert_eq!(ended, State::Ended);
        assert_eq!(state_with(&|i| i.connected = false), State::Away);
        let mut i = info("s1");
        i.tasks = vec![a_task()];
        assert_eq!(state_of(&i, false, false, false), State::Stale);
    }

    #[test]
    fn a_session_with_tasks_sorts_with_the_running_ones() {
        let mut with = info("with");
        with.tasks = vec![a_task()];
        with.last_hello_ms = 1;
        let mut idle = info("idle");
        idle.last_hello_ms = 9;
        let board = live(vec![state(idle), state(with)]);
        let order: Vec<_> = board.rows().iter().map(|r| r.session_id.clone()).collect();
        assert_eq!(order, ["with", "idle"]);
    }

    #[test]
    fn question_events() {
        let mut board = live(vec![state(info("s1"))]);
        board.apply(HUB, &event(Event::QuestionOpened(question("s1", "q1"))), 1);
        assert_eq!(states(&board), [State::Waiting]);
        board.apply(
            HUB,
            &event(Event::QuestionClosed {
                session_id: "s1".into(),
                question_id: "q1".into(),
                outcome: QuestionOutcome::Answered,
                answers: None,
                by: None,
            }),
            1,
        );
        assert_eq!(states(&board), [State::Idle]);
    }

    #[test]
    fn events_for_unknown_sessions_change_nothing() {
        let mut board = live(Vec::new());
        let before = board.clone();
        board.apply(HUB, &event(Event::QuestionOpened(question("x", "q"))), 1);
        board.apply(
            HUB,
            &event(Event::Turn {
                session_id: "x".into(),
                agent_id: None,
                busy: true,
                reason: None,
                at_ms: None,
            }),
            1,
        );
        assert_eq!(board, before);
    }

    #[test]
    fn state_order() {
        let mut s = info("s1");
        s.busy = true;
        s.connected = false;
        let mut st = state(s);
        st.questions = vec![question("s1", "q1")];
        let mut board = live(vec![st]);
        assert!(board.rows().is_empty());
        assert_eq!(board.gone()[0].state, State::Away);
        let mut back = info("s1");
        back.busy = true;
        board.apply(HUB, &event(Event::SessionUpdated(back)), 1);
        assert_eq!(states(&board), [State::Waiting]);
        board.apply(
            HUB,
            &event(Event::QuestionClosed {
                session_id: "s1".into(),
                question_id: "q1".into(),
                outcome: QuestionOutcome::Gone,
                answers: None,
                by: None,
            }),
            1,
        );
        assert_eq!(states(&board), [State::Busy]);
        board.apply(HUB, &down("lost"), 2);
        assert_eq!(states(&board), [State::Stale]);
    }

    #[test]
    fn down_hub_keeps_stale_rows_and_first_failure_time() {
        let mut board = live(vec![state(info("s1"))]);
        board.apply(HUB, &down("reset"), 100);
        board.apply(HUB, &down("timed out"), 200);
        let (_, hub) = board.hubs().next().unwrap();
        assert_eq!(
            hub.status,
            HubStatus::Down {
                since_ms: 100,
                error: "timed out".into()
            }
        );
        let rows = board.rows();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].stale);
    }

    #[test]
    fn reconnect_clears_down() {
        let mut board = live(vec![state(info("s1"))]);
        board.apply(HUB, &down("reset"), 100);
        board.apply(HUB, &connected(), 300);
        assert!(matches!(
            board.hubs().next().unwrap().1.status,
            HubStatus::Connected { .. }
        ));
        board.apply(HUB, &down("again"), 400);
        let (_, hub) = board.hubs().next().unwrap();
        assert_eq!(
            hub.status,
            HubStatus::Down {
                since_ms: 400,
                error: "again".into()
            }
        );
    }

    #[test]
    fn refused_hub() {
        let mut board = live(vec![state(info("s1"))]);
        board.apply(
            HUB,
            &Update::Refused {
                reason: "revoked".into(),
            },
            9,
        );
        assert_eq!(
            board.hubs().next().unwrap().1.status,
            HubStatus::Refused {
                reason: "revoked".into()
            }
        );
        assert!(board.rows()[0].stale);
    }

    fn active(id: &str, project: &str, busy: bool, active_ms: u64) -> SessionState {
        let mut i = info(id);
        i.repo_root = Some(format!("/r/{project}"));
        i.busy = busy;
        i.active_ms = Some(active_ms);
        state(i)
    }

    fn ids(board: &Board) -> Vec<String> {
        board.rows().into_iter().map(|r| r.session_id).collect()
    }

    #[test]
    fn running_sessions_come_first_then_idle_newest_first() {
        let board = live(vec![
            active("old", "a", false, 5),
            active("new", "b", false, 50),
            active("run", "c", true, 1),
        ]);
        assert_eq!(ids(&board), ["run", "new", "old"]);
    }

    #[test]
    fn a_session_without_a_turn_time_is_ordered_by_its_last_hello() {
        let mut quiet = info("quiet");
        quiet.repo_root = Some("/r/q".into());
        quiet.last_hello_ms = 30;
        let board = live(vec![active("a", "a", false, 10), state(quiet)]);
        assert_eq!(ids(&board), ["quiet", "a"]);
    }

    #[test]
    fn a_project_follows_its_first_session() {
        let board = live(vec![
            active("a1", "alpha", false, 40),
            active("b1", "beta", false, 30),
            active("a2", "alpha", false, 10),
        ]);
        assert_eq!(ids(&board), ["a1", "a2", "b1"]);
        let groups = board.groups();
        let shape: Vec<_> = groups.iter().map(|g| (&*g.project, g.rows.len())).collect();
        assert_eq!(shape, [("alpha", 2), ("beta", 1)]);
    }

    #[test]
    fn a_turn_with_its_time_moves_a_session_up() {
        let mut board = live(vec![
            active("a", "alpha", false, 40),
            active("b", "beta", false, 30),
        ]);
        assert_eq!(ids(&board), ["a", "b"]);
        let turn = |busy: bool, at_ms: Option<u64>| {
            event(Event::Turn {
                session_id: "b".into(),
                agent_id: None,
                busy,
                reason: None,
                at_ms,
            })
        };
        board.apply(HUB, &turn(true, Some(90)), 0);
        board.apply(HUB, &turn(false, Some(95)), 0);
        assert_eq!(ids(&board), ["b", "a"]);
        board.apply(HUB, &turn(true, None), 0);
        assert_eq!(ids(&board), ["b", "a"]);
    }

    #[test]
    fn two_hubs_stay_apart() {
        let mut board = live(vec![state(info("s1"))]);
        board.apply("hub2", &connected(), 0);
        board.apply("hub2", &snapshot(vec![state(info("s2"))]), 0);
        board.apply(HUB, &down("x"), 5);
        let rows = board.rows();
        let by_hub: Vec<_> = rows.iter().map(|r| (&*r.hub_id, r.stale)).collect();
        assert_eq!(by_hub, [("hub2", false), ("hub1", true)]);
    }

    #[test]
    fn rows_group_by_project_and_name_themselves() {
        let mut other = info("zzzzzzzzzz");
        other.repo_root = Some("/home/u/repos/beta".into());
        other.name = None;
        other.branch = None;
        let board = live(vec![state(info("s1")), state(info("s2")), state(other)]);
        let groups = board.groups();
        let shape: Vec<_> = groups.iter().map(|g| (&*g.project, g.rows.len())).collect();
        assert_eq!(shape, [("claude", 2), ("beta", 1)]);
        assert_eq!(groups[1].rows[0].label(), "zzzzzzzz");
        assert_eq!(groups[0].rows[0].label(), "Fix the board");
        let mut branch_only = groups[0].rows[0].clone();
        branch_only.name = None;
        assert_eq!(branch_only.label(), "main");
        assert_eq!(board.hub_count(), 1);
    }

    fn ended_at(id: &str, project: &str, at_ms: u64) -> SessionState {
        let mut s = active(id, project, false, 1);
        s.info.ended = Some(Ended {
            reason: None,
            at_ms,
        });
        s
    }

    fn away(id: &str, project: &str, last_hello_ms: u64) -> SessionState {
        let mut s = active(id, project, false, 1);
        s.info.connected = false;
        s.info.last_hello_ms = last_hello_ms;
        s
    }

    #[test]
    fn rows_leave_out_ended_and_away_sessions() {
        let board = live(vec![
            active("a", "alpha", false, 5),
            ended_at("e", "alpha", 90),
            away("w", "alpha", 80),
        ]);
        assert_eq!(ids(&board), ["a"]);
        assert_eq!(board.ended_count(), 1);
    }

    #[test]
    fn gone_lists_ended_and_away_newest_first() {
        let board = live(vec![
            active("a", "alpha", false, 5),
            ended_at("e1", "alpha", 50),
            away("w", "beta", 80),
            ended_at("e2", "gamma", 90),
        ]);
        let gone = board.gone();
        let shape: Vec<_> = gone
            .iter()
            .map(|r| (&*r.session_id, r.last_ms, r.ended, r.away))
            .collect();
        assert_eq!(
            shape,
            [
                ("e2", 90, true, false),
                ("w", 80, false, true),
                ("e1", 50, true, false)
            ]
        );
    }

    #[test]
    fn sessions_of_unconnected_hubs_follow_those_of_connected_ones() {
        let mut board = live(vec![active("old", "alpha", true, 99)]);
        board.apply("hub2", &connected(), 0);
        board.apply("hub2", &snapshot(vec![active("new", "beta", false, 1)]), 0);
        board.apply(HUB, &down("x"), 5);
        assert_eq!(ids(&board), ["new", "old"]);
        let rows = board.rows();
        assert!(!rows[0].stale && rows[1].stale);
    }

    #[test]
    fn a_projects_stale_sessions_stay_under_its_heading() {
        let mut board = live(vec![
            active("stale-a", "alpha", false, 90),
            active("stale-b", "beta", false, 80),
        ]);
        board.apply("hub2", &connected(), 0);
        board.apply(
            "hub2",
            &snapshot(vec![
                active("live-b", "beta", false, 1),
                active("live-a", "alpha", false, 2),
            ]),
            0,
        );
        board.apply(HUB, &down("x"), 5);
        assert_eq!(ids(&board), ["live-a", "live-b", "stale-a", "stale-b"]);
        let groups = board.groups();
        let shape: Vec<_> = groups
            .iter()
            .map(|g| {
                (
                    &*g.project,
                    g.rows.iter().map(|r| &*r.session_id).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                ("alpha", vec!["live-a", "stale-a"]),
                ("beta", vec!["live-b", "stale-b"])
            ]
        );
    }

    #[test]
    fn rows_carry_questions_waiting_agents_and_times() {
        let mut st = state(info("s1"));
        let mut waiting = agent("w", 5, Some(9));
        waiting.info.status = "waiting".into();
        st.agents = vec![waiting, agent("r", 6, None)];
        st.questions = vec![question("s1", "q1"), question("s1", "q2")];
        let board = live(vec![st]);
        let row = &board.rows()[0];
        assert_eq!(row.questions, 2);
        assert_eq!(row.last_ms, 20);
        assert!(!row.ended && !row.away);
        let flags: Vec<_> = row
            .agents
            .iter()
            .map(|a| (&*a.agent_id, a.waiting))
            .collect();
        assert_eq!(flags, [("w", true), ("r", false)]);
    }

    #[test]
    fn an_ended_row_is_dated_by_its_end() {
        let board = live(vec![ended_at("e", "alpha", 70)]);
        let row = &board.gone()[0];
        assert_eq!((row.last_ms, row.ended, row.away), (70, true, false));
    }

    #[test]
    fn an_agent_failed_unless_its_status_or_its_report_says_completed() {
        let mut a = agent("a", 1, Some(2));
        assert!(!failed(&a));
        a.info.status = "running".into();
        assert!(failed(&a));
        a.report_status = Some("completed".into());
        assert!(!failed(&a));
        a.report_status = Some("failed".into());
        assert!(failed(&a));
        a.info.status = "killed".into();
        a.report_status = None;
        assert!(failed(&a));
        assert!(!failed(&agent("b", 1, None)));
    }
}
