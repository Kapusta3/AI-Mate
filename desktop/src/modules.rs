use super::{avatar, err, Result};
use std::path::PathBuf;

pub fn app_root() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(err)?;
    let dir = exe.parent().ok_or("Нет папки приложения")?;
    Ok(dir
        .ancestors()
        .find(|root| dir.starts_with(root.join("desktop/target")))
        .unwrap_or(dir)
        .to_owned())
}

pub fn speech() -> Option<PathBuf> {
    executable("mate-tts.exe")
}

pub fn memory() -> Option<PathBuf> {
    if crate::Store::temporary() {
        return None;
    }
    executable("mate-memory.exe")
}

fn executable(name: &str) -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name(name);
    path.is_file().then_some(path)
}

// Publish compile-time capabilities before WASM mounts. Enforcement stays in Rust.
pub fn ui() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("modules")
        .js_init_script(format!("window.__MATE_MODULES__ = {};", features()))
        .build()
}

fn features() -> serde_json::Value {
    serde_json::json!({
        "assistant": cfg!(feature="assistant"),
        "windows": cfg!(feature="windows"),
        "widgets": cfg!(feature="widgets"),
    })
}

pub fn status() -> serde_json::Value {
    let mut report = features();
    let installed = serde_json::json!({
        "speech": speech().is_some(),
        "avatar": avatar::available(),
        "widgets": cfg!(feature="widgets") && app_root().is_ok_and(|p| p.join("desktop/widgets").is_dir()),
        "memory": memory().is_some(),
        "sqlite": cfg!(feature="sqlite"),
        "documents": cfg!(feature="documents"),
        "portraits": cfg!(feature="portraits"),
    });
    report
        .as_object_mut()
        .unwrap()
        .extend(installed.as_object().unwrap().clone());
    report
}

// Dispatch only after the history transaction succeeds. A module notice must
// never turn a saved answer into a failed request.
pub struct ReplySaved<'a> {
    pub chat: &'a crate::Chat,
    pub target: crate::Target,
    pub history: bool,
    pub smile: bool,
}

impl ReplySaved<'_> {
    pub fn dispatch(self, memory: crate::memory::AfterReply) -> Option<String> {
        let smile = self.smile;
        let notice = crate::memory::after_reply(memory, self);
        if smile {
            crate::workspace::smile_after_reply();
        }
        notice
    }
}
