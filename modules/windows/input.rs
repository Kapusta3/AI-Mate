use super::*;
use base64::Engine;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}
pub fn screenshot() -> Result<(String, (i32, i32))> {
    let (w, h) = size();
    if w <= 0 || h <= 0 || w as i64 * h as i64 > 34000000 {
        return Err("Неподдерживаемый размер экрана".into());
    }
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let ok = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("Нет доступа к экрану".into());
        }
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let captured = if dc.is_null() || bitmap.is_null() {
            false
        } else {
            let old = SelectObject(dc, bitmap);
            let copied = BitBlt(dc, 0, 0, w, h, screen, 0, 0, SRCCOPY | CAPTUREBLT);
            SelectObject(dc, old);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            copied != 0
                && GetDIBits(
                    dc,
                    bitmap,
                    0,
                    h as u32,
                    pixels.as_mut_ptr().cast(),
                    &mut info,
                    DIB_RGB_COLORS,
                ) == h
        };
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        ReleaseDC(std::ptr::null_mut(), screen);
        captured
    };
    if !ok {
        return Err("Не удалось сделать снимок".into());
    }
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    let img = image::RgbaImage::from_raw(w as u32, h as u32, pixels).unwrap();
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 82)
        .encode_image(&rgb)
        .map_err(err)?;
    Ok((
        format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ),
        (w, h),
    ))
}

fn key(vk: u16, scan: u16) -> [INPUT; 2] {
    [0, KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags | if vk == 0 { KEYEVENTF_UNICODE } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    })
}
pub fn dictate() -> Result<()> {
    let [win, up] = key(VK_LWIN, 0);
    let [h, release] = key(b'H' as u16, 0);
    let events = [win, h, release, up];
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid != std::process::id()
            || [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
                .into_iter()
                .any(|k| GetAsyncKeyState(k as i32) < 0)
        {
            return Err("Вернитесь в чат и отпустите клавиши-модификаторы".into());
        }
        if SendInput(4, events.as_ptr(), std::mem::size_of::<INPUT>() as i32) != 4 {
            return Err("Не удалось запустить голосовой ввод Windows".into());
        }
    }
    Ok(())
}
fn mouse(flags: u32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}
pub fn control(arg: &str, screen: Option<(i32, i32)>) -> Result<String> {
    let (action, value) = arg.split_once(' ').ok_or("Укажите действие и параметр")?;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid == 0 || pid == std::process::id() {
            return Err("Для ввода переключитесь из AI Mate в нужное окно".into());
        }
        if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(|key| GetAsyncKeyState(key as i32) < 0)
        {
            return Err("Отпустите клавиши-модификаторы".into());
        }
    }
    let events: Vec<INPUT> = match action {
        "click" | "right" => {
            let (w, h) = screen
                .filter(|s| *s == size())
                .ok_or("Сначала нужен актуальный снимок")?;
            let (x, y) = value.split_once(' ').ok_or("Нужны координаты X Y")?;
            let x = x.parse::<i32>().map_err(err)?;
            let y = y.parse::<i32>().map_err(err)?;
            if !(0..w).contains(&x) || !(0..h).contains(&y) {
                return Err("Точка вне экрана".into());
            }
            if unsafe { SetCursorPos(x, y) } == 0 {
                return Err("Не удалось переместить мышь".into());
            }
            if action == "click" {
                vec![mouse(MOUSEEVENTF_LEFTDOWN, 0), mouse(MOUSEEVENTF_LEFTUP, 0)]
            } else {
                vec![
                    mouse(MOUSEEVENTF_RIGHTDOWN, 0),
                    mouse(MOUSEEVENTF_RIGHTUP, 0),
                ]
            }
        }
        "scroll" => vec![mouse(
            MOUSEEVENTF_WHEEL,
            value
                .parse::<i32>()
                .ok()
                .filter(|v| (-10..=10).contains(v))
                .ok_or("Прокрутка от −10 до 10")?
                * 120,
        )],
        "type" if value.len() <= 1024 => value.encode_utf16().flat_map(|c| key(0, c)).collect(),
        "key" => key(
            match value {
                "enter" => VK_RETURN,
                "escape" => VK_ESCAPE,
                "tab" => VK_TAB,
                "backspace" => VK_BACK,
                "up" => VK_UP,
                "down" => VK_DOWN,
                "left" => VK_LEFT,
                "right" => VK_RIGHT,
                _ => return Err("Клавиша недоступна".into()),
            },
            0,
        )
        .to_vec(),
        _ => return Err("Действие недоступно".into()),
    };
    let n = unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if n as usize != events.len() {
        return Err("Windows не приняла ввод".into());
    }
    Ok("Ввод передан Windows".into())
}
