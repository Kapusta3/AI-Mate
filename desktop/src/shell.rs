use crate::{
    avatar,
    history::CloseMode, Store,
};
use tauri::Manager;
type WindowId = ();
#[derive(Clone)]
pub struct Sender(std::sync::mpsc::Sender<Action>);
impl Sender {
    fn unbounded_send(&self, a: Action) -> Result<(), std::sync::mpsc::SendError<Action>> {
        self.0.send(a)
    }
}
pub enum Action {
    Restore(()),
    TrayReady(bool),
    Avatar(avatar::Command),
    ExitAll,
    Notified(bool),
}
include!("native_tray.rs");
static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TRAY_LOCK: std::sync::Mutex<Option<std::fs::File>> = std::sync::Mutex::new(None);

fn tray_ready(ready: bool) {
    READY.store(ready, Ordering::Relaxed);
    let mut lock = TRAY_LOCK.lock().unwrap();
    if !ready {
        *lock = None;
    } else if lock.is_none() && std::env::var_os("AI_MATE_PREVIEW").is_none() {
        if let Ok(root) = avatar::root() {
            let result = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(root.join(".ai-mate-tray.lock"))
                .and_then(|file| {
                    file.lock_shared()?;
                    Ok(file)
                });
            match result {
                Ok(file) => *lock = Some(file),
                Err(error) => report(format!("Не удалось объединить значки трея · {error}")),
            }
        }
    }
}
static NOTICES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
pub fn report(error: String) {
    if let Ok(mut messages) = NOTICES.lock() {
        messages.push(error);
    }
}
pub fn take_notices() -> Vec<String> {
    NOTICES
        .lock()
        .map(|mut messages| std::mem::take(&mut *messages))
        .unwrap_or_default()
}
pub fn exit(app: &tauri::AppHandle, all: bool) {
    crate::stop();
    crate::tts::shutdown();
    crate::memory::shutdown();
    if all {
        let _ = avatar::close_overlay();
    }
    app.exit(0)
}
pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let win = app.get_webview_window("main").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let background = std::env::args().nth(1).as_deref() == Some("--autostart")
        && Store::open()
            .ok()
            .and_then(|db| db.general())
            .and_then(|s| serde_json::from_str::<crate::api::General>(&s).ok())
            .is_none_or(|g| g.minimized);
    let ready = matches!(
        unsafe { attach(win.hwnd()?.0 as HWND, Sender(tx), ()) },
        Action::TrayReady(true)
    );
    tray_ready(ready);
    if !background || !ready {
        win.show()?
    }
    let handle = app.handle().clone();
    std::thread::spawn(move || {
        for action in rx {
            match action {
                Action::Restore(_) => {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
                Action::TrayReady(ok) => tray_ready(ok),
                Action::Avatar(cmd) => {
                    if let Err(e) = crate::workspace::scene(cmd, "") {
                        report(e);
                    }
                }
                Action::ExitAll => {
                    exit(&handle, true);
                    break;
                }
                Action::Notified(_) => {}
            }
        }
    });
    if std::env::var_os("AI_MATE_PREVIEW").is_none() && avatar::available() {
        std::thread::spawn(move || {
            let result = crate::workspace::scene(avatar::Command::Launch, "").and_then(|s| {
                if background && s.all_hidden() && !Store::open()?.disabled_by_client() {
                    crate::workspace::scene(avatar::Command::Toggle, "")?;
                }
                Ok(())
            });
            if let Err(e) = result {
                report(e);
            }
        });
    }
    Ok(())
}
pub fn close(w: &tauri::Window, event: &tauri::WindowEvent) {
    if let Some(index) = w.label().strip_prefix("widget-").and_then(|s| s.parse::<usize>().ok()) {
        if let Some(main) = w.get_webview_window("main") {
            match event {
                tauri::WindowEvent::Moved(p) if p.x != -32000 && p.y != -32000 => {
                    let _ = main.eval(format!("window.saveWidgetPosition?.({index},{},{})", p.x, p.y));
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = main.eval(format!("window.unpinDesktopWidget({index})"));
                }
                _ => {}
            }
        }
        return;
    }
    if matches!(
        event,
        tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
    ) {
        crate::chrome::resize(w);
    }
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        match Store::open().map(|d| d.close_mode()).unwrap_or_default() {
            CloseMode::Tray => {
                if READY.load(Ordering::Relaxed) {
                    let _ = w.hide();
                } else {
                    let _ = w.minimize();
                }
            }
            mode => exit(w.app_handle(), matches!(mode, CloseMode::Exit)),
        }
    }
}
