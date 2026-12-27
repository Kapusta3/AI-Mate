use crate::{err, Result};
use tauri::{Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

fn place(main: &WebviewWindow, saved: Option<[i32; 2]>) -> Result<PhysicalPosition<i32>> {
    let occupied: Vec<_> = main
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with("widget-"))
        .filter_map(|(_, w)| w.outer_position().ok())
        .collect();
    let free = |x, y, width, height| {
        occupied
            .iter()
            .all(|p| p.x.abs_diff(x) >= width || p.y.abs_diff(y) >= height)
    };
    if let Some([x, y]) = saved {
        for monitor in main.available_monitors().map_err(err)? {
            let area = monitor.work_area();
            let right = area.position.x + area.size.width as i32;
            let bottom = area.position.y + area.size.height as i32;
            let width = (296. * monitor.scale_factor()) as i32;
            let height = (196. * monitor.scale_factor()) as i32;
            if x >= area.position.x
                && y >= area.position.y
                && x <= right - width
                && y <= bottom - height
                && free(x, y, width as u32, height as u32)
            {
                return Ok(PhysicalPosition::new(x, y));
            }
        }
    }
    let monitor = main
        .current_monitor()
        .map_err(err)?
        .or(main.primary_monitor().map_err(err)?)
        .ok_or("Нет монитора")?;
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let width = (308. * scale) as i32;
    let height = (208. * scale) as i32;
    let right = area.position.x + area.size.width as i32;
    let mut pos = area.position;
    for col in 1..=(area.size.width as i32 / width).max(1) {
        for row in 0..(area.size.height as i32 / height).max(1) {
            pos.x = right - col * width;
            pos.y = area.position.y + row * height + (12. * scale) as i32;
            if free(pos.x, pos.y, width as u32, height as u32) {
                return Ok(pos);
            }
        }
    }
    // Keep the grab handles accessible if the screen cannot fit every card.
    let step = (32. * scale) as i32;
    for row in 0..=(area.size.height as i32 - height) / step {
        pos.x = right - width;
        pos.y = area.position.y + row * step;
        if free(pos.x, pos.y, step as u32, step as u32) {
            return Ok(pos);
        }
    }
    Err("Нет места для виджета на этом экране".into())
}

#[tauri::command]
pub async fn desktop_widget(
    window: WebviewWindow,
    index: usize,
    show: bool,
    position: Option<[i32; 2]>,
) -> Result<()> {
    if index >= 1024 || window.label() != "main" {
        return Err("Неизвестный виджет".into());
    }
    let label = format!("widget-{index}");
    if let Some(w) = window.get_webview_window(&label) {
        if !show {
            w.destroy().map_err(err)?;
        }
        return Ok(());
    }
    if !show {
        return Ok(());
    }
    let pos = place(&window, position)?;
    let w = WebviewWindowBuilder::new(
        window.app_handle(),
        label,
        WebviewUrl::App("widget.html".into()),
    )
    .title("AI Mate · Виджет")
    .initialization_script(format!("window.widgetIndex={index}"))
    .inner_size(296., 196.)
    .decorations(false)
    .resizable(false)
    .minimizable(false)
    .maximizable(false)
    .transparent(true)
    .shadow(false)
    .always_on_bottom(true)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .visible(false)
    .disable_drag_drop_handler()
    .build()
    .map_err(err)?;
    if let Err(e) = w.set_position(pos).and_then(|_| w.show()) {
        let _ = w.destroy();
        return Err(err(e));
    }
    Ok(())
}

// The widget webviews never receive the main window's workspace permissions.
#[tauri::command]
pub async fn widget_action(
    window: WebviewWindow,
    action: String,
    offset: Option<[i32; 2]>,
) -> Result<()> {
    let index = window
        .label()
        .strip_prefix("widget-")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&i| i < 1024)
        .ok_or("Нет виджета")?;
    if action == "drag" {
        let [x, y] = offset.ok_or("Нет координат")?;
        let cursor = window.cursor_position().map_err(err)?;
        let mut pos = PhysicalPosition::new(
            cursor.x as i32 - x.clamp(0, 2048),
            cursor.y as i32 - y.clamp(0, 2048),
        );
        if let Some(monitor) = window.monitor_from_point(cursor.x, cursor.y).map_err(err)? {
            let area = monitor.work_area();
            let size = window.outer_size().map_err(err)?;
            pos.x = pos.x.clamp(
                area.position.x,
                area.position.x + area.size.width.saturating_sub(size.width) as i32,
            );
            pos.y = pos.y.clamp(
                area.position.y,
                area.position.y + area.size.height.saturating_sub(size.height) as i32,
            );
        }
        return window.set_position(pos).map_err(err);
    }
    let main = window
        .get_webview_window("main")
        .ok_or("Нет окна AI Mate")?;
    match action.as_str() {
        "open" => {
            main.show().map_err(err)?;
            main.unminimize().map_err(err)?;
            main.set_focus().map_err(err)?;
            main.eval(format!("window.openDesktopWidget({index})"))
                .map_err(err)
        }
        "unpin" => main
            .eval(format!("window.unpinDesktopWidget({index})"))
            .map_err(err),
        _ => Err("Неизвестное действие".into()),
    }
}

fn directory() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe().map_err(err)?;
    exe.ancestors()
        .skip(1)
        .map(|p| p.join("desktop/widgets"))
        .find(|dir| dir.is_dir())
        .ok_or_else(|| "Нет папки desktop/widgets".into())
}

pub fn files() -> Result<serde_json::Value> {
    let dir = directory()?;
    let mut files = std::collections::BTreeMap::new();
    for folder in [&dir, &dir.join("custom")] {
        if !folder.exists() {
            continue;
        }
        for item in std::fs::read_dir(folder).map_err(err)?.flatten() {
            let path = item.path();
            let kind = path.extension().and_then(|v| v.to_str());
            if !(kind == Some("js") || (folder != &dir && kind == Some("json")))
                || !item.file_type().is_ok_and(|t| t.is_file())
                || !item.metadata().is_ok_and(|m| m.len() <= 256 * 1024)
            {
                continue;
            }
            if let Ok(source) = std::fs::read_to_string(&path) {
                let key = path.strip_prefix(&dir).map_err(err)?;
                files.insert(key.to_string_lossy().replace('\\', "/"), source);
            }
        }
    }
    Ok(serde_json::json!(files))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Card {
    title: String,
    body: String,
    kind: String,
    date: String,
    icon: String,
    #[serde(default)]
    goal: u32,
    #[serde(default)]
    current: u32,
}

pub fn save_card(id: &str, text: &str) -> Result<()> {
    write_card(&directory()?.join("custom"), id, text)
}

fn write_card(dir: &std::path::Path, id: &str, text: &str) -> Result<()> {
    use std::fs;
    let card: Card = serde_json::from_str(text).map_err(err)?;
    if !(1..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || text.len() > 8192
        || card.title.trim().is_empty()
        || !matches!(
            card.kind.as_str(),
            "text" | "countdown" | "clock" | "progress"
        )
        || (card.kind == "countdown"
            && chrono::NaiveDate::parse_from_str(&card.date, "%Y-%m-%d").is_err())
        || (card.kind == "progress" && card.goal == 0)
    {
        return Err("Проверьте параметры виджета".into());
    }
    fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    let file = dir.join(format!("{id}.json"));
    let data = serde_json::to_vec_pretty(&card).map_err(err)?;
    fs::write(&tmp, data)
        .and_then(|_| fs::rename(&tmp, file))
        .map_err(|e| {
            let _ = fs::remove_file(tmp);
            err(e)
        })
}

#[test]
fn builder_only_writes_valid_cards() {
    let dir = std::env::temp_dir().join(format!("widget-{}", uuid::Uuid::new_v4()));
    let card =
        r#"{"title":"В отпуск","body":"Июнь","icon":"*","kind":"countdown","date":"2027-06-01"}"#;
    assert!(write_card(&dir, "../escape", card).is_err());
    assert!(write_card(&dir, "one.js", card).is_err());
    assert!(write_card(&dir, "one", &card.replace("06-01", "02-30")).is_err());
    write_card(&dir, "one", card).unwrap();
    write_card(&dir, "one", &card.replace("Июнь", "Лето")).unwrap();
    let path = dir.join("one.json");
    assert!(std::fs::read_to_string(&path).unwrap().contains("Лето"));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
