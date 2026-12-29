use serde::{Deserialize, Serialize};

use crate::provider::{Target, TokenUsage};
#[derive(Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Request {
    Status,
    Prepare {
        #[serde(default)]
        tools: crate::tools::ToolSet,
        target: Target,
        instruction: String,
    },
    Check {
        target: Target,
    },
    Chat {
        target: Target,
        text: String,
    },
    Stream {
        target: Target,
        text: String,
    },
    Converse {
        #[serde(default)]
        tools: crate::tools::ToolSet,
        #[serde(default)]
        memory: String,
        #[serde(default)]
        instruction: String,
        #[serde(default)]
        image: Option<String>,
        #[serde(default)]
        files: Vec<(String, String)>,
        target: Target,
        text: String,
        chat: i64,
        history: Vec<(String, String)>,
    },
    Send {
        text: String,
    },
    History,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Reply {
    Generated { data: String },
    ToolCall {
        name: String,
        arguments: serde_json::Value,
    },
    Activity {
        text: String,
    },
    Schedule {
        text: String,
    },
    Ready,
    Delta {
        text: String,
    },
    Reasoning {
        text: String,
    },
    Models {
        models: Vec<String>,
    },
    Answer {
        text: String,
        answer: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        summary: String,
        #[serde(flatten)]
        usage: TokenUsage,
    },
    Error {
        message: String,
    },
    Accepted {
        text: String,
    },
    History {
        messages: Vec<String>,
    },
    Invalid,
}
