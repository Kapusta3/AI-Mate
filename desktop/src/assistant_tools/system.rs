use super::*;
use std::os::windows::process::CommandExt;
use windows_sys::Win32::{
    Foundation::{BOOL, HWND, LPARAM},
    UI::WindowsAndMessaging::*,
};
pub fn windows_list() -> Vec<(HWND, String)> {
    unsafe extern "system" fn add(w: HWND, p: LPARAM) -> BOOL {
        let mut b = [0u16; 512];
        if IsWindowVisible(w) != 0 {
            let n = GetWindowTextW(w, b.as_mut_ptr(), 512);
            if n > 0 {
                let v = &mut *(p as *mut Vec<(HWND, String)>);
                v.push((w, String::from_utf16_lossy(&b[..n as usize])));
            }
        }
        1
    }
    let mut list = Vec::new();
    unsafe {
        EnumWindows(Some(add), &mut list as *mut _ as isize);
    }
    list
}
fn apps() -> Result<Vec<Value>> {
    // Fixed command. No model input is passed to the interpreter.
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or("Нет Windows")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let out=std::process::Command::new(exe).creation_flags(0x08000000).args(["-NoProfile","-NonInteractive","-Command","[Console]::OutputEncoding=[Text.Encoding]::UTF8; ConvertTo-Json -Compress -InputObject @(Get-StartApps | Select-Object Name,AppID)"]).output().map_err(err)?;
    if !out.status.success() {
        return Err("Не удалось прочитать меню «Пуск»".into());
    }
    serde_json::from_slice(&out.stdout).map_err(err)
}
pub fn com<T: Send>(f: impl FnOnce() -> ::windows::core::Result<T> + Send) -> Result<T> {
    use ::windows::Win32::System::Com::*;
    std::thread::scope(|s| {
        s.spawn(move || unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).map_err(err)?;
            let result = f().map_err(err);
            CoUninitialize();
            result
        })
        .join()
        .map_err(|_| "Ошибка службы Windows")?
    })
}
pub fn run(name: &str, arg: &str, g: &General) -> Result<String> {
    let needle = arg.to_lowercase();
    match name {
        "system_stats" => {
            let mut last = None;
            feeds::metrics(&mut last);
            std::thread::sleep(Duration::from_millis(220));
            let m = feeds::metrics(&mut last);
            if m.is_null() {
                return Err("Нет данных о нагрузке".into());
            }
            Ok(format!(
                "CPU {}%, ОЗУ {}%, использовано {:.2} из {:.2} ГиБ",
                m["cpu"],
                m["ram"],
                m["used"].as_f64().unwrap_or_default(),
                m["total"].as_f64().unwrap_or_default()
            ))
        }
        "volume" => {
            let percent = arg
                .trim_end_matches('%')
                .parse::<u8>()
                .ok()
                .filter(|v| *v <= 100)
                .ok_or("Укажите 0–100")?;
            com(move || unsafe {
                use ::windows::Win32::{
                    Media::Audio::{Endpoints::IAudioEndpointVolume, *},
                    System::Com::*,
                };
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let dev = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
                let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
                vol.SetMasterVolumeLevelScalar(percent as f32 / 100., std::ptr::null())?;
                Ok(format!(
                    "Громкость Windows {:.0}%",
                    vol.GetMasterVolumeLevelScalar()? * 100.
                ))
            })
        }
        "list_windows" => Ok(json!(windows_list()
            .into_iter()
            .map(|(_, title)| title)
            .take(60)
            .collect::<Vec<_>>())
        .to_string()),
        "focus_window" => {
            let list = windows_list()
                .into_iter()
                .filter(|(_, t)| t.to_lowercase().contains(&needle))
                .collect::<Vec<_>>();
            let [(w, title)] = list.as_slice() else {
                return Err("Нужен один точный заголовок из list_windows".into());
            };
            unsafe {
                if IsIconic(*w) != 0 {
                    ShowWindow(*w, SW_RESTORE);
                }
                if SetForegroundWindow(*w) == 0 {
                    return Err("Windows не разрешила смену окна".into());
                }
            }
            Ok(title.clone())
        }
        "list_apps" => Ok(json!(apps()?
            .iter()
            .filter_map(|v| v["Name"].as_str())
            .filter(|n| n.to_lowercase().contains(&needle))
            .take(40)
            .collect::<Vec<_>>())
        .to_string()),
        "launch_app" => {
            let found = apps()?
                .into_iter()
                .filter(|v| {
                    v["Name"]
                        .as_str()
                        .is_some_and(|s| s.to_lowercase() == needle)
                })
                .collect::<Vec<_>>();
            let [app] = found.as_slice() else {
                return Err(
                    "Нужно одно точное название из list_apps. Не открывай другие программы.".into(),
                );
            };
            let id = app["AppID"]
                .as_str()
                .filter(|v| !v.is_empty() && !v.contains(['"', '\r', '\n']))
                .ok_or("Нет идентификатора программы")?;
            general::open(g, &format!("shell:AppsFolder\\{id}"))?;
            Ok(format!("Запуск «{arg}» запрошен через Windows"))
        }
        _ => Err("Неизвестная команда".into()),
    }
}
