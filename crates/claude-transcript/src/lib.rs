//! What a client shows of a session: its rows folded into transcript items, the typed slash
//! commands, and where a command stands. Shared by the phone app and the terminal client.

pub mod backends;
pub mod commands;
pub mod git;
pub mod orchestrator;
pub mod order;
pub mod queue;
pub mod running;
pub mod slash;
pub mod starts;
pub mod transcript;
pub mod usage;

use claude_hub::protocol::CommandStatus;
use serde::Serialize;

/// Where a command stands, as the page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandState {
    /// This app sent it and the hub hasn't said anything yet.
    Sending,
    Pending,
    Delivered,
    Queued,
    Done,
    Refused,
    Lost,
}

impl From<CommandStatus> for CommandState {
    fn from(status: CommandStatus) -> CommandState {
        match status {
            CommandStatus::Pending => CommandState::Pending,
            CommandStatus::Delivered => CommandState::Delivered,
            CommandStatus::Queued => CommandState::Queued,
            CommandStatus::Done => CommandState::Done,
            CommandStatus::Refused => CommandState::Refused,
            CommandStatus::Lost => CommandState::Lost,
        }
    }
}
