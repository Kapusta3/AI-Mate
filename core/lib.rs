//! Shared services used by the desktop client and its --core process.
pub use mate_contracts::activity;
mod attachments;
mod alma;
mod deepseek;
pub mod tools;
mod routing;
mod codex_session;
pub mod connections;
pub mod history;
pub mod protocol;
pub mod provider;
pub mod secret;
pub mod service;
