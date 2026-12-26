#[cfg(windows)]
fn hand_off_update() -> bool {
    use std::{
        io::{BufRead, BufReader},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let script = dir.join("update.ps1");
    if !script.is_file()
        || !dir.join("channel.json").is_file()
        || dir.join("disable-updates").exists()
        || std::env::var_os("AI_MATE_PROJECT").is_some()
        || std::env::var_os("AI_MATE_RESTART").is_some()
    {
        return false;
    }
    let Some(system) = std::env::var_os("SystemRoot") else {
        return false;
    };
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
    .stdin(Stdio::null());
    if std::env::args().nth(1).as_deref() == Some("--autostart") {
        cmd.arg("-Autostart");
    }
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let mut line = String::new();
    let _ = BufReader::new(child.stdout.take().unwrap()).read_line(&mut line);
    line.trim() == "INSTALL"
}
