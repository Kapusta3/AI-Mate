mod expression;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub id: String,
    name: String,
    file: String,
    visible: bool,
}
impl std::fmt::Display for Actor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} · {}", self.name, self.id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scene {
    pub actors: Vec<Actor>,
    pub name: String,
    pub editor_open: bool,
    pub session: (u32, u16),
    pub diagnostics: Vec<String>,
    pub models: Vec<String>,
    pub file: String,
    pub id: String,
    pub visible: bool,
    revision: u64,
}
#[derive(Debug, Clone)]
pub enum Command {
    Refresh,
    Launch,
    Editor,
    OverlayMenu,
    Choose(String),
    Disable,
    Rename(String),
    Toggle,
    Smile,
}
pub fn root() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("AI_MATE_PROJECT").map(PathBuf::from) {
        if p.join("scene.json").is_file() {
            return Ok(p);
        }
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    find_project(&exe)
        .ok_or("Редактор не найден. Проверьте VRM-editor/scene.json или AI_MATE_PROJECT".into())
}

fn find_project(exe: &std::path::Path) -> Option<PathBuf> {
    ["VRM-editor", "ai-mate"]
        .into_iter()
        .flat_map(|name| exe.ancestors().skip(1).map(move |p| p.join(name)))
        .find(|p| p.join("scene.json").is_file())
}
fn session() -> Result<Value, String> {
    let bytes =
        std::fs::read(root()?.join(".ai-mate-session.json")).map_err(|_| "Оверлей выключен")?;
    serde_json::from_slice(&bytes).map_err(|_| "Ошибка сессии".into())
}
fn call(method: &str, params: Value) -> Result<Value, String> {
    request(&session()?, method, params)
}
fn request(session: &Value, method: &str, params: Value) -> Result<Value, String> {
    request_with_timeout(session, method, params, Duration::from_secs(3))
}
fn request_with_timeout(
    session: &Value,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let port = session["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .ok_or("Нет порта")?;
    let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), timeout)
        .map_err(|_| "Движок недоступен")?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    writeln!(
        stream,
        "{}",
        json!({"v":1,"token":session["token"],"method":method,"params":params})
    )
    .map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|_| "Движок не ответил")?;
    let mut response: Value = serde_json::from_str(&line).map_err(|_| "Нет ответа от движка")?;
    if !response["error"].is_null() {
        return Err(format!("Ошибка сцены · {}", response["error"]));
    }
    Ok(response["result"].take())
}
fn identity(s: &Value) -> Result<(u32, u16), String> {
    Ok((
        s["pid"].as_u64().ok_or("Нет PID")? as u32,
        s["port"].as_u64().ok_or("Нет порта")? as u16,
    ))
}
#[cfg(windows)]
fn editor_open(pid: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // Fallback for older engines without editorOpen in the API.
    unsafe {
        let mut hwnd = std::ptr::null_mut();
        loop {
            hwnd = FindWindowExW(
                std::ptr::null_mut(),
                hwnd,
                std::ptr::null(),
                windows_sys::w!("AI Mate · Редактор сцены"),
            );
            if hwnd.is_null() {
                return false;
            }
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == pid && IsWindowVisible(hwnd) != 0 {
                return true;
            }
        }
    }
}
#[cfg(not(windows))]
fn editor_open(_: u32) -> bool {
    false
}

// The engine holds this lock before creating its API session and loading VRM assets.
fn engine_running(project: &std::path::Path) -> Result<bool, String> {
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(project.join(".ai-mate.lock"))
        .map_err(|e| e.to_string())?;
    match lock.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(e) => Err(e.to_string()),
    }
}

fn ensure_running(editor: bool) -> Result<(), String> {
    let project = root()?.canonicalize().map_err(|e| e.to_string())?;
    let mut child = if engine_running(&project)? {
        None
    } else {
        let exe = ["target/release/ai-mate.exe", "ai-mate.exe"]
            .into_iter()
            .map(|p| project.join(p))
            .find(|p| p.is_file())
            .ok_or("Сборка движка не найдена")?;
        Some(
            std::process::Command::new(exe)
                .current_dir(&project)
                .arg("--project")
                .arg(&project)
                .spawn()
                .map_err(|e| e.to_string())?,
        )
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(process) = child.as_mut() {
            if let Some(status) = process.try_wait().map_err(|e| e.to_string())? {
                return Err(format!("Оверлей завершился при запуске ({status})"));
            }
        }
        if let Ok(s) = session() {
            // A previous crash may have left a stale session file.
            if child.as_ref().is_none_or(|p| s["pid"] == p.id())
                && request_with_timeout(&s, "info", json!({}), Duration::from_millis(500)).is_ok()
            {
                if editor {
                    request(&s, "editor.open", json!({}))?;
                }
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Err("Оверлей пока не ответил. Продолжаю подключение в фоне".into());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn read() -> Result<Scene, String> {
    poll(None, true)
}

#[cfg(windows)]
pub fn close_overlay() -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let Ok(project) = root() else { return Ok(()) };
    if !engine_running(&project)? {
        return Ok(());
    }
    let s = session()?;
    let (pid, _) = identity(&s)?;
    request(&s, "info", json!({}))?;
    // Close only the authenticated project's overlay, including a hidden one.
    unsafe {
        let mut hwnd = std::ptr::null_mut();
        loop {
            hwnd = FindWindowExW(
                std::ptr::null_mut(),
                hwnd,
                std::ptr::null(),
                windows_sys::w!("AI Mate"),
            );
            if hwnd.is_null() {
                return Err("Не найдено окно оверлея".into());
            }
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == pid && owner != std::process::id() {
                if PostMessageW(hwnd, WM_CLOSE, 0, 0) == 0 {
                    return Err("Оверлей не принял команду закрытия".into());
                }
                break;
            }
        }
    }
    wait_for_overlay_exit(&project)
}

#[cfg(windows)]
fn wait_for_overlay_exit(project: &std::path::Path) -> Result<(), String> {
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        if !engine_running(project)? {
            return Ok(());
        }
    }
    Err("Оверлей не завершил работу".into())
}

/// Returns false only when the editor itself is open.
#[cfg(windows)]
pub fn prepare_update() -> Result<bool, String> {
    let project = root()?;
    if !engine_running(&project)? {
        return Ok(true);
    }
    let s = session()?;
    let info = request(&s, "info", json!({}))?;
    match info["editorOpen"].as_bool() {
        Some(true) => return Ok(false),
        Some(false) => match request(&s, "overlay.closeForUpdate", json!({}))?.as_str() {
            Some("editor") => return Ok(false),
            Some("closing") => wait_for_overlay_exit(&project)?,
            _ => return Err("Неожиданный ответ оверлея".into()),
        },
        None if editor_open(identity(&s)?.0) => return Ok(false),
        None => close_overlay()?,
    }
    Ok(true)
}
fn diagnostics(info: &Value) -> Vec<String> {
    let mut messages = Vec::new();
    for (field, label) in [
        ("errors", "Сцена"),
        ("pluginErrors", "Мод"),
        ("shaderError", "Шейдер"),
    ] {
        let value = &info[field];
        let entries = value
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(value));
        for text in entries
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let message = format!("{label} · {text}");
            if !messages.contains(&message) {
                messages.push(message);
            }
        }
    }
    messages
}

#[test]
fn editor_diagnostics_include_each_problem_once() {
    let info = json!({"errors":["a", "a"], "pluginErrors":["b"], "shaderError":"c"});
    assert_eq!(diagnostics(&info), ["Сцена · a", "Мод · b", "Шейдер · c"]);
    assert!(diagnostics(&json!({"errors":[], "shaderError":null})).is_empty());
}

pub fn poll(cached: Option<&Scene>, refresh_assets: bool) -> Result<Scene, String> {
    let s = session()?;
    let owner = identity(&s)?;
    let info = request(&s, "info", json!({}))?;
    let open = info["editorOpen"].as_bool().unwrap_or_else(|| editor_open(owner.0));
    let revision = info["revision"].as_u64().ok_or("Нет ревизии")?;
    if let Some(old) =
        cached.filter(|c| !refresh_assets && c.session == owner && c.revision == revision)
    {
        let mut updated = old.clone();
        updated.editor_open = open;
        updated.diagnostics = diagnostics(&info);
        return Ok(updated);
    }
    let scene = request(&s, "scene.get", json!({}))?;
    let models: Vec<String> = serde_json::from_value(request(&s, "assets.list", json!({}))?)
        .map_err(|_| "Не удалось получить библиотеку")?;
    let mut result = from_snapshot(&scene, models, revision, owner, open)?;
    result.diagnostics = diagnostics(&info);
    Ok(result)
}
pub(crate) fn from_snapshot(
    scene: &Value,
    mut models: Vec<String>,
    revision: u64,
    session: (u32, u16),
    editor_open: bool,
) -> Result<Scene, String> {
    let actors = scene["objects"]
        .as_array()
        .ok_or("Нет списка объектов")?
        .iter()
        .filter_map(|obj| {
            let file = obj["file"].as_str()?;
            if obj["type"] != "model" || !file.to_lowercase().ends_with(".vrm") {
                return None;
            }
            Some(Actor {
                id: obj["id"].as_str()?.into(),
                file: file.into(),
                name: obj["name"].as_str().unwrap_or(file).into(),
                visible: obj["visible"] != false,
            })
        })
        .collect();
    models.retain(|p| p.to_lowercase().ends_with(".vrm"));
    models.sort();
    let mut result = Scene {
        actors,
        models,
        revision,
        session,
        editor_open,
        ..Scene::default()
    };
    result.select("");
    Ok(result)
}

impl Scene {
    pub fn react(&self,kind:&str,arg:&str)->Result<String,String>{
        if self.id.is_empty() || !self.visible {return Err("Включите персонажа".into())}
        match kind {
            "emotion"=>return expression::show(self,arg,2300),
            "animation"=>{
                let assets=call("assets.list",json!({}))?;
                let names:Vec<_>=assets.as_array().into_iter().flatten().filter_map(Value::as_str)
                    .filter(|s|s.rsplit_once('.').is_some_and(|(_,ext)|matches!(ext.to_ascii_lowercase().as_str(),"anim"|"fbx"|"unitymotion"))).collect();
                if arg=="list"{return Ok(json!(names).to_string())}
                if !names.contains(&arg){return Err("Клип не найден. Запросите list".into())}
                call("animation.play",json!({"id":self.id,"clip":arg,"once":true,"fade":0.25}))?;
            }
            _=>return Err("Неизвестная эмоция".into())
        }
        Ok("Выполнено".into())
    }
    pub fn all_hidden(&self) -> bool {
        !self.actors.is_empty() && self.actors.iter().all(|actor| !actor.visible)
    }

    pub fn select(&mut self, id: &str) {
        if let Some(a) = self
            .actors
            .iter()
            .find(|a| a.id == id)
            .or_else(|| self.actors.iter().find(|a| a.visible))
            .or_else(|| self.actors.first())
        {
            self.id = a.id.clone();
            self.name = a.name.clone();
            self.file = a.file.clone();
            self.visible = a.visible;
        }
    }
    fn model_operation(&self, file: &str) -> Result<Value, String> {
        if !self.models.iter().any(|entry| entry == file) {
            return Err("Нет такой модели".into());
        }
        let name = std::path::Path::new(file)
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or("Нет имени VRM")?;
        let slot = self
            .actors
            .iter()
            .find(|a| a.file == file)
            .or_else(|| self.actors.iter().find(|a| a.id == self.id))
            .or_else(|| self.actors.first());
        let Some(slot) = slot else {
            return Ok(
                json!({"op":"add","object":{"type":"model","file":file,"name":name,"visible":true}}),
            );
        };
        let mut operations = self.hide_except(&slot.id);
        operations.push(
            json!({"op":"update","id":slot.id,"patch":{"file":file,"name":name,"visible":true}}),
        );
        Ok(json!({"op":"batch","operations":operations}))
    }
    fn hide_except(&self, keep: &str) -> Vec<Value> {
        self.actors
            .iter()
            .filter(|a| a.visible && a.id != keep)
            .map(|a| json!({"op":"update","id":a.id,"patch":{"visible":false}}))
            .collect()
    }

    pub fn run(&self, cmd: Command) -> Result<Scene, String> {
        match cmd {
            Command::Refresh => (),
            Command::Launch => ensure_running(false)?,
            Command::Editor => ensure_running(true)?,
            Command::OverlayMenu => {
                ensure_running(false)?;
                call("tray.open", json!({}))?;
            }
            Command::Smile => {
                expression::show(self,"happy",900)?;
            }
            Command::Disable | Command::Choose(..) | Command::Rename(_) | Command::Toggle => {
                let update = |patch: Value| json!({"op":"update","id":self.id,"patch":patch});
                let operation = match cmd {
                    Command::Disable => json!({"op":"batch","operations":self.hide_except("")}),
                    Command::Choose(file) => self.model_operation(&file)?,
                    Command::Rename(name) => update(json!({"name":name})),
                    Command::Toggle => update(json!({"visible":!self.visible})),
                    _ => return Err("Нет такой модели".into()),
                };
                let current = session()?;
                if identity(&current)? != self.session {
                    return Err("Движок перезапущен. Обновите сцену.".into());
                }
                request(
                    &current,
                    "scene.edit",
                    json!({"revision":self.revision,"operation":operation}),
                )?;
            }
        }
        read()
    }
    pub fn select_file(&mut self, file: &str) {
        if let Some(a) = self.actors.iter().find(|a| a.file == file) {
            self.select(&a.id.clone())
        }
    }
}
#[test]
fn choose_adds_missing_vrm_and_reuses_existing_actor() {
    let file = "models/Мира v2.1.VRM";
    let mut scene = Scene {
        models: vec![file.into()],
        ..Scene::default()
    };
    assert_eq!(
        scene.model_operation(file).unwrap(),
        json!({"op":"add","object":{"type":"model","file":file,"name":"Мира v2.1","visible":true}})
    );
    assert!(scene.model_operation("missing.vrm").is_err());
    scene.actors.push(Actor {
        id: "avatar".into(),
        name: "Old".into(),
        file: file.into(),
        visible: false,
    });
    assert_eq!(
        scene.model_operation(file).unwrap(),
        json!({"op":"batch","operations":[{"op":"update","id":"avatar","patch":{"file":file,"name":"Мира v2.1","visible":true}}]})
    );
    scene.actors[0].visible = true;
    scene.actors.push(Actor {
        id: "extra".into(),
        name: "Second".into(),
        file: "models/b.vrm".into(),
        visible: true,
    });
    scene.models.push("models/c.vrm".into());
    let op = scene.model_operation("models/c.vrm").unwrap();
    assert_eq!(op["operations"][0]["patch"]["visible"], false);
    assert_eq!(op["operations"][1]["id"], "avatar");
    assert_eq!(op["operations"][1]["patch"]["file"], "models/c.vrm");
    assert_eq!(scene.hide_except("").len(), 2);
}

#[test]
#[cfg(windows)]
#[ignore = "opens the local editor and requires the overlay to be stopped"]
fn live_editor_from_client() -> Result<(), String> {
    let project = root()?;
    if engine_running(&project)? {
        return Err("Оверлей уже запущен".into());
    }
    let scene = Scene::default().run(Command::Editor)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while !editor_open(scene.session.0) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    let opened = editor_open(scene.session.0);
    if identity(&session()?)? == scene.session {
        close_overlay()?;
    }
    assert!(opened, "Не появилось окно редактора сцены");
    Ok(())
}

#[test]
#[ignore = "requires a running AI Mate overlay"]
fn live_scene() {
    assert!(engine_running(&root().unwrap()).unwrap());
    ensure_running(false).unwrap();
    let s = read().unwrap();
    println!("{} · {} VRM", s.file, s.models.len());
    assert!(s.actors.is_empty() || s.models.contains(&s.file));
    let updated = poll(Some(&s), false).unwrap();
    assert_eq!(updated.session, s.session);
}

#[test]
fn detects_overlay_before_session_is_ready() {
    let dir = std::env::temp_dir().join(format!("ai-mate-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!engine_running(&dir).unwrap());
    let path = dir.join(".ai-mate.lock");
    let handle = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    handle.try_lock().unwrap();
    assert!(engine_running(&dir).unwrap());
    drop(handle);
    assert!(!engine_running(&dir).unwrap());
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[cfg(any(test, windows))]
fn bubble_lines(text: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() {
                let len = line.len();
                line.push(' ');
                line.push_str(word);
                if fits(&line) {
                    continue;
                }
                line.truncate(len);
                lines.push(std::mem::take(&mut line));
            }
            if fits(word) {
                line.push_str(word);
                continue;
            }
            for cluster in word.graphemes(true) {
                let len = line.len();
                line.push_str(cluster);
                if len != 0 && !fits(&line) {
                    line.truncate(len);
                    lines.push(std::mem::take(&mut line));
                    line.push_str(cluster);
                }
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

#[test]
fn bubble_wraps_long_words_and_keeps_the_last_page() {
    use unicode_segmentation::UnicodeSegmentation;
    let answer = format!("Привет мир!\n{} конец", "👩‍💻а́".repeat(150));
    let lines = bubble_lines(&answer, |s| s.graphemes(true).count() <= 8);
    assert_eq!(lines[0], "Привет");
    assert_eq!(lines[1], "мир!");
    assert_eq!(lines[2], "👩‍💻а́".repeat(4));
    assert!(lines.len() > 5);
    assert_eq!(
        lines.concat().replace(' ', ""),
        answer.split_whitespace().collect::<String>()
    );
}

#[cfg(windows)]
pub fn bubble(answer: &str) {
    use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    let answer = answer.replace('\0', " ");
    static CURRENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    use std::sync::atomic::Ordering::Relaxed;
    let seq = CURRENT.fetch_add(1, Relaxed) + 1;
    unsafe extern "system" fn paint(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_ERASEBKGND {
            return 1;
        }
        if msg != WM_PAINT {
            return DefWindowProcW(h, msg, w, l);
        }
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(h, &mut r);
        let brush = CreateSolidBrush(0x00312a27);
        FillRect(dc, &r, brush);
        DeleteObject(brush);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x00fffafb);
        let old = SelectObject(dc, GetWindowLongPtrW(h, GWLP_USERDATA) as _);
        let mut buf = vec![0u16; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        r.left += 16;
        r.right -= 16;
        r.top += 11;
        r.bottom -= 8;
        DrawTextW(dc, buf.as_mut_ptr(), n, &mut r, DT_CENTER | DT_NOPREFIX);
        SelectObject(dc, old);
        EndPaint(h, &ps);
        0
    }
    std::thread::spawn(move || {
        let Some(pid) = root()
            .ok()
            .and_then(|p| std::fs::read(p.join(".ai-mate-session.json")).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|s| s["pid"].as_u64())
        else {
            return;
        };
        // Only anchor to the visible window owned by the overlay process.
        unsafe {
            let mut handle = std::ptr::null_mut();
            loop {
                handle = FindWindowExW(
                    std::ptr::null_mut(),
                    handle,
                    std::ptr::null(),
                    windows_sys::w!("AI Mate"),
                );
                if handle.is_null() {
                    return;
                }
                let mut owner = 0;
                GetWindowThreadProcessId(handle, &mut owner);
                if u64::from(owner) == pid && IsWindowVisible(handle) != 0 {
                    break;
                }
            }
            let mut area: MONITORINFO = std::mem::zeroed();
            area.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(
                MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST),
                &mut area,
            ) == 0
            {
                return;
            }
            let work = area.rcWork;
            let mut rect: RECT = std::mem::zeroed();
            if GetWindowRect(handle, &mut rect) == 0 {
                return;
            }
            let font = CreateFontW(
                -17,
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                1,
                0,
                0,
                4,
                0,
                windows_sys::w!("Segoe UI"),
            );
            let dc = GetDC(handle);
            let old = SelectObject(dc, font);
            let max_width = (work.right - work.left - 44).clamp(1, 320);
            let measure = |s: &str| {
                let mut wide: Vec<u16> = s.encode_utf16().collect();
                let mut bounds: RECT = std::mem::zeroed();
                DrawTextW(
                    dc,
                    wide.as_mut_ptr(),
                    wide.len() as i32,
                    &mut bounds,
                    DT_CALCRECT | DT_NOPREFIX,
                );
                (bounds.right, bounds.bottom)
            };
            let lines = bubble_lines(&answer, |s| measure(s).0 <= max_width);
            let rows = ((work.bottom - work.top - 30) / measure("Ау").1.max(1)).clamp(1, 5);
            let pages = lines
                .chunks(rows as usize)
                .map(|chunk| {
                    let text = chunk.join("\n");
                    let (w, h) = measure(&text);
                    (text, (w + 40).max(94), h + 24)
                })
                .collect::<Vec<_>>();
            SelectObject(dc, old);
            ReleaseDC(handle, dc);
            for (text, width, height) in pages {
                if seq != CURRENT.load(Relaxed) || IsWindowVisible(handle) == 0 {
                    break;
                }
                let duration = (text.chars().count() as u32 * 60).clamp(3500, 12000);
                let caption: Vec<u16> = text.encode_utf16().chain([0]).collect();
                let position = |r: RECT| {
                    let x = ((r.left + r.right - width) / 2)
                        .min(work.right - width)
                        .max(work.left);
                    let y = (r.top + (r.bottom - r.top) / 9 - height - 8)
                        .min(work.bottom - height)
                        .max(work.top);
                    (x, y)
                };
                let (x, y) = position(rect);
                let win = CreateWindowExW(
                    WS_EX_NOACTIVATE
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_LAYERED
                        | WS_EX_TRANSPARENT,
                    windows_sys::w!("STATIC"),
                    caption.as_ptr(),
                    WS_POPUP,
                    x,
                    y,
                    width,
                    height,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                if win.is_null() {
                    DeleteObject(font);
                    return;
                }
                SetWindowLongPtrW(win, GWLP_USERDATA, font as isize);
                let proc = SetWindowLongPtrW(win, GWLP_WNDPROC, paint as *const () as isize);
                SetWindowRgn(
                    win,
                    CreateRoundRectRgn(0, 0, width + 1, height + 1, 32, 32),
                    1,
                );
                SetLayeredWindowAttributes(win, 0, 0, LWA_ALPHA);
                ShowWindow(win, SW_SHOWNOACTIVATE);
                let start = std::time::Instant::now();
                let mut msg: MSG = std::mem::zeroed();
                while seq == CURRENT.load(Relaxed)
                    && start.elapsed() < Duration::from_millis(duration.into())
                    && IsWindowVisible(handle) != 0
                {
                    let ms = start.elapsed().as_millis() as u32;
                    let alpha = (ms * 2).min(duration.saturating_sub(ms)).min(237);
                    SetLayeredWindowAttributes(win, 0, alpha as u8, LWA_ALPHA);
                    if GetWindowRect(handle, &mut rect) != 0 {
                        let (x, y) = position(rect);
                        SetWindowPos(
                            win,
                            std::ptr::null_mut(),
                            x,
                            y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                        );
                    }
                    while PeekMessageW(&mut msg, win, 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                SetWindowLongPtrW(win, GWLP_WNDPROC, proc);
                DestroyWindow(win);
            }
            DeleteObject(font);
        }
    });
}

/// A single authenticated connection for the duration of a spoken reply.
pub struct Mouth {
    stream: BufReader<TcpStream>,
    token: Value,
    id: String,
}
impl Mouth {
    pub fn connect(scene: &Scene) -> Option<Self> {
        let session = session().ok()?;
        if identity(&session).ok()? != scene.session || !scene.visible || scene.id.is_empty() {
            return None;
        }
        let timeout = Duration::from_millis(120);
        let stream = TcpStream::connect_timeout(&([127,0,0,1], scene.session.1).into(), timeout).ok()?;
        stream.set_read_timeout(Some(timeout)).ok()?;
        stream.set_write_timeout(Some(timeout)).ok()?;
        stream.set_nodelay(true).ok()?;
        Some(Self {stream: BufReader::new(stream), token:session["token"].clone(), id: scene.id.clone()})
    }

    pub fn level(&mut self, value: f32) -> std::io::Result<()> {
        writeln!(self.stream.get_mut(), "{}", json!({
            "v":1, "token":self.token, "method":"speech.level",
            "params":{"id":self.id, "level":value}
        }))?;
        let mut line=String::new();
        self.stream.read_line(&mut line)?;
        let reply: Value=serde_json::from_str(&line)?;
        if !reply["error"].is_null() {
            return Err(std::io::Error::other("Оверлей не поддерживает синхронизацию губ"));
        }
        Ok(())
    }
}
