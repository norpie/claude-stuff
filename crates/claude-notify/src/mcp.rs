//! `claude-notify mcp`: an MCP server over stdio with `notify`, `reachable`, `ask` and `answer`.
//!
//! The config is read again on each call, so a fixed config doesn't need a restart. Questions and
//! their answers are kept in the [`Store`], where the hooks pick the answers up.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::ask;
use crate::config::Config;
use crate::ntfy::{self, Message};
use crate::origin::Origin;
use crate::reachability::{self, Reachability};
use crate::store::{self, Question, Store};

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NotifyParams {
    /// Short title; the host and project are put in front of it.
    pub title: String,
    pub body: String,
    /// 1 (min) to 5 (max); 3 when left out.
    pub priority: Option<u8>,
    /// ntfy tags or emoji short codes, such as `warning` or `white_check_mark`.
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AskParams {
    /// The question, as the user reads it on the phone's lock screen: short and self-contained.
    pub question: String,
    /// 1 to 3 short answers; each becomes a button.
    pub options: Vec<String>,
    /// How long to wait for an answer before it counts as timed out; 1800 (30 minutes) when
    /// left out, at most 43200.
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AnswerParams {
    /// The id `ask` returned.
    pub id: String,
    /// Wait up to this many seconds for an answer (at most 300); 0 or left out returns at once.
    pub wait_secs: Option<u64>,
}

type Check = dyn Fn(Option<&str>) -> Reachability + Send + Sync;
type Clock = dyn Fn() -> Timestamp + Send + Sync;

/// The tools' logic: the config file, where messages come from, and how the phone is checked.
#[derive(Clone)]
pub struct Notifier {
    config_path: PathBuf,
    origin: Origin,
    check: Arc<Check>,
    tz: TimeZone,
    state_dir: Option<PathBuf>,
    session: Option<String>,
    process: Option<String>,
    clock: Arc<Clock>,
    poll_every: Duration,
}

impl Notifier {
    pub fn new(config_path: PathBuf, origin: Origin) -> Self {
        Self {
            config_path,
            origin,
            check: Arc::new(reachability::check),
            tz: TimeZone::system(),
            state_dir: None,
            session: None,
            process: None,
            clock: Arc::new(Timestamp::now),
            poll_every: Duration::from_secs(1),
        }
    }

    /// Where the questions are kept; `ask` and `answer` fail without it.
    pub fn with_state_dir(mut self, dir: PathBuf) -> Self {
        self.state_dir = Some(dir);
        self
    }

    /// The Claude Code session whose hooks are given the answers.
    pub fn with_session(mut self, session: Option<String>) -> Self {
        self.session = session;
        self
    }

    /// The Claude Code process this server runs under, as [`crate::process::key`]; its hooks
    /// are given the answers after `/clear` changes the session id.
    pub fn with_process(mut self, process: Option<String>) -> Self {
        self.process = process;
        self
    }

    pub fn with_clock(mut self, clock: impl Fn() -> Timestamp + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// How often `answer` looks for a reply while it waits.
    pub fn with_poll_every(mut self, every: Duration) -> Self {
        self.poll_every = every;
        self
    }

    /// Checks the phone with `check` instead of `tailscale status`.
    pub fn with_check(
        mut self,
        check: impl Fn(Option<&str>) -> Reachability + Send + Sync + 'static,
    ) -> Self {
        self.check = Arc::new(check);
        self
    }

    pub fn with_time_zone(mut self, tz: TimeZone) -> Self {
        self.tz = tz;
        self
    }

    fn config(&self) -> Result<Config, String> {
        Config::load(&self.config_path).map_err(|e| format!("{e:#}"))
    }

    /// `notify`: publishes, then reports the id and the phone's reachability.
    pub fn notify(&self, p: NotifyParams) -> Result<String, String> {
        let config = self.config()?;
        let message = Message {
            title: Some(self.origin.title(p.title.trim())),
            body: p.body,
            priority: p.priority,
            tags: p.tags.unwrap_or_default(),
            click: config.app_link(self.session.as_deref()),
            ..Message::default()
        };
        let published = ntfy::publish(
            &config.server,
            &config.topic,
            config.token.as_ref(),
            &message,
        )
        .map_err(|e| format!("not sent: {e}"))?;
        let reach = (self.check)(config.phone.as_deref());
        Ok(format!(
            "sent (id {}); {}",
            published.id,
            describe(&reach, Timestamp::now(), &self.tz)
        ))
    }

    /// `reachable`.
    pub fn reachable(&self) -> Result<String, String> {
        let config = self.config()?;
        let reach = (self.check)(config.phone.as_deref());
        Ok(describe(&reach, Timestamp::now(), &self.tz))
    }

    fn store(&self) -> Result<Store, String> {
        let dir = self
            .state_dir
            .as_deref()
            .ok_or("no state dir: neither XDG_STATE_HOME nor HOME is set")?;
        Store::open(dir).map_err(|e| format!("{e:#}"))
    }

    /// `ask`: sends the question when the phone is reachable and returns its id at once.
    pub fn ask(&self, p: AskParams) -> Result<String, String> {
        let checked = ask::check(&p.question, &p.options, p.timeout_secs)?;
        let config = self.config()?;
        if config.reply_token.is_none() {
            return Err(format!(
                "config {}: `reply_token_file` is not set, so the phone's buttons couldn't answer",
                self.config_path.display()
            ));
        }
        let store = self.store()?;
        if let Err(e) = store.prune((self.clock)() - ask::KEEP_SETTLED) {
            eprintln!("claude-notify mcp: pruning old questions: {e:#}");
        }
        let reach = (self.check)(config.phone.as_deref());
        if reach != Reachability::Online {
            return Ok(format!(
                "unreachable: {}. Nothing was sent; go on with your default.",
                describe(&reach, (self.clock)(), &self.tz)
            ));
        }
        let id = ask::new_id().map_err(|e| format!("{e:#}"))?;
        let reply_topic = format!("{}{id}", config.reply_topic_prefix);
        let mut message = ask::message(&config, &self.origin, &checked, &reply_topic);
        message.click = config.app_link(self.session.as_deref());
        let asked_at = (self.clock)();
        ntfy::publish(
            &config.server,
            &config.topic,
            config.token.as_ref(),
            &message,
        )
        .map_err(|e| format!("not sent: {e}"))?;
        store
            .insert(&Question {
                id: id.clone(),
                session: self.session.clone(),
                process: self.process.clone(),
                project: self.origin.project.clone(),
                question: checked.question,
                options: checked.options,
                reply_topic,
                asked_at: asked_at.as_second(),
                timeout_secs: checked.timeout_secs as i64,
                answer: None,
                answered_at: None,
                delivered_at: None,
                held_at: None,
            })
            .map_err(|e| format!("sent, but not stored: {e:#}"))?;
        let delivery = if self.session.is_some() || self.process.is_some() {
            "Keep working, or end your turn: once the user taps an option, or the question times \
             out, it is added to your context after your next tool call, or comes as a new \
             message if your turn has ended"
        } else {
            "This server doesn't know its Claude Code session, so the answer isn't passed on by \
             itself: call `answer` for it"
        };
        Ok(format!(
            "asked (id {id}); phone online. {delivery} (timeout {}). To wait for it instead, call \
             `answer` with this id and wait_secs.",
            store::fmt_secs(checked.timeout_secs as i64)
        ))
    }

    /// `answer`: the answer, `timed out` or `pending`, waiting up to `wait_secs` for it.
    pub fn answer(&self, p: AnswerParams) -> Result<String, String> {
        let wait = Duration::from_secs(p.wait_secs.unwrap_or(0).min(ask::MAX_WAIT_SECS));
        let store = self.store()?;
        let started = std::time::Instant::now();
        let mut config: Option<Config> = None;
        loop {
            let now = (self.clock)();
            let q = store
                .get(p.id.trim())
                .map_err(|e| format!("{e:#}"))?
                .ok_or_else(|| format!("no question with id {:?}", p.id))?;
            if let Some(text) = q.settled_text(now) {
                store
                    .mark_delivered(&q.id, now)
                    .map_err(|e| format!("{e:#}"))?;
                return Ok(text);
            }
            if let Some(config) = &config {
                if started.elapsed() >= wait {
                    return Ok(format!("pending: no answer yet to {}.", q.open_text(now)));
                }
                std::thread::sleep(self.poll_every.min(wait.saturating_sub(started.elapsed())));
                sync_one(config, &store, &q, (self.clock)());
            } else {
                let loaded = self.config()?;
                sync_one(&loaded, &store, &q, (self.clock)());
                config = Some(loaded);
            }
        }
    }

    /// Reads the replies to every open question on this machine; what the server does in the
    /// background while it runs.
    pub fn sync_all(&self) -> anyhow::Result<usize> {
        let Some(dir) = &self.state_dir else {
            return Ok(0);
        };
        let Some(store) = Store::open_existing(dir)? else {
            return Ok(0);
        };
        let now = (self.clock)();
        let open = store.open_questions(now)?;
        if open.is_empty() {
            return Ok(0);
        }
        let config = Config::load(&self.config_path)?;
        ask::sync(&config, &store, &open, now)
    }
}

/// Reads `q`'s reply topic; a failure only means the answer is looked for again later.
fn sync_one(config: &Config, store: &Store, q: &Question, now: Timestamp) {
    if let Err(e) = ask::sync(config, store, std::slice::from_ref(q), now) {
        eprintln!("claude-notify: reading the reply to {}: {e:#}", q.id);
    }
}

/// The reachability as a sentence for Claude: `phone online`, `phone offline since 14:02, ...`.
pub fn describe(reach: &Reachability, now: Timestamp, tz: &TimeZone) -> String {
    const LATE: &str =
        "it arrives when the phone reconnects, if within ntfy's cache time (12h by default)";
    match reach {
        Reachability::Online => "phone online".to_owned(),
        Reachability::Offline { last_seen: None } => format!("phone offline; {LATE}"),
        Reachability::Offline { last_seen: Some(t) } => {
            let seen = t.to_zoned(tz.clone());
            let today = now.to_zoned(tz.clone()).date() == seen.date();
            let when = if today {
                seen.strftime("%H:%M").to_string()
            } else {
                seen.strftime("%Y-%m-%d %H:%M").to_string()
            };
            format!("phone offline since {when}; {LATE}")
        }
        Reachability::Unknown { reason } => {
            format!("phone reachability unknown ({reason})")
        }
    }
}

/// The MCP server: [`Notifier`] behind its tools.
#[derive(Clone)]
pub struct NotifyServer {
    notifier: Arc<Notifier>,
    tool_router: ToolRouter<Self>,
}

fn reply(result: Result<String, String>) -> Result<CallToolResult, ErrorData> {
    Ok(match result {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Err(msg) => CallToolResult::error(vec![ContentBlock::text(msg)]),
    })
}

#[tool_router]
impl NotifyServer {
    pub fn new(notifier: Notifier) -> Self {
        Self {
            notifier: Arc::new(notifier),
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Send a notification to the user's phone (through ntfy). Use it when \
                       something needs the user's attention while they may be away from the \
                       screen: a long job finished or failed, or you are blocked on them. The \
                       host and project are added to the title. Returns the message id and \
                       whether the phone is reachable now; an unreachable phone gets the \
                       message when it reconnects."
    )]
    pub async fn notify(
        &self,
        Parameters(p): Parameters<NotifyParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let notifier = Arc::clone(&self.notifier);
        reply(
            tokio::task::spawn_blocking(move || notifier.notify(p))
                .await
                .unwrap_or_else(|e| Err(format!("notify failed: {e}"))),
        )
    }

    #[tool(
        description = "Whether the user's phone is reachable now (its Tailscale connection: \
                       online, or offline since when). It can't tell whether the user is \
                       looking at it."
    )]
    pub async fn reachable(&self) -> Result<CallToolResult, ErrorData> {
        let notifier = Arc::clone(&self.notifier);
        reply(
            tokio::task::spawn_blocking(move || notifier.reachable())
                .await
                .unwrap_or_else(|e| Err(format!("reachable failed: {e}"))),
        )
    }

    #[tool(
        description = "Ask the user a question on their phone, with 1 to 3 answers as buttons, \
                       without stopping work. Returns an id at once; keep working on what \
                       doesn't depend on the answer. The answer is added to your context after \
                       a later tool call once the user taps a button (or as timed out after \
                       timeout_secs), or comes as a new message if your turn has ended by \
                       then; you can also wait for it with `answer`. When the phone \
                       isn't reachable nothing is sent and it returns `unreachable`: go on with \
                       your default."
    )]
    pub async fn ask(
        &self,
        Parameters(p): Parameters<AskParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let notifier = Arc::clone(&self.notifier);
        reply(
            tokio::task::spawn_blocking(move || notifier.ask(p))
                .await
                .unwrap_or_else(|e| Err(format!("ask failed: {e}"))),
        )
    }

    #[tool(
        description = "The answer to a question sent with `ask`: the option the user tapped, \
                       `timed out`, or `pending`. With wait_secs (at most 300) it waits that \
                       long for the answer before returning `pending`."
    )]
    pub async fn answer(
        &self,
        Parameters(p): Parameters<AnswerParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let notifier = Arc::clone(&self.notifier);
        reply(
            tokio::task::spawn_blocking(move || notifier.answer(p))
                .await
                .unwrap_or_else(|e| Err(format!("answer failed: {e}"))),
        )
    }
}

/// How often the server reads the reply topics of open questions.
const SYNC_EVERY: Duration = Duration::from_secs(3);

/// Reads replies in the background for as long as the process runs, so answers are in the store
/// for the hooks whether or not Claude calls `answer`. The first pass catches up on replies sent
/// while no server ran.
fn spawn_sync(notifier: Arc<Notifier>) {
    std::thread::spawn(move || {
        let mut last_error = String::new();
        loop {
            match notifier.sync_all() {
                Ok(_) => last_error.clear(),
                Err(e) => {
                    let e = format!("{e:#}");
                    if e != last_error {
                        eprintln!("claude-notify: reading replies: {e}");
                        last_error = e;
                    }
                }
            }
            std::thread::sleep(SYNC_EVERY);
        }
    });
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for NotifyServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "claude-notify",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "The user's phone: `notify` sends a notification and says whether the phone is \
                 reachable; `reachable` only checks; `ask` puts a question with up to 3 answer \
                 buttons on it without blocking, and `answer` reads or waits for the reply.",
            )
    }
}

/// Serves the tools over stdin and stdout until the client closes the connection.
pub fn serve(notifier: Notifier) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let server = NotifyServer::new(notifier);
    spawn_sync(Arc::clone(&server.notifier));
    runtime.block_on(async {
        let service = server.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        anyhow::Ok(())
    })
}
