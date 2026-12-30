//! Private JSON-lines protocol. Provider credentials are only needed for analysis.
use ai_mate_core::{history::Chat, provider::Target};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use uuid::Uuid;

#[cfg(windows)]
pub mod client;

pub const PROTOCOL: &str = "--memory-v1";

#[derive(Serialize, Deserialize)]
pub enum Request {
    Prepare {
        history: bool,
        text: String,
        fresh: bool,
    },
    Recall(String),
    Edit {
        action: String,
        revision: Option<Uuid>,
        data: Option<Value>,
        file: Option<PathBuf>,
    },
    Capture {
        generation: Uuid,
        body: String,
    },
    Analyze {
        ticket: Uuid,
        command: bool,
        chat: i64,
        turn: usize,
        source: Vec<String>,
        target: Target,
        history: bool,
    },
    Manual {
        id: i64,
        count: usize,
        target: Target,
    },
}

#[derive(Serialize, Deserialize)]
pub struct Prepared {
    pub readable: bool,
    pub instruction: String,
    pub context: String,
    pub action: AfterReply,
}

#[derive(Serialize, Deserialize)]
pub enum AfterReply {
    None,
    Notice(String),
    Capture(Uuid, String),
    Analyze {
        ticket: Uuid,
        command: bool,
        previous: u8,
    },
}

impl AfterReply {
    pub fn saved(
        self,
        chat: &Chat,
        target: Target,
        history: bool,
    ) -> Result<Option<Request>, String> {
        match self {
            Self::None => Ok(None),
            Self::Notice(message) => Err(message),
            Self::Capture(generation, body) => Ok(Some(Request::Capture { generation, body })),
            Self::Analyze {
                ticket,
                command,
                previous,
            } => {
                let turn = chat.turns.len();
                let count = if history {
                    1 + previous.min(5) as usize
                } else {
                    1
                };
                let source = source(chat, &target, turn, count);
                Ok(Some(Request::Analyze {
                    ticket,
                    command,
                    chat: chat.id,
                    turn,
                    source,
                    target,
                    history,
                }))
            }
        }
    }
}

pub fn source(chat: &Chat, target: &Target, end: usize, count: usize) -> Vec<String> {
    let Some(turns) = chat.turns.get(..end) else {
        return vec![];
    };
    let mut out: Vec<_> = turns
        .iter()
        .rev()
        .take(count)
        .take_while(|t| {
            t.profile.as_ref().is_some_and(|p| {
                p.name == target.profile.name
                    && p.url == target.profile.url
                    && p.codex == target.profile.codex
            })
        })
        .map(|t| {
            t.display
                .as_deref()
                .unwrap_or(if t.previews.is_empty() {
                    &t.question
                } else {
                    ""
                })
                .trim()
                .chars()
                .take(4000)
                .collect()
        })
        .collect();
    out.reverse();
    out
}
