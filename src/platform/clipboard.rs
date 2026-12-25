/// Reads Unicode plain text (`CF_UNICODETEXT`) from the Windows clipboard, normalizing `\r\n` to `\n`.
#[cfg(windows)]
pub fn get_text(owner_hwnd: isize) -> Option<String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    unsafe {
        let hwnd = HWND(owner_hwnd as *mut core::ffi::c_void);
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let res = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(s.replace("\r\n", "\n").replace('\r', "\n"))
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(not(windows))]
pub fn get_text(_owner_hwnd: isize) -> Option<String> {
    None
}

/// Writes Unicode plain text (`CF_UNICODETEXT`) to the Windows clipboard, converting `\n` to `\r\n`.
#[cfg(windows)]
pub fn set_text(owner_hwnd: isize, text: &str) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide: Vec<u16> = crlf.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * 2;

    unsafe {
        let hwnd = HWND(owner_hwnd as *mut core::ffi::c_void);
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let ok = (|| {
            if EmptyClipboard().is_err() {
                return false;
            }
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
                return false;
            };
            let dst = GlobalLock(hmem) as *mut u16;
            if dst.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
            let _ = GlobalUnlock(hmem);
            let handle = windows::Win32::Foundation::HANDLE(hmem.0);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(handle)).is_ok()
        })();
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(not(windows))]
pub fn set_text(_owner_hwnd: isize, _text: &str) -> bool {
    false
}
