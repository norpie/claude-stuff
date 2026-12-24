//! One hub's sessions kept up to date from the hub's messages: the board, the open questions and
//! the transcripts' rows, and the views the page renders from them.

use std::collections::{BTreeMap, BTreeSet};

use claude_hub::protocol::{
    Action, Agent, Answers, BackendOptions, BackgroundTask, ClientMsg, ContextInfo, Event,
    HistoryPage, OpenQuestion, QueueProject, Row, ServerMsg, SessionInfo, SpendInfo, StartOptions,
    TokenUsage, model_label,
};
use claude_transcript::backends;
use claude_transcript::orchestrator;
use claude_transcript::running::cron_words;
use serde::Serialize;

use crate::commands::Commands;
use crate::transcript::{self, Conversation, Item, Older, PageOutcome, Sent, Settled};

#[derive(Debug, Clone)]
struct Session {
    info: SessionInfo,
    agents: BTreeMap<String, Agent>,
    /// Busy flags of agents (not the main conversation) from `Turn` events.
    agent_busy: BTreeMap<String, bool>,
    /// Rows by conversation: `None` is the session's own, else an agent's id.
    conversations: BTreeMap<Option<String>, Conversation>,
    /// Open questions by id.
    open: BTreeMap<String, OpenQuestion>,
    /// How closed questions ended, as far as this app saw.
    settled: BTreeMap<String, Settled>,
    /// This app's answers and the hub's replies to them.
    sent: BTreeMap<String, Sent>,
    commands: Commands,
}

impl Session {
    fn new(info: SessionInfo) -> Session {
        Session {
            info,
            agents: BTreeMap::new(),
            agent_busy: BTreeMap::new(),
            conversations: BTreeMap::new(),
            open: BTreeMap::new(),
            settled: BTreeMap::new(),
            sent: BTreeMap::new(),
            commands: Commands::default(),
        }
    }
}

/// What a message changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changed {
    /// The board or the inbox.
    pub board: bool,
    /// A transcript: its rows, questions, agents or the session's state.
    pub transcript: bool,
}

impl Changed {
    pub const NONE: Changed = Changed {
        board: false,
        transcript: false,
    };
    pub const BOTH: Changed = Changed {
        board: true,
        transcript: true,
    };
    pub const TRANSCRIPT: Changed = Changed {
        board: false,
        transcript: true,
    };

    fn both_if(yes: bool) -> Changed {
        if yes { Changed::BOTH } else { Changed::NONE }
    }
}

#[derive(Debug, Clone, Default)]
pub struct HubBoard {
    sessions: BTreeMap<String, Session>,
    /// The hub run the sessions came from: a new one means the hub restarted.
    run_id: Option<String>,
    /// What the hub offers beyond the base protocol, from its last snapshot.
    features: Vec<String>,
    /// Requests for older rows to send, made while applying the hub's messages.
    asks: Vec<OlderAsk>,
    /// The hub's backends from its last roots reply: a session carries only its backend's id.
    backends: Vec<BackendOptions>,
    /// The roots were asked for on this connection, for those names.
    asked_backends: bool,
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

impl HubBoard {
    pub fn features(&self) -> &[String] {
        &self.features
    }

    /// None when the hub offers no orchestrator, else its row's session if one runs.
    pub fn orchestrator(&self) -> Option<Option<&str>> {
        orchestrator::offered(&self.features).then(|| {
            orchestrator::running(self.sessions.values().map(|s| &s.info))
                .map(|info| info.session_id.as_str())
        })
    }

    /// Applies a message from the hub and says what it changed.
    pub fn apply(&mut self, msg: &ServerMsg) -> Changed {
        match msg {
            ServerMsg::Snapshot { hub, sessions, .. } => {
                let restarted = self.run_id.as_ref().is_some_and(|r| *r != hub.run_id);
                self.run_id = Some(hub.run_id.clone());
                self.features = hub.features.clone();
                self.asked_backends = false;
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
                        .map(|a| (a.info.id.clone(), true))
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
                        session.sent = before.sent;
                        session.commands = before.commands;
                        if restarted {
                            session.commands.hub_restarted();
                        }
                    }
                    self.sessions.insert(id, session);
                }
                Changed::BOTH
            }
            ServerMsg::Event { event, .. } => self.apply_event(event),
            ServerMsg::Roots(options) => {
                let changed = self.backends != options.backends;
                self.backends.clone_from(&options.backends);
                Changed::both_if(changed)
            }
            ServerMsg::History(page) => self.apply_page(page),
            ServerMsg::AnswerResult {
                session_id,
                question_id,
                accepted,
                reason,
            } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    let sent = if *accepted {
                        Sent::Accepted
                    } else {
                        Sent::Refused {
                            reason: reason.clone().unwrap_or_else(|| "refused".into()),
                        }
                    };
                    s.sent.insert(question_id.clone(), sent);
                    Changed::BOTH
                }
                None => Changed::NONE,
            },
            ServerMsg::Command(info) => match self.sessions.get_mut(&info.session_id) {
                Some(s) => {
                    if s.commands.apply(info) {
                        Changed::TRANSCRIPT
                    } else {
                        Changed::NONE
                    }
                }
                None => Changed::NONE,
            },
            _ => Changed::NONE,
        }
    }

    /// Whether to ask the hub for its roots now, to name the backend of a session that isn't
    /// Claude's: true once a connection.
    pub fn wants_backend_names(&mut self) -> bool {
        let wants = !self.asked_backends
            && self
                .sessions
                .values()
                .any(|s| backends::other(Some(&s.info.backend)).is_some());
        self.asked_backends |= wants;
        wants
    }

    fn backend_of(&self, info: &SessionInfo) -> Option<BackendView> {
        let id = backends::other(Some(&info.backend))?;
        let options = StartOptions {
            roots: Vec::new(),
            models: Vec::new(),
            default_model: None,
            backends: self.backends.clone(),
        };
        Some(BackendView {
            id: id.to_string(),
            name: backends::name(Some(&options), id),
        })
    }

    fn apply_event(&mut self, event: &Event) -> Changed {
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
                Changed::BOTH
            }
            Event::SessionRemoved { session_id } => {
                Changed::both_if(self.sessions.remove(session_id).is_some())
            }
            Event::AgentUpdated { session_id, agent } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    if finished(agent) {
                        s.agent_busy.remove(&agent.info.id);
                    } else if agent.busy {
                        s.agent_busy.insert(agent.info.id.clone(), true);
                    }
                    s.agents.insert(agent.info.id.clone(), agent.clone());
                    Changed::BOTH
                }
                None => Changed::NONE,
            },
            Event::Turn {
                session_id,
                agent_id,
                busy,
                at_ms,
                ..
            } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    let moved = at_ms.is_some() && at_ms != &s.info.active_ms;
                    s.info.active_ms = at_ms.or(s.info.active_ms);
                    Changed::both_if(
                        match agent_id {
                            Some(id) => s.agent_busy.insert(id.clone(), *busy) != Some(*busy),
                            None => std::mem::replace(&mut s.info.busy, *busy) != *busy,
                        } || moved,
                    )
                }
                None => Changed::NONE,
            },
            Event::Row { session_id, row } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    let added = s
                        .conversations
                        .entry(row.agent_id.clone())
                        .or_default()
                        .push(row.clone());
                    if added {
                        Changed::TRANSCRIPT
                    } else {
                        Changed::NONE
                    }
                }
                None => Changed::NONE,
            },
            Event::Gap {
                session_id,
                dropped,
            } => match self.sessions.get_mut(session_id) {
                Some(s) => {
                    s.conversations.entry(None).or_default().gap(*dropped);
                    Changed::TRANSCRIPT
                }
                None => Changed::NONE,
            },
            Event::QuestionOpened(q) => match self.sessions.get_mut(&q.session_id) {
                Some(s) => {
                    s.settled.remove(&q.question_id);
                    s.open.insert(q.question_id.clone(), q.clone());
                    Changed::BOTH
                }
                None => Changed::NONE,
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
                    Changed::BOTH
                }
                None => Changed::NONE,
            },
            Event::Notification(_) | Event::NotificationWithdrawn { .. } => Changed::NONE,
        }
    }

    fn apply_page(&mut self, page: &HistoryPage) -> Changed {
        let Some(conversation) = self
            .sessions
            .get_mut(&page.session_id)
            .and_then(|s| s.conversations.get_mut(&page.agent_id))
        else {
            return Changed::NONE;
        };
        match conversation.apply_page(page) {
            PageOutcome::Ignored => Changed::NONE,
            PageOutcome::Applied => Changed::TRANSCRIPT,
            PageOutcome::Retry { before, ask } => {
                self.asks.push(OlderAsk {
                    session_id: page.session_id.clone(),
                    agent_id: page.agent_id.clone(),
                    before,
                    ask,
                });
                Changed::TRANSCRIPT
            }
        }
    }

    /// Starts a request for the conversation's next older page, unless one is out or its start
    /// is here.
    pub fn ask_older(&mut self, session_id: &str, agent_id: Option<&str>) -> Option<OlderAsk> {
        let s = self.sessions.get_mut(session_id)?;
        let key = agent_id.map(str::to_string);
        let (before, ask) = s.conversations.entry(key).or_default().ask_older()?;
        Some(OlderAsk {
            session_id: session_id.to_string(),
            agent_id: agent_id.map(str::to_string),
            before,
            ask,
        })
    }

    /// Requests made while applying messages (a retry before another row), to send.
    pub fn take_asks(&mut self) -> Vec<OlderAsk> {
        std::mem::take(&mut self.asks)
    }

    /// A request that will get no answer: `reason` None when it can be asked again (it was lost
    /// with the connection), else why the hub can't page. Returns whether it was still out.
    pub fn no_answer(&mut self, ask: &OlderAsk, reason: Option<&str>) -> bool {
        self.sessions
            .get_mut(&ask.session_id)
            .and_then(|s| s.conversations.get_mut(&ask.agent_id))
            .is_some_and(|c| c.no_answer(ask.ask, reason))
    }

    /// The ids of the projects with a session that is running and connected to its hub.
    pub fn live_projects(&self) -> BTreeSet<String> {
        self.sessions
            .values()
            .filter(|s| s.info.ended.is_none() && s.info.connected)
            .map(|s| QueueProject::of(&s.info).id)
            .collect()
    }

    /// The connection dropped: requests out will get no answer.
    pub fn connection_lost(&mut self) {
        self.asks.clear();
        for s in self.sessions.values_mut() {
            for c in s.conversations.values_mut() {
                if let Some(ask) = c.asking() {
                    c.no_answer(ask, None);
                }
            }
        }
    }

    /// Lets go of the older pages loaded for a conversation no longer shown.
    pub fn trim(&mut self, session_id: &str, agent_id: Option<&str>) {
        if let Some(c) = self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.conversations.get_mut(&agent_id.map(str::to_string)))
        {
            c.trim();
        }
    }

    pub fn views(&self, hub: &HubKey<'_>) -> Vec<SessionView> {
        self.sessions
            .values()
            .map(|s| self.view_of(s, hub))
            .collect()
    }

    fn view_of(&self, s: &Session, hub: &HubKey<'_>) -> SessionView {
        let mut view = s.view(hub);
        view.backend = self.backend_of(&s.info);
        view.orchestrator = self
            .orchestrator()
            .is_some_and(|row| orchestrator::off_the_list(&s.info, row));
        view.cleared_to = self
            .sessions
            .values()
            .find(|n| n.info.cleared_from.as_deref() == Some(s.info.session_id.as_str()))
            .map(|n| n.info.session_id.clone());
        view
    }

    /// Every open question, oldest first.
    pub fn inbox(&self, hub: &HubKey<'_>) -> Vec<InboxItem> {
        let mut out = Vec::new();
        for s in self.sessions.values() {
            for q in s.open.values() {
                let agent = q.agent_id.as_ref().and_then(|id| s.agents.get(id));
                let first = q.questions.first();
                out.push(InboxItem {
                    hub_id: hub.hub_id.to_string(),
                    session_id: s.info.session_id.clone(),
                    question_id: q.question_id.clone(),
                    agent_id: q.agent_id.clone(),
                    agent: agent.map(|a| AgentLabel {
                        agent_type: a.info.agent_type.clone(),
                        description: a.info.description.clone(),
                    }),
                    project: project_name(s.info.repo_root.as_deref(), &s.info.cwd),
                    branch: s.info.branch.clone(),
                    machine: s.info.machine.clone(),
                    name: s.info.name.clone(),
                    header: first.map(|f| f.header.clone()).unwrap_or_default(),
                    question: first.map(|f| f.question.clone()).unwrap_or_default(),
                    count: q.questions.len(),
                    asked_ms: q.asked_ms,
                    live: hub.connected,
                    sending: matches!(s.sent.get(&q.question_id), Some(Sent::Sending)),
                });
            }
        }
        out.sort_by_key(|q| q.asked_ms);
        out
    }

    /// A conversation's transcript: the session's own (`agent_id` None) or an agent's.
    pub fn transcript(
        &self,
        hub: &HubKey<'_>,
        session_id: &str,
        agent_id: Option<&str>,
    ) -> Option<TranscriptView> {
        let s = self.sessions.get(session_id)?;
        let empty = Conversation::default();
        let key = agent_id.map(str::to_string);
        let conversation = s.conversations.get(&key).unwrap_or(&empty);
        let cx = transcript::Context {
            cwd: &s.info.cwd,
            agents: &s.agents,
            open: &s.open,
            settled: &s.settled,
            sent: &s.sent,
        };
        let mut items = transcript::items(conversation, agent_id, &cx);
        s.commands.place(&mut items, agent_id);
        if let Some(backend) = self.backend_of(&s.info) {
            backends::reword(&mut items, &backend.name);
        }
        let agent = agent_id.and_then(|id| s.agents.get(id));
        Some(TranscriptView {
            head: TranscriptHead {
                session: self.view_of(s, hub),
                agent: agent.map(|a| AgentHead {
                    id: a.info.id.clone(),
                    agent_type: a.info.agent_type.clone(),
                    description: a.info.description.clone(),
                    running: !finished(a),
                    busy: !finished(a) && s.agent_busy.get(&a.info.id).copied().unwrap_or(false),
                    status: if a.ended_ms.is_some() && !finished(a) {
                        a.info.status.clone()
                    } else {
                        a.report_status
                            .clone()
                            .unwrap_or_else(|| a.info.status.clone())
                    },
                }),
                older: OlderView::of(conversation.older()),
                first_ms: conversation.first_ms(),
                waiting_prompts: crate::commands::waiting_prompts(&items),
                features: self.features.clone(),
            },
            items,
        })
    }

    /// Notes an answer this app is about to send; the hub's `AnswerResult` replaces the note.
    pub fn sending(&mut self, session_id: &str, question_id: &str) {
        if let Some(s) = self.sessions.get_mut(session_id) {
            s.sent.insert(question_id.to_string(), Sent::Sending);
        }
    }

    /// Takes back the note of an answer that couldn't be sent.
    pub fn not_sent(&mut self, session_id: &str, question_id: &str) {
        if let Some(s) = self.sessions.get_mut(session_id) {
            s.sent.remove(question_id);
        }
    }

    /// Checks a command before it is sent, as far as this app can tell.
    pub fn check_command(&self, session_id: &str, action: &Action) -> Result<(), String> {
        let s = self
            .sessions
            .get(session_id)
            .ok_or("the hub no longer has this session")?;
        if s.info.ended.is_some() {
            return Err("the session has ended".into());
        }
        if !s.info.connected {
            return Err("the session isn't connected to its hub".into());
        }
        match action {
            Action::Prompt { text, images } => crate::commands::check_prompt(text, images),
            Action::Abort | Action::Stop | Action::SetModel { .. } => Ok(()),
            Action::Note { .. } if !s.info.capabilities.notes => {
                Err("Agents take no messages here".into())
            }
            Action::Note { agent_id, text } => match s.agents.get(agent_id) {
                Some(a) if !finished(a) => crate::commands::check_text(text),
                Some(_) => Err("the agent has finished".into()),
                None => Err("the hub doesn't list this agent".into()),
            },
        }
    }

    /// Notes a command this app is about to send; the hub's `Command` messages follow it.
    pub fn command_sending(
        &mut self,
        session_id: &str,
        command_id: &str,
        action: Action,
        now: u64,
    ) {
        if let Some(s) = self.sessions.get_mut(session_id) {
            s.commands.sending(session_id, command_id, action, now);
        }
    }

    pub fn command_not_sent(&mut self, session_id: &str, command_id: &str) {
        if let Some(s) = self.sessions.get_mut(session_id) {
            s.commands.not_sent(command_id);
        }
    }

    /// This app's commands the hub hasn't acknowledged, to send again.
    pub fn unheard_commands(&self) -> Vec<ClientMsg> {
        self.sessions
            .values()
            .flat_map(|s| s.commands.unheard())
            .collect()
    }

    pub fn has_session(&self, session_id: &str) -> bool {
        self.sessions.contains_key(session_id)
    }

    pub fn open_question(&self, session_id: &str, question_id: &str) -> Option<&OpenQuestion> {
        self.sessions.get(session_id)?.open.get(question_id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentLabel {
    pub agent_type: String,
    pub description: String,
}

/// An open question as the home screen's inbox lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InboxItem {
    pub hub_id: String,
    pub session_id: String,
    pub question_id: String,
    pub agent_id: Option<String>,
    pub agent: Option<AgentLabel>,
    pub project: String,
    pub branch: Option<String>,
    pub machine: String,
    pub name: Option<String>,
    /// The first question's header and text.
    pub header: String,
    pub question: String,
    /// How many questions the call asks.
    pub count: usize,
    pub asked_ms: u64,
    pub live: bool,
    pub sending: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentHead {
    pub id: String,
    pub agent_type: String,
    pub description: String,
    pub running: bool,
    pub busy: bool,
    pub status: String,
}

/// What a transcript's header shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranscriptHead {
    pub session: SessionView,
    /// The agent whose conversation it is, when the hub lists it.
    pub agent: Option<AgentHead>,
    /// What is known of the conversation before its first kept row.
    pub older: OlderView,
    pub first_ms: Option<u64>,
    /// The session's prompts not yet started.
    pub waiting_prompts: usize,
    /// What the session's hub offers beyond the base protocol.
    pub features: Vec<String>,
}

/// Whether older rows can be loaded: `more`, `loading`, `start` (the first row is here) or
/// `refused`, with the hub's reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OlderView {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl OlderView {
    fn of(older: &Older) -> OlderView {
        let (state, reason) = match older {
            Older::More => ("more", None),
            Older::Loading { .. } => ("loading", None),
            Older::Start => ("start", None),
            Older::Refused { reason } => ("refused", Some(reason.clone())),
        };
        OlderView { state, reason }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptView {
    pub head: TranscriptHead,
    pub items: Vec<Item>,
}

/// Checks answers as the hub will, so a mistake shows before sending.
pub fn check_answers(open: &OpenQuestion, answers: &Answers) -> Result<(), String> {
    if answers.is_empty() {
        return Err("no answer given".into());
    }
    for (question, answer) in answers {
        if !open.questions.iter().any(|q| &q.question == question) {
            return Err(format!("the question {question:?} isn't asked"));
        }
        if answer.trim().is_empty() {
            return Err(format!("no answer to {question:?}"));
        }
    }
    Ok(())
}

/// An agent that reported but is listed as `waiting` still holds a background shell, so it counts
/// as running.
fn finished(agent: &Agent) -> bool {
    agent.ended_ms.is_some() && agent.info.status != "waiting"
}

/// What a session's view needs to know about its hub.
pub struct HubKey<'a> {
    pub hub_id: &'a str,
    pub connected: bool,
    /// The sessions this device watches on the hub.
    pub watching: &'a [String],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionView {
    pub hub_id: String,
    pub session_id: String,
    pub machine: String,
    pub project: String,
    /// The folder it runs in, on its machine.
    pub cwd: String,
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
    /// When a turn of it last started or ended, else when it was last heard from.
    pub active_ms: u64,
    /// A turn runs: its own, an agent's, a question waits for an answer, or a background task runs.
    pub running: bool,
    /// What the session has running in the background; empty unless its hub is reachable and the
    /// session is connected and hasn't ended.
    pub tasks: Vec<BackgroundTask>,
    /// The session's cron jobs, on the same terms as `tasks`.
    pub crons: Vec<CronView>,
    /// The agents that run, under their finished ancestors when those are known.
    pub agents: Vec<AgentView>,
    pub model: Option<String>,
    /// The model as Claude Code's picker names it.
    pub model_label: Option<String>,
    pub effort: Option<String>,
    /// What the session can be switched to; absent when it can't switch.
    pub controls: Option<ControlsView>,
    /// The main conversation's context.
    pub context: Option<ContextInfo>,
    /// Every agent of the session, finished ones included, nested like `agents`.
    pub tree: Vec<AgentView>,
    /// The session on the same hub that replaced this one by `/clear`.
    pub cleared_to: Option<String>,
    /// This device watches the session, so its turn ends notify it.
    pub watched: bool,
    pub spend: Option<SpendInfo>,
    /// What runs the session, when it isn't Claude.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendView>,
    /// The backend's own limits in words (`5h 12% · weekly 3%`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<String>,
    /// Why it ended, in words, for the ends that only a backend's session has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_why: Option<&'static str>,
    /// Its agents take messages.
    pub notes: bool,
    /// The images of its tool calls can be fetched.
    pub tool_images: bool,
    /// The orchestrator's row stands for it, or it was one and runs no more: it is left out of
    /// the ordinary list.
    pub orchestrator: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackendView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControlsView {
    pub models: Vec<ModelChoice>,
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelChoice {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CronView {
    pub id: String,
    /// The schedule in words (`claude_transcript::running::cron_words`).
    pub words: String,
    pub prompt: String,
    pub recurring: bool,
    pub next_ms: Option<u64>,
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
    pub model: Option<String>,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub context: Option<ContextInfo>,
    pub usage: Option<TokenUsage>,
    pub spend: Option<SpendInfo>,
    pub children: Vec<AgentView>,
}

impl Session {
    fn view(&self, hub: &HubKey<'_>) -> SessionView {
        let info = &self.info;
        let agents = self.agent_tree(true);
        let tree = self.agent_tree(false);
        let live = hub.connected && info.connected && info.ended.is_none();
        let tasks = if live { info.tasks.clone() } else { Vec::new() };
        let crons = if live {
            info.crons
                .iter()
                .map(|c| CronView {
                    id: c.id.clone(),
                    words: cron_words(c),
                    prompt: c.prompt.clone(),
                    recurring: c.recurring,
                    next_ms: c.next_ms,
                })
                .collect()
        } else {
            Vec::new()
        };
        SessionView {
            orchestrator: false,
            hub_id: hub.hub_id.to_string(),
            session_id: info.session_id.clone(),
            machine: info.machine.clone(),
            project: project_name(info.repo_root.as_deref(), &info.cwd),
            cwd: info.cwd.clone(),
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
            active_ms: info.active_ms.unwrap_or(info.last_hello_ms),
            running: info.ended.is_none()
                && (info.busy
                    || !self.open.is_empty()
                    || self.agent_busy.values().any(|busy| *busy)
                    || !tasks.is_empty()),
            tasks,
            crons,
            agents,
            model: info.model.clone(),
            model_label: info.model.as_deref().map(model_label),
            effort: info.effort.clone(),
            controls: info.controls.as_ref().map(|c| ControlsView {
                models: c
                    .models
                    .iter()
                    .map(|id| ModelChoice {
                        id: id.clone(),
                        label: model_label(id),
                    })
                    .collect(),
                efforts: c.efforts.clone(),
            }),
            context: info.context.clone(),
            tree,
            cleared_to: None,
            watched: hub.watching.contains(&info.session_id),
            spend: info.spend.clone(),
            backend: None,
            limits: (!info.limits.is_empty()).then(|| backends::limits_line(&info.limits)),
            end_why: info
                .ended
                .as_ref()
                .and_then(|e| e.reason.as_deref())
                .and_then(backends::end_why),
            notes: info.capabilities.notes,
            tool_images: info.capabilities.tool_images,
        }
    }

    /// The session's agents, each under its parent when the parent is on show too; an agent whose
    /// parent isn't known or shown sits at the top. With `running_only`, an agent is on show only
    /// while it or one of its agents runs.
    fn agent_tree(&self, running_only: bool) -> Vec<AgentView> {
        let mut keep: BTreeSet<&str> = BTreeSet::new();
        for a in self
            .agents
            .values()
            .filter(|a| !running_only || !finished(a))
        {
            let mut at = Some(a);
            while let Some(agent) = at {
                if !keep.insert(agent.info.id.as_str()) {
                    break;
                }
                at = agent
                    .info
                    .parent_id
                    .as_deref()
                    .and_then(|p| self.agents.get(p));
            }
        }
        let mut shown: Vec<&Agent> = self
            .agents
            .values()
            .filter(|a| keep.contains(a.info.id.as_str()))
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
        tree
    }

    fn agent_view<'a>(
        &self,
        agent: &'a Agent,
        children: &BTreeMap<String, Vec<&'a Agent>>,
        seen: &mut BTreeSet<&'a str>,
    ) -> AgentView {
        let info = &agent.info;
        seen.insert(info.id.as_str());
        let running = !finished(agent);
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
            model: info.model.clone(),
            started_ms: info.started_ms.unwrap_or(agent.first_seen_ms),
            ended_ms: if running { None } else { agent.ended_ms },
            context: info.context.clone(),
            usage: info.usage.clone(),
            spend: agent.spend.clone(),
            children: kids,
        }
    }
}

pub use claude_hub::protocol::project_name;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{QuestionState, Speaker, SpeakerKind};
    use claude_hub::protocol::Spend;
    use claude_hub::protocol::{AgentInfo, Ended, HubInfo, QuestionOutcome, SessionState};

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

    fn snapshot(sessions: Vec<SessionState>) -> ServerMsg {
        ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "jupiter".into(),
                hub_id: "h".into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "0".into(),
                features: Vec::new(),
            },
            seq: 1,
            sessions,
            notifications: Vec::new(),
        }
    }

    fn event(event: Event) -> ServerMsg {
        ServerMsg::Event { seq: 2, event }
    }

    /// Whether the board shows the message's change.
    fn shown(board: &mut HubBoard, msg: &ServerMsg) -> bool {
        board.apply(msg).board
    }

    const HUB: HubKey<'static> = HubKey {
        hub_id: "h",
        connected: true,
        watching: &[],
    };

    fn question(id: &str) -> OpenQuestion {
        serde_json::from_value(serde_json::json!({
            "session_id": "s1", "question_id": id, "agent_id": null, "asked_ms": 100,
            "questions": [{"question": "Which?", "header": "Pick", "multi_select": false,
                           "options": [{"label": "A"}, {"label": "B"}]}]
        }))
        .unwrap()
    }

    fn closed(id: &str, outcome: QuestionOutcome) -> ServerMsg {
        event(Event::QuestionClosed {
            session_id: "s1".into(),
            question_id: id.into(),
            outcome,
            answers: None,
            by: None,
        })
    }

    fn question_state(board: &HubBoard, id: &str) -> QuestionState {
        let t = board.transcript(&HUB, "s1", None).unwrap();
        t.items
            .iter()
            .find_map(|i| match i {
                Item::Question { id: qid, state, .. } if qid == id => Some(*state),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn the_inbox_follows_questions_opening_and_closing() {
        let mut board = HubBoard::default();
        let mut state = SessionState {
            info: info("s1"),
            agents: vec![agent("a1", None, 30, None)],
            rows: vec![Row {
                uuid: "r1".into(),
                agent_id: None,
                at_ms: 150,
                role: claude_hub::protocol::Role::Assistant,
                door: "response".into(),
                is_meta: false,
                name: None,
                blocks: vec![claude_hub::protocol::Block::ToolUse {
                    id: "q1".into(),
                    name: "AskUserQuestion".into(),
                    input: serde_json::json!({"questions": []}),
                }],
            }],
            questions: vec![question("q1")],
            notifications: Vec::new(),
        };
        state.questions[0].asked_ms = 200;
        board.apply(&snapshot(vec![state]));
        let inbox = board.inbox(&HUB);
        assert_eq!(inbox.len(), 1);
        assert_eq!(
            (inbox[0].project.as_str(), inbox[0].header.as_str()),
            ("claude", "Pick")
        );

        let mut from_agent = question("q2");
        from_agent.agent_id = Some("a1".into());
        assert!(shown(&mut board, &event(Event::QuestionOpened(from_agent))));
        let inbox = board.inbox(&HUB);
        // Oldest first.
        assert_eq!(inbox[0].question_id, "q2");
        assert_eq!(inbox[0].agent.as_ref().unwrap().description, "agent a1");
        assert_eq!(question_state(&board, "q1"), QuestionState::Open);

        // Esc closes a question twice (`gone`, then `aborted`): the last one stands.
        assert!(shown(&mut board, &closed("q1", QuestionOutcome::Gone)));
        assert_eq!(question_state(&board, "q1"), QuestionState::Gone);
        board.apply(&closed("q1", QuestionOutcome::Aborted));
        assert_eq!(question_state(&board, "q1"), QuestionState::Aborted);
        let inbox = board.inbox(&HUB);
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].question_id, "q2");
        // A question closed for an unknown session changes nothing.
        assert_eq!(
            board.apply(&event(Event::QuestionClosed {
                session_id: "nope".into(),
                question_id: "q2".into(),
                outcome: QuestionOutcome::Gone,
                answers: None,
                by: None,
            })),
            Changed::NONE
        );
    }

    #[test]
    fn an_answer_is_sending_until_the_hub_replies() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: Vec::new(),
            rows: Vec::new(),
            questions: vec![question("q1")],
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        board.sending("s1", "q1");
        assert!(board.inbox(&HUB)[0].sending);
        let sent = |board: &HubBoard| match &board.transcript(&HUB, "s1", None).unwrap().items[0] {
            Item::Question { sent, .. } => sent.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(sent(&board), Some(Sent::Sending));
        board.apply(&ServerMsg::AnswerResult {
            session_id: "s1".into(),
            question_id: "q1".into(),
            accepted: false,
            reason: Some("stale".into()),
        });
        assert_eq!(
            sent(&board),
            Some(Sent::Refused {
                reason: "stale".into()
            })
        );
        let open = board.open_question("s1", "q1").unwrap();
        assert!(check_answers(open, &Answers::from([("Which?".into(), "A".into())])).is_ok());
        assert!(check_answers(open, &Answers::from([("Which?".into(), " ".into())])).is_err());
        assert!(check_answers(open, &Answers::from([("Other?".into(), "A".into())])).is_err());
        assert!(check_answers(open, &Answers::new()).is_err());
    }

    #[test]
    fn rows_go_to_their_conversation() {
        let mut board = HubBoard::default();
        board.apply(&snapshot(vec![SessionState {
            info: info("s1"),
            agents: vec![agent("a1", None, 30, None)],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        }]));
        let row = |uuid: &str, agent: Option<&str>| Row {
            uuid: uuid.into(),
            agent_id: agent.map(str::to_string),
            at_ms: 5,
            role: claude_hub::protocol::Role::User,
            door: "prompt".into(),
            is_meta: false,
            name: None,
            blocks: vec![claude_hub::protocol::Block::Text {
                text: format!("prompt {uuid}"),
                truncated: false,
            }],
        };
        let changed = board.apply(&event(Event::Row {
            session_id: "s1".into(),
            row: row("r1", None),
        }));
        assert_eq!(changed, Changed::TRANSCRIPT);
        board.apply(&event(Event::Row {
            session_id: "s1".into(),
            row: row("r2", Some("a1")),
        }));
        // The same row again is no change.
        assert_eq!(
            board.apply(&event(Event::Row {
                session_id: "s1".into(),
                row: row("r2", Some("a1")),
            })),
            Changed::NONE
        );
        let main = board.transcript(&HUB, "s1", None).unwrap();
        assert_eq!(main.items.len(), 1);
        assert_eq!(main.head.older.state, "more");
        let sub = board.transcript(&HUB, "s1", Some("a1")).unwrap();
        assert_eq!(sub.items.len(), 1);
        assert_eq!(sub.head.agent.unwrap().id, "a1");
        assert!(board.transcript(&HUB, "nope", None).is_none());

        // A snapshot after a hub restart keeps what the app had when it overlaps.
        board.apply(&snapshot(vec![SessionState {
            info: info("s1"),
            agents: Vec::new(),
            rows: vec![row("r1", None), row("r3", None)],
            questions: Vec::new(),
            notifications: Vec::new(),
        }]));
        assert_eq!(board.transcript(&HUB, "s1", None).unwrap().items.len(), 2);
    }

    /// A live session's messages as `claude-hub watch --json` printed them (app stage 3's check):
    /// Bash, Read and a failed Grep, two background agents and their notifications, a question
    /// with two parts answered in the terminal, and a Markdown reply.
    #[test]
    fn a_recorded_session_reads_as_expected() {
        let mut board = HubBoard::default();
        for line in include_str!("../tests/fixtures/session.jsonl").lines() {
            let msg: ServerMsg = serde_json::from_str(line).unwrap();
            board.apply(&msg);
        }
        let views = board.views(&HUB);
        let sid = views[0].session_id.clone();
        let main = board.transcript(&HUB, &sid, None).unwrap();
        let kinds: Vec<String> = main
            .items
            .iter()
            .map(|i| match i {
                Item::Tool { name, state, .. } => format!("{name}:{state:?}"),
                Item::Agent {
                    agent_type,
                    agent_id,
                    ..
                } => format!("agent:{agent_type}:{}", agent_id.is_some()),
                Item::Report { agent_id, .. } => format!("report:{}", agent_id.is_some()),
                Item::Question { state, .. } => format!("question:{state:?}"),
                Item::Prompt { .. } => "prompt".into(),
                Item::Reply { .. } => "reply".into(),
                Item::Summary { .. } => "summary".into(),
                Item::Notice { text, .. } => format!("notice:{text}"),
                Item::Slash { text, .. } => format!("slash:{text}"),
                Item::Command { action, .. } => format!("command:{action}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "prompt",
                "Bash:Ok",
                "Bash:Failed",
                "Read:Ok",
                "Grep:Failed",
                "Bash:Ok",
                "agent:Explore:true",
                "agent:general-purpose:true",
                "report:true",
                "question:AnsweredInTerminal",
                "report:true",
                "reply",
                "slash:Renamed the session to renamed-demo",
                "notice:Session renamed to: renamed-demo",
            ]
        );
        let Some(Item::Question { answers, .. }) = main.items.get(9) else {
            panic!()
        };
        assert_eq!(
            answers.as_ref().unwrap()["Which colour do you prefer?"],
            "Blue"
        );
        // Each agent's conversation: its prompt, a call, and its reply.
        for agent in &views[0].agents {
            let t = board.transcript(&HUB, &sid, Some(&agent.id)).unwrap();
            let kinds: Vec<&str> = t
                .items
                .iter()
                .map(|i| match i {
                    Item::Prompt { .. } => "prompt",
                    Item::Tool { .. } => "tool",
                    Item::Reply { .. } => "reply",
                    _ => "other",
                })
                .collect();
            assert_eq!(kinds, ["prompt", "tool", "reply"], "{}", agent.id);
        }
    }

    #[test]
    fn a_recorded_agent_session_tells_who_spoke() {
        const SUPERVISOR: &str = "aa111b188da5e33a9";
        const SUB: &str = "a589bfd2d982cbcf8";
        let mut board = HubBoard::default();
        for line in include_str!("../tests/fixtures/agents.jsonl").lines() {
            let msg: ServerMsg = serde_json::from_str(line).unwrap();
            board.apply(&msg);
        }
        let sid = board.views(&HUB)[0].session_id.clone();
        let items = |agent: Option<&str>| board.transcript(&HUB, &sid, agent).unwrap().items;
        let prompts = |agent: Option<&str>| -> Vec<(String, Option<Speaker>)> {
            items(agent)
                .into_iter()
                .filter_map(|i| match i {
                    Item::Prompt { text, from, .. } => Some((text, from)),
                    _ => None,
                })
                .collect()
        };
        let by = |p: &(String, Option<Speaker>)| {
            let from = p.1.as_ref().unwrap();
            (from.kind, from.agent_id.clone())
        };
        let sub = prompts(Some(SUB));
        assert_eq!(sub.len(), 2);
        assert_eq!(by(&sub[0]), (SpeakerKind::Agent, Some(SUPERVISOR.into())));
        assert!(sub[1].0.starts_with("Run the Bash command: timeout 30"));
        assert_eq!(by(&sub[1]), (SpeakerKind::Agent, Some(SUPERVISOR.into())));

        let supervisor = prompts(Some(SUPERVISOR));
        assert_eq!(by(&supervisor[0]), (SpeakerKind::Lead, None));
        let bye = supervisor
            .iter()
            .find(|p| p.0 == "Reply with the word bye.");
        assert_eq!(by(bye.unwrap()), (SpeakerKind::Lead, None));

        let main = prompts(None);
        let twice: Vec<_> = main.iter().filter(|p| p.0 == "sub ran twice").collect();
        assert_eq!(twice.len(), 1);
        assert_eq!(by(twice[0]), (SpeakerKind::Agent, Some(SUPERVISOR.into())));
        let reports: Vec<Option<String>> = items(None)
            .into_iter()
            .filter_map(|i| match i {
                Item::Report { from, .. } => Some(from.and_then(|f| f.agent_id)),
                _ => None,
            })
            .collect();
        assert!(!reports.is_empty());
        assert!(reports.iter().all(|r| r.as_deref() == Some(SUPERVISOR)));
    }

    #[test]
    fn a_turn_stamps_the_session_and_a_question_or_an_agent_makes_it_run() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        assert_eq!((v.active_ms, v.running), (20, false));

        let turn = |busy: bool, agent: Option<&str>, at_ms: Option<u64>| {
            event(Event::Turn {
                session_id: "s1".into(),
                agent_id: agent.map(str::to_string),
                busy,
                reason: None,
                at_ms,
            })
        };
        board.apply(&turn(true, None, Some(500)));
        let v = &board.views(&HUB)[0];
        assert_eq!((v.active_ms, v.running), (500, true));
        board.apply(&turn(false, None, Some(600)));
        let v = &board.views(&HUB)[0];
        assert_eq!((v.active_ms, v.running), (600, false));
        board.apply(&turn(false, None, None));
        assert_eq!(board.views(&HUB)[0].active_ms, 600);

        board.apply(&event(Event::SessionUpdated(info("s1"))));
        assert_eq!(board.views(&HUB)[0].active_ms, 600);

        board.apply(&event(Event::QuestionOpened(question("q1"))));
        assert!(board.views(&HUB)[0].running);
        board.apply(&closed("q1", QuestionOutcome::Gone));
        assert!(!board.views(&HUB)[0].running);

        board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: agent("a1", None, 30, None),
        }));
        board.apply(&turn(true, Some("a1"), Some(700)));
        assert!(board.views(&HUB)[0].running);
    }

    #[test]
    fn tasks_and_crons_reach_the_view_only_while_live_and_only_tasks_make_it_run() {
        let task = BackgroundTask {
            id: "b1".into(),
            kind: "shell".into(),
            description: "sleep".into(),
            command: None,
            started_ms: Some(5),
        };
        let cron = |recurring: bool, human: &str, expression: &str| claude_hub::protocol::CronJob {
            id: "c1".into(),
            cron: expression.into(),
            human: human.into(),
            prompt: "check".into(),
            recurring,
            next_ms: Some(9),
        };
        let with = |f: &dyn Fn(&mut SessionInfo)| {
            let mut i = info("s1");
            i.tasks = vec![task.clone()];
            i.crons = vec![cron(true, "Every 2 minutes", "*/2 * * * *")];
            f(&mut i);
            let mut board = HubBoard::default();
            board.apply(&snapshot(vec![SessionState {
                info: i,
                agents: Vec::new(),
                rows: Vec::new(),
                questions: Vec::new(),
                notifications: Vec::new(),
            }]));
            board
        };
        let v = &with(&|_| {}).views(&HUB)[0].clone();
        assert_eq!(v.tasks, std::slice::from_ref(&task));
        assert!(v.running);
        assert_eq!(v.crons.len(), 1);
        assert_eq!(v.crons[0].words, "every 2 minutes");
        assert_eq!((v.crons[0].recurring, v.crons[0].next_ms), (true, Some(9)));

        let board = with(&|_| {});
        let down = HubKey {
            connected: false,
            ..HUB
        };
        let v = &board.views(&down)[0];
        assert!(v.tasks.is_empty() && v.crons.is_empty() && !v.running);
        let v = &with(&|i| i.connected = false).views(&HUB)[0].clone();
        assert!(v.tasks.is_empty() && v.crons.is_empty() && !v.running);
        let ended = with(&|i| {
            i.ended = Some(Ended {
                reason: None,
                at_ms: 1,
            })
        });
        let v = &ended.views(&HUB)[0];
        assert!(v.tasks.is_empty() && v.crons.is_empty() && !v.running);

        // Cron jobs alone don't make it run, and a one-shot keeps the words of its time.
        let v = &with(&|i| {
            i.tasks.clear();
            i.crons = vec![cron(false, "31 01 10 12 *", "31 01 10 12 *")];
        })
        .views(&HUB)[0]
            .clone();
        assert!(!v.running && v.tasks.is_empty());
        assert_eq!(v.crons[0].words, "10 Dec at 01:31");
        assert!(!v.crons[0].recurring);
    }

    #[test]
    fn snapshot_then_events() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: vec![agent("a1", None, 30, None)],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        assert!(shown(&mut board, &snapshot(vec![state])));
        let v = &board.views(&HUB)[0];
        assert_eq!(v.project, "claude");
        assert_eq!(v.cwd, "/home/u/repos/claude/crates");
        assert_eq!(v.branch.as_deref(), Some("main"));
        assert!(v.connected && !v.busy && v.live);
        assert_eq!(v.agents.len(), 1);
        assert!(v.agents[0].running);

        assert!(shown(
            &mut board,
            &event(Event::Turn {
                session_id: "s1".into(),
                agent_id: None,
                busy: true,
                reason: None,
                at_ms: None,
            })
        ));
        assert!(board.views(&HUB)[0].busy);
        assert!(board.views(&HUB)[0].running);
        // The same state again changes nothing.
        assert!(!shown(
            &mut board,
            &event(Event::Turn {
                session_id: "s1".into(),
                agent_id: None,
                busy: true,
                reason: None,
                at_ms: None,
            })
        ));

        assert!(shown(
            &mut board,
            &event(Event::AgentUpdated {
                session_id: "s1".into(),
                agent: agent("a1", None, 30, Some(40)),
            })
        ));
        let v = &board.views(&HUB)[0];
        assert!(v.agents.is_empty());
        let a = &v.tree[0];
        assert!(!a.running);
        assert_eq!(a.status, "completed");

        let mut ended = info("s1");
        ended.connected = false;
        ended.ended = Some(Ended {
            reason: Some("exit".into()),
            at_ms: 50,
        });
        assert!(shown(&mut board, &event(Event::SessionUpdated(ended))));
        let v = &board.views(&HUB)[0];
        assert!(v.ended && !v.connected);
        assert_eq!(v.last_ms, 50);

        assert!(shown(
            &mut board,
            &event(Event::SessionRemoved {
                session_id: "s1".into()
            })
        ));
        assert!(board.views(&HUB).is_empty());
    }

    #[test]
    fn live_projects_are_those_with_a_running_connected_session() {
        let state = |id: &str, remote: &str| SessionState {
            info: SessionInfo {
                repo_remote: Some(remote.into()),
                ..info(id)
            },
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        let mut gone = state("s3", "https://github.com/u/gone");
        gone.info.ended = Some(claude_hub::protocol::Ended {
            reason: None,
            at_ms: 5,
        });
        let mut dropped = state("s4", "https://github.com/u/dropped");
        dropped.info.connected = false;
        let mut board = HubBoard::default();
        assert!(board.live_projects().is_empty());
        board.apply(&snapshot(vec![
            state("s1", "ssh://host/u/a.git"),
            state("s2", "https://host/u/a"),
            gone,
            dropped,
        ]));
        assert_eq!(
            board.live_projects(),
            BTreeSet::from(["host/u/a".to_string()])
        );
    }

    #[test]
    fn rows_and_unknown_sessions_change_nothing() {
        let mut board = HubBoard::default();
        board.apply(&snapshot(vec![]));
        assert!(!shown(
            &mut board,
            &event(Event::AgentUpdated {
                session_id: "nope".into(),
                agent: agent("a1", None, 1, None),
            })
        ));
        assert!(!shown(
            &mut board,
            &event(Event::Gap {
                session_id: "nope".into(),
                dropped: 3,
            })
        ));
        assert!(!shown(
            &mut board,
            &ServerMsg::Resumed {
                from_seq: 1,
                seq: 1
            }
        ));
    }

    #[test]
    fn the_card_keeps_running_agents_under_their_parents() {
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
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        // Finished agents leave the card: c2 under the running p, and old1 to old3 beside it.
        let top: Vec<&str> = v.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(top, ["p", "orphan"]);
        let p = v.agents.iter().find(|a| a.id == "p").unwrap();
        let kids: Vec<&str> = p.children.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(kids, ["c1"]);
        assert_eq!(v.tree.len(), 5);

        board.apply(&event(Event::Turn {
            session_id: "s1".into(),
            agent_id: Some("c1".into()),
            busy: true,
            reason: None,
            at_ms: None,
        }));
        let v = &board.views(&HUB)[0];
        let p = v.agents.iter().find(|a| a.id == "p").unwrap();
        assert!(p.children[0].busy);
    }

    #[test]
    fn a_sessions_model_and_controls_carry_their_labels() {
        let mut board = HubBoard::default();
        let mut session = info("s1");
        session.model = Some("claude-opus-5-6".into());
        session.effort = Some("high".into());
        session.controls = Some(claude_hub::protocol::Controls {
            models: vec!["claude-sonnet-5".into()],
            efforts: vec!["low".into()],
        });
        board.apply(&snapshot(vec![SessionState {
            info: session,
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        }]));
        let v = &board.views(&HUB)[0];
        assert_eq!(v.model_label.as_deref(), Some("Opus 5.6"));
        assert_eq!(v.effort.as_deref(), Some("high"));
        assert_eq!(
            v.controls.as_ref().unwrap().models,
            [ModelChoice {
                id: "claude-sonnet-5".into(),
                label: "Sonnet 5".into()
            }]
        );
    }

    #[test]
    fn the_full_tree_keeps_every_agent_and_their_figures() {
        let mut board = HubBoard::default();
        let mut deep = agent("deep", Some("c"), 12, Some(30));
        deep.info.model = Some("haiku".into());
        deep.info.context = Some(ContextInfo {
            tokens: 5000,
            window: Some(200_000),
            autocompact_at: None,
        });
        deep.info.usage = Some(TokenUsage {
            output: 77,
            ..Default::default()
        });
        let mut no_start = agent("c", Some("p"), 11, Some(25));
        no_start.info.started_ms = None;
        no_start.first_seen_ms = 9;
        let mut session = info("s1");
        session.model = Some("opus".into());
        session.context = Some(ContextInfo {
            tokens: 90_000,
            window: None,
            autocompact_at: Some(167_000),
        });
        let state = SessionState {
            info: session,
            agents: vec![
                agent("p", None, 10, None),
                no_start,
                deep,
                agent("old1", None, 1, Some(2)),
                agent("old2", None, 1, Some(3)),
                agent("old3", None, 1, Some(4)),
            ],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        assert_eq!(v.model.as_deref(), Some("opus"));
        assert_eq!(v.context.as_ref().unwrap().tokens, 90_000);

        let ids = |list: &[AgentView]| list.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&v.tree), ["old1", "old2", "old3", "p"]);
        let p = v.tree.iter().find(|a| a.id == "p").unwrap();
        assert_eq!(ids(&p.children), ["c"]);
        let c = &p.children[0];
        assert_eq!((c.started_ms, c.ended_ms), (9, Some(25)));
        let deep = &c.children[0];
        assert_eq!(deep.id, "deep");
        assert_eq!(deep.model.as_deref(), Some("haiku"));
        assert_eq!(deep.context.as_ref().unwrap().tokens, 5000);
        assert_eq!(deep.usage.as_ref().unwrap().output, 77);
        assert_eq!((deep.started_ms, deep.ended_ms), (12, Some(30)));

        // The card has the running p alone: c and deep are done.
        assert_eq!(ids(&v.agents), ["p"]);
        assert!(v.agents[0].children.is_empty());
    }

    #[test]
    fn spend_reaches_the_session_and_its_agents() {
        let spend = |all: f64| SpendInfo {
            own: Spend {
                all,
                scoped: Vec::new(),
            },
            total: Spend {
                all: all * 2.0,
                scoped: Vec::new(),
            },
        };
        let mut board = HubBoard::default();
        let mut session = info("s1");
        session.spend = Some(spend(1.5));
        let mut child = agent("c", Some("p"), 11, None);
        child.spend = Some(spend(0.25));
        let state = SessionState {
            info: session,
            agents: vec![agent("p", None, 10, None), child],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        assert_eq!(v.spend, Some(spend(1.5)));
        for list in [&v.tree, &v.agents] {
            let p = &list[0];
            assert_eq!(p.spend, None);
            assert_eq!(p.children[0].spend, Some(spend(0.25)));
        }
    }

    #[test]
    fn an_agent_that_reported_but_waits_on_a_shell_shows_waiting() {
        let mut board = HubBoard::default();
        let mut waiting = agent("w", None, 10, Some(20));
        waiting.info.status = "waiting".into();
        waiting.report_status = Some("completed".into());
        let state = SessionState {
            info: info("s1"),
            agents: vec![
                waiting,
                agent("old1", None, 1, Some(2)),
                agent("old2", None, 1, Some(3)),
                agent("old3", None, 1, Some(4)),
                agent("old4", None, 1, Some(5)),
            ],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        board.apply(&event(Event::Turn {
            session_id: "s1".into(),
            agent_id: Some("w".into()),
            busy: true,
            reason: None,
            at_ms: None,
        }));
        let v = &board.views(&HUB)[0];
        let w = v.tree.iter().find(|a| a.id == "w").unwrap();
        assert!(w.running && w.busy);
        assert_eq!((w.status.as_str(), w.ended_ms), ("waiting", None));
        // It stays on the card, where finished agents don't.
        let card: Vec<&str> = v.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(card, ["w"]);

        let mut done = agent("w", None, 10, Some(20));
        done.report_status = Some("completed".into());
        board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: done,
        }));
        let v = &board.views(&HUB)[0];
        let w = v.tree.iter().find(|a| a.id == "w").unwrap();
        assert!(!w.running);
        assert_eq!((w.status.as_str(), w.ended_ms), ("completed", Some(20)));
        assert!(v.agents.is_empty());
    }

    #[test]
    fn a_running_agent_keeps_its_finished_ancestors_on_the_card() {
        let mut board = HubBoard::default();
        let state = SessionState {
            info: info("s1"),
            agents: vec![
                agent("worker", None, 10, Some(40)),
                agent("coder", Some("worker"), 11, Some(30)),
                agent("explore", Some("coder"), 12, None),
                agent("sibling", Some("worker"), 13, Some(20)),
                agent("loop", Some("loop2"), 14, None),
                agent("loop2", Some("loop"), 15, Some(16)),
            ],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        let ids = |list: &[AgentView]| list.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        // The running explore keeps the done coder and worker above it; the done sibling goes.
        // Agents whose parents form a cycle are both kept and placed once.
        assert_eq!(ids(&v.agents), ["worker", "loop"]);
        assert_eq!(ids(&v.agents[0].children), ["coder"]);
        assert_eq!(ids(&v.agents[0].children[0].children), ["explore"]);
        assert_eq!(ids(&v.agents[1].children), ["loop2"]);

        let mut done = agent("explore", Some("coder"), 12, Some(50));
        done.report_status = Some("completed".into());
        board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: done,
        }));
        let mut done = agent("loop", Some("loop2"), 14, Some(50));
        done.report_status = Some("completed".into());
        board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: done,
        }));
        let v = &board.views(&HUB)[0];
        assert!(v.agents.is_empty());
        assert_eq!(ids(&v.tree), ["worker", "loop"]);
    }

    #[test]
    fn the_hubs_features_come_with_its_snapshot() {
        let mut board = HubBoard::default();
        assert!(board.features().is_empty());
        let ServerMsg::Snapshot {
            hub, seq, sessions, ..
        } = snapshot(Vec::new())
        else {
            unreachable!()
        };
        let hub = HubInfo {
            features: vec!["stop".into()],
            ..hub
        };
        board.apply(&ServerMsg::Snapshot {
            hub,
            seq,
            sessions,
            notifications: Vec::new(),
        });
        assert_eq!(board.features(), ["stop"]);
    }

    #[test]
    fn a_cleared_session_points_to_its_replacement() {
        let mut board = HubBoard::default();
        let mut new = info("s2");
        new.cleared_from = Some("s1".into());
        let state = |info| SessionState {
            info,
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state(info("s1")), state(new)]));
        let v = board.views(&HUB);
        let by = |id: &str| {
            v.iter()
                .find(|s| s.session_id == id)
                .unwrap()
                .cleared_to
                .clone()
        };
        assert_eq!(by("s1").as_deref(), Some("s2"));
        assert_eq!(by("s2"), None);
        let head = board.transcript(&HUB, "s1", None).unwrap().head;
        assert_eq!(head.session.cleared_to.as_deref(), Some("s2"));
    }

    #[test]
    fn a_snapshot_with_a_busy_agent_shows_it_busy() {
        let mut board = HubBoard::default();
        let mut busy = agent("b", None, 10, None);
        busy.busy = true;
        let state = SessionState {
            info: info("s1"),
            agents: vec![busy, agent("idle", None, 10, None)],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        let v = &board.views(&HUB)[0];
        let b = v.tree.iter().find(|a| a.id == "b").unwrap();
        let idle = v.tree.iter().find(|a| a.id == "idle").unwrap();
        assert!(b.busy && !idle.busy);

        // An update that says busy marks it; one that says not busy leaves the turn events in charge.
        let mut up = agent("idle", None, 10, None);
        up.busy = true;
        board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: up,
        }));
        board.apply(&event(Event::AgentUpdated {
            session_id: "s1".into(),
            agent: agent("b", None, 10, None),
        }));
        let v = &board.views(&HUB)[0];
        assert!(v.tree.iter().all(|a| a.busy));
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
            notifications: Vec::new(),
        };
        board.apply(&snapshot(vec![state]));
        // Both have a parent on show, so neither is a root; they still show, once each.
        let v = &board.views(&HUB)[0];
        assert_eq!(v.agents.len(), 1);
        assert_eq!(v.agents[0].id, "a");
        assert_eq!(v.agents[0].children[0].id, "b");
        assert!(v.agents[0].children[0].children.is_empty());
    }

    #[test]
    fn a_session_of_another_backend_is_named_and_offers_what_it_can() {
        let mut codex = info("s2");
        codex.backend = "codex".into();
        codex.capabilities.notes = false;
        codex.capabilities.tool_images = false;
        codex.limits = vec![claude_hub::protocol::LimitInfo {
            label: "5h".into(),
            percent: 12.0,
            resets_ms: None,
        }];
        let state = |info| SessionState {
            info,
            agents: vec![agent("a", None, 1, None)],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        let mut board = HubBoard::default();
        board.apply(&snapshot(vec![state(info("s1")), state(codex.clone())]));
        assert!(board.wants_backend_names());
        assert!(!board.wants_backend_names(), "once a connection");

        let views = board.views(&HUB);
        let claude = &views[0];
        assert_eq!((&claude.backend, &claude.limits), (&None, &None));
        assert!(claude.notes && claude.tool_images);
        let other = &views[1];
        assert_eq!(other.backend.as_ref().unwrap().name, "codex");
        assert_eq!(other.limits.as_deref(), Some("5h 12%"));
        assert!(!other.notes && !other.tool_images);

        let note = Action::Note {
            agent_id: "a".into(),
            text: "hi".into(),
        };
        assert!(board.check_command("s1", &note).is_ok());
        assert!(board.check_command("s2", &note).is_err());

        let roots = ServerMsg::Roots(StartOptions {
            roots: Vec::new(),
            models: Vec::new(),
            default_model: None,
            backends: vec![BackendOptions {
                id: "codex".into(),
                name: "Codex".into(),
                models: Vec::new(),
                default_model: None,
                agents: false,
            }],
        });
        assert_eq!(board.apply(&roots), Changed::BOTH);
        assert_eq!(board.apply(&roots), Changed::NONE);

        board.command_sending("s2", "c1", Action::Abort, 1);
        board.apply(&ServerMsg::Command(claude_hub::protocol::CommandInfo {
            session_id: "s2".into(),
            command_id: "c1".into(),
            action: Action::Abort,
            status: claude_hub::protocol::CommandStatus::Refused,
            reason: Some("unsupported".into()),
            by: None,
            sent_ms: 1,
            updated_ms: 1,
        }));
        codex.ended = Some(Ended {
            at_ms: 2,
            reason: Some("closed".into()),
        });
        board.apply(&event(Event::SessionUpdated(codex)));
        let shown = board.transcript(&HUB, "s2", None).unwrap();
        assert_eq!(shown.head.session.backend.unwrap().name, "Codex");
        assert_eq!(shown.head.session.end_why, Some("closed by its backend"));
        assert!(shown.items.iter().any(|i| matches!(
            i,
            Item::Command { reason: Some(r), .. } if r == "Codex can't do that"
        )));
    }
}
