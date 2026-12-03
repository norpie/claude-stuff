//! The hub's state: sessions, their agents and rows, and the buffer of numbered events.
//!
//! No I/O and no clock: every method that depends on time takes `now_ms`. Methods return the events
//! they produced, already numbered and in the buffer, so the server can broadcast exactly those.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::protocol::{
    Agent, AgentInfo, Answers, AskRequest, AskStatus, Ended, Event, EventBatch, Hello, HubInfo,
    ModEvent, OpenQuestion, QuestionOutcome, QuestionSide, Row, ServerMsg, SessionInfo,
    SessionState,
};

pub const ROWS_PER_CONVERSATION: usize = 200;
/// Settled questions remembered per session.
pub const SETTLED_KEPT: usize = 64;
/// An open question with no ask held or made for this long is taken as abandoned.
pub const QUESTION_IDLE_MS: u64 = 10_000;
pub const EVENT_BUFFER: usize = 2000;
/// A session with no request and no held poll for this long is marked disconnected.
pub const DISCONNECT_AFTER_MS: u64 = 40_000;
/// A session ended or disconnected for this long is removed.
pub const REMOVE_AFTER_MS: u64 = 60 * 60 * 1000;

/// The batch or request named a session the hub doesn't hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown;

pub type Numbered = (u64, Event);

#[derive(Debug)]
struct Log {
    buffer: VecDeque<Numbered>,
    next_seq: u64,
}

impl Log {
    fn push(&mut self, event: Event, out: &mut Vec<Numbered>) {
        let numbered = (self.next_seq, event);
        self.next_seq += 1;
        if self.buffer.len() == EVENT_BUFFER {
            self.buffer.pop_front();
        }
        self.buffer.push_back(numbered.clone());
        out.push(numbered);
    }
}

#[derive(Debug)]
struct Session {
    info: SessionInfo,
    agents: BTreeMap<String, Agent>,
    /// One ring per conversation: `None` is the main one.
    rings: HashMap<Option<String>, VecDeque<Row>>,
    seen: HashSet<String>,
    polls: u32,
    last_request_ms: u64,
    inactive_since_ms: Option<u64>,
    /// The `started_ms` of the copy of the mod that last said hello.
    mod_started_ms: u64,
    questions: BTreeMap<String, Asked>,
    /// The last questions settled, oldest first, so a late ask or answer is told what happened.
    settled: VecDeque<(String, Settled)>,
}

#[derive(Debug)]
struct Asked {
    open: OpenQuestion,
    /// Asks from the mod being held now.
    holds: u32,
    last_ask_ms: u64,
}

#[derive(Debug, Clone)]
struct Settled {
    outcome: QuestionOutcome,
    answers: Option<Answers>,
    by: Option<String>,
}

/// Why a client's answer was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerError {
    UnknownSession,
    UnknownQuestion,
    /// The question was settled already.
    Stale,
    BadAnswer,
}

impl AnswerError {
    pub fn as_str(self) -> &'static str {
        match self {
            AnswerError::UnknownSession => "unknown_session",
            AnswerError::UnknownQuestion => "unknown_question",
            AnswerError::Stale => "stale",
            AnswerError::BadAnswer => "bad_answer",
        }
    }
}

#[derive(Debug)]
pub struct State {
    hub: HubInfo,
    sessions: BTreeMap<String, Session>,
    log: Log,
}

fn is_final(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "killed")
}

fn unknown_agent(id: &str, now: u64) -> Agent {
    Agent {
        info: AgentInfo {
            id: id.to_string(),
            parent_id: None,
            agent_type: "unknown".into(),
            description: String::new(),
            name: None,
            status: "unknown".into(),
            label: None,
            model: None,
            started_ms: None,
        },
        first_seen_ms: now,
        ended_ms: None,
        report_status: None,
    }
}

fn ensure_agent(s: &mut Session, log: &mut Log, out: &mut Vec<Numbered>, id: &str, now: u64) {
    if s.agents.contains_key(id) {
        return;
    }
    let agent = unknown_agent(id, now);
    s.agents.insert(id.to_string(), agent.clone());
    log.push(
        Event::AgentUpdated {
            session_id: s.info.session_id.clone(),
            agent,
        },
        out,
    );
}

fn touch_session(s: &mut Session, log: &mut Log, out: &mut Vec<Numbered>, now: u64) {
    s.last_request_ms = now;
    if s.info.ended.is_none() && !s.info.connected {
        s.info.connected = true;
        s.inactive_since_ms = None;
        log.push(Event::SessionUpdated(s.info.clone()), out);
    }
}

fn merge_agent(old: &Agent, new: AgentInfo, now: u64) -> Agent {
    let mut agent = old.clone();
    agent.info.parent_id = new.parent_id.or(agent.info.parent_id);
    agent.info.agent_type = new.agent_type;
    if !new.description.is_empty() {
        agent.info.description = new.description;
    }
    agent.info.name = new.name.or(agent.info.name);
    agent.info.status = new.status;
    agent.info.label = new.label.or(agent.info.label);
    agent.info.model = new.model.or(agent.info.model);
    agent.info.started_ms = new.started_ms.or(agent.info.started_ms);
    if agent.ended_ms.is_none() && is_final(&agent.info.status) {
        agent.ended_ms = Some(now);
    }
    agent
}

fn emit_agent(s: &Session, log: &mut Log, out: &mut Vec<Numbered>, id: &str) {
    log.push(
        Event::AgentUpdated {
            session_id: s.info.session_id.clone(),
            agent: s.agents[id].clone(),
        },
        out,
    );
}

fn apply_event(s: &mut Session, log: &mut Log, out: &mut Vec<Numbered>, ev: ModEvent, now: u64) {
    let session_id = s.info.session_id.clone();
    match ev {
        ModEvent::Row(row) => {
            if s.seen.contains(&row.uuid) {
                return;
            }
            if let Some(id) = &row.agent_id {
                ensure_agent(s, log, out, id, now);
            }
            s.seen.insert(row.uuid.clone());
            let ring = s.rings.entry(row.agent_id.clone()).or_default();
            if ring.len() == ROWS_PER_CONVERSATION
                && let Some(old) = ring.pop_front()
            {
                s.seen.remove(&old.uuid);
            }
            ring.push_back(row.clone());
            log.push(Event::Row { session_id, row }, out);
        }
        ModEvent::Agent(info) => {
            let id = info.id.clone();
            let merged = match s.agents.get(&id) {
                Some(old) => merge_agent(old, info, now),
                None => merge_agent(&unknown_agent(&id, now), info, now),
            };
            if s.agents.get(&id) != Some(&merged) {
                s.agents.insert(id.clone(), merged);
                emit_agent(s, log, out, &id);
            }
        }
        ModEvent::AgentReport {
            agent_id,
            status,
            at_ms,
        } => {
            ensure_agent(s, log, out, &agent_id, now);
            let mut agent = s.agents[&agent_id].clone();
            agent.report_status = Some(status);
            if agent.ended_ms.is_none() {
                agent.ended_ms = Some(if at_ms > 0 { at_ms } else { now });
            }
            if s.agents[&agent_id] != agent {
                s.agents.insert(agent_id.clone(), agent);
                emit_agent(s, log, out, &agent_id);
            }
        }
        ModEvent::TurnStart { agent_id, .. } => turn(s, log, out, agent_id, true, None, now),
        ModEvent::TurnEnd {
            agent_id, reason, ..
        } => turn(s, log, out, agent_id, false, reason, now),
        ModEvent::QuestionDone {
            question_id,
            by,
            answers,
            ..
        } => {
            let outcome = match by {
                QuestionSide::Hub => QuestionOutcome::Answered,
                QuestionSide::Terminal => QuestionOutcome::AnsweredInTerminal,
                QuestionSide::Aborted => QuestionOutcome::Aborted,
            };
            let previous = settled(s, &question_id).cloned();
            if s.questions.contains_key(&question_id) {
                close_question(s, log, out, &question_id, outcome, answers, None);
            } else if let Some(previous) = previous
                && previous.outcome != outcome
            {
                // The mod's word is what reached the model: it corrects what the hub said before.
                let (answers, by) = if outcome == QuestionOutcome::Answered {
                    (answers.or(previous.answers), previous.by)
                } else {
                    (answers, None)
                };
                close_question(s, log, out, &question_id, outcome, answers, by);
            }
        }
        ModEvent::End { reason, at_ms } => {
            abandon_questions(s, log, out);
            let before = s.info.clone();
            s.info.ended = Some(Ended {
                reason,
                at_ms: if at_ms > 0 { at_ms } else { now },
            });
            s.info.connected = false;
            s.info.busy = false;
            s.inactive_since_ms.get_or_insert(now);
            if s.info != before {
                log.push(Event::SessionUpdated(s.info.clone()), out);
            }
        }
    }
}

fn settled<'a>(s: &'a Session, question_id: &str) -> Option<&'a Settled> {
    s.settled
        .iter()
        .rev()
        .find(|(id, _)| id == question_id)
        .map(|(_, settled)| settled)
}

/// Takes the question off the open list if it is there, remembers how it ended and says so.
fn close_question(
    s: &mut Session,
    log: &mut Log,
    out: &mut Vec<Numbered>,
    question_id: &str,
    outcome: QuestionOutcome,
    answers: Option<Answers>,
    by: Option<String>,
) {
    s.questions.remove(question_id);
    s.settled.retain(|(id, _)| id != question_id);
    if s.settled.len() == SETTLED_KEPT {
        s.settled.pop_front();
    }
    s.settled.push_back((
        question_id.to_string(),
        Settled {
            outcome,
            answers: answers.clone(),
            by: by.clone(),
        },
    ));
    log.push(
        Event::QuestionClosed {
            session_id: s.info.session_id.clone(),
            question_id: question_id.to_string(),
            outcome,
            answers,
            by,
        },
        out,
    );
}

fn abandon_questions(s: &mut Session, log: &mut Log, out: &mut Vec<Numbered>) {
    let ids: Vec<String> = s.questions.keys().cloned().collect();
    for id in ids {
        close_question(s, log, out, &id, QuestionOutcome::Gone, None, None);
    }
}

/// Every answer names one of the question's texts and says something.
fn valid_answers(open: &OpenQuestion, answers: &Answers) -> bool {
    !answers.is_empty()
        && answers.iter().all(|(question, answer)| {
            !answer.trim().is_empty() && open.questions.iter().any(|q| &q.question == question)
        })
}

/// A turn of the main conversation flips `busy` and makes an event only when it changed; an agent's
/// turn is not kept anywhere, so it is always passed on.
fn turn(
    s: &mut Session,
    log: &mut Log,
    out: &mut Vec<Numbered>,
    agent_id: Option<String>,
    busy: bool,
    reason: Option<String>,
    now: u64,
) {
    match &agent_id {
        Some(id) => ensure_agent(s, log, out, id, now),
        None => {
            if s.info.busy == busy {
                return;
            }
            s.info.busy = busy;
        }
    }
    log.push(
        Event::Turn {
            session_id: s.info.session_id.clone(),
            agent_id,
            busy,
            reason,
        },
        out,
    );
}

impl State {
    pub fn new(hub: HubInfo) -> Self {
        Self {
            hub,
            sessions: BTreeMap::new(),
            log: Log {
                buffer: VecDeque::new(),
                next_seq: 1,
            },
        }
    }

    /// The sequence number of the last event made (0 before any).
    pub fn seq(&self) -> u64 {
        self.log.next_seq - 1
    }

    pub fn hello(&mut self, hello: Hello, now: u64) -> Vec<Numbered> {
        let mut out = Vec::new();
        let machine = self.hub.machine.clone();
        let s = self
            .sessions
            .entry(hello.session_id.clone())
            .or_insert_with(|| Session {
                info: SessionInfo {
                    session_id: hello.session_id.clone(),
                    machine,
                    cwd: String::new(),
                    repo_root: None,
                    repo_remote: None,
                    branch: None,
                    tmux_pane: None,
                    tmux: None,
                    name: None,
                    model: None,
                    agent_type: None,
                    first_seen_ms: now,
                    last_hello_ms: now,
                    hellos: 0,
                    connected: true,
                    busy: false,
                    ended: None,
                },
                agents: BTreeMap::new(),
                rings: HashMap::new(),
                seen: HashSet::new(),
                polls: 0,
                last_request_ms: now,
                inactive_since_ms: None,
                mod_started_ms: hello.started_ms,
                questions: BTreeMap::new(),
                settled: VecDeque::new(),
            });
        let new_mod = s.mod_started_ms != hello.started_ms;
        s.mod_started_ms = hello.started_ms;
        let info = &mut s.info;
        info.cwd = hello.cwd;
        info.repo_root = hello.repo_root;
        info.repo_remote = hello.repo_remote;
        info.branch = hello.branch;
        info.tmux_pane = hello.tmux_pane;
        info.tmux = hello.tmux;
        info.model = hello.model.or(info.model.take());
        info.agent_type = hello.agent_type.or(info.agent_type.take());
        info.last_hello_ms = now;
        info.hellos += 1;
        info.ended = None;
        info.connected = true;
        s.last_request_ms = now;
        s.inactive_since_ms = None;
        self.log
            .push(Event::SessionUpdated(s.info.clone()), &mut out);
        // A new copy of the mod (a reload) has lost the hooks that were asking.
        if new_mod {
            abandon_questions(s, &mut self.log, &mut out);
        }
        out
    }

    /// The mod asks for an answer to `req`, opening the question if it is new (or was abandoned).
    /// When the status is `Open` the ask counts as held until [`State::ask_ended`].
    pub fn ask(
        &mut self,
        req: AskRequest,
        now: u64,
    ) -> Result<(AskStatus, Option<Answers>, Vec<Numbered>), Unknown> {
        let s = self.sessions.get_mut(&req.session_id).ok_or(Unknown)?;
        let mut out = Vec::new();
        touch_session(s, &mut self.log, &mut out, now);
        if s.info.ended.is_some() {
            return Ok((AskStatus::Closed, None, out));
        }
        if let Some(asked) = s.questions.get_mut(&req.question_id) {
            asked.holds += 1;
            asked.last_ask_ms = now;
            return Ok((AskStatus::Open, None, out));
        }
        match settled(s, &req.question_id) {
            Some(done) if done.outcome == QuestionOutcome::Answered => {
                return Ok((AskStatus::Answered, done.answers.clone(), out));
            }
            Some(done) if done.outcome != QuestionOutcome::Gone => {
                return Ok((AskStatus::Closed, None, out));
            }
            _ => {}
        }
        let open = OpenQuestion {
            session_id: req.session_id,
            question_id: req.question_id.clone(),
            agent_id: req.agent_id,
            questions: req.questions,
            asked_ms: now,
        };
        s.questions.insert(
            req.question_id,
            Asked {
                open: open.clone(),
                holds: 1,
                last_ask_ms: now,
            },
        );
        self.log.push(Event::QuestionOpened(open), &mut out);
        Ok((AskStatus::Open, None, out))
    }

    /// Where a question stands for the mod, with no side effects. `None`: unknown session.
    pub fn ask_status(
        &self,
        session_id: &str,
        question_id: &str,
    ) -> Option<(AskStatus, Option<Answers>)> {
        let s = self.sessions.get(session_id)?;
        if s.questions.contains_key(question_id) {
            return Some((AskStatus::Open, None));
        }
        Some(match settled(s, question_id) {
            Some(done) if done.outcome == QuestionOutcome::Answered => {
                (AskStatus::Answered, done.answers.clone())
            }
            _ => (AskStatus::Closed, None),
        })
    }

    /// A held ask ended. `dropped`: the mod went away before the hub answered (an aborted turn or a
    /// reload closes the fetch), which abandons the question when no other ask for it is held.
    pub fn ask_ended(
        &mut self,
        session_id: &str,
        question_id: &str,
        dropped: bool,
        now: u64,
    ) -> Vec<Numbered> {
        let mut out = Vec::new();
        let Some(s) = self.sessions.get_mut(session_id) else {
            return out;
        };
        let Some(asked) = s.questions.get_mut(question_id) else {
            return out;
        };
        asked.holds = asked.holds.saturating_sub(1);
        asked.last_ask_ms = now;
        if dropped && asked.holds == 0 {
            close_question(
                s,
                &mut self.log,
                &mut out,
                question_id,
                QuestionOutcome::Gone,
                None,
                None,
            );
        }
        out
    }

    /// A client's answer. Accepted only while the question is open: the first answer wins.
    pub fn answer(
        &mut self,
        session_id: &str,
        question_id: &str,
        answers: Answers,
        by: &str,
    ) -> Result<Vec<Numbered>, AnswerError> {
        let s = self
            .sessions
            .get_mut(session_id)
            .ok_or(AnswerError::UnknownSession)?;
        let Some(asked) = s.questions.get(question_id) else {
            return Err(if settled(s, question_id).is_some() {
                AnswerError::Stale
            } else {
                AnswerError::UnknownQuestion
            });
        };
        if !valid_answers(&asked.open, &answers) {
            return Err(AnswerError::BadAnswer);
        }
        let mut out = Vec::new();
        close_question(
            s,
            &mut self.log,
            &mut out,
            question_id,
            QuestionOutcome::Answered,
            Some(answers),
            Some(by.to_string()),
        );
        Ok(out)
    }

    pub fn apply(&mut self, batch: EventBatch, now: u64) -> Result<Vec<Numbered>, Unknown> {
        let s = self.sessions.get_mut(&batch.session_id).ok_or(Unknown)?;
        let mut out = Vec::new();
        touch_session(s, &mut self.log, &mut out, now);
        if batch.dropped > 0 {
            self.log.push(
                Event::Gap {
                    session_id: batch.session_id,
                    dropped: batch.dropped,
                },
                &mut out,
            );
        }
        for ev in batch.events {
            apply_event(s, &mut self.log, &mut out, ev, now);
        }
        Ok(out)
    }

    /// Counts as a mod request: `None` when the session is unknown, else the events it made
    /// (a disconnected session turns connected again).
    pub fn touch(&mut self, session_id: &str, now: u64) -> Option<Vec<Numbered>> {
        let s = self.sessions.get_mut(session_id)?;
        let mut out = Vec::new();
        touch_session(s, &mut self.log, &mut out, now);
        Some(out)
    }

    pub fn poll_started(&mut self, session_id: &str, now: u64) -> Option<Vec<Numbered>> {
        let out = self.touch(session_id, now)?;
        self.sessions.get_mut(session_id)?.polls += 1;
        Some(out)
    }

    pub fn poll_ended(&mut self, session_id: &str, now: u64) -> Option<Vec<Numbered>> {
        let out = self.touch(session_id, now)?;
        let s = self.sessions.get_mut(session_id)?;
        s.polls = s.polls.saturating_sub(1);
        Some(out)
    }

    /// Sets the session's title. `None` when the session is unknown.
    pub fn set_name(&mut self, session_id: &str, name: Option<String>) -> Option<Vec<Numbered>> {
        let s = self.sessions.get_mut(session_id)?;
        let mut out = Vec::new();
        if s.info.name != name {
            s.info.name = name;
            self.log
                .push(Event::SessionUpdated(s.info.clone()), &mut out);
        }
        Some(out)
    }

    pub fn sweep(&mut self, now: u64) -> Vec<Numbered> {
        let mut out = Vec::new();
        let mut remove = Vec::new();
        for (id, s) in &mut self.sessions {
            let idle: Vec<String> = s
                .questions
                .iter()
                .filter(|(_, q)| {
                    q.holds == 0 && now.saturating_sub(q.last_ask_ms) >= QUESTION_IDLE_MS
                })
                .map(|(id, _)| id.clone())
                .collect();
            for question_id in idle {
                close_question(
                    s,
                    &mut self.log,
                    &mut out,
                    &question_id,
                    QuestionOutcome::Gone,
                    None,
                    None,
                );
            }
            if s.info.connected
                && s.polls == 0
                && now.saturating_sub(s.last_request_ms) >= DISCONNECT_AFTER_MS
            {
                s.info.connected = false;
                s.inactive_since_ms = Some(now);
                self.log
                    .push(Event::SessionUpdated(s.info.clone()), &mut out);
            } else if let Some(since) = s.inactive_since_ms
                && !s.info.connected
                && now.saturating_sub(since) >= REMOVE_AFTER_MS
            {
                remove.push(id.clone());
            }
        }
        for id in remove {
            self.sessions.remove(&id);
            self.log
                .push(Event::SessionRemoved { session_id: id }, &mut out);
        }
        out
    }

    /// Rows of every conversation of a session come in `at_ms` order, ties kept as stored.
    pub fn snapshot(&self) -> ServerMsg {
        let sessions = self
            .sessions
            .values()
            .map(|s| {
                let mut keys: Vec<&Option<String>> = s.rings.keys().collect();
                keys.sort();
                let mut rows: Vec<Row> = keys
                    .into_iter()
                    .flat_map(|k| s.rings[k].iter().cloned())
                    .collect();
                rows.sort_by_key(|r| r.at_ms);
                let mut questions: Vec<OpenQuestion> =
                    s.questions.values().map(|q| q.open.clone()).collect();
                questions.sort_by_key(|q| q.asked_ms);
                SessionState {
                    info: s.info.clone(),
                    agents: s.agents.values().cloned().collect(),
                    rows,
                    questions,
                }
            })
            .collect();
        ServerMsg::Snapshot {
            hub: self.hub.clone(),
            seq: self.seq(),
            sessions,
        }
    }

    /// The events after `seq`, or `None` when some of them have left the buffer (or `seq` is ahead
    /// of the hub's, as after a restart).
    pub fn events_since(&self, seq: u64) -> Option<Vec<Numbered>> {
        let last = self.seq();
        if seq > last {
            return None;
        }
        if seq == last {
            return Some(Vec::new());
        }
        let first = self.log.buffer.front()?.0;
        if seq + 1 < first {
            return None;
        }
        Some(
            self.log
                .buffer
                .iter()
                .filter(|(n, _)| *n > seq)
                .cloned()
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Block, Role};

    fn state() -> State {
        State::new(HubInfo {
            machine: "box".into(),
            hub_id: "h1".into(),
            run_id: "r1".into(),
            started_ms: 0,
            version: "0".into(),
        })
    }

    fn hello(id: &str) -> Hello {
        Hello {
            session_id: id.into(),
            cwd: "/w".into(),
            repo_root: None,
            repo_remote: None,
            branch: Some("main".into()),
            tmux_pane: None,
            tmux: None,
            transcript_path: None,
            model: Some("opus".into()),
            agent_type: None,
            mod_version: "0.1".into(),
            started_ms: 0,
        }
    }

    fn row(uuid: &str, agent: Option<&str>, at: u64) -> ModEvent {
        ModEvent::Row(Row {
            uuid: uuid.into(),
            agent_id: agent.map(Into::into),
            at_ms: at,
            role: Role::Assistant,
            door: "t".into(),
            is_meta: false,
            name: None,
            blocks: vec![Block::Text {
                text: uuid.into(),
                truncated: false,
            }],
        })
    }

    fn agent(id: &str, status: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            parent_id: None,
            agent_type: "Explore".into(),
            description: "d".into(),
            name: None,
            status: status.into(),
            label: None,
            model: None,
            started_ms: None,
        }
    }

    fn batch(id: &str, events: Vec<ModEvent>) -> EventBatch {
        EventBatch {
            session_id: id.into(),
            events,
            dropped: 0,
        }
    }

    fn snap(st: &State) -> Vec<SessionState> {
        match st.snapshot() {
            ServerMsg::Snapshot { sessions, .. } => sessions,
            _ => unreachable!(),
        }
    }

    fn info_of(ev: &Numbered) -> &SessionInfo {
        match &ev.1 {
            Event::SessionUpdated(i) => i,
            other => panic!("not SessionUpdated: {other:?}"),
        }
    }

    #[test]
    fn first_hello() {
        let mut st = state();
        let out = st.hello(hello("s1"), 1000);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, 1);
        let i = info_of(&out[0]);
        assert_eq!(i.machine, "box");
        assert_eq!(i.hellos, 1);
        assert_eq!(i.first_seen_ms, 1000);
        assert!(i.connected && !i.busy && i.ended.is_none());
        assert_eq!(st.seq(), 1);
    }

    #[test]
    fn re_hello_keeps_agents_and_rows_and_bumps_hellos() {
        let mut st = state();
        st.hello(hello("s1"), 1000);
        st.apply(
            batch(
                "s1",
                vec![
                    ModEvent::Agent(agent("a1", "running")),
                    row("u1", None, 1),
                    row("u2", Some("a1"), 2),
                ],
            ),
            1100,
        )
        .unwrap();
        let out = st.hello(hello("s1"), 2000);
        let i = info_of(&out[0]);
        assert_eq!(i.hellos, 2);
        assert_eq!(i.first_seen_ms, 1000);
        assert_eq!(i.last_hello_ms, 2000);
        let s = &snap(&st)[0];
        assert_eq!(s.agents.len(), 1);
        assert_eq!(s.rows.len(), 2);
    }

    #[test]
    fn rows_land_in_their_rings_and_stay_at_the_cap() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        let mut evs = vec![ModEvent::Agent(agent("a1", "running"))];
        for n in 0..250 {
            evs.push(row(&format!("m{n}"), None, n));
            evs.push(row(&format!("a{n}"), Some("a1"), 1000 + n));
        }
        st.apply(batch("s1", evs), 1).unwrap();
        let s = &st.sessions["s1"];
        assert_eq!(s.rings[&None].len(), ROWS_PER_CONVERSATION);
        assert_eq!(
            s.rings[&Some("a1".to_string())].len(),
            ROWS_PER_CONVERSATION
        );
        assert_eq!(s.seen.len(), 2 * ROWS_PER_CONVERSATION);
        assert_eq!(s.rings[&None].front().unwrap().uuid, "m50");
        assert!(!s.seen.contains("m49"));
        let rows = &snap(&st)[0].rows;
        assert_eq!(rows.len(), 400);
        assert!(rows.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
        // An evicted uuid is accepted again.
        let out = st
            .apply(batch("s1", vec![row("m0", None, 5000)]), 2)
            .unwrap();
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn duplicate_uuid_makes_no_event() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        let first = st.apply(batch("s1", vec![row("u1", None, 1)]), 1).unwrap();
        assert_eq!(first.len(), 1);
        let seq = st.seq();
        let again = st.apply(batch("s1", vec![row("u1", None, 1)]), 2).unwrap();
        assert!(again.is_empty());
        assert_eq!(st.seq(), seq);
        assert_eq!(snap(&st)[0].rows.len(), 1);
    }

    #[test]
    fn missing_agent_is_kept_and_its_end_recorded_once() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.apply(
            batch("s1", vec![ModEvent::Agent(agent("a1", "running"))]),
            10,
        )
        .unwrap();
        st.apply(
            batch("s1", vec![ModEvent::Agent(agent("a2", "running"))]),
            20,
        )
        .unwrap();
        assert_eq!(snap(&st)[0].agents.len(), 2);

        let out = st
            .apply(
                batch("s1", vec![ModEvent::Agent(agent("a1", "completed"))]),
                30,
            )
            .unwrap();
        assert_eq!(out.len(), 1);
        let a1 = |st: &State| st.sessions["s1"].agents["a1"].clone();
        assert_eq!(a1(&st).ended_ms, Some(30));

        // Same status again: nothing. A later failed status doesn't move the end.
        let out = st
            .apply(
                batch("s1", vec![ModEvent::Agent(agent("a1", "completed"))]),
                40,
            )
            .unwrap();
        assert!(out.is_empty());
        st.apply(
            batch("s1", vec![ModEvent::Agent(agent("a1", "failed"))]),
            50,
        )
        .unwrap();
        assert_eq!(a1(&st).ended_ms, Some(30));

        let report = ModEvent::AgentReport {
            agent_id: "a2".into(),
            status: "done".into(),
            at_ms: 77,
        };
        st.apply(batch("s1", vec![report.clone()]), 60).unwrap();
        let a2 = st.sessions["s1"].agents["a2"].clone();
        assert_eq!(a2.report_status.as_deref(), Some("done"));
        assert_eq!(a2.ended_ms, Some(77));
        assert!(st.apply(batch("s1", vec![report]), 70).unwrap().is_empty());
    }

    #[test]
    fn unlisted_agent_on_a_row_or_turn_is_created_unknown() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        let out = st
            .apply(batch("s1", vec![row("u1", Some("x"), 1)]), 5)
            .unwrap();
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[0].1, Event::AgentUpdated { agent, .. }
            if agent.info.agent_type == "unknown" && agent.first_seen_ms == 5));
        st.apply(
            batch(
                "s1",
                vec![ModEvent::TurnStart {
                    agent_id: Some("y".into()),
                    at_ms: 1,
                }],
            ),
            6,
        )
        .unwrap();
        assert_eq!(snap(&st)[0].agents.len(), 2);
    }

    #[test]
    fn busy_follows_main_turns_only() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        let start = |agent: Option<&str>| ModEvent::TurnStart {
            agent_id: agent.map(Into::into),
            at_ms: 1,
        };
        let end = |agent: Option<&str>| ModEvent::TurnEnd {
            agent_id: agent.map(Into::into),
            reason: Some("stop".into()),
            at_ms: 2,
        };
        st.apply(batch("s1", vec![start(Some("a1"))]), 1).unwrap();
        assert!(!st.sessions["s1"].info.busy);
        let out = st.apply(batch("s1", vec![start(None)]), 2).unwrap();
        assert!(st.sessions["s1"].info.busy);
        assert!(matches!(&out[0].1, Event::Turn { busy: true, .. }));
        st.apply(batch("s1", vec![end(Some("a1"))]), 3).unwrap();
        assert!(st.sessions["s1"].info.busy);
        // A repeated main start changes nothing.
        assert!(
            st.apply(batch("s1", vec![start(None)]), 4)
                .unwrap()
                .is_empty()
        );
        let out = st.apply(batch("s1", vec![end(None)]), 5).unwrap();
        assert!(!st.sessions["s1"].info.busy);
        assert!(
            matches!(&out[0].1, Event::Turn { busy: false, reason: Some(r), .. } if r == "stop")
        );
    }

    #[test]
    fn event_buffer_wraps_and_events_since_answers_none_for_a_dropped_seq() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        for n in 0..(EVENT_BUFFER as u64 + 100) {
            st.apply(batch("s1", vec![row(&format!("u{n}"), None, n)]), 1)
                .unwrap();
        }
        let last = st.seq();
        assert_eq!(last, EVENT_BUFFER as u64 + 101);
        assert_eq!(st.log.buffer.len(), EVENT_BUFFER);
        let first = last - EVENT_BUFFER as u64 + 1;
        assert_eq!(st.events_since(last), Some(vec![]));
        assert_eq!(st.events_since(last - 3).unwrap().len(), 3);
        assert_eq!(st.events_since(first - 1).unwrap().len(), EVENT_BUFFER);
        assert_eq!(st.events_since(first - 2), None);
        assert_eq!(st.events_since(0), None);
        assert_eq!(st.events_since(last + 1), None);
    }

    #[test]
    fn sweep_disconnects_and_removes_on_the_stated_times() {
        let mut st = state();
        st.hello(hello("s1"), 1000);
        assert!(st.sweep(1000 + DISCONNECT_AFTER_MS - 1).is_empty());
        let out = st.sweep(1000 + DISCONNECT_AFTER_MS);
        assert_eq!(out.len(), 1);
        assert!(!info_of(&out[0]).connected);
        let gone_at = 1000 + DISCONNECT_AFTER_MS;
        assert!(st.sweep(gone_at + REMOVE_AFTER_MS - 1).is_empty());
        let out = st.sweep(gone_at + REMOVE_AFTER_MS);
        assert!(matches!(&out[0].1, Event::SessionRemoved { session_id } if session_id == "s1"));
        assert!(snap(&st).is_empty());

        // An ended session is removed an hour after the end.
        st.hello(hello("s2"), 0);
        st.apply(
            batch(
                "s2",
                vec![ModEvent::End {
                    reason: None,
                    at_ms: 5,
                }],
            ),
            10,
        )
        .unwrap();
        assert!(st.sweep(10 + REMOVE_AFTER_MS - 1).is_empty());
        assert_eq!(st.sweep(10 + REMOVE_AFTER_MS).len(), 1);
    }

    #[test]
    fn a_held_poll_keeps_a_session_connected() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        assert!(st.poll_started("s1", 0).unwrap().is_empty());
        assert!(st.sweep(10 * DISCONNECT_AFTER_MS).is_empty());
        assert!(st.sessions["s1"].info.connected);
        st.poll_ended("s1", 10 * DISCONNECT_AFTER_MS).unwrap();
        assert!(st.sweep(11 * DISCONNECT_AFTER_MS - 1).is_empty());
        assert_eq!(st.sweep(11 * DISCONNECT_AFTER_MS).len(), 1);
    }

    #[test]
    fn touch_reconnects_a_disconnected_session() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.sweep(DISCONNECT_AFTER_MS);
        let out = st.touch("s1", DISCONNECT_AFTER_MS + 1).unwrap();
        assert_eq!(out.len(), 1);
        assert!(info_of(&out[0]).connected);
        assert!(st.touch("s1", DISCONNECT_AFTER_MS + 2).unwrap().is_empty());
    }

    #[test]
    fn unknown_session_in_apply_and_touch() {
        let mut st = state();
        assert_eq!(st.apply(batch("nope", vec![]), 0), Err(Unknown));
        assert!(st.touch("nope", 0).is_none());
        assert!(st.poll_started("nope", 0).is_none());
        assert_eq!(st.seq(), 0);
    }

    #[test]
    fn end_then_hello() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.apply(batch("s1", vec![row("u1", None, 1)]), 1).unwrap();
        let out = st
            .apply(
                batch(
                    "s1",
                    vec![ModEvent::End {
                        reason: Some("exit".into()),
                        at_ms: 9,
                    }],
                ),
                9,
            )
            .unwrap();
        let i = info_of(&out[0]);
        assert!(!i.connected);
        assert_eq!(i.ended.as_ref().unwrap().reason.as_deref(), Some("exit"));
        // A request after the end doesn't reconnect it.
        assert!(st.touch("s1", 10).unwrap().is_empty());
        assert!(!st.sessions["s1"].info.connected);

        let out = st.hello(hello("s1"), 20);
        let i = info_of(&out[0]);
        assert!(i.ended.is_none() && i.connected);
        assert_eq!(i.hellos, 2);
        assert_eq!(snap(&st)[0].rows.len(), 1);
    }

    #[test]
    fn dropped_makes_a_gap_and_set_name_only_on_change() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        let mut b = batch("s1", vec![]);
        b.dropped = 4;
        let out = st.apply(b, 1).unwrap();
        assert!(matches!(&out[0].1, Event::Gap { dropped: 4, .. }));
        assert_eq!(st.set_name("s1", Some("t".into())).unwrap().len(), 1);
        assert!(st.set_name("s1", Some("t".into())).unwrap().is_empty());
        assert!(st.set_name("nope", None).is_none());
    }

    fn ask_req(session: &str, id: &str) -> AskRequest {
        AskRequest {
            session_id: session.into(),
            question_id: id.into(),
            agent_id: None,
            questions: vec![
                serde_json::from_value(serde_json::json!({
                    "question": "Which colour?", "header": "Colour",
                    "options": [{"label": "Red"}, {"label": "Blue"}]
                }))
                .unwrap(),
            ],
        }
    }

    fn answers(text: &str) -> Answers {
        Answers::from([("Which colour?".to_string(), text.to_string())])
    }

    fn done(id: &str, by: QuestionSide, answer: Option<&str>) -> ModEvent {
        ModEvent::QuestionDone {
            question_id: id.into(),
            by,
            answers: answer.map(answers),
            at_ms: 0,
        }
    }

    fn closed(ev: &Numbered) -> (QuestionOutcome, Option<Answers>, Option<String>) {
        match &ev.1 {
            Event::QuestionClosed {
                outcome,
                answers,
                by,
                ..
            } => (*outcome, answers.clone(), by.clone()),
            other => panic!("not QuestionClosed: {other:?}"),
        }
    }

    fn open_ids(st: &State) -> Vec<String> {
        snap(st)[0]
            .questions
            .iter()
            .map(|q| q.question_id.clone())
            .collect()
    }

    #[test]
    fn an_ask_opens_a_question_once_and_the_snapshot_lists_it() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        let (status, _, out) = st.ask(ask_req("s1", "q1"), 10).unwrap();
        assert_eq!(status, AskStatus::Open);
        assert!(matches!(&out[0].1, Event::QuestionOpened(q) if q.question_id == "q1"));
        st.ask_ended("s1", "q1", false, 20);
        let (status, _, out) = st.ask(ask_req("s1", "q1"), 30).unwrap();
        assert_eq!(status, AskStatus::Open);
        assert!(out.is_empty());
        st.ask(ask_req("s1", "q0"), 40).unwrap();
        assert_eq!(open_ids(&st), vec!["q1", "q0"]);
        assert!(st.ask(ask_req("nope", "q1"), 0).is_err());
    }

    #[test]
    fn the_first_answer_wins_and_a_later_one_is_stale() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        let out = st.answer("s1", "q1", answers("Blue"), "phone").unwrap();
        let (outcome, given, by) = closed(&out[0]);
        assert_eq!(outcome, QuestionOutcome::Answered);
        assert_eq!(given, Some(answers("Blue")));
        assert_eq!(by.as_deref(), Some("phone"));
        assert!(open_ids(&st).is_empty());
        assert_eq!(
            st.ask_status("s1", "q1"),
            Some((AskStatus::Answered, Some(answers("Blue"))))
        );
        // The mod's next ask, had it missed the wake-up, still gets the answer.
        let (status, given, _) = st.ask(ask_req("s1", "q1"), 20).unwrap();
        assert_eq!(
            (status, given),
            (AskStatus::Answered, Some(answers("Blue")))
        );
        assert_eq!(
            st.answer("s1", "q1", answers("Red"), "tablet"),
            Err(AnswerError::Stale)
        );
        // The mod confirms what reached the model: nothing new.
        let out = st
            .apply(
                batch("s1", vec![done("q1", QuestionSide::Hub, Some("Blue"))]),
                30,
            )
            .unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn an_answer_in_the_terminal_closes_it_and_a_late_client_is_stale() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        let out = st
            .apply(
                batch("s1", vec![done("q1", QuestionSide::Terminal, Some("Red"))]),
                20,
            )
            .unwrap();
        let (outcome, given, _) = closed(&out[0]);
        assert_eq!(outcome, QuestionOutcome::AnsweredInTerminal);
        assert_eq!(given, Some(answers("Red")));
        assert_eq!(
            st.answer("s1", "q1", answers("Blue"), "phone"),
            Err(AnswerError::Stale)
        );
        assert_eq!(st.ask_status("s1", "q1"), Some((AskStatus::Closed, None)));
        // The held ask that lost ends normally and changes nothing.
        assert!(st.ask_ended("s1", "q1", false, 30).is_empty());
    }

    #[test]
    fn the_terminal_winning_in_the_same_moment_corrects_an_accepted_answer() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        st.answer("s1", "q1", answers("Blue"), "phone").unwrap();
        let out = st
            .apply(
                batch("s1", vec![done("q1", QuestionSide::Terminal, Some("Red"))]),
                20,
            )
            .unwrap();
        let (outcome, given, by) = closed(&out[0]);
        assert_eq!(outcome, QuestionOutcome::AnsweredInTerminal);
        assert_eq!(given, Some(answers("Red")));
        assert_eq!(by, None);
    }

    #[test]
    fn bad_and_unknown_answers_are_refused() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        let wrong_key = Answers::from([("Which size?".to_string(), "L".to_string())]);
        assert_eq!(
            st.answer("s1", "q1", wrong_key, "p"),
            Err(AnswerError::BadAnswer)
        );
        assert_eq!(
            st.answer("s1", "q1", answers("  "), "p"),
            Err(AnswerError::BadAnswer)
        );
        assert_eq!(
            st.answer("s1", "q1", Answers::new(), "p"),
            Err(AnswerError::BadAnswer)
        );
        assert_eq!(
            st.answer("s1", "q9", answers("Red"), "p"),
            Err(AnswerError::UnknownQuestion)
        );
        assert_eq!(
            st.answer("s9", "q1", answers("Red"), "p"),
            Err(AnswerError::UnknownSession)
        );
        // Free text, the "Other" answer, is fine.
        assert!(st.answer("s1", "q1", answers("Green, please"), "p").is_ok());
    }

    #[test]
    fn a_dropped_ask_abandons_the_question_and_a_new_ask_reopens_it() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        // Two held at once: dropping one leaves it open.
        st.ask(ask_req("s1", "q1"), 11).unwrap();
        assert!(st.ask_ended("s1", "q1", true, 12).is_empty());
        let out = st.ask_ended("s1", "q1", true, 13);
        assert_eq!(closed(&out[0]).0, QuestionOutcome::Gone);
        assert_eq!(
            st.answer("s1", "q1", answers("Red"), "p"),
            Err(AnswerError::Stale)
        );
        let (status, _, out) = st.ask(ask_req("s1", "q1"), 14).unwrap();
        assert_eq!(status, AskStatus::Open);
        assert!(matches!(&out[0].1, Event::QuestionOpened(_)));
    }

    #[test]
    fn an_abort_closes_it_and_stops_the_asks() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        let out = st
            .apply(
                batch("s1", vec![done("q1", QuestionSide::Aborted, None)]),
                20,
            )
            .unwrap();
        assert_eq!(closed(&out[0]).0, QuestionOutcome::Aborted);
        let (status, _, out) = st.ask(ask_req("s1", "q1"), 30).unwrap();
        assert_eq!(status, AskStatus::Closed);
        assert!(out.is_empty());
    }

    #[test]
    fn a_reload_the_end_and_idleness_abandon_questions() {
        let mut st = state();
        st.hello(hello("s1"), 0);
        st.ask(ask_req("s1", "q1"), 10).unwrap();
        // The same copy of the mod saying hello again (after a failed fetch) keeps it.
        let out = st.hello(hello("s1"), 20);
        assert_eq!(out.len(), 1);
        let mut reloaded = hello("s1");
        reloaded.started_ms = 99;
        let out = st.hello(reloaded, 30);
        assert_eq!(closed(&out[1]).0, QuestionOutcome::Gone);

        st.ask(ask_req("s1", "q2"), 40).unwrap();
        let out = st
            .apply(
                batch(
                    "s1",
                    vec![ModEvent::End {
                        reason: None,
                        at_ms: 0,
                    }],
                ),
                50,
            )
            .unwrap();
        assert_eq!(closed(&out[0]).0, QuestionOutcome::Gone);
        let (status, _, _) = st.ask(ask_req("s1", "q3"), 60).unwrap();
        assert_eq!(status, AskStatus::Closed);

        let mut st = state();
        st.hello(hello("s2"), 0);
        st.ask(ask_req("s2", "q1"), 100).unwrap();
        // Held asks keep it open however long; idleness counts from the last one's end.
        let long = 100 + 3 * QUESTION_IDLE_MS;
        assert!(st.sweep(long).is_empty());
        st.ask_ended("s2", "q1", false, long);
        assert!(st.sweep(long + QUESTION_IDLE_MS - 1).is_empty());
        let out = st.sweep(long + QUESTION_IDLE_MS);
        assert_eq!(closed(&out[0]).0, QuestionOutcome::Gone);
    }
}
