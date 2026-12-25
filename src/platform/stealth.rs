/// Applies or removes Windows capture exclusion (`WDA_EXCLUDEFROMCAPTURE`) and reads back
/// `GetWindowDisplayAffinity` to confirm DWM actually enforced the flag.
#[cfg(windows)]
pub fn set_capture_excluded(hwnd: isize, excluded: bool) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{GetLastError, HWND};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    if hwnd == 0 {
        return Err("Invalid null HWND".to_string());
    }

    let target = if excluded {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };

    let ok = unsafe { SetWindowDisplayAffinity(hwnd as HWND, target) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "SetWindowDisplayAffinity failed (Win32 error {err})"
        ));
    }

    let mut actual: u32 = 0;
    let check_ok = unsafe { GetWindowDisplayAffinity(hwnd as HWND, &mut actual) };
    if check_ok != 0 && actual == target {
        Ok(())
    } else {
        Err(format!(
            "Display affinity mismatch (expected 0x{target:X}, actual 0x{actual:X})"
        ))
    }
}

#[cfg(not(windows))]
pub fn set_capture_excluded(_hwnd: isize, _excluded: bool) -> Result<(), String> {
    Err("Capture exclusion is only supported on Windows 10 2004+ and Windows 11".to_string())
}

/// Toggles OS-level click-through (`WS_EX_TRANSPARENT`) so mouse clicks pass straight through
/// to underlying presentation or meeting windows.
#[cfg(windows)]
pub fn set_click_through(hwnd: isize, enabled: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    if hwnd == 0 {
        return;
    }
    let h = hwnd as HWND;
    let mut style = get_window_long_ptr(h, GWL_EXSTYLE);
    if enabled {
        style |= (WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize;
    } else {
        style &= !(WS_EX_TRANSPARENT as isize);
    }
    set_window_long_ptr(h, GWL_EXSTYLE, style);
    unsafe {
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(windows))]
pub fn set_click_through(_hwnd: isize, _enabled: bool) {}

/// Hides or shows the window in the Windows Taskbar and Alt+Tab switcher via `WS_EX_TOOLWINDOW`.
#[cfg(windows)]
pub fn set_hide_from_taskbar(hwnd: isize, hidden: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsWindowVisible, SetWindowPos, ShowWindow, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, WS_EX_APPWINDOW,
        WS_EX_TOOLWINDOW,
    };

    if hwnd == 0 {
        return;
    }
    let h = hwnd as HWND;
    let was_visible = unsafe { IsWindowVisible(h) != 0 };

    // Windows shell refreshes taskbar button presence cleanly when toggled while hidden.
    if was_visible {
        unsafe {
            ShowWindow(h, SW_HIDE);
        }
    }

    let mut style = get_window_long_ptr(h, GWL_EXSTYLE);
    if hidden {
        style |= WS_EX_TOOLWINDOW as isize;
        style &= !(WS_EX_APPWINDOW as isize);
    } else {
        style &= !(WS_EX_TOOLWINDOW as isize);
        style |= WS_EX_APPWINDOW as isize;
    }
    set_window_long_ptr(h, GWL_EXSTYLE, style);

    unsafe {
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
        );
        if was_visible {
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
    }
}

#[cfg(not(windows))]
pub fn set_hide_from_taskbar(_hwnd: isize, _hidden: bool) {}

/// Sets the native Win32 window icon from the embedded `.ico` resource (ID 1).
#[cfg(windows)]
pub fn apply_embedded_icon(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, WM_SETICON,
    };

    if hwnd == 0 {
        return;
    }
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let res_id = std::ptr::without_provenance::<u16>(1);
        let big = LoadImageW(hinst, res_id, IMAGE_ICON, 32, 32, LR_DEFAULTSIZE);
        if !big.is_null() {
            SendMessageW(hwnd as HWND, WM_SETICON, ICON_BIG as usize, big as isize);
        }
        let small = LoadImageW(hinst, res_id, IMAGE_ICON, 16, 16, 0);
        if !small.is_null() {
            SendMessageW(
                hwnd as HWND,
                WM_SETICON,
                ICON_SMALL as usize,
                small as isize,
            );
        }
    }
}

#[cfg(not(windows))]
pub fn apply_embedded_icon(_hwnd: isize) {}

/// Centers the window horizontally near the top edge of its current monitor (below the webcam).
#[cfg(windows)]
pub fn snap_below_webcam(hwnd: isize) {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };

    if hwnd == 0 {
        return;
    }
    let h = hwnd as HWND;
    unsafe {
        let mut win_rect: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut win_rect) == 0 {
            return;
        }
        let win_w = win_rect.right - win_rect.left;

        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }

        let work = info.rcWork;
        let work_w = work.right - work.left;
        let x = work.left + ((work_w - win_w) / 2).max(0);
        let y = work.top + 8;

        SetWindowPos(
            h,
            std::ptr::null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(windows))]
pub fn snap_below_webcam(_hwnd: isize) {}

#[cfg(windows)]
pub fn set_window_visible(hwnd: isize, visible: bool, activate: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE,
    };

    if hwnd == 0 {
        return;
    }
    let h = hwnd as HWND;
    unsafe {
        if visible {
            if activate {
                ShowWindow(h, SW_RESTORE);
                ShowWindow(h, SW_SHOW);
                SetForegroundWindow(h);
            } else {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        } else {
            ShowWindow(h, SW_HIDE);
        }
    }
}

#[cfg(not(windows))]
pub fn set_window_visible(_hwnd: isize, _visible: bool, _activate: bool) {}

#[cfg(windows)]
pub fn is_window_visible(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    if hwnd == 0 {
        return true;
    }
    unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

#[cfg(not(windows))]
pub fn is_window_visible(_hwnd: isize) -> bool {
    true
}

#[cfg(windows)]
pub fn get_window_outer_pos_size(
    hwnd: isize,
    pixels_per_point: f32,
) -> Option<([f32; 2], [f32; 2])> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic};

    if hwnd == 0 || pixels_per_point <= 0.1 {
        return None;
    }
    let h = hwnd as HWND;
    unsafe {
        if IsIconic(h) != 0 {
            return None;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut rect) == 0 {
            return None;
        }
        let w = (rect.right - rect.left) as f32 / pixels_per_point;
        let h_px = (rect.bottom - rect.top) as f32 / pixels_per_point;
        if w < 100.0 || h_px < 80.0 {
            return None;
        }
        Some((
            [
                rect.left as f32 / pixels_per_point,
                rect.top as f32 / pixels_per_point,
            ],
            [w, h_px],
        ))
    }
}

#[cfg(not(windows))]
pub fn get_window_outer_pos_size(
    _hwnd: isize,
    _pixels_per_point: f32,
) -> Option<([f32; 2], [f32; 2])> {
    None
}

#[cfg(windows)]
fn get_window_long_ptr(hwnd: windows_sys::Win32::Foundation::HWND, index: i32) -> isize {
    #[cfg(target_pointer_width = "64")]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, index)
    }
    #[cfg(target_pointer_width = "32")]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW(hwnd, index) as isize
    }
}

#[cfg(windows)]
fn set_window_long_ptr(
    hwnd: windows_sys::Win32::Foundation::HWND,
    index: i32,
    new_long: isize,
) -> isize {
    #[cfg(target_pointer_width = "64")]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(hwnd, index, new_long)
    }
    #[cfg(target_pointer_width = "32")]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW(hwnd, index, new_long as i32)
            as isize
    }
}
