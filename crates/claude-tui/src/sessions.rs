//! Every hub's sessions with what a transcript needs: agents, rows by conversation and questions.
//! Folded from the hubs' updates the way `claude-app`'s `HubBoard` does, without its commands and
//! sent answers.

use std::collections::{BTreeMap, BTreeSet};

use claude_hub::client::Update;
use claude_hub::protocol::{
    Agent, ClientMsg, Event, HistoryPage, OpenQuestion, Row, ServerMsg, SessionInfo,
};
use claude_transcript::transcript::{
    self, Context, Conversation, Item, Older, PageOutcome, Settled,
};

use crate::board::{State, finished, project_name, state_of};

/// How long a request for older rows is waited on.
const ASK_TIMEOUT_MS: u64 = 20_000;

#[derive(Debug, Clone)]
struct Session {
    info: SessionInfo,
    agents: BTreeMap<String, Agent>,
    /// Running agents with a turn going.
    agent_busy: BTreeSet<String>,
    /// Rows by conversation: `None` is the session's own, else an agent's id.
    conversations: BTreeMap<Option<String>, Conversation>,
    open: BTreeMap<String, OpenQuestion>,
    settled: BTreeMap<String, Settled>,
    /// The request for older rows last sent per conversation: its number and when it went out.
    asked: BTreeMap<Option<String>, (u64, u64)>,
}

impl Session {
    fn new(info: SessionInfo) -> Session {
        Session {
            info,
            agents: BTreeMap::new(),
            agent_busy: BTreeSet::new(),
            conversations: BTreeMap::new(),
            open: BTreeMap::new(),
            settled: BTreeMap::new(),
            asked: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Default)]
struct HubSessions {
    connected: bool,
    sessions: BTreeMap<String, Session>,
    /// Requests for older rows made while applying messages, to send.
    asks: Vec<OlderAsk>,
}

/// A request for a conversation's older rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderAsk {
    pub session_id: String,
    pub agent_id: Option<String>,
    pub before: Option<String>,
    /// The conversation's number for it.
    pub ask: u64,
}

impl OlderAsk {
    pub fn msg(&self) -> ClientMsg {
        ClientMsg::History {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            before: self.before.clone(),
            limit: Some(transcript::PAGE_ROWS),
        }
    }
}

/// One line of a session's agent tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    /// None for the session's own conversation.
    pub agent_id: Option<String>,
    /// The session's own conversation reads `main`.
    pub agent_type: String,
    pub description: String,
    /// 0 for the session's own conversation, 1 for an agent with no parent.
    pub depth: usize,
    pub busy: bool,
    pub ended: bool,
}

/// What the top of a session's view shows, as the board shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub project: String,
    pub branch: Option<String>,
    pub machine: String,
    pub name: Option<String>,
    pub state: State,
}

#[derive(Debug, Default)]
pub struct Sessions {
    hubs: BTreeMap<String, HubSessions>,
}

impl Sessions {
    /// Applies an update from a hub. Returns whether anything a view shows may have changed.
    pub fn apply(&mut self, hub_id: &str, update: &Update) -> bool {
        let hub = self.hubs.entry(hub_id.to_string()).or_default();
        match update {
            Update::Connected { .. } => {
                hub.connected = true;
                true
            }
            Update::Disconnected { .. } => {
                hub.connected = false;
                hub.connection_lost();
                true
            }
            Update::Refused { .. } => {
                hub.connected = false;
                hub.connection_lost();
                true
            }
            Update::Message(msg) => hub.message(msg),
        }
    }

    /// The requests made while applying `hub_id`'s messages (a retry before another row), to send.
    pub fn take_asks(&mut self, hub_id: &str, now_ms: u64) -> Vec<OlderAsk> {
        let Some(hub) = self.hubs.get_mut(hub_id) else {
            return Vec::new();
        };
        let asks = std::mem::take(&mut hub.asks);
        for ask in &asks {
            if let Some(s) = hub.sessions.get_mut(&ask.session_id) {
                s.asked.insert(ask.agent_id.clone(), (ask.ask, now_ms));
            }
        }
        asks
    }

    /// Gives up on requests for older rows that have been out for `ASK_TIMEOUT_MS`: the
    /// conversation reads `Refused { reason: "no_answer" }`, and a new request is allowed.
    /// Returns whether any was given up.
    pub fn expire(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for hub in self.hubs.values_mut() {
            for s in hub.sessions.values_mut() {
                for (agent, conversation) in &mut s.conversations {
                    let Some(ask) = conversation.asking() else {
                        continue;
                    };
                    let out_since = match s.asked.get(agent) {
                        Some(&(n, at)) if n == ask => at,
                        _ => continue,
                    };
                    if now_ms.saturating_sub(out_since) >= ASK_TIMEOUT_MS {
                        changed |= conversation.no_answer(ask, Some("no_answer"));
                    }
                }
            }
        }
        changed
    }

    /// Starts a request for the conversation's next older page, unless one is out or its start
    /// is here.
    pub fn ask_older(
        &mut self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<&str>,
        now_ms: u64,
    ) -> Option<OlderAsk> {
        let s = self.hubs.get_mut(hub_id)?.sessions.get_mut(session_id)?;
        let (before, ask) = s
            .conversations
            .entry(agent_id.map(str::to_string))
            .or_default()
            .ask_older()?;
        s.asked.insert(agent_id.map(str::to_string), (ask, now_ms));
        Some(OlderAsk {
            session_id: session_id.to_string(),
            agent_id: agent_id.map(str::to_string),
            before,
            ask,
        })
    }

    fn session(&self, hub_id: &str, session_id: &str) -> Option<&Session> {
        self.hubs.get(hub_id)?.sessions.get(session_id)
    }

    pub fn has_session(&self, hub_id: &str, session_id: &str) -> bool {
        self.session(hub_id, session_id).is_some()
    }

    pub fn head(&self, hub_id: &str, session_id: &str) -> Option<Head> {
        let hub = self.hubs.get(hub_id)?;
        let s = hub.sessions.get(session_id)?;
        Some(Head {
            project: project_name(s.info.repo_root.as_deref(), &s.info.cwd),
            branch: s.info.branch.clone(),
            machine: s.info.machine.clone(),
            name: s.info.name.clone(),
            state: state_of(
                &s.info,
                !s.open.is_empty(),
                !s.agent_busy.is_empty(),
                hub.connected,
            ),
        })
    }

    /// The session's own conversation first, then every agent (ended ones too) under its parent,
    /// children by start time. An agent whose parent isn't known hangs from the session.
    pub fn tree(&self, hub_id: &str, session_id: &str) -> Vec<TreeRow> {
        let Some(s) = self.session(hub_id, session_id) else {
            return Vec::new();
        };
        let mut rows = vec![TreeRow {
            agent_id: None,
            agent_type: "main".into(),
            description: String::new(),
            depth: 0,
            busy: s.info.busy,
            ended: s.info.ended.is_some(),
        }];
        let mut children: BTreeMap<Option<&str>, Vec<&Agent>> = BTreeMap::new();
        for a in s.agents.values() {
            let parent = a
                .info
                .parent_id
                .as_deref()
                .filter(|p| *p != a.info.id && s.agents.contains_key(*p));
            children.entry(parent).or_default().push(a);
        }
        for list in children.values_mut() {
            list.sort_by_key(|a| (a.info.started_ms, a.first_seen_ms, &a.info.id));
        }
        let mut seen = BTreeSet::new();
        walk(s, &children, None, 1, &mut seen, &mut rows);
        rows
    }

    /// The conversation's transcript items, or None when the session isn't known.
    pub fn items(
        &self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<&str>,
    ) -> Option<Vec<Item>> {
        let s = self.session(hub_id, session_id)?;
        let empty = Conversation::default();
        let conversation = s
            .conversations
            .get(&agent_id.map(str::to_string))
            .unwrap_or(&empty);
        let sent = BTreeMap::new();
        let cx = Context {
            cwd: &s.info.cwd,
            agents: &s.agents,
            open: &s.open,
            settled: &s.settled,
            sent: &sent,
        };
        Some(transcript::items(conversation, agent_id, &cx))
    }

    /// What lies before the conversation's first kept row.
    pub fn older(&self, hub_id: &str, session_id: &str, agent_id: Option<&str>) -> Older {
        self.session(hub_id, session_id)
            .and_then(|s| s.conversations.get(&agent_id.map(str::to_string)))
            .map(|c| c.older().clone())
            .unwrap_or_default()
    }
}

fn walk<'a>(
    s: &Session,
    children: &BTreeMap<Option<&'a str>, Vec<&'a Agent>>,
    parent: Option<&'a str>,
    depth: usize,
    seen: &mut BTreeSet<&'a str>,
    rows: &mut Vec<TreeRow>,
) {
    for a in children.get(&parent).into_iter().flatten() {
        if !seen.insert(a.info.id.as_str()) {
            continue;
        }
        let ended = finished(a);
        rows.push(TreeRow {
            agent_id: Some(a.info.id.clone()),
            agent_type: a.info.agent_type.clone(),
            description: a.info.description.clone(),
            depth,
            busy: !ended && s.agent_busy.contains(&a.info.id),
            ended,
        });
        walk(s, children, Some(a.info.id.as_str()), depth + 1, seen, rows);
    }
}

impl HubSessions {
    fn message(&mut self, msg: &ServerMsg) -> bool {
        match msg {
            ServerMsg::Snapshot { sessions, .. } => {
                let mut old = std::mem::take(&mut self.sessions);
                for state in sessions {
                    let id = state.info.session_id.clone();
                    let mut session = Session::new(state.info.clone());
                    session.agents = state
                        .agents
                        .iter()
                        .map(|a| (a.info.id.clone(), a.clone()))
                        .collect();
                    session.agent_busy = state
                        .agents
                        .iter()
                        .filter(|a| a.busy && !finished(a))
                        .map(|a| a.info.id.clone())
                        .collect();
                    session.open = state
                        .questions
                        .iter()
                        .map(|q| (q.question_id.clone(), q.clone()))
                        .collect();
                    let mut by_conversation: BTreeMap<Option<String>, Vec<Row>> = BTreeMap::new();
                    for row in &state.rows {
                        by_conversation
                            .entry(row.agent_id.clone())
                            .or_default()
                            .push(row.clone());
                    }
                    let mut before = old.remove(&id);
                    for (key, rows) in by_conversation {
                        let kept = before.as_mut().and_then(|b| b.conversations.remove(&key));
                        session
                            .conversations
                            .insert(key, Conversation::from_snapshot(kept, rows));
                    }
                    if let Some(before) = before {
                        session.settled = before.settled;
                    }
                    self.sessions.insert(id, session);
                }
                true
            }
            ServerMsg::Event { event, .. } => self.event(event),
            ServerMsg::History(page) => self.page(page),
            _ => false,
        }
    }

    fn event(&mut self, event: &Event) -> bool {
        match event {
            Event::SessionUpdated(info) => {
                self.sessions
                    .entry(info.session_id.clone())
                    .and_modify(|s| s.info = info.clone())
                    .or_insert_with(|| Session::new(info.clone()));
                true
            }
            Event::SessionRemoved { session_id } => self.sessions.remove(session_id).is_some(),
            Event::AgentUpdated { session_id, agent } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    if finished(agent) {
                        s.agent_busy.remove(&agent.info.id);
                    } else if agent.busy {
                        s.agent_busy.insert(agent.info.id.clone());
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
                    Some(id) if *busy => s.agent_busy.insert(id.clone()),
                    Some(id) => s.agent_busy.remove(id),
                    None => std::mem::replace(&mut s.info.busy, *busy) != *busy,
                },
                None => false,
            },
            Event::Row { session_id, row } => match self.sessions.get_mut(session_id) {
                Some(s) => s
                    .conversations
                    .entry(row.agent_id.clone())
                    .or_default()
                    .push(row.clone()),
                None => false,
            },
            Event::Gap {
                session_id,
                dropped,
            } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    s.conversations.entry(None).or_default().gap(*dropped);
                    true
                }
                None => false,
            },
            Event::QuestionOpened(q) => match self.sessions.get_mut(&q.session_id) {
                Some(s) => {
                    s.settled.remove(&q.question_id);
                    s.open.insert(q.question_id.clone(), q.clone());
                    true
                }
                None => false,
            },
            Event::QuestionClosed {
                session_id,
                question_id,
                outcome,
                answers,
                by,
            } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    s.open.remove(question_id);
                    s.settled.insert(
                        question_id.clone(),
                        Settled {
                            outcome: *outcome,
                            answers: answers.clone(),
                            by: by.clone(),
                        },
                    );
                    true
                }
                None => false,
            },
            Event::Notification(_) | Event::NotificationWithdrawn { .. } => false,
        }
    }

    fn page(&mut self, page: &HistoryPage) -> bool {
        let Some(conversation) = self
            .sessions
            .get_mut(&page.session_id)
            .and_then(|s| s.conversations.get_mut(&page.agent_id))
        else {
            return false;
        };
        match conversation.apply_page(page) {
            PageOutcome::Ignored => false,
            PageOutcome::Applied => true,
            PageOutcome::Retry { before, ask } => {
                self.asks.push(OlderAsk {
                    session_id: page.session_id.clone(),
                    agent_id: page.agent_id.clone(),
                    before,
                    ask,
                });
                true
            }
        }
    }

    /// The connection dropped: requests out will get no answer, and the ones queued to send are
    /// moot.
    fn connection_lost(&mut self) {
        self.asks.clear();
        for s in self.sessions.values_mut() {
            for c in s.conversations.values_mut() {
                if let Some(ask) = c.asking() {
                    c.no_answer(ask, None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use claude_hub::protocol::{AgentInfo, Block, HubInfo, QuestionOutcome, Role, SessionState};
    use claude_transcript::transcript::QuestionState;

    use super::*;

    const HUB: &str = "hub1";
    const SESSION: &str = "s1";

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
            context: None,
            cleared_from: None,
            spend: None,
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

    fn row(uuid: &str, agent_id: Option<&str>, role: Role, text: &str) -> Row {
        Row {
            uuid: uuid.into(),
            agent_id: agent_id.map(str::to_string),
            at_ms: 1,
            role,
            door: "response".into(),
            is_meta: false,
            name: None,
            blocks: vec![Block::Text {
                text: text.into(),
                truncated: false,
            }],
        }
    }

    fn snapshot(agents: Vec<Agent>, rows: Vec<Row>) -> Update {
        Update::Message(ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "jupiter".into(),
                hub_id: HUB.into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "0".into(),
                features: Vec::new(),
            },
            sessions: vec![SessionState {
                info: info(SESSION),
                agents,
                rows,
                questions: Vec::new(),
                notifications: Vec::new(),
            }],
            seq: 1,
            notifications: Vec::new(),
        })
    }

    fn event(event: Event) -> Update {
        Update::Message(ServerMsg::Event { seq: 2, event })
    }

    fn row_event(r: Row) -> Update {
        event(Event::Row {
            session_id: SESSION.into(),
            row: r,
        })
    }

    fn page(before: Option<&str>, rows: Vec<Row>, start: bool, reason: Option<&str>) -> Update {
        Update::Message(ServerMsg::History(HistoryPage {
            session_id: SESSION.into(),
            agent_id: None,
            before: before.map(str::to_string),
            rows,
            start,
            reason: reason.map(str::to_string),
        }))
    }

    fn connected() -> Sessions {
        let mut s = Sessions::default();
        s.apply(
            HUB,
            &Update::Connected {
                address: "a".into(),
            },
        );
        s
    }

    fn ids(items: &[Item]) -> Vec<&str> {
        items.iter().map(Item::id).collect()
    }

    #[test]
    fn a_snapshot_then_row_events_build_a_conversation() {
        let mut s = connected();
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r1", None, Role::User, "hello")]),
        );
        assert!(s.apply(HUB, &row_event(row("r2", None, Role::Assistant, "hi"))));
        assert!(!s.apply(HUB, &row_event(row("r2", None, Role::Assistant, "hi"))));
        let items = s.items(HUB, SESSION, None).unwrap();
        assert!(matches!(items[0], Item::Prompt { .. }));
        assert!(matches!(items[1], Item::Reply { .. }));
        assert_eq!(items.len(), 2);
        assert!(s.items(HUB, "other", None).is_none());
    }

    #[test]
    fn agents_nest_in_the_tree_and_ended_ones_are_marked() {
        let mut s = connected();
        let mut busy = agent("a2", Some("a1"), 30, None);
        busy.busy = true;
        s.apply(
            HUB,
            &snapshot(
                vec![
                    agent("a3", None, 40, None),
                    busy,
                    agent("a1", None, 20, Some(50)),
                    agent("a4", Some("gone"), 60, None),
                ],
                vec![],
            ),
        );
        let tree = s.tree(HUB, SESSION);
        let shape: Vec<_> = tree
            .iter()
            .map(|r| (r.agent_id.as_deref(), r.depth, r.busy, r.ended))
            .collect();
        assert_eq!(
            shape,
            [
                (None, 0, false, false),
                (Some("a1"), 1, false, true),
                (Some("a2"), 2, true, false),
                (Some("a3"), 1, false, false),
                (Some("a4"), 1, false, false),
            ]
        );
        assert_eq!(tree[0].agent_type, "main");
        assert_eq!(tree[2].description, "agent a2");
    }

    #[test]
    fn a_turn_event_changes_busy_flags() {
        let mut s = connected();
        s.apply(HUB, &snapshot(vec![agent("a1", None, 20, None)], vec![]));
        let turn = |agent_id: Option<&str>, busy| {
            event(Event::Turn {
                session_id: SESSION.into(),
                agent_id: agent_id.map(str::to_string),
                busy,
                reason: None,
            })
        };
        assert!(s.apply(HUB, &turn(Some("a1"), true)));
        assert!(s.tree(HUB, SESSION)[1].busy);
        assert!(s.apply(HUB, &turn(None, true)));
        assert!(s.tree(HUB, SESSION)[0].busy);
        assert_eq!(s.head(HUB, SESSION).unwrap().state, State::Busy);
        assert!(s.apply(HUB, &turn(Some("a1"), false)));
        assert!(!s.tree(HUB, SESSION)[1].busy);
    }

    #[test]
    fn a_history_page_prepends() {
        let mut s = connected();
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r3", None, Role::User, "third")]),
        );
        let ask = s.ask_older(HUB, SESSION, None, 0).unwrap();
        assert_eq!(ask.before.as_deref(), Some("r3"));
        assert!(matches!(s.older(HUB, SESSION, None), Older::Loading { .. }));
        assert!(s.ask_older(HUB, SESSION, None, 0).is_none());
        let older = vec![
            row("r1", None, Role::User, "first"),
            row("r2", None, Role::Assistant, "second"),
        ];
        assert!(s.apply(HUB, &page(Some("r3"), older, true, None)));
        let items = s.items(HUB, SESSION, None).unwrap();
        assert_eq!(ids(&items).len(), 3);
        assert!(matches!(&items[0], Item::Prompt { text, .. } if text == "first"));
        assert_eq!(s.older(HUB, SESSION, None), Older::Start);
        assert!(s.ask_older(HUB, SESSION, None, 0).is_none());
    }

    #[test]
    fn the_ask_is_a_history_request_of_a_page() {
        let ask = OlderAsk {
            session_id: "s".into(),
            agent_id: Some("a".into()),
            before: Some("r".into()),
            ask: 1,
        };
        assert_eq!(
            ask.msg(),
            ClientMsg::History {
                session_id: "s".into(),
                agent_id: Some("a".into()),
                before: Some("r".into()),
                limit: Some(transcript::PAGE_ROWS),
            }
        );
    }

    #[test]
    fn an_unknown_row_makes_a_retry_ask() {
        let mut s = connected();
        let mut queued = row("q1", None, Role::User, "queued");
        queued.door = "response".into();
        s.apply(
            HUB,
            &snapshot(
                vec![],
                vec![queued, row("r2", None, Role::Assistant, "later")],
            ),
        );
        let first = s.ask_older(HUB, SESSION, None, 0).unwrap();
        assert_eq!(first.before.as_deref(), Some("q1"));
        assert!(s.apply(HUB, &page(Some("q1"), vec![], false, Some("unknown_row"))));
        let asks = s.take_asks(HUB, 0);
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].before.as_deref(), Some("r2"));
        assert_ne!(asks[0].ask, first.ask);
        assert!(s.take_asks(HUB, 0).is_empty());
    }

    #[test]
    fn an_ask_with_no_answer_is_refused_after_twenty_seconds() {
        let mut s = connected();
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r2", None, Role::User, "x")]),
        );
        s.ask_older(HUB, SESSION, None, 1_000).unwrap();
        assert!(!s.expire(20_000), "out for 19 s");
        assert!(matches!(s.older(HUB, SESSION, None), Older::Loading { .. }));
        assert!(s.expire(21_000), "out for 20 s");
        assert_eq!(
            s.older(HUB, SESSION, None),
            Older::Refused {
                reason: "no_answer".into()
            }
        );
        assert!(!s.expire(60_000), "nothing is out any more");
        assert!(s.ask_older(HUB, SESSION, None, 61_000).is_some());
    }

    #[test]
    fn a_retry_ask_is_timed_from_when_it_is_taken() {
        let mut s = connected();
        let mut queued = row("q1", None, Role::User, "queued");
        queued.door = "response".into();
        s.apply(
            HUB,
            &snapshot(
                vec![],
                vec![queued, row("r2", None, Role::Assistant, "later")],
            ),
        );
        s.ask_older(HUB, SESSION, None, 0).unwrap();
        s.apply(HUB, &page(Some("q1"), vec![], false, Some("unknown_row")));
        assert_eq!(s.take_asks(HUB, 15_000).len(), 1);
        assert!(!s.expire(30_000), "15 s since the retry");
        assert!(s.expire(35_000));
    }

    #[test]
    fn a_disconnect_frees_a_pending_ask() {
        let mut s = connected();
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r2", None, Role::User, "x")]),
        );
        s.ask_older(HUB, SESSION, None, 0).unwrap();
        assert!(matches!(s.older(HUB, SESSION, None), Older::Loading { .. }));
        s.apply(
            HUB,
            &Update::Disconnected {
                error: "gone".into(),
                retry_in: Duration::from_secs(1),
            },
        );
        assert_eq!(s.older(HUB, SESSION, None), Older::More);
        assert_eq!(s.head(HUB, SESSION).unwrap().state, State::Stale);
        assert!(s.ask_older(HUB, SESSION, None, 0).is_some());
    }

    #[test]
    fn a_question_opening_and_closing_changes_its_item() {
        let mut s = connected();
        let mut call = row("r1", None, Role::Assistant, "");
        call.blocks = vec![Block::ToolUse {
            id: "q1".into(),
            name: "AskUserQuestion".into(),
            input: serde_json::json!({"questions": [{"question": "Which?", "header": "Pick",
                "multiSelect": false, "options": [{"label": "A"}]}]}),
        }];
        s.apply(HUB, &snapshot(vec![], vec![call]));
        let q = OpenQuestion {
            session_id: SESSION.into(),
            question_id: "q1".into(),
            agent_id: None,
            questions: Vec::new(),
            asked_ms: 5,
        };
        let state = |s: &Sessions| {
            s.items(HUB, SESSION, None)
                .unwrap()
                .into_iter()
                .find_map(|i| match i {
                    Item::Question { state, .. } => Some(state),
                    _ => None,
                })
        };
        assert_eq!(state(&s), Some(QuestionState::Waiting));
        s.apply(HUB, &event(Event::QuestionOpened(q)));
        assert_eq!(state(&s), Some(QuestionState::Open));
        assert_eq!(s.head(HUB, SESSION).unwrap().state, State::Waiting);
        s.apply(
            HUB,
            &event(Event::QuestionClosed {
                session_id: SESSION.into(),
                question_id: "q1".into(),
                outcome: QuestionOutcome::AnsweredInTerminal,
                answers: None,
                by: None,
            }),
        );
        assert_eq!(state(&s), Some(QuestionState::AnsweredInTerminal));
        assert_eq!(s.head(HUB, SESSION).unwrap().state, State::Idle);
    }

    #[test]
    fn a_new_snapshot_keeps_the_pages_loaded_before() {
        let mut s = connected();
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r2", None, Role::User, "second")]),
        );
        s.ask_older(HUB, SESSION, None, 0).unwrap();
        s.apply(
            HUB,
            &page(
                Some("r2"),
                vec![row("r1", None, Role::User, "first")],
                true,
                None,
            ),
        );
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r2", None, Role::User, "second")]),
        );
        assert_eq!(s.items(HUB, SESSION, None).unwrap().len(), 2);
    }

    #[test]
    fn the_head_reads_like_the_board() {
        let s = {
            let mut s = connected();
            s.apply(HUB, &snapshot(vec![], vec![]));
            s
        };
        let head = s.head(HUB, SESSION).unwrap();
        assert_eq!(head.project, "claude");
        assert_eq!(head.branch.as_deref(), Some("main"));
        assert_eq!(head.machine, "jupiter");
        assert_eq!(head.name.as_deref(), Some("Fix the board"));
        assert_eq!(head.state, State::Idle);
        assert!(s.head(HUB, "other").is_none());
    }
}
