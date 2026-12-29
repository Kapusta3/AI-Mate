//! Use only the user's library in the installed Windows player. No account
//! credentials, external audio URLs, global keystrokes or screen coordinates.
use super::*;
use ::windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use ::windows::Win32::{Foundation::HWND, System::Com::*, UI::Accessibility::*};
use std::thread::sleep;
const FAMILY: &str = "A025C540.Yandex.Music_vfvw9svesycw6";
const LOGIN:&str="Войдите в Яндекс Музыку для Windows и добавьте треки в «Моя музыка». Воспроизведение не начато.";
fn player_process(pid: i32) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    #[link(name = "kernel32")]
    extern "system" {
        fn GetPackageFamilyName(
            handle: *mut std::ffi::c_void,
            len: *mut u32,
            name: *mut u16,
        ) -> i32;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
        if process.is_null() {
            return false;
        }
        let mut size = 256;
        let mut b = [0u16; 256];
        let result = GetPackageFamilyName(process, &mut size, b.as_mut_ptr());
        CloseHandle(process);
        result == 0
            && size > 0
            && String::from_utf16_lossy(&b[..size as usize - 1]).eq_ignore_ascii_case(FAMILY)
    }
}
fn normalize(q: &str) -> String {
    q.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
fn matches_track(label: &str, query: &str) -> bool {
    let l = normalize(label);
    let q = normalize(query);
    !l.is_empty()
        && (q == "any"
            || q == "list"
            || (!q.is_empty()
                && q.split_whitespace()
                    .all(|word| l.split_whitespace().any(|token| token == word))))
}
unsafe fn elements(
    u: &IUIAutomation,
    root: &IUIAutomationElement,
) -> ::windows::core::Result<Vec<IUIAutomationElement>> {
    let all = root.FindAll(TreeScope_Descendants, &u.CreateTrueCondition()?)?;
    Ok((0..all.Length()?.min(1600))
        .filter_map(|i| all.GetElement(i).ok())
        .collect())
}
unsafe fn press(el: &IUIAutomationElement) -> bool {
    if !el.CurrentProcessId().is_ok_and(player_process) {
        return false;
    }
    if let Ok(invoke) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
        return invoke.Invoke().is_ok();
    }
    false
}
unsafe fn name(el: &IUIAutomationElement) -> String {
    el.CurrentName().map(|n| n.to_string()).unwrap_or_default()
}
unsafe fn library(
    u: &IUIAutomation,
    root: &IUIAutomationElement,
    query: &str,
    play: bool,
) -> Result<String> {
    let nodes = elements(u, root).map_err(err)?;
    if nodes
        .iter()
        .any(|e| name(e) == "Авторизоваться" && e.CurrentProcessId().is_ok_and(player_process))
    {
        return Err(LOGIN.into());
    }
    let tab = nodes
        .iter()
        .find(|e| name(e) == "Треки" && e.CurrentProcessId().is_ok_and(player_process))
        .ok_or("Откройте «Моя музыка → Треки» в приложении Яндекс Музыка")?;
    if !press(tab) {
        tab.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            .and_then(|p| p.Select())
            .map_err(|_| "Плеер не разрешил открыть коллекцию")?;
    }
    for _ in 0..8 {
        sleep(Duration::from_millis(350));
        let mut matches = vec![];
        let nodes = elements(u, root).map_err(err)?;
        if nodes.iter().any(|e| name(e) == "Авторизоваться") {
            return Err(LOGIN.into());
        }
        for row in nodes
            .iter()
            .filter(|e| e.CurrentControlType().ok() == Some(UIA_ListItemControlTypeId))
        {
            if !row.CurrentProcessId().is_ok_and(player_process) {
                continue;
            }
            let children = elements(u, row).map_err(err)?;
            let texts = children
                .iter()
                .filter(|c| c.CurrentControlType().ok() == Some(UIA_TextControlTypeId))
                .map(|c| name(c))
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>();
            let label = if texts.is_empty() {
                name(row)
            } else {
                texts.join(" · ")
            };
            let button = children.iter().find(|c| {
                c.CurrentControlType().ok() == Some(UIA_ButtonControlTypeId)
                    && matches!(
                        name(c).as_str(),
                        "Слушать" | "Воспроизвести" | "Играть" | "Play"
                    )
            });
            // Exclude navigation items and album/playlist tiles.
            if button.is_none()
                && !texts
                    .iter()
                    .any(|v| v.contains(':') && v.chars().all(|c| c.is_ascii_digit() || c == ':'))
            {
                continue;
            }
            if !matches_track(&label, query) {
                continue;
            }
            if !play {
                matches.push(label);
                if matches.len() == 50 {
                    break;
                }
                continue;
            }
            if !press(button.unwrap_or(row)) {
                return Err("Плеер не предоставил кнопку запуска этого трека".into());
            }
            return confirm(&label);
        }
        if !matches.is_empty() {
            return Ok(json!(matches).to_string());
        }
    }
    Err("В видимой части коллекции Яндекс Музыки подходящий трек не найден. Проверьте раздел «Моя музыка → Треки».".into())
}
fn confirm(label: &str) -> Result<String> {
    for _ in 0..12 {
        sleep(Duration::from_millis(300));
        let sessions = Manager::RequestAsync()
            .and_then(|r| r.get())
            .and_then(|m| m.GetSessions())
            .map_err(err)?;
        for s in sessions {
            if !s
                .SourceAppUserModelId()
                .is_ok_and(|id| id.to_string().starts_with(FAMILY))
                || s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).ok()
                    != Some(Status::Playing)
            {
                continue;
            }
            let p = s
                .TryGetMediaPropertiesAsync()
                .and_then(|r| r.get())
                .map_err(err)?;
            let title = p.Title().map_err(err)?.to_string();
            let artist = p.Artist().map_err(err)?.to_string();
            if !title.is_empty()
                && matches_track(label, &title)
                && (artist.is_empty() || matches_track(label, &artist))
            {
                return Ok(format!("Сейчас играет {artist} — {title}"));
            }
        }
    }
    Err("Яндекс Музыка не подтвердила воспроизведение выбранного трека".into())
}
pub fn run(action: &str, arg: &str, g: &General) -> Result<String> {
    if arg.len() > 260 {
        return Err("Слишком длинное название".into());
    }
    general::open(g, &format!("shell:AppsFolder\\{FAMILY}!App"))?;
    system::com(|| unsafe {
        let u: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        for _ in 0..24 {
            sleep(Duration::from_millis(250));
            for (w, title) in system::windows_list() {
                if !title
                    .replace('.', " ")
                    .to_lowercase()
                    .contains("яндекс музыка")
                {
                    continue;
                }
                let Ok(root) = u.ElementFromHandle(HWND(w as isize)) else {
                    continue;
                };
                let Ok(nodes) = elements(&u, &root) else {
                    continue;
                };
                if !nodes.iter().any(|e| {
                    matches!(name(e).as_str(), "Авторизоваться" | "Треки")
                        && e.CurrentProcessId().is_ok_and(player_process)
                }) {
                    continue;
                }
                return Ok(library(&u, &root, arg, action == "play_music"));
            }
        }
        Ok(Err("Не удалось подключиться к окну Яндекс Музыки для Windows. Откройте приложение и войдите в аккаунт.".into()))
    })?
}
#[test]
fn match_artist_without_substituting_a_different_song() {
    assert!(matches_track("Север — Звёзды · 2:00", "звезды север"));
    assert!(!matches_track("Север — Звёзды", "звезда"));
    assert!(!matches_track("Трек", "!"));
}
#[test]
#[ignore = "opens the local Yandex Music app and checks library access only"]
fn check_player() {
    match run("music_library", "list", &General::default()) {
        Ok(_) => println!("Library available"),
        Err(s) => {
            println!("{s}");
            assert_eq!(s, LOGIN)
        }
    }
}
