use super::*;
#[derive(Default)]
struct Updater {
    status: String,
    install: Option<std::process::ChildStdin>,
}
static UPDATER: Mutex<Updater> = Mutex::new(Updater {
    status: String::new(),
    install: None,
});

fn update_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_owned();
    (cfg!(windows)
        && std::env::var_os("AI_MATE_PROJECT").is_none()
        && !dir.join("disable-updates").exists()
        && ["update.ps1", "version-format.ps1", "channel.json", "public.xml"]
            .iter()
            .all(|f| dir.join(f).is_file()))
    .then_some(dir)
}

fn can_check(status: &str) -> bool {
    matches!(status, "" | "CURRENT" | "ERROR")
}

#[tauri::command]
pub fn updates(input: Input, app: tauri::AppHandle) -> Result<(String, bool, String)> {
    let version = env!("CARGO_PKG_VERSION").to_string();
    let Some(dir) = update_dir() else {
        return Ok((version, false, "DISABLED".into()));
    };
    let flag =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Нет папки данных")?)
            .join("AI-Mate-auto-off");
    let mut state = UPDATER.lock().map_err(err)?;
    let auto = !flag.try_exists().map_err(err)?;
    match input.op.as_str() {
        "toggle" => {
            if auto {
                fs::write(flag, []).map_err(err)?
            } else {
                fs::remove_file(flag).map_err(err)?
            }
        }
        "install" => {
            if state.status.starts_with("READY ") && state.install.is_some() {
                state.status = "PREPARE".into();
                std::thread::spawn(move || {
                    use std::io::Write;
                    let result = avatar::prepare_update();
                    let mut state = UPDATER.lock().unwrap();
                    if state.status != "PREPARE" {
                        return;
                    }
                    match result {
                        Ok(false) => state.status = "READY EDITOR".into(),
                        Err(e) => state.status = format!("READY OVERLAY {e}"),
                        Ok(true) => {
                            if let Some(pipe) = &mut state.install {
                                if writeln!(pipe, "INSTALL").is_err() {
                                    state.status = "ERROR".into();
                                }
                            }
                        }
                    }
                });
            }
        }
        "check" | "startup" if can_check(&state.status) => {
            if input.op == "check" || (auto && std::env::var_os("AI_MATE_RESTART").is_none()) {
                state.status = "CHECK".into();
                #[cfg(windows)]
                std::thread::spawn(move || {
                    let result = run_updater(dir, app).unwrap_or("ERROR");
                    let mut state = UPDATER.lock().unwrap();
                    state.install = None;
                    state.status = result.into();
                });
            }
        }
        _ => {}
    }
    Ok((version, auto ^ (input.op == "toggle"), state.status.clone()))
}

#[cfg(windows)]
fn run_updater(dir: std::path::PathBuf, app: tauri::AppHandle) -> Option<&'static str> {
    use std::{
        io::{BufRead, BufReader},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let script = dir.join("update.ps1");
    let system = std::env::var_os("SystemRoot")?;
    let mut cmd = Command::new(
        std::path::PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(script)
    .arg(std::process::id().to_string())
    .arg(env!("CARGO_PKG_VERSION"))
    .current_dir(std::env::temp_dir())
    .creation_flags(0x08000000)
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .stdin(Stdio::piped());
    if std::env::args().nth(1).as_deref() == Some("--autostart") {
        cmd.arg("-Autostart");
    }
    let mut child = cmd.spawn().ok()?;
    let mut result = None;
    for line in BufReader::new(child.stdout.take()?)
        .lines()
        .map_while(std::result::Result::ok)
    {
        match line.as_str() {
            "INSTALL" => {
                shell::exit(&app, false);
                return Some("PREPARE");
            }
            "CURRENT" => result = Some("CURRENT"),
            _ => {
                let mut state = UPDATER.lock().ok()?;
                if line.starts_with("READY ") && state.install.is_none() {
                    state.install = child.stdin.take();
                }
                state.status = line;
            }
        }
    }
    child.wait().ok()?;
    result
}
