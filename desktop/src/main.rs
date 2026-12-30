#![cfg_attr(windows, windows_subsystem = "windows")]
use mate_avatar as avatar;
use mate_contracts as api;
use mate_feeds as feeds;
#[cfg(feature="windows")]
use mate_windows::autostart;
mod chat;
mod memory;
mod modules;
mod profiles;
mod update;
use chat::{instruction, name_template, page, personality};
use profiles::Active;
mod assistant_tools;
mod background;
mod chrome;
#[cfg(feature="widgets")]
// Tauri commands need the shell's WebView2 runtime and Windows manifest.
#[path = "../../modules/widgets/commands.rs"]
mod desktop_widgets;
#[cfg(all(test, feature="assistant", feature="windows", feature="sqlite"))]
mod live;
mod exchange;
mod general;
mod shell;
mod tts;
mod workspace;
use ai_mate_core::{connections, history, protocol, provider, secret, service};
use exchange::stop;

use api::*;
use connections::{preset, Saved, PRESETS};
use history::Chat;
use mate_storage::Store;
use provider::Target;
use std::{fs, sync::Mutex, time::Instant};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[cfg(feature="widgets")]
fn widget_handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    tauri::generate_handler![desktop_widgets::desktop_widget, desktop_widgets::widget_action]
}

fn local_only(
    handler: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    #[cfg(feature="widgets")]
    let widgets = widget_handler();
    move |invoke| {
        let label = invoke.message.webview_ref().label();
        #[cfg(feature="widgets")]
        if matches!(invoke.message.command(), "desktop_widget" | "widget_action")
            && (label == "main" || (label.starts_with("widget-") && invoke.message.command() == "widget_action"))
        {
            return widgets(invoke);
        }
        if label != "main" {
            invoke.resolver.reject("Недоступно");
            return true;
        }
        handler(invoke)
    }
}
fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::tauri_build_context!()
}

// Check the packaged bytes directly, without the webview's index.html fallback.
fn embedded_ui_hash() -> Result<String> {
    use sha2::{Digest, Sha256};
    let context = app_context();
    let assets = context.assets();
    let html = assets
        .get(&"index.html".into())
        .ok_or("Missing index.html")?;
    let index = std::str::from_utf8(&html).map_err(err)?;
    let path = index
        .split(['"', '\''])
        .find(|s| s.ends_with(".wasm"))
        .ok_or("Missing WASM reference in index.html")?;
    let wasm = assets
        .get(&path.into())
        .ok_or("Missing or corrupt embedded WASM")?;
    if !wasm.starts_with(b"\0asm\x01\0\0\0") {
        return Err("Invalid WASM header".into());
    }
    Ok(format!("{:x}", Sha256::digest(&wasm)))
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--modules") {
        println!("{}", modules::status());
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--check-ui") {
        match embedded_ui_hash() {
            Ok(hash) => println!("{hash}"),
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--core") {
        let _ = service::serve(std::io::stdin().lock(), std::io::stdout().lock());
        return;
    }
    let Some(_instance) =
        shell::acquire_or_restore(std::env::args().nth(1).as_deref() != Some("--autostart"))
    else {
        return;
    };
    if let Ok(db) = Store::open() {
        if Store::temporary() {
            shell::report("Временный режим. Диалоги, черновики и настройки чата будут потеряны при выходе. Память отключена.".into());
        }
        general::startup(&general::read(&db))
    }
    tauri::Builder::default()
        .plugin(modules::ui())
        .setup(shell::setup)
        .on_window_event(shell::close)
        .manage(Active::default())
        .invoke_handler(local_only(tauri::generate_handler![
            update::updates,
            chrome::chrome,
            workspace::workspace,
            background::background,
            exchange::stop,
            assistant_tools::tool_decision,
            assistant_tools::dictate,
            chat::open_chat,
            chat::send_message,
            memory::memory,
            memory::analyze_chat,
            profiles::settings,
            profiles::models,
            profiles::forget,
            profiles::apply
        ]))
        .run(app_context())
        .expect("Не удалось запустить AI Mate");
}
