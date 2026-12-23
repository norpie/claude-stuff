//! Drives the sessions a backend holds: it does for them what the mod does for a Claude session,
//! through the same calls on the hub's state.

use std::collections::{HashMap, VecDeque};
use std::future::{Future, pending};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use futures_util::stream::FuturesUnordered;
use tokio::time::Instant;

use super::backend::{AgentEvent, AgentSession, Backend, Held, Interrupted, SessionError};
use super::{PollGuard, Shared, devices, git, now_ms, short};
use crate::history;
use crate::protocol::{
    Action, AgentInfo, Answers, AskRequest, AskStatus, Capabilities, CommandInfo, CommandStatus,
    ContextInfo, Controls, EventBatch, Hello, LimitInfo, ModEvent, Question, QuestionSide,
    SlashCommand,
};
use crate::state::Hold;

/// How long a call to the session may take, a prompt's aside.
const CALL_WAIT: Duration = Duration::from_secs(60);
/// How long a resumed session's history read may take: commands wait for it, and the sweep refuses
/// one left untaken for 30 s.
const RESUME_WAIT: Duration = Duration::from_secs(10);
/// A prompt not taken by then is reported `queued`, which the sweep leaves alone.
const QUEUED_AFTER: Duration = Duration::from_secs(2);
/// Rows a resumed session starts with.
const RESUME_ROWS: usize = 100;
const NAME_MAX: usize = 80;

/// Where the session was started.
pub(super) struct Place {
    pub folder: PathBuf,
    pub resumed: bool,
}

/// Runs the session in a task of its own, which [`stop`] waits for. A stopping hub drops it.
pub(super) fn start(sh: &Arc<Shared>, backend: Arc<dyn Backend>, held: Held, place: Place) {
    let mut drivers = sh.drivers();
    if *sh.stopping.borrow() {
        return;
    }
    drivers.retain(|d| !d.is_finished());
    drivers.push(tokio::spawn(run(sh.clone(), backend, held, place)));
}

/// Tells every driver to end its session and waits, up to `limit`.
pub(super) async fn stop(sh: &Shared, limit: Duration) {
    let drivers = {
        let mut lock = sh.drivers();
        sh.stopping.send_replace(true);
        std::mem::take(&mut *lock)
    };
    let deadline = Instant::now() + limit;
    for mut driver in drivers {
        if tokio::time::timeout_at(deadline, &mut driver)
            .await
            .is_err()
        {
            driver.abort();
        }
    }
}

struct Driver {
    sh: Arc<Shared>,
    session: Arc<dyn AgentSession>,
    /// The session's id, which changes when it is replaced.
    id: String,
    folder: PathBuf,
    repo: git::Identity,
    backend: &'static str,
    /// Set in front of the backend's ask ids, which start again with its process: the state
    /// remembers how a question was settled.
    nonce: String,
    /// Keeps the session connected.
    poll: Option<PollGuard>,
    controls: Option<Controls>,
    capabilities: Capabilities,
    limits: Vec<LimitInfo>,
    agents: HashMap<String, AgentInfo>,
    /// Open questions: the hub's id to the backend's.
    asks: HashMap<String, String>,
    /// The session's own slash commands.
    slash: Vec<SlashCommand>,
    /// Commands behind the one under way.
    waiting: VecDeque<CommandInfo>,
    /// The `Stop` under way.
    stopping: Option<CommandInfo>,
}

/// The command under way, of those that go one at a time.
struct Current {
    command: CommandInfo,
    /// When to report it `queued`.
    queued_at: Option<Instant>,
    call: BoxFuture<'static, Result<(), SessionError>>,
}

/// What a call that runs beside the current command came to.
enum Side {
    Abort(CommandInfo, Result<Interrupted, SessionError>),
    Stop {
        command: CommandInfo,
        interrupted: Option<Result<Interrupted, SessionError>>,
        closed: Result<(), SessionError>,
    },
    Answer(Result<(), SessionError>),
}

type Sides = FuturesUnordered<BoxFuture<'static, Side>>;

async fn timed<T>(call: impl Future<Output = Result<T, SessionError>>) -> Result<T, SessionError> {
    tokio::time::timeout(CALL_WAIT, call)
        .await
        .unwrap_or_else(|_| Err(SessionError::Failed("no_result".to_string())))
}

fn reason(error: SessionError) -> String {
    match error {
        SessionError::Unsupported => "unsupported".to_string(),
        SessionError::UnknownModel => "unknown_model".to_string(),
        SessionError::NoEffort => "no_effort".to_string(),
        SessionError::Failed(text) => text,
    }
}

/// The word of a text that is only `/word`.
fn lone_word(text: &str) -> Option<&str> {
    let word = text.trim().strip_prefix('/')?;
    let plain = !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || c == '/');
    plain.then_some(word)
}

fn builtin(name: &str, description: &str) -> SlashCommand {
    SlashCommand {
        name: name.to_string(),
        description: description.to_string(),
        source: "builtin".to_string(),
        plugin: None,
        skill: false,
    }
}

async fn run(sh: Arc<Shared>, backend: Arc<dyn Backend>, held: Held, place: Place) {
    let Held {
        session_id,
        name,
        model,
        effort,
        controls,
        capabilities,
        limits,
        session,
        mut events,
    } = held;
    let mut stopping = sh.stopping.subscribe();
    let folder = place.folder.clone();
    let repo = tokio::task::spawn_blocking(move || git::identity(&folder))
        .await
        .unwrap_or_default();
    let nonce = devices::random_hex(4).unwrap_or_else(|_| now_ms().to_string());
    let mut driver = Driver {
        sh: sh.clone(),
        session,
        id: session_id,
        folder: place.folder,
        repo,
        backend: backend.id(),
        nonce,
        poll: None,
        controls,
        capabilities,
        limits,
        agents: HashMap::new(),
        asks: HashMap::new(),
        slash: Vec::new(),
        waiting: VecDeque::new(),
        stopping: None,
    };
    driver.hello(None, name, model, effort);
    if place.resumed {
        tokio::select! {
            () = driver.backfill(&*backend) => {}
            () = async { let _ = stopping.wait_for(|s| *s).await; } => {}
        }
    }

    let mut current: Option<Current> = None;
    let mut side = Sides::new();
    let ended = loop {
        // Registered before the state is looked at, so no wake-up is lost.
        let ready = sh.commands_ready.notified();
        let answered = sh.answered.notified();
        tokio::pin!(ready, answered);
        ready.as_mut().enable();
        answered.as_mut().enable();
        if *stopping.borrow() {
            break Some("hub_stopped".to_string());
        }
        driver.answers(&side);
        driver.take(&side);
        driver.next(&mut current);
        let queued_at = current.as_ref().and_then(|c| c.queued_at);
        tokio::select! {
            () = async { let _ = stopping.wait_for(|s| *s).await; } => {}
            event = events.next() => match event {
                Some(AgentEvent::Closed { reason })
                | Some(AgentEvent::Hub(ModEvent::End { reason: Some(reason), .. })) => {
                    break Some(reason);
                }
                Some(AgentEvent::Hub(ModEvent::End { reason: None, .. })) | None => {
                    break Some("closed".to_string());
                }
                Some(event) => driver.event(event, current.as_ref()),
            },
            result = async {
                match &mut current {
                    Some(c) => (&mut c.call).await,
                    None => pending().await,
                }
            } => {
                if let Some(done) = current.take() {
                    driver.finished(&done.command, result);
                }
            }
            () = async {
                match queued_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => pending().await,
                }
            } => {
                if let Some(c) = &mut current {
                    c.queued_at = None;
                    driver.report(&c.command, CommandStatus::Queued, None);
                }
            }
            Some(done) = side.next() => {
                if driver.side(done) {
                    break None;
                }
            }
            () = &mut ready => {}
            () = &mut answered => {}
        }
    };
    match ended {
        Some(reason) => match driver.stopping.take() {
            // A stop the session ended under was carried out.
            Some(command) => {
                driver.report(&command, CommandStatus::Done, None);
                driver.end("exit");
            }
            None => driver.end(&reason),
        },
        None => driver.end("exit"),
    }
    driver.poll = None;
}

impl Driver {
    fn apply(&self, session_id: &str, events: Vec<ModEvent>, context: Option<ContextInfo>) {
        let batch = EventBatch {
            session_id: session_id.to_string(),
            events,
            dropped: 0,
            context,
        };
        let mut state = self.sh.state();
        if let Ok(out) = state.apply(batch, now_ms()) {
            self.sh.publish(out);
            self.sh.publish_commands(&mut state);
        }
    }

    fn report(&self, command: &CommandInfo, status: CommandStatus, reason: Option<String>) {
        let result = ModEvent::CommandResult {
            command_id: command.command_id.clone(),
            status,
            reason,
            at_ms: now_ms(),
        };
        self.apply(&command.session_id, vec![result], None);
    }

    fn refuse(&self, command: &CommandInfo, reason: &str) {
        self.report(command, CommandStatus::Refused, Some(reason.to_string()));
    }

    /// Says hello for the session, as its mod would, and marks its start ready.
    fn hello(
        &mut self,
        cleared_from: Option<String>,
        name: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    ) {
        let now = now_ms();
        let hello = Hello {
            session_id: self.id.clone(),
            cwd: self.folder.display().to_string(),
            start_dir: None,
            repo_root: self.repo.root.clone(),
            repo_remote: self.repo.remote.clone(),
            branch: self.repo.branch.clone(),
            tmux_pane: None,
            tmux: None,
            transcript_path: None,
            model,
            agent_type: None,
            mod_version: env!("CARGO_PKG_VERSION").to_string(),
            started_ms: now,
            cleared_from,
            commands: true,
            set_model: true,
            effort,
            backend: Some(self.backend.to_string()),
            peer: false,
        };
        let hold = Hold {
            controls: self.controls.clone(),
            capabilities: self.capabilities,
            limits: self.limits.clone(),
            name,
        };
        {
            let mut state = self.sh.state();
            let out = state.hello(hello, now);
            self.sh.publish(out);
            let out = state.hold(&self.id, hold);
            self.sh.publish(out);
            if let Some(out) = state.poll_started(&self.id, now) {
                self.sh.publish(out);
            }
            self.sh.publish_commands(&mut state);
        }
        self.poll = Some(PollGuard {
            shared: self.sh.clone(),
            session_id: self.id.clone(),
        });
        eprintln!(
            "hello {} ({}) cwd {}",
            short(&self.id),
            self.backend,
            self.folder.display()
        );
        let started = self.sh.starts().hello(&self.id, None, now);
        if let Some(start) = started {
            self.sh.publish_start(start);
        }
        self.send_slash();
    }

    /// A resumed session's last rows, before anything it says.
    async fn backfill(&self, backend: &dyn Backend) {
        let read = backend.history(&self.id, None, None, RESUME_ROWS.min(history::MAX_LIMIT));
        let page = tokio::time::timeout(RESUME_WAIT, read)
            .await
            .unwrap_or(Err("no_result"));
        match page {
            Ok(page) => {
                let rows = page.rows.into_iter().map(ModEvent::Row).collect();
                self.apply(&self.id, rows, None);
            }
            Err(reason) => eprintln!("resume {}: no history: {reason}", short(&self.id)),
        }
    }

    fn send_slash(&self) {
        let own = [
            builtin("compact", "Compact the conversation"),
            builtin("rename", "Name the session"),
        ];
        let commands = self
            .slash
            .iter()
            .filter(|c| !own.iter().any(|o| o.name == c.name))
            .chain(&own)
            .cloned()
            .collect();
        self.apply(&self.id, vec![ModEvent::SlashCommands { commands }], None);
    }

    fn end(&self, reason: &str) {
        eprintln!("end {} ({reason})", short(&self.id));
        let end = ModEvent::End {
            reason: Some(reason.to_string()),
            at_ms: now_ms(),
        };
        self.apply(&self.id, vec![end], None);
    }

    fn event(&mut self, event: AgentEvent, current: Option<&Current>) {
        match event {
            AgentEvent::Hub(ModEvent::SlashCommands { commands }) => {
                self.slash = commands;
                self.send_slash();
            }
            AgentEvent::Hub(mut event) => {
                if let ModEvent::Agent(info) = &mut event {
                    let kept = self.agents.get(&info.id).and_then(|a| a.context.clone());
                    info.context = info.context.take().or(kept);
                    self.agents.insert(info.id.clone(), info.clone());
                }
                self.apply(&self.id, vec![event], None);
            }
            AgentEvent::Context {
                agent_id: None,
                context,
            } => self.apply(&self.id, Vec::new(), Some(context)),
            AgentEvent::Context {
                agent_id: Some(agent_id),
                context,
            } => {
                let info = self
                    .agents
                    .entry(agent_id.clone())
                    .or_insert_with(|| AgentInfo {
                        id: agent_id,
                        parent_id: None,
                        agent_type: "unknown".to_string(),
                        description: String::new(),
                        name: None,
                        status: "unknown".to_string(),
                        label: None,
                        model: None,
                        started_ms: None,
                        context: None,
                        usage: None,
                        cwd: None,
                    });
                info.context = Some(context);
                let event = ModEvent::Agent(info.clone());
                self.apply(&self.id, vec![event], None);
            }
            AgentEvent::Settings {
                model,
                effort,
                controls,
            } => {
                self.controls.clone_from(&controls);
                let mut state = self.sh.state();
                let out = state.set_settings(&self.id, model, effort, controls);
                self.sh.publish(out);
            }
            AgentEvent::Name(name) => {
                let mut state = self.sh.state();
                if let Some(out) = state.set_name(&self.id, name) {
                    self.sh.publish(out);
                }
            }
            AgentEvent::Limits(limits) => {
                self.limits.clone_from(&limits);
                let mut state = self.sh.state();
                let out = state.set_limits(&self.id, limits);
                self.sh.publish(out);
            }
            AgentEvent::Ask {
                id,
                agent_id,
                questions,
            } => self.ask(id, agent_id, questions),
            AgentEvent::AskClosed { id } => {
                let question_id = format!("{}-{id}", self.nonce);
                if self.asks.remove(&question_id).is_some() {
                    let done = ModEvent::QuestionDone {
                        question_id,
                        by: QuestionSide::Aborted,
                        answers: None,
                        at_ms: now_ms(),
                    };
                    self.apply(&self.id, vec![done], None);
                }
            }
            AgentEvent::Replaced { session_id } => self.replaced(session_id, current),
            // Ends the loop before it gets here.
            AgentEvent::Closed { .. } => {}
        }
    }

    fn ask(&mut self, id: String, agent_id: Option<String>, questions: Vec<Question>) {
        let question_id = format!("{}-{id}", self.nonce);
        let request = AskRequest {
            session_id: self.id.clone(),
            question_id: question_id.clone(),
            agent_id,
            questions,
        };
        let mut state = self.sh.state();
        if let Ok((status, _, out)) = state.ask(request, now_ms()) {
            self.sh.publish(out);
            if status == AskStatus::Open {
                self.asks.insert(question_id, id);
            }
        }
    }

    /// The same process goes on under a new id, as a Claude session does after `/clear`.
    fn replaced(&mut self, session_id: String, current: Option<&Current>) {
        if let Some(c) = current
            && matches!(&c.command.action, Action::Prompt { text, .. } if lone_word(text).is_some())
        {
            self.report(&c.command, CommandStatus::Done, None);
        }
        let (model, effort) = self
            .sh
            .state()
            .session_info(&self.id)
            .map(|i| (i.model.clone(), i.effort.clone()))
            .unwrap_or_default();
        self.end("clear");
        self.poll = None;
        let old = std::mem::replace(&mut self.id, session_id);
        self.agents.clear();
        self.asks.clear();
        self.waiting.clear();
        self.hello(Some(old), None, model, effort);
    }

    /// Hands every answered question to the session.
    fn answers(&mut self, side: &Sides) {
        if self.asks.is_empty() {
            return;
        }
        let mut answered: Vec<(String, Answers)> = Vec::new();
        {
            let state = self.sh.state();
            self.asks.retain(
                |question_id, id| match state.ask_status(&self.id, question_id) {
                    Some((AskStatus::Open, _)) => true,
                    Some((AskStatus::Answered, Some(answers))) => {
                        answered.push((id.clone(), answers));
                        false
                    }
                    _ => false,
                },
            );
        }
        for (id, answers) in answered {
            let session = self.session.clone();
            side.push(Box::pin(async move {
                Side::Answer(timed(session.answer(&id, &answers)).await)
            }));
        }
    }

    /// Takes the session's new commands: an abort or a stop runs at once, the rest wait their
    /// turn.
    fn take(&mut self, side: &Sides) {
        let (commands, busy) = {
            let mut state = self.sh.state();
            let commands = state.take_held(&self.id, now_ms());
            self.sh.publish_commands(&mut state);
            (
                commands,
                state.session_info(&self.id).is_some_and(|i| i.busy),
            )
        };
        for command in commands {
            let session = self.session.clone();
            match command.action {
                Action::Abort => side.push(Box::pin(async move {
                    let result = timed(session.interrupt()).await;
                    Side::Abort(command, result)
                })),
                Action::Stop => {
                    self.stopping = Some(command.clone());
                    side.push(Box::pin(async move {
                        let interrupted = match busy {
                            true => Some(timed(session.interrupt()).await),
                            false => None,
                        };
                        let closed = timed(session.close()).await;
                        Side::Stop {
                            command,
                            interrupted,
                            closed,
                        }
                    }))
                }
                Action::Prompt { .. } | Action::Note { .. } | Action::SetModel { .. } => {
                    self.waiting.push_back(command);
                }
            }
        }
    }

    /// Starts the next waiting command when none is under way, and reports those left waiting as
    /// `queued`.
    fn next(&mut self, current: &mut Option<Current>) {
        while current.is_none() {
            let Some(command) = self.waiting.pop_front() else {
                return;
            };
            *current = self.call(command);
        }
        let behind: Vec<CommandInfo> = {
            let state = self.sh.state();
            self.waiting
                .iter()
                .filter(|c| {
                    state.command_status(&self.id, &c.command_id) == Some(CommandStatus::Delivered)
                })
                .cloned()
                .collect()
        };
        for command in behind {
            self.report(&command, CommandStatus::Queued, None);
        }
    }

    /// The call a command makes; `None` when it is refused right away.
    fn call(&self, command: CommandInfo) -> Option<Current> {
        let session = self.session.clone();
        let mut queued_at = None;
        let call: BoxFuture<'static, Result<(), SessionError>> = match command.action.clone() {
            Action::Prompt { text, images } => {
                let whole = text.trim();
                let word = lone_word(whole).filter(|_| images.is_empty());
                let rename = whole
                    .strip_prefix("/rename ")
                    .map(str::trim)
                    .filter(|name| images.is_empty() && !name.contains('\n'));
                if word == Some("compact") {
                    Box::pin(async move { timed(session.compact()).await })
                } else if let Some(name) = rename {
                    let name = name.to_string();
                    Box::pin(async move { timed(session.rename(&name)).await })
                } else if word.is_some_and(|w| !self.slash.iter().any(|c| c.name == w)) {
                    self.refuse(&command, "unknown_command");
                    return None;
                } else {
                    queued_at = Some(Instant::now() + QUEUED_AFTER);
                    let paths: Vec<PathBuf> = images
                        .into_iter()
                        .filter_map(|i| i.path.map(PathBuf::from))
                        .collect();
                    Box::pin(async move { session.prompt(&text, &paths).await })
                }
            }
            Action::Note { agent_id, text } => {
                Box::pin(async move { timed(session.note(&agent_id, &text)).await })
            }
            Action::SetModel { model, effort } => Box::pin(async move {
                timed(async {
                    if let Some(model) = &model {
                        session.set_model(model).await?;
                    }
                    if let Some(effort) = &effort {
                        session.set_effort(effort).await?;
                    }
                    Ok(())
                })
                .await
            }),
            // Never waiting.
            Action::Abort | Action::Stop => return None,
        };
        Some(Current {
            command,
            queued_at,
            call,
        })
    }

    fn finished(&self, command: &CommandInfo, result: Result<(), SessionError>) {
        match result {
            Ok(()) => {
                self.report(command, CommandStatus::Done, None);
                self.name_after(command);
            }
            Err(e) => self.refuse(command, &reason(e)),
        }
    }

    /// An unnamed session is named after its first prompt's first line.
    fn name_after(&self, command: &CommandInfo) {
        let Action::Prompt { text, .. } = &command.action else {
            return;
        };
        let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) else {
            return;
        };
        if command.session_id != self.id
            || lone_word(text).is_some()
            || line.starts_with("/rename ")
        {
            return;
        }
        let mut state = self.sh.state();
        if state
            .session_info(&self.id)
            .is_some_and(|i| i.name.is_none())
            && let Some(out) = state.set_name(&self.id, Some(line.chars().take(NAME_MAX).collect()))
        {
            self.sh.publish(out);
        }
    }

    fn drop_prompts(&self, texts: &[String]) {
        let waiting: Vec<String> = self.waiting.iter().map(|c| c.command_id.clone()).collect();
        let mut state = self.sh.state();
        for text in texts {
            state.drop_prompt(&self.id, text, &waiting, now_ms());
        }
        self.sh.publish_commands(&mut state);
    }

    /// True once the session is closed.
    fn side(&mut self, done: Side) -> bool {
        match done {
            Side::Abort(command, Ok(Interrupted::NotBusy)) => self.refuse(&command, "not_busy"),
            Side::Abort(command, Ok(Interrupted::Stopped { dropped })) => {
                self.drop_prompts(&dropped);
                self.report(&command, CommandStatus::Done, None);
            }
            Side::Abort(command, Err(e)) => self.refuse(&command, &reason(e)),
            Side::Stop {
                command,
                interrupted,
                closed,
            } => {
                match interrupted {
                    Some(Ok(Interrupted::Stopped { dropped })) => self.drop_prompts(&dropped),
                    Some(Err(e)) => {
                        eprintln!("stop {}: interrupt: {}", command.command_id, reason(e));
                    }
                    Some(Ok(Interrupted::NotBusy)) | None => {}
                }
                self.stopping = None;
                match closed {
                    Ok(()) => {
                        self.report(&command, CommandStatus::Done, None);
                        return true;
                    }
                    Err(e) => self.refuse(&command, &reason(e)),
                }
            }
            Side::Answer(Ok(())) => {}
            Side::Answer(Err(e)) => {
                eprintln!("answer in {}: {}", short(&self.id), reason(e));
            }
        }
        false
    }
}
