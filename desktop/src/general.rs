use super::*;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub fn read(db: &Store) -> General {
    db.general()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(General {
            minimized: true,
            ..Default::default()
        })
}
pub fn startup(g: &General) {
    if g.voice.enabled {
        tts::configure(&g.voice);
    }
    if g.discrete {
        let flags = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
        std::env::set_var(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            format!("{flags} --force-high-performance-gpu"),
        );
    }
    if g.discord {
        connect(true)
    }
}
pub fn save(db: &Store, g: &General) -> Result<()> {
    let old = read(db);
    db.save_general(serde_json::to_string(g).map_err(err)?)
        .map_err(err)?;
    if old.discord != g.discord {
        connect(g.discord)
    }
    if old.voice != g.voice {
        tts::configure(&g.voice);
    }
    Ok(())
}
pub fn open(g: &General, url: &str) -> Result<()> {
    use windows_sys::Win32::UI::{
        Shell::{
            SHQueryUserNotificationState, ShellExecuteW, QUNS_PRESENTATION_MODE,
            QUNS_RUNNING_D3D_FULL_SCREEN,
        },
        WindowsAndMessaging::{SW_SHOWNOACTIVATE, SW_SHOWNORMAL},
    };
    let app = match g.browser.as_str() {
        "Microsoft Edge" => Some("msedge.exe"),
        "Google Chrome" => Some("chrome.exe"),
        "Firefox" => Some("firefox.exe"),
        _ => None,
    }
    .filter(|_| url.starts_with("https://"));
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let file = wide(app.unwrap_or(url));
    let param = wide(url);
    unsafe {
        let mut state = 0;
        SHQueryUserNotificationState(&mut state);
        let quiet = g.background
            || (!g.fullscreen
                && matches!(state, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE));
        let code = ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            file.as_ptr(),
            if app.is_some() {
                param.as_ptr()
            } else {
                std::ptr::null()
            },
            std::ptr::null(),
            if quiet {
                SW_SHOWNOACTIVATE
            } else {
                SW_SHOWNORMAL
            },
        );
        if code as usize <= 32 {
            return Err("Не удалось открыть приложение. Проверьте выбор браузера.".into());
        }
    }
    Ok(())
}

pub fn search(g: &General, q: &str, rebuild: bool) -> Result<Vec<String>> {
    if !rebuild {
        if q.trim().is_empty() {
            return Err("Введите имя файла".into());
        }
        match g.search.as_str() {
            "windows" => {
                let encoded = q.bytes().map(|b| format!("%{b:02x}")).collect::<String>();
                open(g, &format!("search-ms:query={encoded}"))?;
                return Ok(vec![]);
            }
            "everything" => {
                let exe = std::env::var_os("ProgramFiles")
                    .map(PathBuf::from)
                    .ok_or("Нет папки программ")?
                    .join("Everything/Everything.exe");
                std::process::Command::new(exe)
                    .args(["-search", q])
                    .spawn()
                    .map_err(|_| "Everything не найден в Program Files")?;
                return Ok(vec![]);
            }
            _ => (),
        }
    }
    let file = connections::path()
        .ok_or("Нет папки данных")?
        .with_file_name("file-index.sqlite3");
    let mut db = rusqlite::Connection::open(file).map_err(err)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS paths(name TEXT,path TEXT);CREATE TABLE IF NOT EXISTS scope(folder TEXT,excluded TEXT)").map_err(err)?;
    if rebuild {
        let root = Path::new(g.folder.trim());
        if !root.is_absolute() || !root.is_dir() {
            return Err("Выберите существующую папку для индексации".into());
        }
        let excluded = g
            .exclude
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| root.join(s).to_string_lossy().to_lowercase())
            .collect::<Vec<_>>();
        let tx = db.transaction().map_err(err)?;
        tx.execute_batch("DELETE FROM paths;DELETE FROM scope")
            .map_err(err)?;
        tx.execute("INSERT INTO scope VALUES(?,?)", [&g.folder, &g.exclude])
            .map_err(err)?;
        let mut stack = vec![root.to_owned()];
        let mut count = 0;
        {
            use std::os::windows::fs::MetadataExt;
            let mut insert = tx.prepare("INSERT INTO paths VALUES(?,?)").map_err(err)?;
            while let Some(dir) = stack.pop() {
                if excluded
                    .iter()
                    .any(|e| Path::new(&dir.to_string_lossy().to_lowercase()).starts_with(e))
                {
                    continue;
                }
                let Ok(entries) = fs::read_dir(dir) else {
                    continue;
                };
                for item in entries.flatten() {
                    let Ok(m) = item.metadata() else { continue };
                    if m.file_attributes() & 0x400 != 0 {
                        continue;
                    }
                    if m.is_dir() {
                        stack.push(item.path())
                    } else {
                        insert
                            .execute([
                                item.file_name().to_string_lossy().to_lowercase(),
                                item.path().display().to_string(),
                            ])
                            .map_err(err)?;
                        count += 1
                    }
                }
            }
        }
        tx.commit().map_err(err)?;
        return Ok(vec![format!("Проиндексировано файлов: {count}")]);
    }
    if db
        .query_row(
            "SELECT 1 FROM scope WHERE folder=? AND excluded=?",
            [&g.folder, &g.exclude],
            |_| Ok(()),
        )
        .is_err()
    {
        return Err("Сначала перестройте индекс для выбранной папки".into());
    }
    let mut stmt = db
        .prepare("SELECT path FROM paths WHERE instr(name,?)>0 LIMIT 100")
        .map_err(err)?;
    let mut rows = stmt
        .query_map([q.to_lowercase()], |r| r.get(0))
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(err)?;
    if rows.is_empty() {
        rows.push("Файлы не найдены".into())
    }
    Ok(rows)
}

fn packet(pipe: &mut fs::File, op: u32, data: Value) -> Result<()> {
    let bytes = data.to_string();
    pipe.write_all(&op.to_le_bytes()).map_err(err)?;
    pipe.write_all(&(bytes.len() as u32).to_le_bytes())
        .map_err(err)?;
    pipe.write_all(bytes.as_bytes()).map_err(err)?;
    let mut header = [0; 8];
    pipe.read_exact(&mut header).map_err(err)?;
    let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
    if size > 65536 {
        return Err("Некорректный ответ Discord".into());
    }
    let mut body = vec![0; size];
    pipe.read_exact(&mut body).map_err(err)?;
    let reply: Value = serde_json::from_slice(&body).map_err(err)?;
    if reply["evt"] == "ERROR" || header[0] == 2 {
        let code = reply["code"].as_u64().or_else(|| reply["data"]["code"].as_u64()).unwrap_or_default();
        if code == 4000 {
            return Err("Discord не смог проверить приложение (4000). Проверь подключение Discord к сети.".into());
        }
        return Err(format!("Discord отклонил запрос (код {code})."));
    }
    if (op == 0 && reply["evt"] != "READY") || (op == 1 && reply["cmd"] != "SET_ACTIVITY") {
        return Err("Нет подтверждения от Discord.".into());
    }
    Ok(())
}
const DISCORD_APP_ID: &str = "1586458668105474150";

fn presence(rev: usize) -> Result<fs::File> {
    let mut pipe = (0..10)
        .find_map(|i| {
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(format!(r"\\.\pipe\discord-ipc-{i}"))
                .ok()
        })
        .ok_or("Сначала откройте Discord")?;
    packet(&mut pipe, 0, json!({"v":1,"client_id":DISCORD_APP_ID}))?;
    if !current(rev) { return Err("Отключено".into()); }
    packet(
        &mut pipe,
        1,
        json!({"cmd":"SET_ACTIVITY","nonce":"1","args":{"pid":std::process::id(),"activity":{"details":"AI Mate","timestamps":{"start":chrono::Utc::now().timestamp()}}}}),
    )?;
    Ok(pipe)
}
static REV: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static STATUS: Mutex<Option<String>> = Mutex::new(None);

pub fn discord_status() -> Option<String> {
    STATUS.lock().unwrap().clone()
}
fn current(rev: usize) -> bool {
    REV.load(std::sync::atomic::Ordering::SeqCst) == rev
}
fn update_status(rev: usize, message: String) {
    let mut status = STATUS.lock().unwrap();
    if current(rev) {
        *status = Some(message);
    }
}
fn connected(pipe: &fs::File) -> bool {
    use std::{ffi::c_void, os::windows::io::AsRawHandle, ptr::null_mut};
    #[link(name = "kernel32")]
    extern "system" {
        fn PeekNamedPipe(pipe: *mut c_void, buf: *mut c_void, len: u32, read: *mut u32,
            available: *mut u32, left: *mut u32) -> i32;
    }
    // A disconnected Discord client closes its end of the pipe.
    unsafe { PeekNamedPipe(pipe.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), null_mut()) != 0 }
}
fn connect(enabled: bool) {
    use std::time::Duration;
    let rev = REV.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    *STATUS.lock().unwrap() = enabled.then(|| "Подключение к Discord…".into());
    if !enabled { return; }
    std::thread::spawn(move || {
        let mut delay = 5;
        while current(rev) {
            match presence(rev) {
                Ok(pipe) => {
                    update_status(rev, "Discord подтвердил активность AI Mate".into());
                    while current(rev) && connected(&pipe) {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    delay = 5;
                    update_status(rev, "Связь с Discord прервана. Подключаюсь снова…".into());
                }
                Err(e) => {
                    update_status(rev, format!("{e} Повтор через {delay} с."));
                    std::thread::sleep(Duration::from_secs(delay));
                    delay = (delay * 2).min(60);
                }
            }
        }
    });
}
