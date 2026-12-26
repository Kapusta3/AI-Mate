#[cfg(windows)]
pub fn protect(bytes: &[u8], url: &str, encrypt: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    fn blob(s: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
        Some(CRYPT_INTEGER_BLOB {
            pbData: s.as_ptr().cast_mut(),
            cbData: s.len().try_into().ok()?,
        })
    }
    let input = blob(bytes)?;
    let entropy = blob(url.as_bytes())?;
    let mut output = CRYPT_INTEGER_BLOB {
        pbData: null_mut(),
        cbData: 0,
    };
    // DPAPI reads both input buffers during the call. Its output belongs to LocalAlloc.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(result)
    }
}
#[cfg(not(windows))]
pub fn protect(_: &[u8], _: &str, _: bool) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
#[test]
fn bound_to_endpoint() {
    let encrypted = protect(b"example", "https://one", true).unwrap();
    assert_eq!(
        protect(&encrypted, "https://one", false).unwrap(),
        b"example"
    );
    assert!(protect(&encrypted, "https://two", false).is_none());
}
