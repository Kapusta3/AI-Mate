//! Optional Windows integrations. The main window and its tray belong to the shell.
use mate_contracts::General;
use mate_feeds as feeds;
use serde_json::{json, Value};
use std::time::Duration;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub mod autostart;
pub mod general;
pub mod input;
mod media;
pub mod music;
pub mod sensors;
pub mod system;
pub use media::media;

pub fn copy(text: &str) -> Result<()> {
    clipboard_win::set_clipboard_string(text).map_err(err)
}
