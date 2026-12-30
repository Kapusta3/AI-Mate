//! The graph, vector index and extraction queue belong to this process.
use ai_mate_core::{connections, provider::Target};
use mate_memory_api::{AfterReply, Request, PROTOCOL};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

use mate_storage::PersistentStore as Store;
mod graph;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn handle(request: Request) -> Result<Value> {
    match request {
        Request::Prepare {
            history,
            text,
            fresh,
        } => serde_json::to_value(graph::prepare(history, &text, fresh)).map_err(err),
        Request::Recall(query) => graph::tool_recall(&query).map(Value::String),
        Request::Edit {
            action,
            revision,
            data,
            file,
        } => graph::edit(action, revision, data, file),
        Request::Capture { generation, body } => Ok(json!(graph::capture(generation, &body))),
        Request::Analyze {
            ticket,
            command,
            chat,
            turn,
            source,
            target,
            history,
        } => {
            graph::extraction::schedule(chat, turn, source, target, history, ticket)?;
            Ok(json!(command.then_some(
                "«Запомни» выключено. Автоанализ работает отдельно."
            )))
        }
        Request::Manual { id, count, target } => {
            graph::extraction::analyze_chat(id, count, target).map(Value::String)
        }
    }
}

fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() != Some(PROTOCOL) {
        return Err(io::Error::other("Нужен совместимый клиент AI Mate"));
    }
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let reply = serde_json::from_str::<Request>(&line?)
            .map_err(|_| "Неверная команда памяти".to_owned())
            .and_then(handle);
        serde_json::to_writer(&mut out, &reply)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
