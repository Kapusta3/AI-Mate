use eframe::egui;
use std::{
    cell::Cell,
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{DataExchange::*, Memory::*},
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const FILE_DROP_FORMAT: u32 = ::windows::Win32::System::Ole::CF_HDROP.0 as u32;

thread_local! {
    static FILE_PASTE_WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
}

// egui-winit consumes Ctrl+V even when the clipboard has files instead of text.
unsafe extern "system" fn file_clipboard_keys(
    window: HWND, message: u32, key: WPARAM, flags: LPARAM, id: usize, _: usize,
) -> LRESULT {
    unsafe {
        if message == WM_KEYDOWN && key == b'V' as usize && flags & (1 << 30) == 0
            && GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(VK_MENU as i32) >= 0
        {
            FILE_PASTE_WINDOW.set(window);
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(file_clipboard_keys), id);
        }
        DefSubclassProc(window, message, key, flags)
    }
}

pub fn file_paste_requested(editor_focused: bool) -> bool {
    let active = unsafe { GetActiveWindow() };
    let requested = FILE_PASTE_WINDOW.replace(null_mut());
    if editor_focused && !active.is_null() {
        unsafe { SetWindowSubclass(active, Some(file_clipboard_keys), 0, 0) };
        requested == active
    } else {
        false
    }
}

fn file_drop_data(paths: &[PathBuf]) -> std::io::Result<HGLOBAL> {
    let mut names = Vec::new();
    for path in paths {
        names.extend(shell_path(path).encode_wide().chain([0]));
    }
    names.push(0);
    let offset = size_of::<DROPFILES>();
    unsafe {
        let data = GlobalAlloc(GMEM_MOVEABLE, offset + size_of_val(names.as_slice()));
        if data.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let pointer = GlobalLock(data);
        if pointer.is_null() {
            let error = std::io::Error::last_os_error();
            GlobalFree(data);
            return Err(error);
        }
        pointer.cast::<DROPFILES>().write(DROPFILES {
            pFiles: offset as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        });
        std::ptr::copy_nonoverlapping(names.as_ptr(), pointer.byte_add(offset).cast(), names.len());
        GlobalUnlock(data);
        Ok(data)
    }
}

fn drop_paths(data: HDROP) -> Vec<PathBuf> {
    unsafe {
        let count = DragQueryFileW(data, u32::MAX, null_mut(), 0);
        (0..count).filter_map(|index| {
            let len = DragQueryFileW(data, index, null_mut(), 0);
            let mut path = vec![0; len as usize + 1];
            let copied = DragQueryFileW(data, index, path.as_mut_ptr(), len + 1);
            (copied != 0).then(|| PathBuf::from(OsString::from_wide(&path[..copied as usize])))
        }).collect()
    }
}

pub fn copy_file_paths(paths: &[PathBuf]) -> std::io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let data = file_drop_data(paths)?;
    unsafe {
        let result = if OpenClipboard(GetActiveWindow()) == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            let stored = EmptyClipboard() != 0 && !SetClipboardData(FILE_DROP_FORMAT, data).is_null();
            let result = if stored { Ok(()) } else { Err(std::io::Error::last_os_error()) };
            CloseClipboard();
            result
        };
        if result.is_err() {
            GlobalFree(data);
        }
        result
    }
}

pub fn clipboard_file_paths() -> std::io::Result<Vec<PathBuf>> {
    unsafe {
        if IsClipboardFormatAvailable(FILE_DROP_FORMAT) == 0 {
            return Ok(Vec::new());
        }
        if OpenClipboard(GetActiveWindow()) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let data = GetClipboardData(FILE_DROP_FORMAT);
        let result = if data.is_null() { Err(std::io::Error::last_os_error()) } else { Ok(drop_paths(data)) };
        CloseClipboard();
        result
    }
}

#[cfg(test)]
#[test]
fn clipboard_file_list_round_trips_multiple_unicode_paths() -> std::io::Result<()> {
    let paths = vec![PathBuf::from(r"C:\Папка\файл 1.txt"), PathBuf::from(r"C:\Папка\файл 2.obj")];
    let data = file_drop_data(&paths)?;
    let actual = drop_paths(data);
    unsafe { GlobalFree(data) };
    assert_eq!(actual, paths);
    Ok(())
}
fn wide(v: &str) -> Vec<u16> {
    v.encode_utf16().chain([0]).collect()
}
pub fn cursor() -> POINT {
    unsafe {
        let mut p = zeroed();
        GetCursorPos(&mut p);
        p
    }
}
pub fn bounds(hwnd: isize) -> RECT {
    unsafe {
        let mut r = zeroed();
        GetWindowRect(hwnd as HWND, &mut r);
        r
    }
}
pub fn move_to(hwnd: isize, x: i32, y: i32) {
    unsafe {
        SetWindowPos(
            hwnd as HWND,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
pub fn set_topmost(hwnd: isize, topmost: bool) {
    unsafe {
        SetWindowPos(
            hwnd as HWND,
            if topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
pub fn down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 }
}
pub fn foreground() -> isize {
    unsafe { GetForegroundWindow() as isize }
}
pub fn owns_cursor(hwnd: isize, p: POINT) -> bool {
    unsafe { WindowFromPoint(p) == hwnd as HWND }
}
pub fn capture_pointer(hwnd: isize) {
    unsafe {
        SetCapture(hwnd as HWND);
    }
}
pub fn release_pointer(hwnd: isize) {
    unsafe {
        if GetCapture() == hwnd as HWND {
            ReleaseCapture();
        }
    }
}
pub fn passthrough(hwnd: isize, pass: bool) {
    unsafe {
        let h = hwnd as HWND;
        let bits = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let next = if pass {
            bits | WS_EX_TRANSPARENT | WS_EX_LAYERED
        } else {
            bits & !WS_EX_TRANSPARENT
        };
        if bits != next {
            SetWindowLongW(h, GWL_EXSTYLE, next as i32);
        }
    }
}
#[derive(Clone, Copy)]
pub struct Surface {
    pub taskbar: bool,
    pub id: isize,
    pub rect: RECT,
    pub edge: i32,
}
pub fn surface_geometry(id: isize) -> Option<(RECT, i32)> {
    unsafe {
        let hwnd = id as HWND;
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        let mut rect = zeroed::<RECT>();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        ) < 0
            && GetWindowRect(hwnd, &mut rect) == 0
        {
            return None;
        }
        let edge = if IsZoomed(hwnd) != 0 {
            rect.bottom
        } else {
            rect.top
        };
        (rect.right - rect.left > 6 && rect.bottom - rect.top > 6).then_some((rect, edge))
    }
}
struct Query {
    own: isize,
    list: Vec<Surface>,
}
unsafe extern "system" fn collect(hwnd: HWND, ptr: LPARAM) -> BOOL {
    unsafe {
        let q = &mut *(ptr as *mut Query);
        if hwnd as isize == q.own || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut name = [0u16; 80];
        let n = GetClassNameW(hwnd, name.as_mut_ptr(), 80);
        let class = String::from_utf16_lossy(&name[..n.max(0) as usize]);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow"
        ) {
            return 1;
        }
        let taskbar = class.contains("TrayWnd");
        if !taskbar && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
            return 1;
        }
        if let Some((rect, edge)) = surface_geometry(hwnd as isize) {
            q.list.push(Surface {
                taskbar,
                id: hwnd as isize,
                rect,
                edge,
            });
        }
        1
    }
}
pub fn surfaces(own: isize) -> Vec<Surface> {
    let mut q = Query { own, list: vec![] };
    unsafe {
        EnumWindows(Some(collect), (&mut q as *mut Query) as isize);
    }
    q.list
}
pub fn move_file(source: &std::path::Path, dest: &std::path::Path) -> anyhow::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let src: Vec<u16> = source.as_os_str().encode_wide().chain([0]).collect();
    let dst: Vec<u16> = dest.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(src.as_ptr(), dst.as_ptr()) }
        == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
pub fn open_file(path: &std::path::Path, choose: bool) {
    unsafe {
        let verb = wide(if choose { "openas" } else { "open" });
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            wide(&path.to_string_lossy()).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}
pub fn thumbnail(path: &std::path::Path) -> Option<image::RgbaImage> {
    use ::windows::{
        Win32::{
            Foundation::SIZE,
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            UI::Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
            },
        },
        core::HSTRING,
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let frame = (|| {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
            let handle = factory
                .GetImage(SIZE { cx: 512, cy: 384 }, SIIGBF_THUMBNAILONLY)
                .ok()?
                .0;
            let image = (|| {
                let mut bitmap: BITMAP = zeroed();
                if GetObjectW(
                    handle,
                    size_of::<BITMAP>() as i32,
                    (&mut bitmap as *mut BITMAP).cast(),
                ) == 0
                {
                    return None;
                }
                let (w, h) = (bitmap.bmWidth, bitmap.bmHeight.abs());
                if w <= 0 || h <= 0 || w > 2048 || h > 2048 {
                    return None;
                }
                let mut info: BITMAPINFO = zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = w;
                info.bmiHeader.biHeight = -h;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                let mut pixels = vec![0u8; w as usize * h as usize * 4];
                let dc = GetDC(null_mut());
                let rows = GetDIBits(
                    dc,
                    handle,
                    0,
                    h as u32,
                    pixels.as_mut_ptr().cast(),
                    &mut info,
                    DIB_RGB_COLORS,
                );
                ReleaseDC(null_mut(), dc);
                if rows == 0 {
                    return None;
                }
                let opaque = pixels.chunks_exact(4).all(|p| p[3] == 0);
                for p in pixels.chunks_exact_mut(4) {
                    p.swap(0, 2);
                    if opaque {
                        p[3] = 255;
                    } else if p[3] > 0 {
                        let alpha = u16::from(p[3]);
                        for channel in &mut p[..3] {
                            *channel = (u16::from(*channel) * 255 / alpha).min(255) as u8;
                        }
                    }
                }
                image::RgbaImage::from_raw(w as u32, h as u32, pixels)
            })();
            DeleteObject(handle);
            image
        })();
        CoUninitialize();
        frame
    }
}
fn shell_path(path: &Path) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    use std::borrow::Cow;
    match path.to_str() {
        Some(path) if path.starts_with(r"\\?\UNC\") => Cow::Owned(format!("\\\\{}", &path[8..]).into()),
        Some(path) if path.starts_with(r"\\?\") && path.as_bytes().get(5) == Some(&b':') => Cow::Borrowed(std::ffi::OsStr::new(&path[4..])),
        _ => Cow::Borrowed(path.as_os_str()),
    }
}

pub(crate) fn shell_file_item(path: &Path) -> ::windows::core::Result<::windows::Win32::UI::Shell::IShellItem> {
    use ::windows::{Win32::UI::Shell::SHCreateItemFromParsingName, core::HSTRING};
    let path = shell_path(path);
    let name = HSTRING::from(&*path);
    unsafe { SHCreateItemFromParsingName(&name, None) }
}

pub(crate) fn shell_file_data(path: &std::path::Path) -> ::windows::core::Result<::windows::Win32::System::Com::IDataObject> {
    use ::windows::Win32::UI::Shell::BHID_DataObject;
    unsafe { shell_file_item(path)?.BindToHandler(None, &BHID_DataObject) }
}

pub fn recycle_files(paths: &[PathBuf]) -> anyhow::Result<()> {
    use ::windows::Win32::{
        Foundation::HWND,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Ole::{OleInitialize, OleUninitialize},
        },
        UI::Shell::{
            FOF_NO_CONNECTED_ELEMENTS, FOF_WANTNUKEWARNING, FOFX_ADDUNDORECORD,
            FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
        },
    };
    unsafe {
        OleInitialize(None)?;
        let result = (|| -> anyhow::Result<()> {
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            operation.SetOwnerWindow(HWND(GetActiveWindow()))?;
            operation.SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOFX_ADDUNDORECORD
                    | FOF_WANTNUKEWARNING
                    | FOF_NO_CONNECTED_ELEMENTS,
            )?;
            for path in paths {
                operation.DeleteItem(&shell_file_item(path)?, None)?;
            }
            let result = operation.PerformOperations();
            let aborted = operation.GetAnyOperationsAborted();
            result?;
            anyhow::ensure!(!aborted?.as_bool(), "Удаление было прервано");
            Ok(())
        })();
        OleUninitialize();
        result
    }
}

pub fn export_drag(path: &std::path::Path, move_file: bool) -> anyhow::Result<()> {
    use ::windows::{
        Win32::{
            System::Ole::*,
            UI::Shell::SHDoDragDrop,
        },
    };
    unsafe {
        OleInitialize(None)?;
        let captured = GetCapture();
        ReleaseCapture();
        let result = (|| -> ::windows::core::Result<()> {
            let data = shell_file_data(path)?;
            let effect = if move_file { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
            SHDoDragDrop(None, &data, None, effect)?;
            Ok(())
        })();
        if !captured.is_null() {
            PostMessageW(captured, WM_LBUTTONUP, 0, 0);
        }
        OleUninitialize();
        result?;
    }
    Ok(())
}
pub fn floor(p: POINT) -> i32 {
    unsafe {
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut info) == 0 {
            return p.y;
        }
        info.rcWork.bottom
    }
}
pub enum Action {
    Command(u32),
    Mod(String),
}
pub enum PointerButton {
    Press(POINT),
    Release(POINT),
}

struct Hook {
    tray_lock: Option<std::fs::File>,
    tray_visible: Cell<bool>,
    tx: Sender<Action>,
    clicks: Sender<PointerButton>,
    ctx: egui::Context,
    icon: Option<HICON>,
    taskbar_created: u32,
    tray_state: Arc<Mutex<crate::plugins::TrayState>>,
}
const TRAY: u32 = WM_APP + 47;
const TRAY_TIMER: usize = 0x414d;

pub fn open_tray(hwnd: isize) {
    unsafe { PostMessageW(hwnd as HWND, TRAY, 1, WM_RBUTTONUP as isize); }
}

impl Hook {
    fn sync_tray(&self, hwnd: HWND) {
        // The client keeps a shared lock only while its tray icon is available.
        // Windows releases it even when the client crashes.
        let managed = self.tray_lock.as_ref().is_some_and(|file| match file.try_lock() {
            Ok(()) => { let _ = file.unlock(); false }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(_) => false,
        });
        if self.tray_visible.get() == managed {
            let op = if managed { NIM_DELETE } else { NIM_ADD };
            let ok = unsafe { Shell_NotifyIconW(op, &icon(hwnd, self.icon)) != 0 };
            self.tray_visible.set(!managed && ok);
        }
    }
}
fn tray_icon() -> Option<HICON> {
    let image = image::load_from_memory(include_bytes!("../assets/tray.png"))
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    let mut color = image.into_raw();
    for pixel in color.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        for i in 0..3 {
            pixel[i] = (u16::from(pixel[i]) * u16::from(pixel[3]) / 255) as u8;
        }
    }
    unsafe {
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(color.as_ptr(), bits.cast(), color.len());
        let mask = CreateBitmap(width as i32, height as i32, 1, 1, null());
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: bitmap,
        });
        DeleteObject(bitmap);
        DeleteObject(mask);
        (!icon.is_null()).then_some(icon)
    }
}
unsafe fn icon(h: HWND, handle: Option<HICON>) -> NOTIFYICONDATAW {
    unsafe {
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = h;
        n.uID = 1;
        n.uFlags = NIF_MESSAGE | NIF_TIP | NIF_ICON;
        n.uCallbackMessage = TRAY;
        n.hIcon = handle.unwrap_or_else(|| LoadIconW(null_mut(), IDI_APPLICATION));
        for (i, c) in "AI Mate".encode_utf16().enumerate() {
            n.szTip[i] = c;
        }
        n
    }
}
const TRAY_ACTION: u32 = WM_APP + 48;
const TRAY_BACKGROUND: u32 = 0x001e1e1e;

#[derive(Clone, Copy)]
enum TrayPage {
    Main,
    Extensions,
    Mods,
    Controls,
}

#[derive(Clone, Copy)]
enum TrayEntry {
    Heading(&'static str),
    Divider,
    Mod(usize),
    Command(u32, &'static str, &'static str),
    Submenu(&'static str, TrayPage),
    Back(TrayPage),
}

impl TrayEntry {
    fn height(self) -> i32 {
        match self {
            Self::Divider => 8,
            _ => 28,
        }
    }

    fn selectable(self) -> bool {
        !matches!(self, Self::Heading(_) | Self::Divider)
    }
}

struct TrayPopup {
    owner: HWND,
    page: TrayPage,
    visible: bool,
    state: crate::plugins::TrayState,
    tx: Sender<Action>,
    dpi: i32,
    font: HFONT,
    anchor: POINT,
    work_area: RECT,
    selected: Option<usize>,
}

impl TrayPopup {
    fn entries(&self) -> Vec<TrayEntry> {
        use TrayEntry::*;
        use TrayPage::*;
        match self.page {
            Main => vec![
                Heading("AI Mate"),
                Command(1, "Редактор сцены", "Ctrl+Alt+S"),
                Command(
                    6,
                    if self.visible {
                        "Скрыть персонажа"
                    } else {
                        "Показать персонажа"
                    },
                    "",
                ),
                Divider,
                Submenu("Расширения", Extensions),
                Submenu("Управление", Controls),
                Divider,
                Command(5, "Выход", ""),
            ],
            Extensions => vec![
                Back(Main),
                Divider,
                Command(7, "Эффект PS1", ""),
                Command(9, "Эффект VHS", ""),
                Submenu("Моды", Mods),
            ],
            Controls => vec![
                Back(Main),
                Divider,
                Command(2, "Перемещение и размер", "Ctrl+Alt+E"),
                Command(3, "Следующая анимация", "Ctrl+Alt+→"),
                Command(4, "Перезагрузить", "Ctrl+Alt+R"),
                Divider,
                Command(8, "Автозапуск Windows", ""),
            ],
            Mods => [Back(Extensions), Divider]
                .into_iter()
                .chain((0..self.state.mods.len()).map(Mod))
                .collect(),
        }
    }

    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    fn row_at(&self, y: i32) -> Option<usize> {
        let mut top = self.px(8);
        self.entries().iter().position(|row| {
            let bottom = top + self.px(row.height());
            let hit = row.selectable() && (top..bottom).contains(&y);
            top = bottom;
            hit
        })
    }

    unsafe fn place(&self, hwnd: HWND) {
        unsafe {
            let width = self.px(if matches!(self.page, TrayPage::Controls) {
                310
            } else {
                280
            });
            let height = self.px(16)
                + self
                    .entries()
                    .iter()
                    .map(|row| self.px(row.height()))
                    .sum::<i32>();
            let bounds = self.work_area;
            let x = self
                .anchor
                .x
                .clamp(bounds.left, (bounds.right - width).max(bounds.left));
            let y = if self.anchor.y + height <= bounds.bottom {
                self.anchor.y
            } else {
                self.anchor.y - height
            };
            let y = y.clamp(bounds.top, (bounds.bottom - height).max(bounds.top));
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, self.px(9), self.px(9));
            if !region.is_null() && SetWindowRgn(hwnd, region, 0) == 0 {
                DeleteObject(region);
            }
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
            InvalidateRect(hwnd, null(), 0);
        }
    }

    unsafe fn activate(&mut self, hwnd: HWND, entry: TrayEntry) {
        unsafe {
            match entry {
                TrayEntry::Mod(i) => {
                    let _ = self.tx.send(Action::Mod(self.state.mods[i].0.clone()));
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                TrayEntry::Command(id, ..) => {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    PostMessageW(self.owner, TRAY_ACTION, id as usize, 0);
                }
                TrayEntry::Submenu(_, page) | TrayEntry::Back(page) => {
                    self.page = page;
                    self.selected = None;
                    self.place(hwnd);
                }
                _ => {}
            }
        }
    }

    unsafe fn paint(&self, hwnd: HWND) {
        unsafe {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut paint);
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let fill = |area: &RECT, color| {
                let brush = CreateSolidBrush(color);
                FillRect(dc, area, brush);
                DeleteObject(brush);
            };
            fill(&client, TRAY_BACKGROUND);
            let old = SelectObject(dc, self.font);
            SetBkMode(dc, TRANSPARENT as i32);
            let mut top = self.px(8);
            for (index, row) in self.entries().into_iter().enumerate() {
                let bottom = top + self.px(row.height());
                let rect = RECT {
                    top,
                    bottom,
                    ..client
                };
                top = bottom;
                if matches!(row, TrayEntry::Divider) {
                    let y = (rect.top + rect.bottom) / 2;
                    fill(
                        &RECT {
                            top: y,
                            bottom: y + 1,
                            ..rect
                        },
                        0x00555555,
                    );
                    continue;
                }
                if self.selected == Some(index) {
                    fill(&rect, 0x00343434);
                }
                let (label, detail, chevron, checked) = match row {
                    TrayEntry::Heading(label) => (label, "", false, false),
                    TrayEntry::Mod(i) => (
                        self.state.mods[i].1.as_str(),
                        "",
                        false,
                        self.state.mods[i].2,
                    ),
                    TrayEntry::Command(id, label, detail) => {
                        (label, detail, false, self.state.effects & (1 << id) != 0)
                    }
                    TrayEntry::Submenu(label, _) => (label, "", true, false),
                    TrayEntry::Back(_) => ("‹  Назад", "", false, false),
                    TrayEntry::Divider => unreachable!(),
                };
                let draw = |text: &str, mut area: RECT, color, flags| {
                    SetTextColor(dc, color);
                    DrawTextW(
                        dc,
                        wide(text).as_ptr(),
                        -1,
                        &mut area,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | flags,
                    );
                };
                let left = self.px(20);
                let right = rect.right - self.px(20);
                draw(
                    label,
                    RECT {
                        left,
                        right,
                        ..rect
                    },
                    if matches!(row, TrayEntry::Heading(_)) {
                        0x00b8a89b
                    } else {
                        0x00f2f2f2
                    },
                    0,
                );
                draw(detail, RECT { right, ..rect }, 0x00bdbdbd, DT_RIGHT);
                if checked {
                    draw(
                        "✓",
                        RECT {
                            left: self.px(4),
                            ..rect
                        },
                        0x00bdbdbd,
                        0,
                    );
                }
                if chevron {
                    let x = right - self.px(5);
                    let y = (rect.top + rect.bottom) / 2;
                    let delta = self.px(3);
                    let pen = CreatePen(PS_SOLID, self.px(1), 0x00bdbdbd);
                    let old_pen = SelectObject(dc, pen);
                    MoveToEx(dc, x, y - delta, null_mut());
                    LineTo(dc, x + delta, y);
                    LineTo(dc, x, y + delta);
                    SelectObject(dc, old_pen);
                    DeleteObject(pen);
                }
            }
            SelectObject(dc, old);
            EndPaint(hwnd, &paint);
        }
    }
}

unsafe extern "system" fn tray_popup_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        let popup = &mut *(data as *mut TrayPopup);
        match msg {
            WM_PAINT => popup.paint(hwnd),
            WM_ERASEBKGND => return 1,
            WM_NCHITTEST => return HTCLIENT as LRESULT,
            WM_ACTIVATE if w as u16 == WA_INACTIVE as u16 => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            WM_MOUSEMOVE => {
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tracking);
                let selected = popup.row_at(i32::from((l >> 16) as i16));
                if selected != popup.selected {
                    popup.selected = selected;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_MOUSELEAVE => {
                popup.selected = None;
                InvalidateRect(hwnd, null(), 0);
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                if let Some(selected) = popup.row_at(i32::from((l >> 16) as i16)) {
                    popup.activate(hwnd, popup.entries()[selected]);
                }
            }
            WM_KEYDOWN => {
                let entries = popup.entries();
                match w as u16 {
                    VK_ESCAPE => {
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    }
                    VK_DOWN | VK_UP => {
                        let count = entries.len();
                        let forward = w as u16 == VK_DOWN;
                        let start = popup
                            .selected
                            .unwrap_or(if forward { count - 1 } else { 0 });
                        popup.selected = (1..=count)
                            .map(|offset| {
                                (start + if forward { offset } else { count - offset }) % count
                            })
                            .find(|&index| entries[index].selectable());
                        InvalidateRect(hwnd, null(), 0);
                    }
                    VK_RETURN | VK_RIGHT => {
                        if let Some(entry) = popup.selected.map(|index| entries[index])
                            && (w as u16 == VK_RETURN || matches!(entry, TrayEntry::Submenu(..)))
                        {
                            popup.activate(hwnd, entry);
                        }
                    }
                    VK_LEFT => {
                        if let TrayEntry::Back(page) = entries[0] {
                            popup.activate(hwnd, TrayEntry::Back(page));
                        }
                    }
                    _ => {}
                }
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(tray_popup_proc), id);
                DeleteObject(popup.font);
                drop(Box::from_raw(data as *mut TrayPopup));
                return DefSubclassProc(hwnd, msg, w, l);
            }
            _ => return DefSubclassProc(hwnd, msg, w, l),
        }
        0
    }
}

unsafe fn show_tray_popup(owner: HWND, state: crate::plugins::TrayState, tx: Sender<Action>) {
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
        let anchor = cursor();
        let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let (mut dpi, mut vertical) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical);
        let mut face = [0; 32];
        face[..8].copy_from_slice(&wide("Segoe UI")[..8]);
        let font = CreateFontIndirectW(&LOGFONTW {
            lfHeight: -(13 * dpi as i32 / 96),
            lfWeight: FW_NORMAL as i32,
            lfQuality: CLEARTYPE_QUALITY,
            lfFaceName: face,
            ..zeroed()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            wide("STATIC").as_ptr(),
            wide("AI Mate · Меню").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            owner,
            null_mut(),
            null_mut(),
            null(),
        );
        if hwnd.is_null() {
            DeleteObject(font);
            return;
        }
        let popup = Box::into_raw(Box::new(TrayPopup {
            owner,
            page: TrayPage::Main,
            visible: IsWindowVisible(owner) != 0,
            state,
            tx,
            dpi: dpi as i32,
            font,
            anchor,
            work_area: info.rcWork,
            selected: None,
        }));
        if SetWindowSubclass(hwnd, Some(tray_popup_proc), 882, popup as usize) == 0 {
            drop(Box::from_raw(popup));
            DeleteObject(font);
            DestroyWindow(hwnd);
            return;
        }
        (*popup).place(hwnd);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }
}
unsafe extern "system" fn proc(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        let hook = &*(data as *const Hook);
        let mut action = 0;
        match msg {
            TRAY_ACTION => action = w as u32,
            WM_HOTKEY => action = w as u32,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP => {
                // Use the coordinates carried by this message. GetMessagePos can
                // already refer to the end of a fast gesture.
                let mut screen = POINT {
                    x: i32::from(l as i16),
                    y: i32::from((l >> 16) as i16),
                };
                ClientToScreen(h, &mut screen);
                let _ = hook.clicks.send(if msg == WM_LBUTTONUP {
                    PointerButton::Release(screen)
                } else {
                    PointerButton::Press(screen)
                });
                hook.ctx.request_repaint();
            }
            TRAY if l as u32 == WM_LBUTTONDBLCLK => action = 1,
            TRAY if l as u32 == WM_RBUTTONUP => {
                let state = hook.tray_state.lock().unwrap().clone();
                show_tray_popup(h, state, hook.tx.clone());
            }
            WM_TIMER if w == TRAY_TIMER => {
                hook.sync_tray(h);
                return 0;
            }
            msg if msg == hook.taskbar_created && msg != 0 => {
                hook.tray_visible.set(false);
                hook.sync_tray(h);
            }
            WM_NCDESTROY => {
                KillTimer(h, TRAY_TIMER);
                if hook.tray_visible.get() {
                    Shell_NotifyIconW(NIM_DELETE, &icon(h, hook.icon));
                }
                if let Some(icon) = hook.icon {
                    DestroyIcon(icon);
                }
                for id in 1..=5 {
                    UnregisterHotKey(h, id);
                }
                RemoveWindowSubclass(h, Some(proc), id);
                drop(Box::from_raw(data as *mut Hook));
                return DefSubclassProc(h, msg, w, l);
            }
            _ => {}
        }
        if action != 0 {
            if action == 6 {
                ShowWindow(
                    h,
                    if IsWindowVisible(h) != 0 {
                        SW_HIDE
                    } else {
                        SW_SHOWNOACTIVATE
                    },
                );
            } else {
                if IsWindowVisible(h) == 0 {
                    ShowWindow(h, SW_SHOWNOACTIVATE);
                }
                let _ = hook.tx.send(Action::Command(action));
            }
            hook.ctx.request_repaint();
            return 0;
        }
        DefSubclassProc(h, msg, w, l)
    }
}
pub fn attach(
    h: isize,
    ctx: egui::Context,
    tray_state: Arc<Mutex<crate::plugins::TrayState>>,
    project: &Path,
) -> (Receiver<Action>, Receiver<PointerButton>) {
    let (tx, rx) = channel();
    let (clicks, presses) = channel();
    unsafe {
        let hwnd = h as HWND;
        let icon_handle = tray_icon();
        let hook = Box::into_raw(Box::new(Hook {
            tray_lock: std::fs::OpenOptions::new().read(true).write(true).create(true)
                .truncate(false).open(project.join(".ai-mate-tray.lock")).ok(),
            tray_visible: Cell::new(false),
            tx,
            clicks,
            ctx,
            icon: icon_handle,
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            tray_state,
        }));
        if SetWindowSubclass(hwnd, Some(proc), 881, hook as usize) == 0 {
            drop(Box::from_raw(hook));
            if let Some(icon) = icon_handle {
                DestroyIcon(icon);
            }
            return (rx, presses);
        }
        (*hook).sync_tray(hwnd);
        SetTimer(hwnd, TRAY_TIMER, 750, None);
        for (id, key) in [(1, 0x53), (2, 0x45), (3, 0x27), (4, 0x52), (5, 0x51)] {
            RegisterHotKey(hwnd, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key);
        }
    }
    (rx, presses)
}
pub fn toggle_autostart(root: &std::path::Path) -> anyhow::Result<bool> {
    use windows_sys::Win32::System::Registry::*;
    unsafe {
        let path = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let name = wide("AI Mate Native");
        let mut key = null_mut();
        let err = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut key,
        );
        anyhow::ensure!(err == 0, "Registry {err}");
        let enabled = RegQueryValueExW(
            key,
            name.as_ptr(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0;
        let err = if enabled {
            RegDeleteValueW(key, name.as_ptr())
        } else {
            let data = wide(&format!(
                "\"{}\" --project \"{}\"",
                std::env::current_exe()?.display(),
                root.display()
            ));
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        };
        RegCloseKey(key);
        anyhow::ensure!(err == 0, "Registry {err}");
        Ok(!enabled)
    }
}
