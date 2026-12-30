#![cfg(windows)]
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

#[test]
fn module_report_matches_the_build() {
    let exe = Path::new(env!("CARGO_BIN_EXE_mate-desktop"));
    let output = Command::new(exe).arg("--modules").output().unwrap();
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["speech"], exe.with_file_name("mate-tts.exe").is_file());
    assert_eq!(report["documents"], cfg!(feature="documents"));
    assert_eq!(report["memory"], cfg!(feature="sqlite") && exe.with_file_name("mate-memory.exe").is_file());
    assert_eq!(report["assistant"], cfg!(feature="assistant"));
    assert_eq!(report["windows"], cfg!(feature="windows"));
    if !cfg!(feature="widgets") { assert_eq!(report["widgets"], false); }
    assert_eq!(report["sqlite"], cfg!(feature="sqlite"));
    assert_eq!(report["portraits"], cfg!(feature="portraits"));
}

#[test]
fn executable_contains_complete_ui_module() {
    use sha2::{Digest, Sha256};
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/dist");
    let index = fs::read_to_string(dist.join("index.html")).unwrap();
    let module = index.split(['"', '\'']).find(|s| s.ends_with(".wasm")).unwrap();
    let bytes = fs::read(dist.join(module.trim_start_matches('/'))).unwrap();
    let expected = format!("{:x}", Sha256::digest(&bytes));
    // Test the shipped executable, not the separate binary built for unit tests.
    let result = Command::new(env!("CARGO_BIN_EXE_mate-desktop"))
        .arg("--check-ui").output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
}

// Check that WebView2 painted content without depending on the active theme.
fn painted(hwnd: HWND) -> bool {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    unsafe {
        // WebView2 composites a child surface, so sample the final screen pixels.
        let mut origin = std::mem::zeroed();
        windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin);
        let dc = GetDC(std::ptr::null_mut());
        let mut bounds = std::mem::zeroed();
        GetClientRect(hwnd, &mut bounds);
        let mut colors = std::collections::HashSet::new();
        'sample: for y in 1..24 {
            for x in 1..32 {
                colors.insert(GetPixel(
                    dc,
                    origin.x + bounds.right * x / 32,
                    origin.y + bounds.bottom * y / 24,
                ));
                if colors.len() > 8 {
                    break 'sample;
                }
            }
        }
        ReleaseDC(std::ptr::null_mut(), dc);
        colors.len() > 8
    }
}

fn wait(label: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(
            start.elapsed() < Duration::from_secs(18),
            "timeout: {label}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn window(pid: u32) -> HWND {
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
                return hwnd;
            }
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == pid {
                return hwnd;
            }
        }
    }
}

fn tray_icon(hwnd: HWND) -> bool {
    use windows_sys::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
    unsafe {
        let mut icon: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        icon.cbSize = std::mem::size_of_val(&icon) as u32;
        icon.hWnd = hwnd;
        icon.uID = 1;
        Shell_NotifyIconGetRect(&icon, &mut std::mem::zeroed()) >= 0
    }
}

fn relaunch(launch: &mut Command, original: HWND) {
    let mut second = launch.spawn().unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = second.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if start.elapsed() > Duration::from_secs(8) || !window(second.id()).is_null() {
            let _ = second.kill();
            let _ = second.wait();
            panic!("second launch did not hand off to the existing client");
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    wait("original window restored", || unsafe {
        IsWindowVisible(original) != 0 && IsIconic(original) == 0
    });
    wait("webview painted after restore", || painted(original));
}

#[test]
#[ignore = "requires an isolated AI_MATE_PROJECT containing the built engine"]
fn overlay_installation() {
    use mate_avatar as avatar;
    let dir = std::path::PathBuf::from(std::env::var_os("AI_MATE_PROJECT").unwrap());
    assert!(dir.join("update-test-only").is_file());
    assert!(dir.join("scene.json").is_file());
    let mut engine = Command::new(dir.join("ai-mate.exe"))
        .arg("--project").arg(&dir).spawn().unwrap();
    let result = std::panic::catch_unwind(|| {
        wait("overlay API", || avatar::poll(None, false).is_ok());
        assert!(avatar::prepare_update().unwrap());
        wait("overlay exit", || !dir.join(".ai-mate-session.json").exists());
        assert!(avatar::prepare_update().unwrap());
    });
    if result.is_err() { let _ = engine.kill(); }
    let status = engine.wait().unwrap();
    result.unwrap();
    assert!(status.success());
}

#[test]
#[ignore = "opens a private Windows client and overlay using a local engine build"]
fn lifecycle() {
    let engine = Path::new("../VRM-editor/target/release/ai-mate.exe");
    let dir = std::env::temp_dir().join(format!("ai-mate-tray-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("assets/models")).unwrap();
    fs::copy(
        "../VRM-editor/assets/models/inka.vrm",
        dir.join("assets/models/test.vrm"),
    )
    .unwrap();
    fs::copy(engine, dir.join("ai-mate.exe")).unwrap();
    fs::write(
        dir.join("scene.json"),
        r#"{"objects":[{"type":"model","id":"avatar","file":"models/test.vrm","visible":false}]}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("AI Mate")).unwrap();
    {
        let db = rusqlite::Connection::open(dir.join("AI Mate/history.sqlite3")).unwrap();
        db.execute_batch("CREATE TABLE desktop(id INTEGER PRIMARY KEY,data TEXT NOT NULL)")
            .unwrap();
        let data = serde_json::json!({"alarms":[[chrono::Local::now().timestamp()+5,"Проверка уведомлений AI Mate"]]});
        db.execute("INSERT INTO desktop VALUES(1,?)", [data.to_string()])
            .unwrap();
    }
    let session = dir.join(".ai-mate-session.json");
    let mut launch = Command::new(env!("CARGO_BIN_EXE_mate-desktop"));
    launch
        .env_remove("AI_MATE_PREVIEW")
        .env("WEBVIEW2_USER_DATA_FOLDER", dir.join("web"))
        .env("APPDATA", &dir)
        .env("AI_MATE_PROJECT", &dir);
    let mut overlay = 0;
    for mode in ["tray", "avatar", "exit"] {
        if mode != "tray" {
            let db = rusqlite::Connection::open(dir.join("AI Mate/history.sqlite3")).unwrap();
            db.execute("INSERT OR REPLACE INTO window_settings VALUES(1,?)", [mode])
                .unwrap();
        }
        let mut child = if mode == "tray" {
            Command::new(launch.get_program())
                .arg("--autostart")
                .env_remove("AI_MATE_PREVIEW")
                .env("WEBVIEW2_USER_DATA_FOLDER", dir.join("web"))
                .env("APPDATA", &dir)
                .env("AI_MATE_PROJECT", &dir)
                .spawn()
                .unwrap()
        } else {
            launch.spawn().unwrap()
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait("client and overlay", || {
                !window(child.id()).is_null() && session.exists()
            });
            let hwnd = window(child.id());
            let s: serde_json::Value =
                serde_json::from_slice(&fs::read(&session).unwrap()).unwrap();
            let pid = s["pid"].as_u64().unwrap() as u32;
            if overlay == 0 {
                overlay = pid;
            }
            assert_eq!(overlay, pid);
            wait("overlay window", || !window(pid).is_null());
            wait("only the client owns a tray icon", || {
                tray_icon(hwnd) && !tray_icon(window(pid))
            });
            std::thread::sleep(Duration::from_millis(900));
            if mode == "tray" {
                assert_eq!(
                    unsafe { IsWindowVisible(hwnd) },
                    0,
                    "login should start hidden"
                );
                wait("alarm handled while hidden", || {
                    let db =
                        rusqlite::Connection::open(dir.join("AI Mate/history.sqlite3")).unwrap();
                    let data: String = db
                        .query_row("SELECT data FROM desktop WHERE id=1", [], |row| row.get(0))
                        .unwrap();
                    serde_json::from_str::<serde_json::Value>(&data).unwrap()["alarms"]
                        == serde_json::json!([])
                });
                assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
                wait("login shows the model", || {
                    fs::read(dir.join("scene.json"))
                        .ok()
                        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                        .is_some_and(|s| {
                            s["objects"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|o| o["id"] == "avatar" && o["visible"] == true)
                        })
                });
                relaunch(&mut launch, hwnd);
                for cycle in 1..=3 {
                    unsafe {
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    }
                    wait("hidden", || unsafe { IsWindowVisible(hwnd) == 0 });
                    assert!(child.try_wait().unwrap().is_none());
                    std::thread::sleep(Duration::from_millis(650));
                    if cycle == 2 {
                        relaunch(&mut launch, hwnd);
                    } else {
                        unsafe {
                            PostMessageW(hwnd, WM_APP + 127, 1, WM_LBUTTONUP as isize);
                        }
                    }
                    wait("restored", || unsafe { IsWindowVisible(hwnd) != 0 });
                    std::thread::sleep(Duration::from_millis(800));
                    assert!(painted(hwnd), "blank after restore {cycle}");
                }
                unsafe {
                    PostMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
                }
                wait("minimized", || unsafe { IsIconic(hwnd) != 0 });
                relaunch(&mut launch, hwnd);
                relaunch(&mut launch, hwnd);
                assert_eq!(window(child.id()), hwnd);
            } else {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                wait("client exit", || child.try_wait().unwrap().is_some());
                if mode == "avatar" {
                    wait("standalone overlay tray icon", || tray_icon(window(pid)));
                }
            }
            if mode == "exit" {
                wait("overlay exit", || {
                    window(pid).is_null() && !session.exists()
                });
            } else {
                assert!(!window(pid).is_null());
            }
            println!("{mode} passed");
        }));
        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        if let Err(panic) = result {
            if overlay != 0 && !window(overlay).is_null() {
                unsafe {
                    PostMessageW(window(overlay), WM_CLOSE, 0, 0);
                }
            }
            std::panic::resume_unwind(panic);
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    fs::remove_dir_all(dir).unwrap();
}
