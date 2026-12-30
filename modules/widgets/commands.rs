use super::{err, Result};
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
