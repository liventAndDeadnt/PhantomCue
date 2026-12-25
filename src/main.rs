#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod platform;
mod ui;

#[cfg(windows)]
fn main() {
    win_main::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("PhantomCue requires Windows 10 (2004+) or Windows 11.");
}

#[cfg(windows)]
mod win_main {
    use crate::app::{PhantomCueApp, WinCmd, WM_APP_WAKE};
    use crate::core::config::AppConfig;
    use crate::platform::{dialog, stealth};
    use crate::ui::d2d::D2dRenderer;
    use crate::ui::layout::UiTarget;
    use std::cell::RefCell;
    use std::time::Duration;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::DwmFlush;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW,
        GetSystemMetrics, GetWindowRect, LoadCursorW, LoadImageW, PeekMessageW, PostQuitMessage,
        RegisterClassExW, SetCursor, SetWindowPos, ShowWindow, TranslateMessage, CS_DBLCLKS,
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
        HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_IBEAM,
        IMAGE_ICON, LR_DEFAULTSIZE, MINMAXINFO, MSG, PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOW, WM_CHAR, WM_CLOSE,
        WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_KEYDOWN,
        WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
        WM_SETCURSOR, WM_SETFOCUS, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_EX_APPWINDOW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
    };

    const WM_MOUSELEAVE: u32 = 0x02A3;

    thread_local! {
        static APP: RefCell<Option<PhantomCueApp>> = const { RefCell::new(None) };
        static HIGH_SURROGATE: RefCell<Option<u16>> = const { RefCell::new(None) };
    }

    /// Borrows `PhantomCueApp` via `try_borrow_mut` (never panics on unexpected Win32 re-entrancy)
    /// and executes any queued Win32 window commands AFTER releasing the borrow.
    fn dispatch_app<R>(f: impl FnOnce(&mut PhantomCueApp) -> R) -> Option<R> {
        let (res, cmds, hwnd_raw) = APP.with(|cell| {
            let Ok(mut guard) = cell.try_borrow_mut() else {
                return (None, Vec::new(), 0);
            };
            let Some(app) = guard.as_mut() else {
                return (None, Vec::new(), 0);
            };
            let r = f(app);
            let cmds = std::mem::take(&mut app.win_cmds);
            let h = app.hwnd_raw;
            (Some(r), cmds, h)
        });

        if !cmds.is_empty() && hwnd_raw != 0 {
            execute_win_cmds(hwnd_raw, cmds);
        }
        res
    }

    fn execute_win_cmds(hwnd_raw: isize, cmds: Vec<WinCmd>) {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        for cmd in cmds {
            match cmd {
                WinCmd::SetRect { x, y, w, h } => unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        x,
                        y,
                        w.max(360),
                        h.max(150),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                },
                WinCmd::SetTopmost(top) => unsafe {
                    let z = if top { HWND_TOPMOST } else { HWND_NOTOPMOST };
                    let _ = SetWindowPos(
                        hwnd,
                        Some(z),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                },
                WinCmd::SetClickThrough(enabled) => {
                    stealth::set_click_through(hwnd_raw, enabled);
                }
                WinCmd::SetHideTaskbar(hidden) => {
                    stealth::set_hide_from_taskbar(hwnd_raw, hidden);
                }
                WinCmd::SetVisible { visible, activate } => {
                    stealth::set_window_visible(hwnd_raw, visible, activate);
                    if visible {
                        dispatch_app(|app| app.sync_surface_and_render());
                    }
                }
                WinCmd::SnapWebcam => {
                    stealth::snap_below_webcam(hwnd_raw);
                    dispatch_app(|app| {
                        app.record_window_geometry();
                        app.sync_surface_and_render();
                    });
                }
                WinCmd::OpenFileDialog => {
                    if let Some(path) = dialog::pick_script_file(Some(hwnd_raw)) {
                        dispatch_app(|app| app.load_selected_file(path));
                    }
                }
                WinCmd::CaptureMouse => unsafe {
                    SetCapture(hwnd);
                },
                WinCmd::ReleaseMouse => unsafe {
                    let _ = ReleaseCapture();
                },
                WinCmd::Quit => unsafe {
                    PostQuitMessage(0);
                },
            }
        }
    }

    pub fn run() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

            let config = AppConfig::load();
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("PhantomCueWindow");

            let icon_big = LoadImageW(
                Some(hinst.into()),
                windows::core::PCWSTR(std::ptr::without_provenance::<u16>(1)),
                IMAGE_ICON,
                32,
                32,
                LR_DEFAULTSIZE,
            )
            .ok()
            .map(|h| windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
            .unwrap_or_default();

            let icon_sm = LoadImageW(
                Some(hinst.into()),
                windows::core::PCWSTR(std::ptr::without_provenance::<u16>(1)),
                IMAGE_ICON,
                16,
                16,
                windows::Win32::UI::WindowsAndMessaging::IMAGE_FLAGS(0),
            )
            .ok()
            .map(|h| windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
            .unwrap_or_default();

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                hIcon: icon_big,
                hIconSm: icon_sm,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mut ex_style = WS_EX_LAYERED;
            if config.always_on_top {
                ex_style |= WS_EX_TOPMOST;
            }
            if config.hide_from_taskbar {
                ex_style |= WS_EX_TOOLWINDOW;
            } else {
                ex_style |= WS_EX_APPWINDOW;
            }

            // WS_POPUP | WS_THICKFRAME enables native 8-way Windows sizing via WM_NCHITTEST,
            // while WM_NCCALCSIZE -> 0 removes any non-client frame offset.
            let Ok(hwnd) = CreateWindowExW(
                ex_style,
                class_name,
                w!("PhantomCue"),
                WS_POPUP | WS_THICKFRAME,
                100,
                60,
                config.window_size[0].round() as i32,
                config.window_size[1].round() as i32,
                None,
                None,
                Some(hinst.into()),
                None,
            ) else {
                CoUninitialize();
                return;
            };

            let raw_dpi = GetDpiForWindow(hwnd);
            let dpi = if raw_dpi == 0 { 96.0 } else { raw_dpi as f32 };
            let scale = dpi / 96.0;

            let phys_w = (config.window_size[0] * scale).round() as i32;
            let phys_h = (config.window_size[1] * scale).round() as i32;
            let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
            let sh = GetSystemMetrics(SM_CYSCREEN).max(600);

            let (phys_x, phys_y) = if let Some([lx, ly]) = config.window_pos {
                let px = (lx * scale).round() as i32;
                let py = (ly * scale).round() as i32;
                // Guard against off-screen or accidental (0,0) crash coordinates
                if px >= -phys_w + 120 && px <= sw - 120 && py >= 0 && py <= sh - 80 {
                    (px, py)
                } else {
                    default_top_center(phys_w)
                }
            } else {
                default_top_center(phys_w)
            };

            let _ = SetWindowPos(
                hwnd,
                None,
                phys_x,
                phys_y,
                phys_w.max(400),
                phys_h.max(150),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );

            let Ok(d2d) = D2dRenderer::new(dpi) else {
                CoUninitialize();
                return;
            };

            let app = PhantomCueApp::new(hwnd, d2d, config);
            APP.with(|cell| {
                *cell.borrow_mut() = Some(app);
            });

            let _ = ShowWindow(hwnd, SW_SHOW);

            let mut msg = MSG::default();
            'main_loop: loop {
                let scrolling = APP.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|a| a.is_actively_scrolling()))
                        .unwrap_or(false)
                });

                if scrolling {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                            break 'main_loop;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    let still_scrolling = dispatch_app(|app| {
                        if app.is_actively_scrolling() {
                            app.step_playback_and_render();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);

                    if still_scrolling && DwmFlush().is_err() {
                        std::thread::sleep(Duration::from_millis(16));
                    }
                } else {
                    let ret = GetMessageW(&mut msg, None, 0, 0);
                    if ret.0 <= 0 {
                        break 'main_loop;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            dispatch_app(|app| app.flush_dirty());
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    let _ = guard.take();
                }
            });

            CoUninitialize();
        }
    }

    unsafe fn default_top_center(phys_w: i32) -> (i32, i32) {
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        (((sw - phys_w) / 2).max(20), 24)
    }

    /// Computes logical coordinates relative to the actual outer window origin (`GetWindowRect`).
    unsafe fn cursor_logical(hwnd: HWND, scale: f32) -> Option<(f32, f32)> {
        let mut wr = RECT::default();
        let mut pt = windows::Win32::Foundation::POINT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() || GetCursorPos(&mut pt).is_err() {
            return None;
        }
        Some((
            (pt.x - wr.left) as f32 / scale,
            (pt.y - wr.top) as f32 / scale,
        ))
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            // Remove 100% of Win32 non-client border insets while keeping WS_THICKFRAME sizing enabled.
            WM_NCCALCSIZE => LRESULT(0),

            WM_ERASEBKGND => LRESULT(1),

            WM_GETMINMAXINFO => {
                let raw_dpi = GetDpiForWindow(hwnd);
                let scale = if raw_dpi == 0 {
                    1.0
                } else {
                    (raw_dpi as f32) / 96.0
                };
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = (400.0 * scale).round() as i32;
                mmi.ptMinTrackSize.y = (150.0 * scale).round() as i32;
                LRESULT(0)
            }

            WM_NCHITTEST => {
                let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut wr = RECT::default();
                if GetWindowRect(hwnd, &mut wr).is_err() {
                    return LRESULT(HTCLIENT as isize);
                }

                let raw_dpi = GetDpiForWindow(hwnd);
                let scale = if raw_dpi == 0 {
                    1.0
                } else {
                    (raw_dpi as f32) / 96.0
                };

                let (ghost, maximized, hit_target) = APP.with(|cell| {
                    let Ok(guard) = cell.try_borrow() else {
                        return (false, false, None);
                    };
                    let Some(app) = guard.as_ref() else {
                        return (false, false, None);
                    };
                    let lx = (sx - wr.left) as f32 / scale;
                    let ly = (sy - wr.top) as f32 / scale;
                    (
                        app.ghost_enabled,
                        app.is_maximized,
                        app.hit_target_at(lx, ly),
                    )
                });

                if ghost {
                    return LRESULT(HTCLIENT as isize);
                }

                // 1. 8-way native resize borders & corners (when not maximized)
                if !maximized {
                    let edge = (7.0 * scale).round() as i32;
                    let corner = (14.0 * scale).round() as i32;

                    let near_l = sx < wr.left + corner;
                    let near_r = sx >= wr.right - corner;
                    let near_t = sy < wr.top + corner;
                    let near_b = sy >= wr.bottom - corner;

                    if near_t && near_l && (sx < wr.left + edge || sy < wr.top + edge) {
                        return LRESULT(HTTOPLEFT as isize);
                    }
                    if near_t && near_r && (sx >= wr.right - edge || sy < wr.top + edge) {
                        return LRESULT(HTTOPRIGHT as isize);
                    }
                    if near_b && near_l && (sx < wr.left + edge || sy >= wr.bottom - edge) {
                        return LRESULT(HTBOTTOMLEFT as isize);
                    }
                    if near_b && near_r && (sx >= wr.right - edge || sy >= wr.bottom - edge) {
                        return LRESULT(HTBOTTOMRIGHT as isize);
                    }
                    if sx < wr.left + edge {
                        return LRESULT(HTLEFT as isize);
                    }
                    if sx >= wr.right - edge {
                        return LRESULT(HTRIGHT as isize);
                    }
                    if sy < wr.top + edge {
                        return LRESULT(HTTOP as isize);
                    }
                    if sy >= wr.bottom - edge {
                        return LRESULT(HTBOTTOM as isize);
                    }
                }

                // 2. Native OS window drag when hovering the empty top bar (excluding top-right buttons)
                if matches!(hit_target, Some(UiTarget::DragBar)) {
                    return LRESULT(HTCAPTION as isize);
                }

                LRESULT(HTCLIENT as isize)
            }

            WM_NCLBUTTONDBLCLK => {
                if wparam.0 as u32 == HTCAPTION {
                    dispatch_app(|app| app.toggle_maximize());
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }

            WM_SETCURSOR => {
                let hit = (lparam.0 & 0xFFFF) as u32;
                if hit == HTCLIENT {
                    let cursor_id = APP.with(|cell| {
                        let Ok(guard) = cell.try_borrow() else {
                            return IDC_ARROW;
                        };
                        let Some(app) = guard.as_ref() else {
                            return IDC_ARROW;
                        };
                        match app.hovered_target {
                            Some(UiTarget::EdTextBox) => IDC_IBEAM,
                            Some(UiTarget::Canvas)
                            | Some(UiTarget::DragBar)
                            | Some(UiTarget::PopBody)
                            | None => IDC_ARROW,
                            Some(_) => IDC_HAND,
                        }
                    });
                    if let Ok(cur) = LoadCursorW(None, cursor_id) {
                        SetCursor(Some(cur));
                        return LRESULT(1);
                    }
                }
                // Let DefWindowProcW set native resize cursors (HTLEFT, HTRIGHT, HTBOTTOMRIGHT, etc.)
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }

            WM_SIZE => {
                dispatch_app(|app| app.sync_surface_and_render());
                LRESULT(0)
            }

            WM_EXITSIZEMOVE => {
                dispatch_app(|app| {
                    app.record_window_geometry();
                    app.sync_surface_and_render();
                });
                LRESULT(0)
            }

            WM_DPICHANGED => {
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                dispatch_app(|app| app.sync_surface_and_render());
                LRESULT(0)
            }

            WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
                let is_nc = msg == WM_NCMOUSEMOVE;
                dispatch_app(|app| {
                    if !app.tracking_mouse_leave {
                        let flags = if is_nc {
                            TME_LEAVE | TME_NONCLIENT
                        } else {
                            TME_LEAVE
                        };
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: flags,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        if TrackMouseEvent(&mut tme).is_ok() {
                            app.tracking_mouse_leave = true;
                        }
                    }
                    if let Some((lx, ly)) = cursor_logical(hwnd, app.d2d.scale()) {
                        app.on_mouse_move(lx, ly);
                    }
                });
                if is_nc {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                } else {
                    LRESULT(0)
                }
            }

            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                dispatch_app(|app| {
                    // Only treat as true leave if cursor actually left the outer window bounds
                    let mut wr = RECT::default();
                    let mut pt = windows::Win32::Foundation::POINT::default();
                    let still_inside = GetWindowRect(hwnd, &mut wr).is_ok()
                        && GetCursorPos(&mut pt).is_ok()
                        && pt.x >= wr.left
                        && pt.x < wr.right
                        && pt.y >= wr.top
                        && pt.y < wr.bottom;
                    app.tracking_mouse_leave = false;
                    if !still_inside {
                        app.on_mouse_leave();
                    }
                });
                LRESULT(0)
            }

            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let dbl = msg == WM_LBUTTONDBLCLK;
                dispatch_app(|app| {
                    if let Some((lx, ly)) = cursor_logical(hwnd, app.d2d.scale()) {
                        app.on_left_down(lx, ly, dbl);
                    }
                });
                LRESULT(0)
            }

            WM_LBUTTONUP => {
                dispatch_app(|app| app.on_left_up());
                LRESULT(0)
            }

            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                dispatch_app(|app| {
                    if let Some(pos) = cursor_logical(hwnd, app.d2d.scale()) {
                        app.pointer = Some(pos);
                    }
                    app.on_mouse_wheel(delta);
                });
                LRESULT(0)
            }

            WM_KEYDOWN => {
                let vk = (wparam.0 & 0xFFFF) as u16;
                dispatch_app(|app| app.on_key_down(vk));
                LRESULT(0)
            }

            WM_CHAR => {
                let unit = (wparam.0 & 0xFFFF) as u16;
                let ch_opt = if (0xD800..=0xDBFF).contains(&unit) {
                    HIGH_SURROGATE.with(|s| *s.borrow_mut() = Some(unit));
                    None
                } else if (0xDC00..=0xDFFF).contains(&unit) {
                    let prev = HIGH_SURROGATE.with(|s| s.borrow_mut().take());
                    prev.and_then(|hi| char::decode_utf16([hi, unit]).next()?.ok())
                } else {
                    HIGH_SURROGATE.with(|s| *s.borrow_mut() = None);
                    char::from_u32(unit as u32)
                };

                if let Some(ch) = ch_opt {
                    dispatch_app(|app| app.on_char(ch));
                }
                LRESULT(0)
            }

            WM_SETFOCUS => {
                dispatch_app(|app| {
                    if app.is_editing {
                        app.editor.focused = true;
                        app.editor.caret_visible = true;
                        app.set_caret_timer(true);
                        app.render();
                    }
                });
                LRESULT(0)
            }

            WM_KILLFOCUS => {
                dispatch_app(|app| {
                    if app.is_editing {
                        app.editor.focused = false;
                        app.set_caret_timer(false);
                        app.render();
                    }
                });
                LRESULT(0)
            }

            WM_TIMER => {
                dispatch_app(|app| app.on_timer(wparam.0));
                LRESULT(0)
            }

            WM_APP_WAKE => {
                dispatch_app(|app| app.on_app_wake());
                LRESULT(0)
            }

            WM_CLOSE => {
                dispatch_app(|app| app.flush_dirty());
                PostQuitMessage(0);
                LRESULT(0)
            }

            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }

            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
