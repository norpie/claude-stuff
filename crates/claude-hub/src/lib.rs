//! The hub: collects Claude Code sessions from the mod and serves them to clients.

pub mod client;
#[cfg(feature = "server")]
pub mod history;
pub mod pairing;
pub use hub_protocol as protocol;
#[cfg(feature = "server")]
pub mod server;
#[cfg(feature = "server")]
pub mod state;
#[cfg(feature = "server")]
pub mod title;
#[cfg(feature = "server")]
pub mod watch;
