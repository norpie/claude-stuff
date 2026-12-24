//! Every hub's sessions with what a transcript needs: agents, rows by conversation and questions.
//! Folded from the hubs' updates the way `claude-app`'s `HubBoard` does, without its commands and
//! sent answers.

use std::collections::{BTreeMap, BTreeSet};

use claude_hub::client::Update;
use claude_hub::protocol::{
    Action, Agent, BackgroundTask, Capabilities, ClientMsg, ContextInfo, Controls, CronJob, Event,
    HistoryPage, LocksInfo, Notification, NotificationKind, OpenQuestion, QueueMark, QueueProject,
    Row, ServerMsg, SessionInfo, SpendInfo, StartOptions,
};
use claude_transcript::backends;
use claude_transcript::commands::{self, Commands};
use claude_transcript::queue::{self, HubQueue, QueueSource, QueueView};
use claude_transcript::starts::{StartView, Starts, Want};
use claude_transcript::transcript::{
    self, Context, Conversation, Item, Older, PageOutcome, Sent, Settled,
};
use claude_transcript::usage::{self, HubUsage, Reading, UsageView};

use crate::board::{State, finished, project_name, state_of};
use crate::model_menu::Current;
use crate::notices::Notices;
use crate::requests::{Reply, Requests};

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
    /// Commands to the session, this client's and others', by id.
    commands: Commands,
    /// Answers this client sent, by question id; kept across a snapshot.
    sent: BTreeMap<String, Sent>,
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
            commands: Commands::default(),
            sent: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Default)]
struct HubSessions {
    connected: bool,
    sessions: BTreeMap<String, Session>,
    /// Requests for older rows made while applying messages, to send.
    asks: Vec<OlderAsk>,
    /// Other messages to send: commands and starts sent again after a reconnect.
    outgoing: Vec<ClientMsg>,
    /// The hub run the last `Welcome` named.
    run_id: Option<String>,
    requests: Requests,
    starts: Starts,
    /// From the last `Welcome` or `Snapshot`.
    machine: String,
    features: Vec<String>,
    device_id: Option<String>,
    queue: HubQueue,
    notices: Notices,
    usage: Option<Reading>,
    /// The last locks and landings the hub sent.
    locks: Option<LocksInfo>,
    /// The sessions this device watches.
    watching: BTreeSet<String>,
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

/// One open question, as the inbox lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxRow {
    pub hub_id: String,
    pub session_id: String,
    pub question_id: String,
    pub agent_id: Option<String>,
    /// `main` for the session's own conversation.
    pub agent_type: String,
    pub project: String,
    pub machine: String,
    /// The first question's header and text.
    pub header: String,
    pub text: String,
    /// How many questions the card holds.
    pub questions: usize,
    pub asked_ms: u64,
    pub branch: Option<String>,
    /// The session's name.
    pub name: Option<String>,
    /// The asking agent's description; empty for `main`.
    pub agent_description: String,
    /// This client's answer is on its way.
    pub sending: bool,
    /// Its hub isn't connected.
    pub stale: bool,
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
    /// An agent that ended in failure or was killed.
    pub failed: bool,
    /// The agent's listed status; empty for the session's own conversation.
    pub status: String,
}

/// What the top of a session's view shows, as the board shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub project: String,
    pub branch: Option<String>,
    pub machine: String,
    pub name: Option<String>,
    pub state: State,
    /// This device is told when a turn of the session ends.
    pub watched: bool,
}

/// One standing notification, with where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct NoticeRow {
    pub hub_id: String,
    pub machine: String,
    /// Empty when the session isn't known.
    pub project: String,
    pub notification: Notification,
}

/// What the sidebar shows of a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figures {
    pub context: Option<ContextInfo>,
    pub spend: Option<SpendInfo>,
    /// Agents run under it, so its spend has a part of their own.
    pub has_agents: bool,
    pub model: Option<String>,
    /// The main conversation's only.
    pub effort: Option<String>,
    pub started_ms: Option<u64>,
    pub ended_ms: Option<u64>,
    /// Output tokens; an agent's own only.
    pub output: Option<u64>,
}

/// A session's spend, as the usage screen lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct SpendRow {
    pub hub_id: String,
    pub session_id: String,
    pub machine: String,
    pub project: String,
    pub name: Option<String>,
    pub spend: SpendInfo,
}

/// One machine's locks and landings, the hubs naming it merged.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineLocks {
    pub hub_id: String,
    pub machine: String,
    /// The hub's features have `locks`.
    pub tracked: bool,
    pub connected: bool,
    pub info: Option<LocksInfo>,
}

#[derive(Debug, Default)]
pub struct Sessions {
    hubs: BTreeMap<String, HubSessions>,
    /// The session the screen shows.
    looking: Option<(String, String)>,
}

impl Sessions {
    /// Applies an update from a hub. Returns whether anything a view shows may have changed.
    pub fn apply(&mut self, hub_id: &str, update: &Update) -> bool {
        let hub = self.hubs.entry(hub_id.to_string()).or_default();
        match update {
            Update::Connected { .. } => {
                hub.connected = true;
                // The hub may have come back with another config.
                hub.requests.forget(&Want::Roots);
                let again = hub.unheard();
                hub.outgoing.extend(again);
                true
            }
            Update::Disconnected { .. } | Update::Refused { .. } => {
                hub.connected = false;
                hub.connection_lost();
                true
            }
            Update::Message(msg) => {
                let changed = hub.message(msg);
                // A notification for the session on screen is seen already: tell the hub, which
                // withdraws it. A question stays until it is answered.
                if let ServerMsg::Event {
                    event: Event::Notification(n),
                    ..
                } = msg
                    && n.kind != NotificationKind::Question
                    && self
                        .looking
                        .as_ref()
                        .is_some_and(|(h, s)| h == hub_id && *s == n.session_id)
                {
                    hub.outgoing.push(ClientMsg::Opened {
                        session_id: n.session_id.clone(),
                    });
                }
                changed
            }
        }
    }

    /// Sets the session the screen shows, or None when it shows none.
    pub fn look(&mut self, at: Option<(&str, &str)>) {
        self.looking = at.map(|(h, s)| (h.to_string(), s.to_string()));
    }

    pub fn features(&self, hub_id: &str) -> &[String] {
        self.hubs.get(hub_id).map_or(&[], |h| &h.features)
    }

    pub fn watched(&self, hub_id: &str, session_id: &str) -> bool {
        self.hubs
            .get(hub_id)
            .is_some_and(|h| h.watching.contains(session_id))
    }

    /// The merged review queue at `now_ms`.
    pub fn queue_view(&self, now_ms: u64) -> QueueView {
        let live: Vec<BTreeSet<String>> = self
            .hubs
            .values()
            .map(|h| {
                h.sessions
                    .values()
                    .filter(|s| s.info.ended.is_none() && s.info.connected)
                    .map(|s| QueueProject::of(&s.info).id)
                    .collect()
            })
            .collect();
        let sources: Vec<QueueSource<'_>> = self
            .hubs
            .iter()
            .zip(&live)
            .map(|((id, h), live_projects)| QueueSource {
                hub_id: id,
                machine: &h.machine,
                connected: h.connected,
                live_projects,
                queue: &h.queue,
            })
            .collect();
        let mut view = queue::view(&sources, now_ms);
        // The hub names a project by its remote or its folder, a worktree's own folder included;
        // the board and the notifications name it by its repository's folder, as here.
        for it in view
            .unseen
            .iter_mut()
            .chain(&mut view.open)
            .chain(&mut view.history)
        {
            let name = project_name(None, &it.item.project.path);
            if !name.is_empty() {
                it.project_name = name;
            }
        }
        view
    }

    /// Marks a queue item: it applies to the view at once, and the message is for the caller to
    /// send.
    pub fn queue_mark(
        &mut self,
        hub_id: &str,
        item_id: &str,
        mark: QueueMark,
        now_ms: u64,
    ) -> ClientMsg {
        if let Some(hub) = self.hubs.get_mut(hub_id) {
            hub.queue.sending_mark(item_id, mark, now_ms);
        }
        ClientMsg::QueueMark {
            item_id: item_id.to_string(),
            mark,
        }
    }

    /// Answers a decision; the message is for the caller to send.
    pub fn queue_answer(&mut self, hub_id: &str, item_id: &str, text: &str) -> ClientMsg {
        if let Some(hub) = self.hubs.get_mut(hub_id) {
            hub.queue.sending_answer(item_id);
        }
        ClientMsg::QueueAnswer {
            item_id: item_id.to_string(),
            text: text.to_string(),
        }
    }

    /// The standing notifications of every hub meant for this device, oldest first.
    pub fn notices(&self) -> Vec<NoticeRow> {
        let mut rows: Vec<NoticeRow> = Vec::new();
        for (hub_id, hub) in &self.hubs {
            for n in hub.notices.all() {
                if hub.device_id.as_deref().is_some_and(|d| !n.is_for(d)) {
                    continue;
                }
                let project = hub
                    .sessions
                    .get(&n.session_id)
                    .map(|s| project_name(s.info.repo_root.as_deref(), &s.info.cwd))
                    .unwrap_or_default();
                rows.push(NoticeRow {
                    hub_id: hub_id.clone(),
                    machine: hub.machine.clone(),
                    project,
                    notification: n.clone(),
                });
            }
        }
        rows.sort_by(|a, b| {
            (a.notification.at_ms, &a.hub_id, &a.notification.id).cmp(&(
                b.notification.at_ms,
                &b.hub_id,
                &b.notification.id,
            ))
        });
        rows
    }

    /// Each machine's locks, by machine name. Two hubs naming one machine merge: tracked or
    /// connected if either is, with the newer info and the hub id it came from.
    pub fn locks_view(&self) -> Vec<MachineLocks> {
        let mut machines: BTreeMap<&str, MachineLocks> = BTreeMap::new();
        for (hub_id, h) in &self.hubs {
            if h.machine.is_empty() {
                continue;
            }
            let tracked = h.features.iter().any(|f| f == "locks");
            let entry = machines.entry(&h.machine).or_insert_with(|| MachineLocks {
                hub_id: hub_id.clone(),
                machine: h.machine.clone(),
                tracked: false,
                connected: false,
                info: None,
            });
            entry.tracked |= tracked;
            entry.connected |= h.connected;
            if let Some(info) = &h.locks
                && entry
                    .info
                    .as_ref()
                    .is_none_or(|have| info.updated_ms > have.updated_ms)
            {
                entry.hub_id = hub_id.clone();
                entry.info = Some(info.clone());
            }
        }
        machines.into_values().collect()
    }

    /// The readings the usage screen shows at `now_ms`.
    pub fn usage_view(&self, now_ms: u64) -> UsageView {
        let hubs: Vec<HubUsage<'_>> = self
            .hubs
            .iter()
            .map(|(id, h)| HubUsage {
                hub_id: id,
                machine: &h.machine,
                reading: h.usage.as_ref(),
            })
            .collect();
        usage::choose(&hubs, i64::try_from(now_ms).unwrap_or(i64::MAX))
    }

    /// The sessions with a spend, the largest share of the all-models limit first.
    pub fn spend_rows(&self) -> Vec<SpendRow> {
        let mut rows: Vec<SpendRow> = self
            .hubs
            .iter()
            .flat_map(|(hub_id, h)| {
                h.sessions.values().filter_map(move |s| {
                    Some(SpendRow {
                        hub_id: hub_id.clone(),
                        session_id: s.info.session_id.clone(),
                        machine: s.info.machine.clone(),
                        project: project_name(s.info.repo_root.as_deref(), &s.info.cwd),
                        name: s.info.name.clone(),
                        spend: s.info.spend.clone()?,
                    })
                })
            })
            .collect();
        rows.sort_by(|a, b| {
            b.spend
                .total
                .all
                .total_cmp(&a.spend.total.all)
                .then_with(|| (&a.hub_id, &a.session_id).cmp(&(&b.hub_id, &b.session_id)))
        });
        rows
    }

    /// What to send `hub_id` after applying its messages: history retries (before another row),
    /// commands sent again after a reconnect and starts sent again after a login.
    pub fn take_outgoing(&mut self, hub_id: &str, now_ms: u64) -> Vec<ClientMsg> {
        let Some(hub) = self.hubs.get_mut(hub_id) else {
            return Vec::new();
        };
        let mut out = std::mem::take(&mut hub.outgoing);
        for ask in std::mem::take(&mut hub.asks) {
            if let Some(s) = hub.sessions.get_mut(&ask.session_id) {
                s.asked.insert(ask.agent_id.clone(), (ask.ask, now_ms));
            }
            out.push(ask.msg());
        }
        out
    }

    /// Gives up on requests for older rows that have been out for `ASK_TIMEOUT_MS`: the
    /// conversation reads `Refused { reason: "no_answer" }`, and a new request is allowed.
    /// Returns whether any was given up.
    pub fn expire(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for hub in self.hubs.values_mut() {
            changed |= hub.requests.expire(now_ms);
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

    /// The context and spend of a conversation: the session's own, or an agent's.
    pub fn figures(&self, hub_id: &str, session_id: &str, agent: Option<&str>) -> Figures {
        let Some(s) = self.session(hub_id, session_id) else {
            return Figures::default();
        };
        match agent.and_then(|id| s.agents.get(id)) {
            Some(a) => Figures {
                context: a.info.context.clone(),
                spend: a.spend.clone(),
                has_agents: s
                    .agents
                    .values()
                    .any(|c| c.info.parent_id.as_deref() == Some(a.info.id.as_str())),
                model: a.info.model.clone(),
                effort: None,
                started_ms: Some(a.info.started_ms.unwrap_or(a.first_seen_ms)),
                ended_ms: a.ended_ms,
                output: a.info.usage.as_ref().map(|u| u.output),
            },
            None => Figures {
                context: s.info.context.clone(),
                spend: s.info.spend.clone(),
                has_agents: !s.agents.is_empty(),
                model: s.info.model.clone(),
                effort: s.info.effort.clone(),
                started_ms: Some(s.info.first_seen_ms),
                ended_ms: s.info.ended.as_ref().map(|e| e.at_ms),
                output: None,
            },
        }
    }

    /// Whether the session or any of its agents has a context or spend to show.
    pub fn has_figures(&self, hub_id: &str, session_id: &str) -> bool {
        self.session(hub_id, session_id).is_some_and(|s| {
            s.info.context.is_some()
                || s.info.spend.is_some()
                || !s.info.limits.is_empty()
                || backends::other(Some(&s.info.backend)).is_some()
                || s.agents
                    .values()
                    .any(|a| a.info.context.is_some() || a.spend.is_some())
        })
    }

    /// Drops everything held for a hub that was removed.
    pub fn forget_hub(&mut self, hub_id: &str) {
        self.hubs.remove(hub_id);
        if self.looking.as_ref().is_some_and(|(h, _)| h == hub_id) {
            self.looking = None;
        }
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
            watched: hub.watching.contains(session_id),
            state: state_of(
                &s.info,
                !s.open.is_empty(),
                !s.agent_busy.is_empty(),
                hub.connected,
            ),
        })
    }

    /// The session's background tasks and cron jobs; none for one that has ended, lost its mod or
    /// whose hub isn't connected, since what it last said may be out of date.
    pub fn running(&self, hub_id: &str, session_id: &str) -> (Vec<BackgroundTask>, Vec<CronJob>) {
        let live = self.hubs.get(hub_id).is_some_and(|h| h.connected);
        match self.session(hub_id, session_id) {
            Some(s) if live && s.info.connected && s.info.ended.is_none() => {
                (s.info.tasks.clone(), s.info.crons.clone())
            }
            _ => (Vec::new(), Vec::new()),
        }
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
            failed: false,
            status: String::new(),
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
        let cx = Context {
            cwd: &s.info.cwd,
            agents: &s.agents,
            open: &s.open,
            settled: &s.settled,
            sent: &s.sent,
        };
        let mut items = transcript::items(conversation, agent_id, &cx);
        s.commands.place(&mut items, agent_id);
        if let Some((_, name)) = self.other_backend(hub_id, session_id) {
            backends::reword(&mut items, &name);
        }
        Some(items)
    }

    /// A question that is open on the hub, as the hub last said.
    pub fn open_question(
        &self,
        hub_id: &str,
        session_id: &str,
        question_id: &str,
    ) -> Option<&OpenQuestion> {
        self.session(hub_id, session_id)?.open.get(question_id)
    }

    /// The main conversation has a turn running.
    pub fn main_busy(&self, hub_id: &str, session_id: &str) -> bool {
        self.session(hub_id, session_id)
            .is_some_and(|s| s.info.busy)
    }

    /// What the session can be switched to and what it runs, or why it can't be switched now.
    pub fn switching(
        &self,
        hub_id: &str,
        session_id: &str,
    ) -> Result<(Controls, Current), &'static str> {
        self.can_send(hub_id, session_id, None)?;
        let info = self.session(hub_id, session_id).map(|s| &s.info);
        info.and_then(|i| {
            Some((
                i.controls.clone()?,
                Current {
                    model: i.model.clone(),
                    effort: i.effort.clone(),
                },
            ))
        })
        .ok_or("This session can't switch models from here")
    }

    /// What became of the answer this client sent to `question_id`.
    pub fn sent(&self, hub_id: &str, session_id: &str, question_id: &str) -> Option<Sent> {
        self.session(hub_id, session_id)?
            .sent
            .get(question_id)
            .cloned()
    }

    /// How a question that is no longer open ended.
    pub fn settled(&self, hub_id: &str, session_id: &str, question_id: &str) -> Option<Settled> {
        self.session(hub_id, session_id)?
            .settled
            .get(question_id)
            .cloned()
    }

    /// Notes an answer about to be sent; the hub's `AnswerResult` replaces the note.
    pub fn answering(&mut self, hub_id: &str, session_id: &str, question_id: &str) {
        if let Some(s) = self.session_mut(hub_id, session_id) {
            s.sent.insert(question_id.to_string(), Sent::Sending);
        }
    }

    /// Takes back the note of an answer that couldn't be sent.
    pub fn answer_not_sent(&mut self, hub_id: &str, session_id: &str, question_id: &str) {
        if let Some(s) = self.session_mut(hub_id, session_id) {
            s.sent.remove(question_id);
        }
    }

    /// Notes a command about to be sent; the hub's `Command` messages follow it.
    pub fn sending_command(
        &mut self,
        hub_id: &str,
        session_id: &str,
        command_id: &str,
        action: Action,
        now_ms: u64,
    ) {
        if let Some(s) = self.session_mut(hub_id, session_id) {
            s.commands.sending(session_id, command_id, action, now_ms);
        }
    }

    pub fn command_not_sent(&mut self, hub_id: &str, session_id: &str, command_id: &str) {
        if let Some(s) = self.session_mut(hub_id, session_id) {
            s.commands.not_sent(command_id);
        }
    }

    /// This client's commands on `hub_id` that the hub hasn't acknowledged, to send again.
    pub fn unheard(&self, hub_id: &str) -> Vec<ClientMsg> {
        self.hubs
            .get(hub_id)
            .map(HubSessions::unheard)
            .unwrap_or_default()
    }

    /// Prompts shown in a conversation that the agent hasn't taken yet.
    pub fn waiting_prompts(&self, hub_id: &str, session_id: &str, agent_id: Option<&str>) -> usize {
        self.items(hub_id, session_id, agent_id)
            .map_or(0, |items| commands::waiting_prompts(&items))
    }

    /// Whether a command can be sent to the session, or to one of its agents, as far as this
    /// client can tell.
    pub fn can_send(
        &self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<&str>,
    ) -> Result<(), &'static str> {
        let hub = self
            .hubs
            .get(hub_id)
            .filter(|h| h.connected)
            .ok_or("Machine offline")?;
        let s = hub.sessions.get(session_id).ok_or("Session ended")?;
        if s.info.ended.is_some() {
            return Err("Session ended");
        }
        if !s.info.connected {
            return Err("Session not connected");
        }
        match agent_id {
            None => Ok(()),
            Some(_) if !s.info.capabilities.notes => Err("Agents take no messages here"),
            Some(id) => match s.agents.get(id) {
                Some(a) if !finished(a) => Ok(()),
                _ => Err("Agent ended"),
            },
        }
    }

    /// The folder the session runs in.
    pub fn cwd(&self, hub_id: &str, session_id: &str) -> Option<String> {
        Some(self.session(hub_id, session_id)?.info.cwd.clone())
    }

    /// The session that replaced `session_id` through `/clear`.
    pub fn cleared_to(&self, hub_id: &str, session_id: &str) -> Option<String> {
        self.hubs
            .get(hub_id)?
            .sessions
            .values()
            .find(|n| n.info.cleared_from.as_deref() == Some(session_id))
            .map(|n| n.info.session_id.clone())
    }

    /// Every hub's open questions, oldest first.
    pub fn inbox(&self) -> Vec<InboxRow> {
        let mut rows = Vec::new();
        for (hub_id, hub) in &self.hubs {
            for s in hub.sessions.values() {
                for q in s.open.values() {
                    let first = q.questions.first();
                    rows.push(InboxRow {
                        hub_id: hub_id.clone(),
                        session_id: q.session_id.clone(),
                        question_id: q.question_id.clone(),
                        agent_id: q.agent_id.clone(),
                        agent_type: match &q.agent_id {
                            None => "main".to_string(),
                            Some(id) => s
                                .agents
                                .get(id)
                                .map_or_else(|| "agent".to_string(), |a| a.info.agent_type.clone()),
                        },
                        project: project_name(s.info.repo_root.as_deref(), &s.info.cwd),
                        machine: s.info.machine.clone(),
                        header: first.map(|f| f.header.clone()).unwrap_or_default(),
                        text: first.map(|f| f.question.clone()).unwrap_or_default(),
                        questions: q.questions.len(),
                        asked_ms: q.asked_ms,
                        branch: s.info.branch.clone(),
                        name: s.info.name.clone(),
                        agent_description: q
                            .agent_id
                            .as_ref()
                            .and_then(|id| s.agents.get(id))
                            .map(|a| a.info.description.clone())
                            .unwrap_or_default(),
                        sending: s.sent.get(&q.question_id) == Some(&Sent::Sending),
                        stale: !hub.connected,
                    });
                }
            }
        }
        rows.sort_by(|a, b| {
            (a.asked_ms, &a.hub_id, &a.session_id, &a.question_id).cmp(&(
                b.asked_ms,
                &b.hub_id,
                &b.session_id,
                &b.question_id,
            ))
        });
        rows
    }

    pub fn question_count(&self) -> usize {
        self.hubs
            .values()
            .flat_map(|h| h.sessions.values())
            .map(|s| s.open.len())
            .sum()
    }

    /// Starts a request whose reply goes to this client alone. None while the same one waits, or
    /// was answered less than `fresh_ms` ago when given.
    pub fn ask(
        &mut self,
        hub_id: &str,
        want: Want,
        now_ms: u64,
        fresh_ms: Option<u64>,
    ) -> Option<ClientMsg> {
        self.hubs
            .entry(hub_id.to_string())
            .or_default()
            .requests
            .ask(want, now_ms, fresh_ms)
    }

    pub fn request(&self, hub_id: &str, want: &Want) -> Option<&Reply> {
        self.hubs.get(hub_id)?.requests.get(want)
    }

    /// Notes a start about to be sent and returns its message.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        hub_id: &str,
        start_id: &str,
        root: &str,
        path: &str,
        model: Option<String>,
        agent: Option<String>,
        resume: Option<String>,
        now_ms: u64,
    ) -> ClientMsg {
        self.hubs
            .entry(hub_id.to_string())
            .or_default()
            .starts
            .sending(start_id, root, path, model, agent, resume, now_ms)
    }

    /// Notes a start of the orchestrator about to be sent and returns its message.
    pub fn start_orchestrator(&mut self, hub_id: &str, start_id: &str, now_ms: u64) -> ClientMsg {
        self.hubs
            .entry(hub_id.to_string())
            .or_default()
            .starts
            .sending_orchestrator(start_id, now_ms)
    }

    /// Names the backend of a start about to be sent, and returns its message anew.
    pub fn start_on(&mut self, hub_id: &str, start_id: &str, backend: &str) -> Option<ClientMsg> {
        self.hubs
            .get_mut(hub_id)?
            .starts
            .on_backend(start_id, backend)
    }

    /// The hub's roots and what a start there can ask, once it has said.
    pub fn options(&self, hub_id: &str) -> Option<&StartOptions> {
        match self.request(hub_id, &Want::Roots)? {
            Reply::Answered(msg) => match &**msg {
                ServerMsg::Roots(o) => Some(o),
                _ => None,
            },
            _ => None,
        }
    }

    /// The backend of a session that isn't Claude's, as its id and the name the hub gives it.
    pub fn other_backend(&self, hub_id: &str, session_id: &str) -> Option<(&str, String)> {
        let id = backends::other(Some(&self.session(hub_id, session_id)?.info.backend))?;
        Some((id, backends::name(self.options(hub_id), id)))
    }

    /// What the backend of the session lets a client ask of it; everything while not known.
    pub fn capabilities(&self, hub_id: &str, session_id: &str) -> Capabilities {
        self.session(hub_id, session_id)
            .map_or_else(Capabilities::default, |s| s.info.capabilities)
    }

    /// The plan limits of the session's backend, in a line; empty when it sends none.
    pub fn limits_line(&self, hub_id: &str, session_id: &str) -> String {
        self.session(hub_id, session_id)
            .map(|s| backends::limits_line(&s.info.limits))
            .unwrap_or_default()
    }

    /// Why the session ended, in words, for the ends that only a backend's session has.
    pub fn end_why(&self, hub_id: &str, session_id: &str) -> Option<&'static str> {
        let ended = self.session(hub_id, session_id)?.info.ended.as_ref()?;
        backends::end_why(ended.reason.as_deref()?)
    }

    pub fn start_not_sent(&mut self, hub_id: &str, start_id: &str) {
        if let Some(h) = self.hubs.get_mut(hub_id) {
            h.starts.not_sent(start_id);
        }
    }

    /// This client's starts on `hub_id`, oldest first.
    pub fn starts(&self, hub_id: &str) -> Vec<StartView> {
        self.hubs.get(hub_id).map_or_else(Vec::new, |h| {
            h.starts.views(hub_id, |id| h.sessions.contains_key(id))
        })
    }

    fn session_mut(&mut self, hub_id: &str, session_id: &str) -> Option<&mut Session> {
        self.hubs.get_mut(hub_id)?.sessions.get_mut(session_id)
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
            failed: crate::board::failed(a),
            status: a.info.status.clone(),
        });
        walk(s, children, Some(a.info.id.as_str()), depth + 1, seen, rows);
    }
}

impl HubSessions {
    fn message(&mut self, msg: &ServerMsg) -> bool {
        match msg {
            ServerMsg::Snapshot {
                hub,
                sessions,
                notifications,
                ..
            } => {
                self.machine = hub.machine.clone();
                self.features = hub.features.clone();
                self.notices.snapshot(sessions, notifications);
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
                        session.sent = before.sent;
                        session.commands = before.commands;
                    }
                    self.sessions.insert(id, session);
                }
                true
            }
            ServerMsg::Event { event, .. } => self.event(event),
            ServerMsg::History(page) => self.page(page),
            ServerMsg::Welcome { hub, device_id, .. } => {
                let restarted = self.run_id.as_ref().is_some_and(|r| *r != hub.run_id);
                self.run_id = Some(hub.run_id.clone());
                self.machine = hub.machine.clone();
                self.features = hub.features.clone();
                self.device_id = Some(device_id.clone());
                if restarted {
                    for s in self.sessions.values_mut() {
                        s.commands.hub_restarted();
                    }
                }
                let again = self.starts.logged_in(&hub.run_id);
                self.outgoing.extend(again);
                true
            }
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
                    true
                }
                None => false,
            },
            ServerMsg::Command(info) => self
                .sessions
                .get_mut(&info.session_id)
                .is_some_and(|s| s.commands.apply(info)),
            ServerMsg::Start(info) => self.starts.apply(info),
            ServerMsg::Queue(_)
            | ServerMsg::QueueChanged { .. }
            | ServerMsg::QueueResult { .. } => self.queue.apply(msg),
            ServerMsg::Usage(info) => {
                self.usage = Some(Reading::new(info.clone()));
                true
            }
            ServerMsg::Locks(info) => {
                self.locks = Some(info.clone());
                true
            }
            ServerMsg::Watching { session_ids } => {
                self.watching = session_ids.iter().cloned().collect();
                true
            }
            other => self.requests.apply(other),
        }
    }

    fn unheard(&self) -> Vec<ClientMsg> {
        self.sessions
            .values()
            .flat_map(|s| s.commands.unheard())
            .collect()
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
            Event::SessionRemoved { session_id } => {
                let removed = self.sessions.remove(session_id).is_some();
                self.notices.session_removed(session_id) | removed
            }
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
            Event::Notification(n) => self.notices.add(n),
            Event::NotificationWithdrawn {
                notification_id, ..
            } => self.notices.withdraw(notification_id),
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
        self.outgoing.clear();
        self.requests.lost();
        self.queue.connection_lost();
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

    use claude_hub::protocol::{
        AgentInfo, Block, CommandInfo, CommandStatus, Ended, HubInfo, QuestionOutcome, QueueItem,
        QueueKind, QueueList, Role, SessionState, Spend, StartInfo, StartStatus, UsageInfo,
    };
    use claude_transcript::CommandState;
    use claude_transcript::starts::StartState;
    use claude_transcript::transcript::QuestionState;

    use super::*;

    const HUB: &str = "hub1";
    const SESSION: &str = "s1";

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
                at_ms: None,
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
        let asks = s.take_outgoing(HUB, 0);
        assert_eq!(asks.len(), 1);
        let ClientMsg::History { before, .. } = &asks[0] else {
            panic!("not a history request: {:?}", asks[0]);
        };
        assert_eq!(before.as_deref(), Some("r2"));
        assert_ne!(asks[0], first.msg());
        assert!(s.take_outgoing(HUB, 0).is_empty());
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
        assert_eq!(s.take_outgoing(HUB, 15_000).len(), 1);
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

    #[test]
    fn running_gives_the_lists_only_while_the_session_is_live() {
        let task = BackgroundTask {
            id: "b1".into(),
            kind: "shell".into(),
            description: "sleep".into(),
            command: None,
            started_ms: None,
        };
        let mut s = connected();
        s.apply(HUB, &snapshot(vec![], vec![]));
        assert_eq!(s.running(HUB, SESSION), (vec![], vec![]));
        let update = |f: &dyn Fn(&mut SessionInfo)| {
            let mut i = info(SESSION);
            i.tasks = vec![task.clone()];
            f(&mut i);
            event(Event::SessionUpdated(i))
        };
        s.apply(HUB, &update(&|_| {}));
        assert_eq!(s.running(HUB, SESSION).0, std::slice::from_ref(&task));
        assert_eq!(s.head(HUB, SESSION).unwrap().state, State::Tasks);
        s.apply(HUB, &update(&|i| i.connected = false));
        assert!(s.running(HUB, SESSION).0.is_empty());
        s.apply(
            HUB,
            &update(&|i| {
                i.ended = Some(Ended {
                    reason: None,
                    at_ms: 1,
                })
            }),
        );
        assert!(s.running(HUB, SESSION).0.is_empty());
        s.apply(HUB, &update(&|_| {}));
        s.apply(
            HUB,
            &Update::Disconnected {
                error: "x".into(),
                retry_in: Duration::from_secs(1),
            },
        );
        assert!(s.running(HUB, SESSION).0.is_empty());
        assert!(s.running(HUB, "other").0.is_empty());
    }

    fn welcome(run: &str) -> Update {
        Update::Message(ServerMsg::Welcome {
            device_id: "d".into(),
            token: "t".into(),
            hub: HubInfo {
                machine: "jupiter".into(),
                hub_id: HUB.into(),
                run_id: run.into(),
                started_ms: 0,
                version: "0".into(),
                features: Vec::new(),
            },
            addresses: Vec::new(),
        })
    }

    fn command_info(
        id: &str,
        action: Action,
        status: CommandStatus,
        sent: u64,
        updated: u64,
    ) -> CommandInfo {
        CommandInfo {
            session_id: SESSION.into(),
            command_id: id.into(),
            action,
            status,
            reason: None,
            by: Some("tui".into()),
            sent_ms: sent,
            updated_ms: updated,
        }
    }

    fn prompt(text: &str) -> Action {
        Action::Prompt {
            text: text.into(),
            images: Vec::new(),
        }
    }

    fn command_states(s: &Sessions, agent: Option<&str>) -> Vec<(String, CommandState)> {
        s.items(HUB, SESSION, agent)
            .unwrap()
            .into_iter()
            .filter_map(|i| match i {
                Item::Command { id, state, .. } => Some((id, state)),
                _ => None,
            })
            .collect()
    }

    fn open_question(id: &str, agent: Option<&str>, asked_ms: u64) -> OpenQuestion {
        OpenQuestion {
            session_id: SESSION.into(),
            question_id: id.into(),
            agent_id: agent.map(str::to_string),
            questions: vec![claude_hub::protocol::Question {
                question: "Which?".into(),
                header: "Pick".into(),
                options: Vec::new(),
                multi_select: false,
                extra: Default::default(),
            }],
            asked_ms,
        }
    }

    #[test]
    fn a_command_is_placed_in_its_conversation_and_follows_the_hubs_word() {
        let mut s = connected();
        s.apply(
            HUB,
            &snapshot(vec![], vec![row("r1", None, Role::User, "hi")]),
        );
        s.sending_command(HUB, SESSION, "c1", prompt("next"), 100);
        assert_eq!(
            command_states(&s, None),
            [("cmd:c1".to_string(), CommandState::Sending)]
        );
        let info = |status, updated| {
            Update::Message(ServerMsg::Command(command_info(
                "c1",
                prompt("next"),
                status,
                100,
                updated,
            )))
        };
        assert!(s.apply(HUB, &info(CommandStatus::Pending, 101)));
        assert_eq!(command_states(&s, None)[0].1, CommandState::Pending);
        assert!(s.apply(HUB, &info(CommandStatus::Done, 105)));
        assert_eq!(command_states(&s, None)[0].1, CommandState::Done);
        assert!(
            !s.apply(HUB, &info(CommandStatus::Pending, 101)),
            "older word"
        );
        assert_eq!(command_states(&s, None)[0].1, CommandState::Done);
    }

    #[test]
    fn a_note_is_placed_in_the_agents_conversation() {
        let mut s = connected();
        let mut inner = row("a1", Some("ag"), Role::Assistant, "working");
        inner.agent_id = Some("ag".into());
        s.apply(
            HUB,
            &snapshot(vec![agent("ag", None, 1, None)], vec![inner]),
        );
        let note = Action::Note {
            agent_id: "ag".into(),
            text: "look at x".into(),
        };
        s.sending_command(HUB, SESSION, "c1", note, 100);
        assert_eq!(command_states(&s, Some("ag")).len(), 1);
        assert!(command_states(&s, None).is_empty());
    }

    #[test]
    fn a_command_not_sent_is_taken_back() {
        let mut s = connected();
        s.apply(HUB, &snapshot(vec![], vec![]));
        s.sending_command(HUB, SESSION, "c1", prompt("x"), 1);
        s.command_not_sent(HUB, SESSION, "c1");
        assert!(command_states(&s, None).is_empty());
        assert!(s.unheard(HUB).is_empty());
    }

    #[test]
    fn unheard_commands_are_sent_again_after_a_reconnect() {
        let mut s = connected();
        s.apply(HUB, &snapshot(vec![], vec![]));
        s.sending_command(HUB, SESSION, "c1", prompt("lost on the wire"), 1);
        s.sending_command(HUB, SESSION, "c2", prompt("heard"), 2);
        s.apply(
            HUB,
            &Update::Message(ServerMsg::Command(command_info(
                "c2",
                prompt("heard"),
                CommandStatus::Pending,
                2,
                3,
            ))),
        );
        assert_eq!(s.unheard(HUB).len(), 1);
        s.apply(
            HUB,
            &Update::Disconnected {
                error: "gone".into(),
                retry_in: Duration::from_secs(1),
            },
        );
        assert!(s.take_outgoing(HUB, 0).is_empty());
        s.apply(
            HUB,
            &Update::Connected {
                address: "a".into(),
            },
        );
        let out = s.take_outgoing(HUB, 0);
        assert_eq!(
            out,
            [ClientMsg::Command {
                session_id: SESSION.into(),
                command_id: "c1".into(),
                action: prompt("lost on the wire"),
            }]
        );
    }

    #[test]
    fn a_restarted_hub_loses_the_unsettled_commands_it_knew() {
        let mut s = connected();
        s.apply(HUB, &welcome("run1"));
        s.apply(HUB, &snapshot(vec![], vec![]));
        s.sending_command(HUB, SESSION, "c1", prompt("a"), 1);
        s.apply(
            HUB,
            &Update::Message(ServerMsg::Command(command_info(
                "c1",
                prompt("a"),
                CommandStatus::Queued,
                1,
                2,
            ))),
        );
        s.apply(HUB, &welcome("run1"));
        assert_eq!(command_states(&s, None)[0].1, CommandState::Queued);
        s.apply(HUB, &welcome("run2"));
        assert_eq!(command_states(&s, None)[0].1, CommandState::Lost);
    }

    #[test]
    fn an_answer_result_marks_the_question_accepted_or_refused() {
        let mut s = connected();
        s.apply(HUB, &snapshot(vec![], vec![]));
        let result = |accepted, reason: Option<&str>| {
            Update::Message(ServerMsg::AnswerResult {
                session_id: SESSION.into(),
                question_id: "q1".into(),
                accepted,
                reason: reason.map(str::to_string),
            })
        };
        s.answering(HUB, SESSION, "q1");
        assert_eq!(s.hubs[HUB].sessions[SESSION].sent["q1"], Sent::Sending);
        assert!(s.apply(HUB, &result(false, Some("stale"))));
        assert_eq!(
            s.hubs[HUB].sessions[SESSION].sent["q1"],
            Sent::Refused {
                reason: "stale".into()
            }
        );
        assert!(s.apply(HUB, &result(true, None)));
        assert_eq!(s.hubs[HUB].sessions[SESSION].sent["q1"], Sent::Accepted);
        s.answering(HUB, SESSION, "q2");
        s.answer_not_sent(HUB, SESSION, "q2");
        assert!(!s.hubs[HUB].sessions[SESSION].sent.contains_key("q2"));
        s.apply(HUB, &snapshot(vec![], vec![]));
        assert_eq!(
            s.hubs[HUB].sessions[SESSION].sent["q1"],
            Sent::Accepted,
            "kept across a snapshot"
        );
    }

    #[test]
    fn the_inbox_lists_open_questions_of_every_hub_oldest_first() {
        let mut s = Sessions::default();
        for hub in ["hubA", "hubB"] {
            s.apply(
                hub,
                &Update::Connected {
                    address: "a".into(),
                },
            );
            s.apply(hub, &snapshot(vec![agent("ag", None, 1, None)], vec![]));
        }
        s.apply(
            "hubA",
            &event(Event::QuestionOpened(open_question("qa", None, 50))),
        );
        s.apply(
            "hubB",
            &event(Event::QuestionOpened(open_question("qb", Some("ag"), 20))),
        );
        s.apply(
            "hubA",
            &event(Event::QuestionOpened(open_question("qc", None, 90))),
        );
        assert_eq!(s.question_count(), 3);
        let rows = s.inbox();
        assert_eq!(
            rows.iter()
                .map(|r| r.question_id.as_str())
                .collect::<Vec<_>>(),
            ["qb", "qa", "qc"]
        );
        assert_eq!(rows[0].hub_id, "hubB");
        assert_eq!(rows[0].agent_type, "Explore");
        assert_eq!(rows[1].agent_type, "main");
        assert_eq!(rows[1].project, "claude");
        assert_eq!(rows[1].machine, "jupiter");
        assert_eq!(
            (rows[1].header.as_str(), rows[1].text.as_str()),
            ("Pick", "Which?")
        );
        assert_eq!(rows[1].questions, 1);
        s.apply(
            "hubA",
            &event(Event::QuestionClosed {
                session_id: SESSION.into(),
                question_id: "qa".into(),
                outcome: QuestionOutcome::AnsweredInTerminal,
                answers: None,
                by: None,
            }),
        );
        assert_eq!(s.question_count(), 2);
        assert_eq!(
            s.inbox()
                .iter()
                .map(|r| r.question_id.as_str())
                .collect::<Vec<_>>(),
            ["qb", "qc"]
        );
    }

    #[test]
    fn an_inbox_row_carries_the_session_and_the_agent() {
        let mut s = connected();
        let mut ag = agent("ag", None, 1, None);
        ag.info.description = "read the logs".into();
        s.apply(HUB, &snapshot(vec![ag], vec![]));
        s.apply(
            HUB,
            &event(Event::QuestionOpened(open_question("qa", Some("ag"), 5))),
        );
        s.apply(
            HUB,
            &event(Event::QuestionOpened(open_question("qb", None, 6))),
        );
        s.answering(HUB, SESSION, "qb");
        let rows = s.inbox();
        assert_eq!(rows[0].branch.as_deref(), Some("main"));
        assert_eq!(rows[0].name.as_deref(), Some("Fix the board"));
        assert_eq!(rows[0].agent_description, "read the logs");
        assert!(!rows[0].sending);
        assert!(!rows[0].stale);
        assert_eq!(rows[1].agent_description, "");
        assert!(rows[1].sending);
        s.apply(
            HUB,
            &Update::Disconnected {
                error: "x".into(),
                retry_in: Duration::from_secs(1),
            },
        );
        assert!(s.inbox().iter().all(|r| r.stale));
    }

    #[test]
    fn figures_carry_the_run_of_an_agent_and_of_the_session() {
        let mut s = connected();
        let mut ag = agent("ag", None, 100, Some(160));
        ag.info.model = Some("claude-opus-4".into());
        ag.info.usage = Some(claude_hub::protocol::TokenUsage {
            input: 1,
            output: 12_000,
            cache_read: 0,
            cache_write: 0,
        });
        let mut quiet = agent("quiet", None, 100, None);
        quiet.info.started_ms = None;
        quiet.first_seen_ms = 77;
        s.apply(HUB, &snapshot(vec![ag, quiet], vec![]));
        let f = s.figures(HUB, SESSION, Some("ag"));
        assert_eq!(f.model.as_deref(), Some("claude-opus-4"));
        assert_eq!((f.started_ms, f.ended_ms), (Some(100), Some(160)));
        assert_eq!(f.output, Some(12_000));
        let f = s.figures(HUB, SESSION, Some("quiet"));
        assert_eq!((f.started_ms, f.ended_ms, f.output), (Some(77), None, None));
        let f = s.figures(HUB, SESSION, None);
        assert_eq!((f.started_ms, f.ended_ms, f.output), (Some(10), None, None));
        let mut ended = info(SESSION);
        ended.model = Some("claude-sonnet-4".into());
        ended.ended = Some(Ended {
            reason: None,
            at_ms: 500,
        });
        s.apply(HUB, &event(Event::SessionUpdated(ended)));
        let f = s.figures(HUB, SESSION, None);
        assert_eq!(f.model.as_deref(), Some("claude-sonnet-4"));
        assert_eq!(f.ended_ms, Some(500));
    }

    #[test]
    fn a_cleared_session_points_to_its_replacement() {
        let mut s = connected();
        let mut next = info("s2");
        next.cleared_from = Some(SESSION.into());
        s.apply(
            HUB,
            &Update::Message(ServerMsg::Snapshot {
                hub: HubInfo {
                    machine: "jupiter".into(),
                    hub_id: HUB.into(),
                    run_id: "r".into(),
                    started_ms: 0,
                    version: "0".into(),
                    features: Vec::new(),
                },
                sessions: vec![
                    SessionState {
                        info: info(SESSION),
                        agents: vec![],
                        rows: vec![],
                        questions: vec![],
                        notifications: vec![],
                    },
                    SessionState {
                        info: next,
                        agents: vec![],
                        rows: vec![],
                        questions: vec![],
                        notifications: vec![],
                    },
                ],
                seq: 1,
                notifications: vec![],
            }),
        );
        assert_eq!(s.cleared_to(HUB, SESSION).as_deref(), Some("s2"));
        assert_eq!(s.cleared_to(HUB, "s2"), None);
    }

    #[test]
    fn can_send_says_why_not() {
        let mut s = Sessions::default();
        assert_eq!(s.can_send(HUB, SESSION, None), Err("Machine offline"));
        s.apply(
            HUB,
            &Update::Connected {
                address: "a".into(),
            },
        );
        assert_eq!(s.can_send(HUB, SESSION, None), Err("Session ended"));
        let agents = vec![agent("run", None, 1, None), agent("done", None, 1, Some(5))];
        s.apply(HUB, &snapshot(agents, vec![]));
        assert_eq!(s.can_send(HUB, SESSION, None), Ok(()));
        assert_eq!(s.can_send(HUB, SESSION, Some("run")), Ok(()));
        assert_eq!(s.can_send(HUB, SESSION, Some("done")), Err("Agent ended"));
        let mut gone = info(SESSION);
        gone.connected = false;
        s.apply(HUB, &event(Event::SessionUpdated(gone.clone())));
        assert_eq!(s.can_send(HUB, SESSION, None), Err("Session not connected"));
        gone.ended = Some(claude_hub::protocol::Ended {
            reason: None,
            at_ms: 9,
        });
        s.apply(HUB, &event(Event::SessionUpdated(gone)));
        assert_eq!(s.can_send(HUB, SESSION, None), Err("Session ended"));
        s.apply(
            HUB,
            &Update::Disconnected {
                error: "x".into(),
                retry_in: Duration::from_secs(1),
            },
        );
        assert_eq!(s.can_send(HUB, SESSION, None), Err("Machine offline"));
    }

    #[test]
    fn waiting_prompts_counts_prompts_the_agent_hasnt_taken() {
        let mut s = connected();
        s.apply(HUB, &snapshot(vec![], vec![]));
        assert_eq!(s.waiting_prompts(HUB, SESSION, None), 0);
        s.sending_command(HUB, SESSION, "c1", prompt("later"), 100);
        s.apply(
            HUB,
            &Update::Message(ServerMsg::Command(command_info(
                "c1",
                prompt("later"),
                CommandStatus::Queued,
                100,
                101,
            ))),
        );
        assert_eq!(s.waiting_prompts(HUB, SESSION, None), 1);
    }

    #[test]
    fn a_hub_that_comes_back_is_asked_for_its_options_again() {
        let mut s = connected();
        s.ask(HUB, Want::Roots, 0, None).unwrap();
        s.ask(HUB, Want::Projects, 0, None).unwrap();
        let options = claude_hub::protocol::StartOptions {
            backends: Vec::new(),
            roots: Vec::new(),
            models: Vec::new(),
            default_model: None,
        };
        s.apply(HUB, &Update::Message(ServerMsg::Roots(options)));
        assert!(s.options(HUB).is_some());
        s.apply(
            HUB,
            &Update::Connected {
                address: "a:1".into(),
            },
        );
        assert_eq!(s.request(HUB, &Want::Roots), None);
        assert!(s.request(HUB, &Want::Projects).is_some());
    }

    #[test]
    fn requests_go_through_the_hub_and_end_with_the_connection() {
        use crate::requests::Reply;
        let mut s = connected();
        let msg = s.ask(HUB, Want::Roots, 0, None).unwrap();
        assert_eq!(msg, ClientMsg::Roots);
        assert_eq!(s.ask(HUB, Want::Roots, 1, None), None);
        assert_eq!(s.request(HUB, &Want::Roots), Some(&Reply::Waiting));
        let reply = ServerMsg::Roots(claude_hub::protocol::StartOptions {
            backends: Vec::new(),
            roots: Vec::new(),
            models: Vec::new(),
            default_model: None,
        });
        assert!(s.apply(HUB, &Update::Message(reply.clone())));
        assert_eq!(
            s.request(HUB, &Want::Roots),
            Some(&Reply::Answered(Box::new(reply)))
        );
        s.ask(HUB, Want::Projects, 5, None);
        s.apply(
            HUB,
            &Update::Disconnected {
                error: "x".into(),
                retry_in: Duration::from_secs(1),
            },
        );
        assert_eq!(
            s.request(HUB, &Want::Projects),
            Some(&Reply::Failed("disconnected".into()))
        );
        s.ask(
            HUB,
            Want::SlashCommands {
                session_id: "s".into(),
            },
            100,
            None,
        );
        assert!(s.expire(20_100));
        assert_eq!(
            s.request(
                HUB,
                &Want::SlashCommands {
                    session_id: "s".into()
                }
            ),
            Some(&Reply::Failed("no_answer".into()))
        );
    }

    fn start_info(id: &str, status: StartStatus, updated: u64) -> StartInfo {
        StartInfo {
            backend: None,
            start_id: id.into(),
            root: "/r".into(),
            path: "p".into(),
            model: None,
            agent: None,
            resume: None,
            status,
            session_id: Some("s9".into()),
            tmux_pane: None,
            reason: None,
            output: None,
            trusted: false,
            by: Some("tui".into()),
            sent_ms: 1,
            updated_ms: updated,
        }
    }

    #[test]
    fn starts_follow_the_hub_and_are_sent_again_only_to_the_same_run() {
        let mut s = connected();
        s.apply(HUB, &welcome("run1"));
        let msg = s.start(HUB, "st1", "/r", "p", None, None, None, 10);
        assert!(matches!(msg, ClientMsg::Start { .. }));
        assert_eq!(s.starts(HUB).len(), 1);
        assert_eq!(s.starts(HUB)[0].state, StartState::Sending);
        s.apply(
            HUB,
            &Update::Message(ServerMsg::Start(start_info(
                "st1",
                StartStatus::Starting,
                20,
            ))),
        );
        assert_eq!(s.starts(HUB)[0].state, StartState::Starting);
        // The same run logs in again: the start is sent again.
        s.apply(HUB, &welcome("run1"));
        assert_eq!(s.take_outgoing(HUB, 0), std::slice::from_ref(&msg));
        // Another run: it is lost, not sent.
        s.apply(HUB, &welcome("run2"));
        assert!(s.take_outgoing(HUB, 0).is_empty());
        assert_eq!(s.starts(HUB)[0].state, StartState::Lost);
        s.start(HUB, "st2", "/r", "q", None, None, None, 30);
        s.start_not_sent(HUB, "st2");
        assert_eq!(s.starts(HUB).len(), 1);
    }

    fn msg(m: ServerMsg) -> Update {
        Update::Message(m)
    }

    fn queue_item(id: &str, kind: QueueKind) -> QueueItem {
        QueueItem {
            files: vec![],
            id: id.into(),
            project: QueueProject::of(&info(SESSION)),
            key: id.into(),
            kind,
            title: format!("title {id}"),
            lines: Vec::new(),
            new_lines: Vec::new(),
            links: Vec::new(),
            default: None,
            options: Vec::new(),
            session_id: SESSION.into(),
            machine: "jupiter".into(),
            posted_ms: 1,
            updated_ms: 1,
            updates: 1,
            order_ms: 1,
            seen_ms: None,
            done_ms: None,
            done_by: None,
            answer: None,
            cleared_ms: None,
        }
    }

    fn queue_msg(items: Vec<QueueItem>) -> Update {
        msg(ServerMsg::Queue(QueueList {
            items,
            last_opened_ms: None,
        }))
    }

    fn disconnected() -> Update {
        Update::Disconnected {
            error: "x".into(),
            retry_in: Duration::from_secs(1),
        }
    }

    #[test]
    fn the_queue_follows_the_hub_and_a_decision_can_be_answered_while_its_project_is_live() {
        let mut s = connected();
        s.apply(HUB, &welcome("r"));
        s.apply(HUB, &snapshot(Vec::new(), Vec::new()));
        s.apply(
            HUB,
            &queue_msg(vec![
                queue_item("q1", QueueKind::Decision),
                queue_item("q2", QueueKind::Done),
            ]),
        );
        let view = s.queue_view(10);
        assert_eq!(view.unseen.len(), 2);
        assert_eq!(view.unseen[0].hub_machine, "jupiter");
        assert!(view.unseen[0].can_answer);
        assert!(!view.unseen[1].can_answer);

        s.apply(
            HUB,
            &msg(ServerMsg::QueueChanged {
                items: Vec::new(),
                removed: vec!["q2".into()],
                last_opened_ms: Some(5),
            }),
        );
        let view = s.queue_view(10);
        assert_eq!(view.unseen.len(), 1);
        assert_eq!(view.last_opened_ms, Some(5));

        let mut ended = info(SESSION);
        ended.ended = Some(Ended {
            reason: None,
            at_ms: 3,
        });
        s.apply(HUB, &event(Event::SessionUpdated(ended)));
        assert!(!s.queue_view(10).unseen[0].can_answer);
    }

    #[test]
    fn a_mark_shows_at_once_and_a_refusal_stays_on_the_item() {
        let mut s = connected();
        s.apply(HUB, &queue_msg(vec![queue_item("q1", QueueKind::Action)]));
        let out = s.queue_mark(HUB, "q1", QueueMark::Seen, 50);
        assert_eq!(
            out,
            ClientMsg::QueueMark {
                item_id: "q1".into(),
                mark: QueueMark::Seen
            }
        );
        let view = s.queue_view(60);
        assert!(view.unseen.is_empty());
        assert_eq!(view.open[0].pending, Some("seen"));

        s.apply(
            HUB,
            &msg(ServerMsg::QueueResult {
                item_id: "q1".into(),
                accepted: false,
                reason: Some("unknown_item".into()),
                session_id: None,
            }),
        );
        let view = s.queue_view(60);
        assert_eq!(view.unseen[0].pending, None);
        assert_eq!(
            view.unseen[0].refused.as_deref(),
            Some("refused: unknown_item")
        );
    }

    #[test]
    fn an_answer_is_pending_until_the_result_and_a_lost_connection_ends_it() {
        let mut s = connected();
        s.apply(HUB, &queue_msg(vec![queue_item("q1", QueueKind::Decision)]));
        let out = s.queue_answer(HUB, "q1", "yes");
        assert_eq!(
            out,
            ClientMsg::QueueAnswer {
                item_id: "q1".into(),
                text: "yes".into()
            }
        );
        assert_eq!(s.queue_view(1).unseen[0].pending, Some("answer"));
        s.apply(HUB, &disconnected());
        let view = s.queue_view(1);
        assert_eq!(view.unseen[0].pending, None);
        assert!(!view.unseen[0].can_answer);
    }

    fn notification(id: &str, session: &str, kind: NotificationKind, at_ms: u64) -> Notification {
        Notification {
            id: id.into(),
            session_id: session.into(),
            kind,
            title: format!("title {id}"),
            text: String::new(),
            at_ms,
            question: None,
            item_id: None,
            devices: Vec::new(),
        }
    }

    fn notified(n: Notification) -> Update {
        event(Event::Notification(n))
    }

    #[test]
    fn notifications_come_with_the_snapshot_and_follow_events() {
        let mut s = connected();
        s.apply(HUB, &welcome("r"));
        let state = SessionState {
            info: info(SESSION),
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: vec![
                notification("n2", SESSION, NotificationKind::Turn, 20),
                notification("n1", SESSION, NotificationKind::Notify, 10),
            ],
        };
        s.apply(
            HUB,
            &msg(ServerMsg::Snapshot {
                hub: HubInfo {
                    machine: "jupiter".into(),
                    hub_id: HUB.into(),
                    run_id: "r".into(),
                    started_ms: 0,
                    version: "0".into(),
                    features: vec!["stop".into()],
                },
                seq: 1,
                sessions: vec![state],
                notifications: vec![notification("top", "gone", NotificationKind::Review, 15)],
            }),
        );
        let ids = |s: &Sessions| -> Vec<String> {
            s.notices().into_iter().map(|r| r.notification.id).collect()
        };
        assert_eq!(ids(&s), ["n1", "top", "n2"]);
        let rows = s.notices();
        assert_eq!(rows[0].project, "claude");
        assert_eq!(rows[0].machine, "jupiter");
        assert_eq!(rows[1].project, "");
        assert_eq!(s.features(HUB), ["stop"]);

        assert!(s.apply(
            HUB,
            &notified(notification("n3", SESSION, NotificationKind::Turn, 5))
        ));
        assert_eq!(ids(&s), ["n3", "n1", "top", "n2"]);
        assert!(s.apply(
            HUB,
            &event(Event::NotificationWithdrawn {
                session_id: SESSION.into(),
                notification_id: "n1".into(),
                reason: "opened".into(),
            })
        ));
        assert_eq!(ids(&s), ["n3", "top", "n2"]);
        s.apply(
            HUB,
            &event(Event::SessionRemoved {
                session_id: SESSION.into(),
            }),
        );
        assert_eq!(ids(&s), ["top"]);
    }

    #[test]
    fn notifications_for_other_devices_are_left_out() {
        let mut s = connected();
        s.apply(HUB, &welcome("r"));
        let mut other = notification("n1", SESSION, NotificationKind::Notify, 1);
        other.devices = vec!["elsewhere".into()];
        let mut mine = notification("n2", SESSION, NotificationKind::Notify, 2);
        mine.devices = vec!["d".into()];
        s.apply(HUB, &notified(other));
        s.apply(HUB, &notified(mine));
        let ids: Vec<String> = s.notices().into_iter().map(|r| r.notification.id).collect();
        assert_eq!(ids, ["n2"]);
    }

    #[test]
    fn a_notification_for_the_session_on_screen_asks_the_hub_to_withdraw_it() {
        let mut s = connected();
        s.apply(HUB, &snapshot(Vec::new(), Vec::new()));
        s.take_outgoing(HUB, 0);
        s.look(Some((HUB, SESSION)));
        s.apply(
            HUB,
            &notified(notification("n1", SESSION, NotificationKind::Turn, 1)),
        );
        s.apply(
            HUB,
            &notified(notification("n2", "other", NotificationKind::Turn, 2)),
        );
        s.apply(
            HUB,
            &notified(notification("n3", SESSION, NotificationKind::Question, 3)),
        );
        assert_eq!(
            s.take_outgoing(HUB, 0),
            [ClientMsg::Opened {
                session_id: SESSION.into()
            }]
        );
        s.look(None);
        s.apply(
            HUB,
            &notified(notification("n4", SESSION, NotificationKind::Turn, 4)),
        );
        assert!(s.take_outgoing(HUB, 0).is_empty());
    }

    #[test]
    fn usage_and_watching_come_from_the_hubs_messages() {
        use claude_transcript::usage::Role as UsageRole;
        let mut s = connected();
        s.apply(HUB, &welcome("r"));
        let view = s.usage_view(10);
        assert_eq!(view.entries[0].role, UsageRole::Unheard);
        s.apply(
            HUB,
            &msg(ServerMsg::Usage(UsageInfo {
                available: false,
                view: None,
                reason: Some("off".into()),
                updated_ms: 7,
            })),
        );
        let view = s.usage_view(10);
        assert_eq!(view.entries[0].role, UsageRole::Unavailable);
        assert_eq!(view.entries[0].reason.as_deref(), Some("off"));
        assert_eq!(view.entries[0].machine, "jupiter");

        assert!(!s.watched(HUB, SESSION));
        s.apply(
            HUB,
            &msg(ServerMsg::Watching {
                session_ids: vec![SESSION.into()],
            }),
        );
        assert!(s.watched(HUB, SESSION));
        s.apply(
            HUB,
            &msg(ServerMsg::Watching {
                session_ids: Vec::new(),
            }),
        );
        assert!(!s.watched(HUB, SESSION));
    }

    #[test]
    fn spend_rows_list_sessions_with_a_spend_largest_first() {
        let spend = |all: f64| SpendInfo {
            own: Spend {
                all,
                scoped: Vec::new(),
            },
            total: Spend {
                all,
                scoped: Vec::new(),
            },
        };
        let mut s = connected();
        for (id, all) in [("a", Some(1.5)), ("b", Some(4.0)), ("c", None)] {
            let mut i = info(id);
            i.spend = all.map(spend);
            s.apply(HUB, &event(Event::SessionUpdated(i)));
        }
        let ids: Vec<String> = s.spend_rows().into_iter().map(|r| r.session_id).collect();
        assert_eq!(ids, ["b", "a"]);
    }

    fn locks_info(machine: &str, updated_ms: u64) -> LocksInfo {
        LocksInfo {
            machine: machine.into(),
            resources: Vec::new(),
            landings: Vec::new(),
            updated_ms,
        }
    }

    fn welcome_on(hub_id: &str, machine: &str, features: &[&str]) -> Update {
        Update::Message(ServerMsg::Welcome {
            device_id: "d".into(),
            token: "t".into(),
            hub: HubInfo {
                machine: machine.into(),
                hub_id: hub_id.into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "0".into(),
                features: features.iter().map(|f| f.to_string()).collect(),
            },
            addresses: Vec::new(),
        })
    }

    #[test]
    fn locks_view_keeps_a_hub_message() {
        let mut s = Sessions::default();
        s.apply("h1", &welcome_on("h1", "jupiter", &["locks"]));
        s.apply(
            "h1",
            &Update::Connected {
                address: "a".into(),
            },
        );
        assert!(s.apply("h1", &msg(ServerMsg::Locks(locks_info("jupiter", 5)))));
        let view = s.locks_view();
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].machine, "jupiter");
        assert!(view[0].tracked && view[0].connected);
        assert_eq!(view[0].info.as_ref().map(|i| i.updated_ms), Some(5));
    }

    #[test]
    fn locks_view_marks_a_hub_without_the_feature() {
        let mut s = Sessions::default();
        s.apply("h1", &welcome_on("h1", "mars", &[]));
        let view = s.locks_view();
        assert!(!view[0].tracked);
        assert!(!view[0].connected);
        assert!(view[0].info.is_none());
    }

    #[test]
    fn locks_view_merges_hubs_of_one_machine() {
        let mut s = Sessions::default();
        s.apply("h1", &welcome_on("h1", "jupiter", &[]));
        s.apply("h2", &welcome_on("h2", "jupiter", &["locks"]));
        s.apply(
            "h2",
            &Update::Connected {
                address: "a".into(),
            },
        );
        s.apply("h1", &msg(ServerMsg::Locks(locks_info("jupiter", 9))));
        s.apply("h2", &msg(ServerMsg::Locks(locks_info("jupiter", 4))));
        let view = s.locks_view();
        assert_eq!(view.len(), 1);
        assert!(view[0].tracked && view[0].connected);
        assert_eq!(view[0].hub_id, "h1");
        assert_eq!(view[0].info.as_ref().map(|i| i.updated_ms), Some(9));
        s.apply("h2", &msg(ServerMsg::Locks(locks_info("jupiter", 12))));
        let view = s.locks_view();
        assert_eq!(view[0].hub_id, "h2");
        assert_eq!(view[0].info.as_ref().map(|i| i.updated_ms), Some(12));
    }

    #[test]
    fn locks_view_lists_machines_by_name() {
        let mut s = Sessions::default();
        s.apply("h1", &welcome_on("h1", "venus", &["locks"]));
        s.apply("h2", &welcome_on("h2", "earth", &["locks"]));
        let names: Vec<String> = s.locks_view().into_iter().map(|m| m.machine).collect();
        assert_eq!(names, ["earth", "venus"]);
    }
}
