use std::{io, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: *const u16 = windows_sys::w!("AI Mate Client");

fn command(exe: &Path) -> Vec<u16> {
    std::iter::once(b'"' as u16)
        .chain(exe.as_os_str().encode_wide())
        .chain("\" --autostart\0".encode_utf16())
        .collect()
}

pub fn configure(change: Option<bool>) -> io::Result<bool> {
    entry(RUN, &std::env::current_exe()?, change)
}

// Read the actual per-user Run entry instead of keeping a second preference.
fn entry(key: &str, exe: &Path, change: Option<bool>) -> io::Result<bool> {
    let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let data = command(exe);
    let status = unsafe {
        match change {
            Some(true) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                NAME,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            ),
            Some(false) => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), NAME),
            None => {
                let mut value = vec![0u16; 32768];
                let mut len = (value.len() * 2) as u32;
                let result = RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    NAME,
                    RRF_RT_REG_SZ,
                    null_mut(),
                    value.as_mut_ptr().cast(),
                    &mut len,
                );
                if result == ERROR_SUCCESS {
                    return Ok(value[..len as usize / 2] == data);
                }
                result
            }
        }
    };
    match status {
        ERROR_FILE_NOT_FOUND if change != Some(true) => Ok(false),
        ERROR_SUCCESS => Ok(change == Some(true)),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

#[test]
fn round_trip_outside_startup_folder() {
    // Use a disposable key. Never register the test executable at logon.
    let key = format!(r"Software\AI-Mate-Test-{}", std::process::id());
    let exe = Path::new(r"C:\Программы\AI Mate\AI-Mate.exe");
    assert_eq!(
        String::from_utf16(&command(exe)).unwrap(),
        "\"C:\\Программы\\AI Mate\\AI-Mate.exe\" --autostart\0"
    );
    assert!(!entry(&key, exe, None).unwrap());
    assert!(entry(&key, exe, Some(true)).unwrap());
    assert!(entry(&key, exe, None).unwrap());
    assert!(!entry(&key, exe, Some(false)).unwrap());
    assert!(!entry(&key, exe, None).unwrap());
    let wide: Vec<u16> = key.encode_utf16().chain([0]).collect();
    assert_eq!(
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide.as_ptr()) },
        ERROR_SUCCESS
    );
}
