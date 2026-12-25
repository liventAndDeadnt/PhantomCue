use std::collections::VecDeque;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

pub const STATE_GHOST: u8 = 1 << 0;
pub const STATE_STEALTH: u8 = 1 << 1;
pub const STATE_HIDE_TASKBAR: u8 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformEvent {
    TogglePlay,
    SpeedUp,
    SpeedDown,
    SkipBack,
    SkipForward,
    Reset,
    ToggleGhost,
    ToggleHide,
    ShowAndFocus,
    ToggleStealth,
    ToggleHideTaskbar,
    SnapWebcam,
    Quit,
}

/// Owns a hidden Win32 helper window running a blocking `GetMessageW` loop on a background
/// thread for both system-wide hotkeys and the System Tray icon.
/// Uses 0% CPU while idle and wakes the UI thread only when an event actually occurs.
pub struct PlatformService {
    queue: Arc<Mutex<VecDeque<PlatformEvent>>>,
    state_flags: Arc<AtomicU8>,
    main_hwnd: Arc<AtomicIsize>,
    #[cfg(windows)]
    helper_hwnd: isize,
    handle: Option<std::thread::JoinHandle<()>>,
    hotkeys_ok: bool,
}

impl PlatformService {
    pub fn start(initial_flags: u8, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let state_flags = Arc::new(AtomicU8::new(initial_flags));
        let main_hwnd = Arc::new(AtomicIsize::new(0));

        #[cfg(windows)]
        {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<(isize, bool)>();
            let q_clone = Arc::clone(&queue);
            let flags_clone = Arc::clone(&state_flags);
            let hwnd_clone = Arc::clone(&main_hwnd);

            let handle = std::thread::spawn(move || {
                win_impl::run_service_loop(q_clone, flags_clone, hwnd_clone, wake, ready_tx);
            });

            let (helper_hwnd, hotkeys_ok) = ready_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap_or((0, false));

            Self {
                queue,
                state_flags,
                main_hwnd,
                helper_hwnd,
                handle: Some(handle),
                hotkeys_ok,
            }
        }

        #[cfg(not(windows))]
        {
            let _ = wake;
            Self {
                queue,
                state_flags,
                main_hwnd,
                handle: None,
                hotkeys_ok: false,
            }
        }
    }

    pub fn set_main_hwnd(&self, hwnd: isize) {
        self.main_hwnd.store(hwnd, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn hotkeys_active(&self) -> bool {
        self.hotkeys_ok
    }

    pub fn update_state_flags(&self, ghost: bool, stealth: bool, hide_taskbar: bool) {
        let mut bits = 0u8;
        if ghost {
            bits |= STATE_GHOST;
        }
        if stealth {
            bits |= STATE_STEALTH;
        }
        if hide_taskbar {
            bits |= STATE_HIDE_TASKBAR;
        }
        self.state_flags.store(bits, Ordering::Relaxed);
    }

    pub fn drain_events(&self) -> Vec<PlatformEvent> {
        let Ok(mut guard) = self.queue.lock() else {
            return Vec::new();
        };
        guard.drain(..).collect()
    }
}

impl Drop for PlatformService {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.helper_hwnd != 0 {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                    self.helper_hwnd as windows_sys::Win32::Foundation::HWND,
                    windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    0,
                    0,
                );
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::mpsc::Sender;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_DOWN, VK_LEFT,
        VK_RIGHT, VK_SPACE, VK_UP,
    };
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, IsWindowVisible, LoadImageW, PostMessageW,
        PostQuitMessage, RegisterClassW, SetForegroundWindow, ShowWindowAsync, TrackPopupMenu,
        TranslateMessage, IMAGE_ICON, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
        SW_RESTORE, SW_SHOW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CLOSE, WM_DESTROY,
        WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_USER, WNDCLASSW,
        WS_OVERLAPPED,
    };

    const WM_TRAY: u32 = WM_USER + 1;
    const TRAY_UID: u32 = 1;

    const HK_TOGGLE_PLAY: i32 = 1;
    const HK_SPEED_UP: i32 = 2;
    const HK_SPEED_DOWN: i32 = 3;
    const HK_SKIP_BACK: i32 = 4;
    const HK_SKIP_FWD: i32 = 5;
    const HK_RESET: i32 = 6;
    const HK_TOGGLE_GHOST: i32 = 7;
    const HK_TOGGLE_HIDE: i32 = 8;

    const CMD_SHOW_HIDE: u32 = 101;
    const CMD_PLAY_PAUSE: u32 = 102;
    const CMD_GHOST: u32 = 103;
    const CMD_STEALTH: u32 = 104;
    const CMD_TASKBAR: u32 = 105;
    const CMD_SNAP: u32 = 106;
    const CMD_QUIT: u32 = 107;

    struct ThreadContext {
        queue: Arc<Mutex<VecDeque<PlatformEvent>>>,
        state_flags: Arc<AtomicU8>,
        main_hwnd: Arc<AtomicIsize>,
        wake: Arc<dyn Fn() + Send + Sync>,
    }

    impl ThreadContext {
        fn push(&self, ev: PlatformEvent) {
            if let Ok(mut guard) = self.queue.lock() {
                guard.push_back(ev);
            }
            (self.wake)();
        }

        /// Ensures the main window is visible/woken natively when hidden via SW_HIDE,
        /// because hidden Win32 windows may not pump egui repaints until shown.
        fn wake_hidden_window(&self) {
            let raw = self.main_hwnd.load(Ordering::Relaxed);
            if raw != 0 {
                let h = raw as HWND;
                unsafe {
                    if IsWindowVisible(h) == 0 {
                        ShowWindowAsync(h, SW_SHOW);
                        ShowWindowAsync(h, SW_RESTORE);
                    }
                }
            }
        }

        fn trigger_quit(&self, helper_hwnd: HWND) {
            // Remove tray icon immediately so exit feels instant and clean.
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = helper_hwnd;
                nid.uID = TRAY_UID;
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }

            self.push(PlatformEvent::Quit);

            let raw = self.main_hwnd.load(Ordering::Relaxed);
            if raw != 0 {
                unsafe {
                    PostMessageW(raw as HWND, WM_CLOSE, 0, 0);
                }
            }

            // Failsafe: if winit does not pump WM_CLOSE while hidden, exit cleanly after brief flush window.
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(350));
                std::process::exit(0);
            });
        }
    }

    thread_local! {
        static CTX: std::cell::RefCell<Option<ThreadContext>> = const { std::cell::RefCell::new(None) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn run_service_loop(
        queue: Arc<Mutex<VecDeque<PlatformEvent>>>,
        state_flags: Arc<AtomicU8>,
        main_hwnd: Arc<AtomicIsize>,
        wake: Arc<dyn Fn() + Send + Sync>,
        ready_tx: Sender<(isize, bool)>,
    ) {
        CTX.with(|c| {
            *c.borrow_mut() = Some(ThreadContext {
                queue,
                state_flags,
                main_hwnd,
                wake,
            });
        });

        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let class_name = wide("PhantomCueServiceWnd");

            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );

            if hwnd.is_null() {
                let _ = ready_tx.send((0, false));
                return;
            }

            // Register global hotkeys independently (best-effort per key).
            let mods_once = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
            let mods_repeat = MOD_CONTROL | MOD_SHIFT;

            let mut any_ok = false;
            any_ok |= RegisterHotKey(hwnd, HK_TOGGLE_PLAY, mods_once, VK_SPACE as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_SPEED_UP, mods_repeat, VK_UP as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_SPEED_DOWN, mods_repeat, VK_DOWN as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_SKIP_BACK, mods_repeat, VK_LEFT as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_SKIP_FWD, mods_repeat, VK_RIGHT as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_RESET, mods_once, b'R' as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_TOGGLE_GHOST, mods_once, b'G' as u32) != 0;
            any_ok |= RegisterHotKey(hwnd, HK_TOGGLE_HIDE, mods_once, b'H' as u32) != 0;

            // Add System Tray icon using the embedded resource icon (ID 1).
            let hicon = LoadImageW(
                hinst,
                std::ptr::without_provenance::<u16>(1),
                IMAGE_ICON,
                16,
                16,
                0,
            );
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_UID;
            nid.uFlags = NIF_MESSAGE | NIF_TIP | if !hicon.is_null() { NIF_ICON } else { 0 };
            nid.uCallbackMessage = WM_TRAY;
            nid.hIcon = hicon;
            let tip = wide("PhantomCue");
            let copy_len = tip.len().min(nid.szTip.len());
            nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
            Shell_NotifyIconW(NIM_ADD, &nid);

            let _ = ready_tx.send((hwnd as isize, any_ok));

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Cleanup tray and hotkeys cleanly before exiting thread.
            Shell_NotifyIconW(NIM_DELETE, &nid);
            for id in [
                HK_TOGGLE_PLAY,
                HK_SPEED_UP,
                HK_SPEED_DOWN,
                HK_SKIP_BACK,
                HK_SKIP_FWD,
                HK_RESET,
                HK_TOGGLE_GHOST,
                HK_TOGGLE_HIDE,
            ] {
                UnregisterHotKey(hwnd, id);
            }
            DestroyWindow(hwnd);
        }

        CTX.with(|c| {
            *c.borrow_mut() = None;
        });
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_HOTKEY => {
                let ev = match wparam as i32 {
                    HK_TOGGLE_PLAY => Some(PlatformEvent::TogglePlay),
                    HK_SPEED_UP => Some(PlatformEvent::SpeedUp),
                    HK_SPEED_DOWN => Some(PlatformEvent::SpeedDown),
                    HK_SKIP_BACK => Some(PlatformEvent::SkipBack),
                    HK_SKIP_FWD => Some(PlatformEvent::SkipForward),
                    HK_RESET => Some(PlatformEvent::Reset),
                    HK_TOGGLE_GHOST => Some(PlatformEvent::ToggleGhost),
                    HK_TOGGLE_HIDE => Some(PlatformEvent::ToggleHide),
                    _ => None,
                };
                if let Some(ev) = ev {
                    CTX.with(|c| {
                        if let Some(ctx) = c.borrow().as_ref() {
                            if ev == PlatformEvent::ToggleHide {
                                let raw = ctx.main_hwnd.load(Ordering::Relaxed);
                                if raw != 0 && IsWindowVisible(raw as HWND) == 0 {
                                    ctx.wake_hidden_window();
                                    ctx.push(PlatformEvent::ShowAndFocus);
                                    return;
                                }
                            }
                            ctx.push(ev);
                        }
                    });
                }
                0
            }
            WM_TRAY => {
                let mouse_msg = (lparam as u32) & 0xFFFF;
                if mouse_msg == WM_LBUTTONUP || mouse_msg == WM_LBUTTONDBLCLK {
                    CTX.with(|c| {
                        if let Some(ctx) = c.borrow().as_ref() {
                            ctx.wake_hidden_window();
                            ctx.push(PlatformEvent::ShowAndFocus);
                        }
                    });
                } else if mouse_msg == WM_RBUTTONUP {
                    show_tray_menu(hwnd);
                }
                0
            }
            WM_CLOSE => {
                PostQuitMessage(0);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn show_tray_menu(hwnd: HWND) {
        let flags = CTX.with(|c| {
            c.borrow()
                .as_ref()
                .map(|ctx| ctx.state_flags.load(Ordering::Relaxed))
                .unwrap_or(0)
        });

        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let ghost_flag = if (flags & STATE_GHOST) != 0 {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let stealth_flag = if (flags & STATE_STEALTH) != 0 {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let taskbar_flag = if (flags & STATE_HIDE_TASKBAR) != 0 {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };

        let items: [(u32, u32, &str); 8] = [
            (MF_STRING, CMD_SHOW_HIDE, "Show / Hide\tCtrl+Shift+H"),
            (MF_STRING, CMD_PLAY_PAUSE, "Play / Pause\tCtrl+Shift+Space"),
            (
                MF_STRING | ghost_flag,
                CMD_GHOST,
                "Ghost Click-Through\tCtrl+Shift+G",
            ),
            (
                MF_STRING | stealth_flag,
                CMD_STEALTH,
                "Hide from Capture (OBS)",
            ),
            (MF_STRING | taskbar_flag, CMD_TASKBAR, "Hide from Taskbar"),
            (MF_SEPARATOR, 0, ""),
            (MF_STRING, CMD_SNAP, "Snap Below Webcam"),
            (MF_STRING, CMD_QUIT, "Quit PhantomCue"),
        ];

        for (style, id, label) in items {
            if style == MF_SEPARATOR {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            } else {
                let text = wide(label);
                AppendMenuW(menu, style, id as usize, text.as_ptr());
            }
        }

        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);

        let chosen = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        ) as u32;

        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        let ev = match chosen {
            CMD_SHOW_HIDE => Some(PlatformEvent::ToggleHide),
            CMD_PLAY_PAUSE => Some(PlatformEvent::TogglePlay),
            CMD_GHOST => Some(PlatformEvent::ToggleGhost),
            CMD_STEALTH => Some(PlatformEvent::ToggleStealth),
            CMD_TASKBAR => Some(PlatformEvent::ToggleHideTaskbar),
            CMD_SNAP => Some(PlatformEvent::SnapWebcam),
            CMD_QUIT => Some(PlatformEvent::Quit),
            _ => None,
        };
        if let Some(ev) = ev {
            CTX.with(|c| {
                if let Some(ctx) = c.borrow().as_ref() {
                    match ev {
                        PlatformEvent::Quit => ctx.trigger_quit(hwnd),
                        PlatformEvent::ToggleHide => {
                            let raw = ctx.main_hwnd.load(Ordering::Relaxed);
                            if raw != 0 && IsWindowVisible(raw as HWND) == 0 {
                                ctx.wake_hidden_window();
                                ctx.push(PlatformEvent::ShowAndFocus);
                            } else {
                                ctx.push(PlatformEvent::ToggleHide);
                            }
                        }
                        _ => ctx.push(ev),
                    }
                }
            });
        }
    }
}
