//! Native commands keep the UI contract stable when the graph is not installed.
use super::{err, modules, Active, Result, Store};
pub use mate_memory_api::AfterReply;
use mate_memory_api::{client::Service, Prepared, Request};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{process::Command, sync::Mutex};
use uuid::Uuid;

const OFF: &str = "Модуль памяти недоступен. Проверьте mate-memory.exe рядом с клиентом.";
const TEMP: &str = "Во временном режиме граф памяти отключён.";
static SERVICE: Mutex<Service> = Mutex::new(Service::new());

pub fn shutdown() {
    if let Ok(mut service) = SERVICE.lock() {
        service.shutdown();
    }
}

fn call<T: DeserializeOwned>(request: Request) -> Result<T> {
    if Store::temporary() {
        return Err(TEMP.into());
    }
    let mut command = Command::new(modules::memory().ok_or(OFF)?);
    let value = SERVICE.lock().map_err(err)?.ask(&mut command, request)?;
    serde_json::from_value(value).map_err(err)
}

// Change only the permissions snapshot for this request, never the saved settings.
fn disable_recall(g: &mut mate_contracts::General) {
    g.tools
        .rules
        .insert("recall".into(), mate_contracts::catalog::Access::Deny);
}

pub fn prepare(
    instruction: &mut String,
    general: &mut mate_contracts::General,
    text: &str,
    fresh: bool,
) -> (String, AfterReply) {
    if modules::memory().is_some() {
        match call::<Prepared>(Request::Prepare {
            history: !general.no_context,
            text: text.into(),
            fresh,
        }) {
            Ok(prepared) => {
                if !prepared.readable {
                    disable_recall(general);
                }
                instruction.push_str(&prepared.instruction);
                return (prepared.context, prepared.action);
            }
            Err(error) => super::shell::report(error),
        }
    }
    disable_recall(general);
    instruction.push_str("\nГраф памяти отключён. Чтение и запись невозможны.");
    (String::new(), AfterReply::None)
}

pub fn after_reply(action: AfterReply, event: modules::ReplySaved<'_>) -> Option<String> {
    match action.saved(event.chat, event.target, event.history) {
        Ok(Some(request)) => call(request).unwrap_or_else(Some),
        Ok(None) => None,
        Err(message) => Some(message),
    }
}

#[cfg(feature="assistant")]
pub fn tool_recall(query: &str) -> Result<String> {
    call(Request::Recall(query.into()))
}

#[tauri::command]
pub async fn memory(action: String, revision: Option<Uuid>, data: Option<Value>) -> Result<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        if Store::temporary() {
            return Err(TEMP.into());
        }
        if modules::memory().is_none() {
            return Err(OFF.into());
        }
        // Select files in the client before contacting the worker. A dialog must
        // not block the graph while a reply is being streamed in another window.
        let dialog = || rfd::FileDialog::new().add_filter("AI Mate · Память", &["amemory"]);
        let file = match action.as_str() {
            "import" => dialog().pick_file(),
            "export" => dialog().set_file_name("AI Mate.amemory").save_file(),
            _ => None,
        };
        if matches!(action.as_str(), "import" | "export") && file.is_none() {
            return Ok(Value::Null);
        }
        call(Request::Edit {
            action,
            revision,
            data,
            file,
        })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn analyze_chat(
    id: i64,
    count: usize,
    state: tauri::State<'_, Active>,
) -> Result<String> {
    let target = state
        .lock()
        .map_err(err)?
        .clone()
        .ok_or("Выберите подключение")?;
    tauri::async_runtime::spawn_blocking(move || call(Request::Manual { id, count, target }))
        .await
        .map_err(err)?
}
