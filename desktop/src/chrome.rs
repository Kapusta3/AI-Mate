use crate::{api::Input, err, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    webview::WebviewBuilder, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl, Window,
};
static WANTED: AtomicBool = AtomicBool::new(false);
static NOTICE_HEIGHT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const URL: &str = "https://chatgpt.com/dots";
fn allowed(url: &tauri::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.host_str().is_some_and(|host| {
            [
                "chatgpt.com",
                "openai.com",
                "auth0.com",
                "accounts.google.com",
                "login.live.com",
                "login.microsoftonline.com",
                "appleid.apple.com",
                "challenges.cloudflare.com",
            ]
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")))
        })
}
fn bounds(win: &Window) -> Result<(LogicalPosition<f64>, LogicalSize<f64>)> {
    let size = win
        .inner_size()
        .map_err(err)?
        .to_logical::<f64>(win.scale_factor().map_err(err)?);
    // The native Dots webview sits above the HTML notification layer.
    let reserve = f64::from(NOTICE_HEIGHT.load(Ordering::Relaxed));
    Ok((
        LogicalPosition::new(12., 94.),
        LogicalSize::new(size.width - 24., (size.height - 136. - reserve).max(1.)),
    ))
}
pub fn resize(win: &Window) {
    if let Some(web) = win.get_webview("alma") {
        if let Ok((pos, size)) = bounds(win) {
            let _ = web.set_bounds(tauri::Rect {
                position: pos.into(),
                size: size.into(),
            });
        }
    }
}
fn open(win: &Window) -> Result<()> {
    static CREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = CREATE.lock().map_err(err)?;
    let view = if let Some(view) = win.get_webview("alma") {
        view
    } else {
        let (pos, size) = bounds(win)?;
        let path = win
            .path()
            .app_local_data_dir()
            .map_err(err)?
            .join("ChatGPT");
        std::fs::create_dir_all(&path).map_err(err)?;
        let builder = WebviewBuilder::new("alma", WebviewUrl::External(URL.parse().map_err(err)?))
            .initialization_script("window.addEventListener('contextmenu', e => e.preventDefault(), true)")
            .data_directory(path)
            .on_navigation(allowed);
        win.add_child(builder, pos, size).map_err(err)?
    };
    if WANTED.load(Ordering::Acquire) {
        resize(win);
        view.show().map_err(err)?;
        view.set_focus().map_err(err)
    } else {
        view.hide().map_err(err)
    }
}
#[tauri::command]
pub async fn chrome(webview: Webview, input: Input) -> Result<()> {
    let win = webview.window();
    match input.op.as_str() {
        "notice_height" => {
            NOTICE_HEIGHT.store(input.id.clamp(0, 8192) as u32, Ordering::Relaxed);
            if WANTED.load(Ordering::Acquire) {
                resize(&win);
            }
            return Ok(());
        }
        "min" => win.minimize(),
        "size" => {
            if win.is_maximized().map_err(err)? {
                win.unmaximize()
            } else {
                win.maximize()
            }
        }
        "close" => win.close(),
        "drag" => win.start_dragging(),
        "dots" => {
            WANTED.store(true, Ordering::Release);
            return tauri::async_runtime::spawn_blocking(move || open(&win))
                .await
                .map_err(err)?;
        }
        "leave" => {
            WANTED.store(false, Ordering::Release);
            if let Some(v) = win.get_webview("alma") {
                v.hide().map_err(err)?;
            }
            webview.set_focus()
        }
        "reload" => {
            if let Some(v) = win.get_webview("alma") {
                v.navigate(URL.parse().map_err(err)?)
            } else {
                return open(&win);
            }
        }
        _ => return Err("Нет такой команды".into()),
    }
    .map_err(err)
}
#[test]
fn dots_origins() {
    for (s, ok) in [
        (URL, true),
        ("https://auth.openai.com", true),
        ("https://chatgpt.com.example.org", false),
        ("http://chatgpt.com", false),
        ("http://tauri.localhost", false),
    ] {
        assert_eq!(allowed(&s.parse().unwrap()), ok)
    }
}
