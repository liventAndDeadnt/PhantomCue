use std::path::PathBuf;

/// Opens a native Windows file picker for `.txt` and `.md` scripts via `GetOpenFileNameW`
/// without pulling in extra crate dependencies.
#[cfg(windows)]
pub fn pick_script_file(owner_hwnd: Option<isize>) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let mut filter: Vec<u16> =
        "Text and Markdown (*.txt;*.md)\0*.txt;*.md\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let mut title: Vec<u16> = "Open Script\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 4096];

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner_hwnd.unwrap_or(0) as HWND;
    ofn.lpstrFilter = filter.as_mut_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_mut_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }

    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    if end == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&file_buf[..end])))
}

#[cfg(not(windows))]
pub fn pick_script_file(_owner_hwnd: Option<isize>) -> Option<PathBuf> {
    None
}
