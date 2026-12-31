use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::{
    Foundation::*,
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    UI::{Shell::*, WindowsAndMessaging::*},
};

const CALLBACK: u32 = WM_APP + 127;
const RESTORE: u32 = WM_APP + 128;
static ACTOR: AtomicU8 = AtomicU8::new(0);

// Scope the client to a Windows session and data directory, including when
// the same profile is opened from both the installed and development builds.
fn instance_name() -> &'static [u16] {
    use std::hash::{DefaultHasher, Hash, Hasher};
    static NAME: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let mut hash = DefaultHasher::new();
        crate::connections::path().hash(&mut hash);
        format!("Local\\AI-Mate-Client-{:016x}", hash.finish())
            .encode_utf16()
            .chain([0])
            .collect()
    })
}

pub struct Instance(OwnedHandle);
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0.as_raw_handle());
        }
    }
}

pub fn acquire_or_restore(restore: bool) -> Option<Instance> {
    let name = instance_name().as_ptr();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name);
        if handle.is_null() {
            MessageBoxW(
                std::ptr::null_mut(),
                windows_sys::w!("Не удалось проверить запуск клиента"),
                windows_sys::w!("AI Mate"),
                MB_ICONERROR,
            );
            return None;
        }
        let guard = OwnedHandle::from_raw_handle(handle);
        // The first instance may still be creating its window or shutting down.
        for _ in 0..100 {
            match WaitForSingleObject(handle, 50) {
                WAIT_OBJECT_0 | WAIT_ABANDONED => return Some(Instance(guard)),
                WAIT_TIMEOUT if !restore => return None,
                WAIT_TIMEOUT => (),
                _ => break,
            }
            let mut hwnd = std::ptr::null_mut();
            loop {
                hwnd = FindWindowExW(
                    std::ptr::null_mut(),
                    hwnd,
                    std::ptr::null(),
                    windows_sys::w!("AI Mate"),
                );
                if hwnd.is_null() {
                    break;
                }
                // The VRM overlay has the same caption but no client property.
                if GetPropW(hwnd, name).is_null() {
                    continue;
                }
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                AllowSetForegroundWindow(pid);
                if PostMessageW(hwnd, RESTORE, 0, 0) != 0 {
                    return None;
                }
            }
        }
        None
    }
}

pub fn set_actor(visible: Option<bool>) {
    ACTOR.store(
        match visible {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        },
        Ordering::Relaxed,
    );
}

struct Tray {
    tx: Sender,
    id: WindowId,
    restart: u32,
    icon: NOTIFYICONDATAW,
}

pub unsafe fn attach(hwnd: HWND, tx: Sender, id: WindowId) -> Action {
    unsafe {
        let mut icon: NOTIFYICONDATAW = std::mem::zeroed();
        icon.cbSize = std::mem::size_of_val(&icon) as u32;
        icon.hWnd = hwnd;
        icon.uID = 1;
        icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        icon.uCallbackMessage = CALLBACK;
        icon.hIcon = make_icon(hwnd);
        for (dst, src) in icon.szTip.iter_mut().zip("AI Mate".encode_utf16()) {
            *dst = src
        }
        let tray = Box::new(Tray {
            tx,
            id,
            restart: RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")),
            icon,
        });
        let data = Box::into_raw(tray);
        if SetWindowSubclass(hwnd, Some(callback), 1, data as usize) == 0 {
            drop(Box::from_raw(data));
            DestroyIcon(icon.hIcon);
            return Action::TrayReady(false);
        }
        SetPropW(hwnd, instance_name().as_ptr(), hwnd);
        Action::TrayReady(Shell_NotifyIconW(NIM_ADD, &icon) != 0)
    }
}
unsafe fn make_icon(hwnd: HWND) -> HICON {
    // Tauri embeds the multi-resolution app icon as IDI_APPLICATION.
    LoadImageW(
        GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as HINSTANCE,
        IDI_APPLICATION,
        IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        LR_DEFAULTCOLOR,
    ) as HICON
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    key: usize,
    data: usize,
) -> LRESULT {
    // WebView2 opens the system menu directly for draggable regions.
    // Windows sets the high word for its own system menu (Alt+Space).
    if msg == WM_INITMENUPOPUP && l >> 16 == 0 && w as HMENU == GetSystemMenu(hwnd, 0) {
        EndMenu();
        return 0;
    }
    let ptr = data as *mut Tray;
    if msg == WM_NCDESTROY {
        RemovePropW(hwnd, instance_name().as_ptr());
        RemoveWindowSubclass(hwnd, Some(callback), key);
        let tray = Box::from_raw(ptr);
        Shell_NotifyIconW(NIM_DELETE, &tray.icon);
        DestroyIcon(tray.icon.hIcon);
    } else if msg == RESTORE {
        let _ = (*ptr).tx.unbounded_send(Action::Restore((*ptr).id));
        return 0;
    } else if msg == (*ptr).restart && msg != 0 {
        let ok = Shell_NotifyIconW(NIM_ADD, &(*ptr).icon) != 0;
        let _ = (*ptr).tx.unbounded_send(Action::TrayReady(ok));
        if !ok {
            ShowWindow(hwnd, SW_RESTORE);
        }
    } else if msg == CALLBACK && w == 1 {
        // The popup runs a nested message loop. Don't borrow the subclass data across it.
        let tx = (*ptr).tx.clone();
        let id = (*ptr).id;
        let command = match l as u32 {
            WM_LBUTTONUP | NIN_BALLOONUSERCLICK => 1,
            WM_RBUTTONUP => menu(hwnd),
            _ => 0,
        };
        let action = match command {
            1 => Action::Restore(id),
            2 => Action::Avatar(crate::avatar::Command::Toggle),
            3 => Action::ExitAll,
            4 => Action::Avatar(crate::avatar::Command::Editor),
            5 => Action::Avatar(crate::avatar::Command::OverlayMenu),
            _ => return 0,
        };
        let _ = tx.unbounded_send(action);
        return 0;
    }
    DefSubclassProc(hwnd, msg, w, l)
}

unsafe fn menu(hwnd: HWND) -> i32 {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return 0;
    }
    let actor = ACTOR.load(Ordering::Relaxed);
    AppendMenuW(menu, MF_STRING, 1, windows_sys::w!("Открыть AI Mate"));
    AppendMenuW(
        menu,
        if actor == 0 { MF_GRAYED } else { MF_STRING },
        2,
        if actor == 1 {
            windows_sys::w!("Показать персонажа")
        } else {
            windows_sys::w!("Скрыть персонажа")
        },
    );
    AppendMenuW(menu, MF_STRING, 4, windows_sys::w!("Редактор сцены"));
    AppendMenuW(menu, MF_STRING, 5, windows_sys::w!("Меню оверлея и модов"));
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, 3, windows_sys::w!("Полностью выйти"));
    let mut point: POINT = std::mem::zeroed();
    GetCursorPos(&mut point);
    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    command
}

pub unsafe fn balloon(hwnd: HWND, message: String) -> Action {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of_val(&data) as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        for (d, c) in data
            .szInfoTitle
            .iter_mut()
            .zip("AI Mate · Напоминание".encode_utf16())
        {
            *d = c
        }
        for (d, c) in data.szInfo.iter_mut().take(255).zip(message.encode_utf16()) {
            *d = c
        }
        Action::Notified(Shell_NotifyIconW(NIM_MODIFY, &data) != 0)
    }
}
