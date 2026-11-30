//! `claude-notify mcp`: an MCP server over stdio with `notify` and `reachable`.
//!
//! The config is read again on each call, so a fixed config doesn't need a restart. Stage 3 adds
//! `ask` and `answer` to [`NotifyServer`].

use std::path::PathBuf;
use std::sync::Arc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::config::Config;
use crate::ntfy::{self, Message};
use crate::origin::Origin;
use crate::reachability::{self, Reachability};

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

type Check = dyn Fn(Option<&str>) -> Reachability + Send + Sync;

/// The tools' logic: the config file, where messages come from, and how the phone is checked.
#[derive(Clone)]
pub struct Notifier {
    config_path: PathBuf,
    origin: Origin,
    check: Arc<Check>,
    tz: TimeZone,
}

impl Notifier {
    pub fn new(config_path: PathBuf, origin: Origin) -> Self {
        Self {
            config_path,
            origin,
            check: Arc::new(reachability::check),
            tz: TimeZone::system(),
        }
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
                "Notifications to the user's phone: `notify` sends one and says whether the \
                 phone is reachable; `reachable` only checks.",
            )
    }
}

/// Serves the tools over stdin and stdout until the client closes the connection.
pub fn serve(notifier: Notifier) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let service = NotifyServer::new(notifier)
            .serve(rmcp::transport::stdio())
            .await?;
        service.waiting().await?;
        anyhow::Ok(())
    })
}
