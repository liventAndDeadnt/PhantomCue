use crate::core::config::AppConfig;
use crate::core::history::TextHistory;
use crate::core::player::PlayerState;
use crate::core::watcher::FileWatcher;
use crate::platform::service::{PlatformEvent, PlatformService, STATE_HIDE_TASKBAR, STATE_STEALTH};
use crate::platform::stealth;
use crate::ui::d2d::{D2dRenderer, RectF, ScriptLayoutCache};
use crate::ui::editor::DirectWriteEditor;
use crate::ui::layout::{
    compute_popover_rect, level_to_px, render_frame, slider_ratio_at, FrameState, HitList, UiTarget,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, KillTimer, PostMessageW, SetTimer, WM_APP,
};

pub const WM_APP_WAKE: u32 = WM_APP + 1;
pub const TIMER_SAVE: usize = 1;
pub const TIMER_CARET: usize = 2;
const SAVE_DEBOUNCE_MS: u32 = 650;
const CARET_BLINK_MS: u32 = 530;

/// Deferred Win32 window commands executed strictly outside any `RefCell` borrow
/// so synchronous `wnd_proc` re-entrancy (`WM_SIZE`, `WM_ACTIVATE`, modal dialogs) can never panic.
pub enum WinCmd {
    SetRect { x: i32, y: i32, w: i32, h: i32 },
    SetTopmost(bool),
    SetClickThrough(bool),
    SetHideTaskbar(bool),
    SetVisible { visible: bool, activate: bool },
    SnapWebcam,
    OpenFileDialog,
    CaptureMouse,
    ReleaseMouse,
    Quit,
}

pub struct PhantomCueApp {
    pub hwnd: HWND,
    pub hwnd_raw: isize,
    pub d2d: D2dRenderer,
    pub config: AppConfig,
    pub history: TextHistory,
    pub player: PlayerState,
    pub script_cache: ScriptLayoutCache,
    pub horiz_cache: Option<(u64, String)>,
    pub editor: DirectWriteEditor,
    pub hits: HitList,
    pub win_cmds: Vec<WinCmd>,

    pub is_editing: bool,
    pub settings_open: bool,
    pub settings_scroll_y: f32,
    pub settings_content_h: f32,
    pub is_maximized: bool,
    restore_rect: Option<RECT>,

    pub window_visible: bool,
    pub stealth_verified: bool,
    pub stealth_error: Option<String>,
    pub ghost_enabled: bool,

    pub pointer: Option<(f32, f32)>,
    pub hovered_target: Option<UiTarget>,
    pub active_drag: Option<UiTarget>,
    pub tracking_mouse_leave: bool,

    pub service: PlatformService,
    pub watcher: FileWatcher,
    pub last_frame: Instant,
    config_dirty: bool,
    script_dirty: bool,
    save_timer_active: bool,
    caret_timer_active: bool,
}

impl PhantomCueApp {
    pub fn new(hwnd: HWND, d2d: D2dRenderer, config: AppConfig) -> Self {
        let hwnd_raw = hwnd.0 as isize;
        let initial_script = config.load_script();
        let history = TextHistory::new(initial_script);

        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut core::ffi::c_void)),
                WM_APP_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        });

        let mut init_flags = 0u8;
        if config.stealth_enabled {
            init_flags |= STATE_STEALTH;
        }
        if config.hide_from_taskbar {
            init_flags |= STATE_HIDE_TASKBAR;
        }
        let service = PlatformService::start(init_flags, Arc::clone(&wake));
        service.set_main_hwnd(hwnd_raw);

        let mut watcher = FileWatcher::new();
        if config.watch_file {
            if let Some(ref p) = config.linked_file {
                watcher.watch(PathBuf::from(p), wake);
            }
        }

        let mut app = Self {
            hwnd,
            hwnd_raw,
            d2d,
            config,
            history,
            player: PlayerState::default(),
            script_cache: ScriptLayoutCache::default(),
            horiz_cache: None,
            editor: DirectWriteEditor::default(),
            hits: HitList::default(),
            win_cmds: Vec::with_capacity(4),
            is_editing: false,
            settings_open: false,
            settings_scroll_y: 0.0,
            settings_content_h: 456.0,
            is_maximized: false,
            restore_rect: None,
            window_visible: true,
            stealth_verified: false,
            stealth_error: None,
            ghost_enabled: false,
            pointer: None,
            hovered_target: None,
            active_drag: None,
            tracking_mouse_leave: false,
            service,
            watcher,
            last_frame: Instant::now(),
            config_dirty: false,
            script_dirty: false,
            save_timer_active: false,
            caret_timer_active: false,
        };

        stealth::apply_embedded_icon(hwnd_raw);
        app.apply_stealth();
        app.sync_surface_and_render();

        app
    }

    pub fn is_actively_scrolling(&self) -> bool {
        self.player.is_playing && !self.is_editing && self.window_visible
    }

    /// Uses `GetWindowRect` directly so DIBSection dimensions always match `UpdateLayeredWindow`.
    pub fn sync_surface_and_render(&mut self) {
        unsafe {
            let mut wr = RECT::default();
            if GetWindowRect(self.hwnd, &mut wr).is_err() {
                return;
            }
            let pw = (wr.right - wr.left).max(1);
            let ph = (wr.bottom - wr.top).max(1);
            let raw_dpi = GetDpiForWindow(self.hwnd);
            let dpi = if raw_dpi == 0 { 96.0 } else { raw_dpi as f32 };
            if !self.d2d.ensure_surface(pw, ph, dpi) {
                return;
            }
        }
        self.render();
    }

    pub fn render(&mut self) {
        if !self.window_visible {
            return;
        }
        let mut st = FrameState {
            config: &self.config,
            history: &self.history,
            player: &mut self.player,
            script_cache: &mut self.script_cache,
            horiz_cache: &mut self.horiz_cache,
            editor: &mut self.editor,
            is_editing: self.is_editing,
            settings_open: self.settings_open,
            settings_scroll_y: &mut self.settings_scroll_y,
            settings_content_h: &mut self.settings_content_h,
            is_maximized: self.is_maximized,
            ghost_enabled: self.ghost_enabled,
            stealth_verified: self.stealth_verified,
            stealth_error: self.stealth_error.as_deref(),
            pointer: self.pointer,
            active_drag: self.active_drag,
        };
        render_frame(&self.d2d, &mut st, &mut self.hits);
        self.d2d.present_layered(self.hwnd);

        if let Some((mx, my)) = self.pointer {
            self.hovered_target = self.hits.hit(mx, my).map(|z| z.target);
        } else {
            self.hovered_target = None;
        }
    }

    pub fn step_playback_and_render(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;

        self.player.step(
            dt,
            self.config.speed_px_per_sec,
            self.config.direction,
            self.config.loop_scroll,
        );
        self.render();
    }

    fn sync_service_flags(&self) {
        self.service.update_state_flags(
            self.ghost_enabled,
            self.config.stealth_enabled && self.stealth_verified,
            self.config.hide_from_taskbar,
        );
    }

    pub fn apply_stealth(&mut self) {
        match stealth::set_capture_excluded(self.hwnd_raw, self.config.stealth_enabled) {
            Ok(()) => {
                self.stealth_error = None;
                self.stealth_verified = self.config.stealth_enabled;
            }
            Err(err) => {
                self.stealth_error = Some(err);
                self.stealth_verified = false;
            }
        }
        self.sync_service_flags();
    }

    pub fn set_ghost(&mut self, enabled: bool) {
        self.ghost_enabled = enabled;
        if enabled {
            self.settings_open = false;
            self.pointer = None;
            self.active_drag = None;
        }
        self.win_cmds.push(WinCmd::SetClickThrough(enabled));
        self.sync_service_flags();
    }

    pub fn request_window_hidden(&mut self, hidden: bool, activate: bool) {
        self.window_visible = !hidden;
        if hidden {
            self.player.is_playing = false;
            self.settings_open = false;
            self.set_caret_timer(false);
        }
        self.win_cmds.push(WinCmd::SetVisible {
            visible: !hidden,
            activate,
        });
    }

    pub fn toggle_maximize(&mut self) {
        unsafe {
            if self.is_maximized {
                self.is_maximized = false;
                if let Some(r) = self.restore_rect.take() {
                    self.win_cmds.push(WinCmd::SetRect {
                        x: r.left,
                        y: r.top,
                        w: (r.right - r.left).max(400),
                        h: (r.bottom - r.top).max(150),
                    });
                }
            } else {
                let mut cur = RECT::default();
                if GetWindowRect(self.hwnd, &mut cur).is_ok() {
                    self.restore_rect = Some(cur);
                }
                let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(mon, &mut mi).as_bool() {
                    self.is_maximized = true;
                    let w = mi.rcWork;
                    self.win_cmds.push(WinCmd::SetRect {
                        x: w.left,
                        y: w.top,
                        w: (w.right - w.left).max(400),
                        h: (w.bottom - w.top).max(150),
                    });
                }
            }
        }
    }

    pub fn toggle_play(&mut self) {
        if self.is_editing {
            return;
        }
        if !self.player.is_playing {
            self.last_frame = Instant::now();
            self.settings_open = false;
            if self.player.progress(self.config.direction) >= 0.995 {
                self.player.reset(self.config.direction);
            }
        }
        self.player.is_playing = !self.player.is_playing;
    }

    fn set_editing(&mut self, editing: bool) {
        self.is_editing = editing;
        if editing {
            self.player.is_playing = false;
            self.settings_open = false;
            self.editor.clamp_cursors(self.history.text());
            self.editor.focused = true;
            self.editor.caret_visible = true;
            self.set_caret_timer(true);
        } else {
            self.set_caret_timer(false);
        }
    }

    pub fn set_caret_timer(&mut self, active: bool) {
        unsafe {
            if active && !self.caret_timer_active {
                let _ = SetTimer(Some(self.hwnd), TIMER_CARET, CARET_BLINK_MS, None);
                self.caret_timer_active = true;
            } else if !active && self.caret_timer_active {
                let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
                self.caret_timer_active = false;
            }
        }
    }

    fn schedule_save(&mut self) {
        if !self.save_timer_active {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_SAVE, SAVE_DEBOUNCE_MS, None);
            }
            self.save_timer_active = true;
        }
    }

    pub fn mark_config_dirty(&mut self) {
        self.config_dirty = true;
        self.schedule_save();
    }

    pub fn mark_script_dirty(&mut self) {
        self.script_dirty = true;
        self.schedule_save();
    }

    pub fn record_window_geometry(&mut self) {
        if self.is_maximized || !self.window_visible {
            return;
        }
        let scale = self.d2d.scale();
        if let Some((pos, size)) = stealth::get_window_outer_pos_size(self.hwnd_raw, scale) {
            let pos_changed = self
                .config
                .window_pos
                .map(|p| (p[0] - pos[0]).abs() > 1.5 || (p[1] - pos[1]).abs() > 1.5)
                .unwrap_or(true);
            let size_changed = (self.config.window_size[0] - size[0]).abs() > 1.5
                || (self.config.window_size[1] - size[1]).abs() > 1.5;
            if pos_changed || size_changed {
                self.config.window_pos = Some(pos);
                self.config.window_size = size;
                self.mark_config_dirty();
            }
        }
    }

    pub fn flush_dirty(&mut self) {
        if self.save_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SAVE);
            }
            self.save_timer_active = false;
        }
        if self.config_dirty {
            self.config.save();
            self.config_dirty = false;
        }
        if self.script_dirty {
            AppConfig::save_script(self.history.text());
            self.script_dirty = false;
        }
    }

    pub fn on_timer(&mut self, timer_id: usize) {
        match timer_id {
            TIMER_SAVE => self.flush_dirty(),
            TIMER_CARET => {
                if self.is_editing && self.editor.focused && self.window_visible {
                    self.editor.caret_visible = !self.editor.caret_visible;
                    self.render();
                } else {
                    self.set_caret_timer(false);
                }
            }
            _ => {}
        }
    }

    pub fn load_selected_file(&mut self, path: PathBuf) {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let content = raw.replace("\r\n", "\n").replace('\r', "\n");
            self.history.commit(content, Instant::now(), true);
            self.editor.caret = 0;
            self.editor.anchor = 0;
            self.editor.scroll_y = 0.0;
            self.player.mark_reset();
            self.config.linked_file = Some(path.to_string_lossy().into_owned());
            self.mark_config_dirty();
            self.mark_script_dirty();
            self.sync_file_watcher();
            self.render();
        }
    }

    fn sync_file_watcher(&mut self) {
        if self.config.watch_file {
            if let Some(ref p) = self.config.linked_file {
                let pb = PathBuf::from(p);
                if self.watcher.watched_path() != Some(&pb) {
                    let h = self.hwnd_raw;
                    self.watcher.watch(
                        pb,
                        Arc::new(move || unsafe {
                            let _ = PostMessageW(
                                Some(HWND(h as *mut core::ffi::c_void)),
                                WM_APP_WAKE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }),
                    );
                }
                return;
            }
        }
        self.watcher.stop();
    }

    pub fn on_app_wake(&mut self) {
        let mut need_redraw = false;

        if let Some(reloaded) = self.watcher.take_reload() {
            let clean = reloaded.replace("\r\n", "\n").replace('\r', "\n");
            if self.history.commit(clean, Instant::now(), true) {
                self.editor.clamp_cursors(self.history.text());
                self.mark_script_dirty();
                need_redraw = true;
            }
        }

        for ev in self.service.drain_events() {
            need_redraw = true;
            match ev {
                PlatformEvent::TogglePlay => self.toggle_play(),
                PlatformEvent::SpeedUp => {
                    self.config.adjust_speed(15.0);
                    self.mark_config_dirty();
                }
                PlatformEvent::SpeedDown => {
                    self.config.adjust_speed(-15.0);
                    self.mark_config_dirty();
                }
                PlatformEvent::SkipBack => {
                    if !self.is_editing {
                        self.player.skip_seconds(
                            -5.0,
                            self.config.speed_px_per_sec,
                            self.config.direction,
                        );
                    }
                }
                PlatformEvent::SkipForward => {
                    if !self.is_editing {
                        self.player.skip_seconds(
                            5.0,
                            self.config.speed_px_per_sec,
                            self.config.direction,
                        );
                    }
                }
                PlatformEvent::Reset => {
                    if !self.is_editing {
                        self.player.mark_reset();
                    }
                }
                PlatformEvent::ToggleGhost => self.set_ghost(!self.ghost_enabled),
                PlatformEvent::ToggleHide => {
                    let vis = stealth::is_window_visible(self.hwnd_raw);
                    self.request_window_hidden(vis, !vis);
                }
                PlatformEvent::ShowAndFocus => {
                    if self.ghost_enabled {
                        self.set_ghost(false);
                    }
                    self.request_window_hidden(false, true);
                }
                PlatformEvent::ToggleStealth => {
                    self.config.stealth_enabled = !self.config.stealth_enabled;
                    self.apply_stealth();
                    self.mark_config_dirty();
                }
                PlatformEvent::ToggleHideTaskbar => {
                    self.config.hide_from_taskbar = !self.config.hide_from_taskbar;
                    self.win_cmds
                        .push(WinCmd::SetHideTaskbar(self.config.hide_from_taskbar));
                    self.sync_service_flags();
                    self.mark_config_dirty();
                }
                PlatformEvent::SnapWebcam => {
                    if self.is_maximized {
                        self.is_maximized = false;
                        self.restore_rect = None;
                    }
                    self.win_cmds.push(WinCmd::SnapWebcam);
                }
                PlatformEvent::Quit => {
                    self.flush_dirty();
                    self.win_cmds.push(WinCmd::Quit);
                    return;
                }
            }
        }

        if need_redraw {
            self.render();
        }
    }

    pub fn hit_target_at(&self, lx: f32, ly: f32) -> Option<UiTarget> {
        self.hits.hit(lx, ly).map(|z| z.target)
    }

    pub fn on_mouse_move(&mut self, lx: f32, ly: f32) {
        let was_outside = self.pointer.is_none();
        self.pointer = Some((lx, ly));

        if let Some(drag) = self.active_drag {
            self.apply_drag_at(drag, lx, ly, false);
            self.render();
            return;
        }

        let new_hover = self.hits.hit(lx, ly).map(|z| z.target);
        let zen_reveal = was_outside && self.config.zen_mode && self.player.is_playing;
        if zen_reveal || new_hover != self.hovered_target {
            self.hovered_target = new_hover;
            self.render();
        }
    }

    pub fn on_mouse_leave(&mut self) {
        self.tracking_mouse_leave = false;
        if self.active_drag.is_some() {
            return;
        }
        self.pointer = None;
        if self.hovered_target.is_some() || (self.config.zen_mode && self.player.is_playing) {
            self.hovered_target = None;
            self.render();
        }
    }

    pub fn on_left_down(&mut self, lx: f32, ly: f32, is_double_click: bool) {
        self.pointer = Some((lx, ly));
        let target = self.hits.hit(lx, ly).map(|z| z.target);

        let Some(target) = target else {
            if self.settings_open {
                self.settings_open = false;
                self.render();
            }
            return;
        };

        if is_double_click {
            match target {
                UiTarget::DragBar => {
                    self.toggle_maximize();
                    return;
                }
                UiTarget::Canvas => {
                    self.toggle_play();
                    self.render();
                    return;
                }
                _ => {}
            }
        }

        match target {
            // DragBar is handled natively by WM_NCHITTEST -> HTCAPTION (no SendMessageW needed)
            UiTarget::DragBar => {}
            UiTarget::WinClose => {
                self.flush_dirty();
                self.win_cmds.push(WinCmd::Quit);
            }
            UiTarget::WinMaximize => self.toggle_maximize(),
            UiTarget::WinMinimize => self.request_window_hidden(true, false),
            UiTarget::RetryStealth => {
                self.config.stealth_enabled = true;
                self.apply_stealth();
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::Canvas => {
                if self.settings_open {
                    self.settings_open = false;
                    self.render();
                }
            }
            UiTarget::DockEdit => {
                self.set_editing(true);
                self.render();
            }
            UiTarget::DockSettings => {
                self.settings_open = !self.settings_open;
                self.render();
            }
            UiTarget::DockRestart => {
                self.player.mark_reset();
                self.render();
            }
            UiTarget::DockPlayPause => {
                self.toggle_play();
                self.render();
            }
            UiTarget::DockSpeedSlider(_)
            | UiTarget::RightScrollbar(_)
            | UiTarget::PopFontSlider(_)
            | UiTarget::PopBgSlider(_)
            | UiTarget::PopScrollbar(_)
            | UiTarget::EdScrollbar
            | UiTarget::EdTextBox => {
                self.win_cmds.push(WinCmd::CaptureMouse);
                self.active_drag = Some(target);
                self.apply_drag_at(target, lx, ly, true);
                self.render();
            }
            UiTarget::PopBody => {}
            UiTarget::PopDir(dir) => {
                if self.config.direction != dir {
                    self.config.direction = dir;
                    self.player.mark_reset();
                    self.mark_config_dirty();
                    self.render();
                }
            }
            UiTarget::PopAlign(align) => {
                if self.config.text_align != align {
                    self.config.text_align = align;
                    self.mark_config_dirty();
                    self.render();
                }
            }
            UiTarget::PopGuide => {
                self.config.show_reading_guide = !self.config.show_reading_guide;
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::PopLoop => {
                self.config.loop_scroll = !self.config.loop_scroll;
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::PopStealth => {
                if self.stealth_error.is_some() {
                    self.config.stealth_enabled = true;
                } else {
                    self.config.stealth_enabled = !self.config.stealth_enabled;
                }
                self.apply_stealth();
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::PopGhost => {
                self.set_ghost(!self.ghost_enabled);
                self.render();
            }
            UiTarget::PopPin => {
                self.config.always_on_top = !self.config.always_on_top;
                self.win_cmds
                    .push(WinCmd::SetTopmost(self.config.always_on_top));
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::PopZen => {
                self.config.zen_mode = !self.config.zen_mode;
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::PopTaskbar => {
                self.config.hide_from_taskbar = !self.config.hide_from_taskbar;
                self.win_cmds
                    .push(WinCmd::SetHideTaskbar(self.config.hide_from_taskbar));
                self.sync_service_flags();
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::PopSnapWebcam => {
                if self.is_maximized {
                    self.is_maximized = false;
                    self.restore_rect = None;
                }
                self.win_cmds.push(WinCmd::SnapWebcam);
            }
            UiTarget::EdUndo => {
                if self.history.undo() {
                    self.editor.clamp_cursors(self.history.text());
                    self.mark_script_dirty();
                    self.render();
                }
            }
            UiTarget::EdRedo => {
                if self.history.redo() {
                    self.editor.clamp_cursors(self.history.text());
                    self.mark_script_dirty();
                    self.render();
                }
            }
            UiTarget::EdOpenFile => {
                self.win_cmds.push(WinCmd::OpenFileDialog);
            }
            UiTarget::EdWatchToggle => {
                self.config.watch_file = !self.config.watch_file;
                self.sync_file_watcher();
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::EdUnlink => {
                self.config.linked_file = None;
                self.watcher.stop();
                self.mark_config_dirty();
                self.render();
            }
            UiTarget::EdClear => {
                if !self.history.text().is_empty() {
                    self.history.commit(String::new(), Instant::now(), true);
                    self.editor.caret = 0;
                    self.editor.anchor = 0;
                    self.editor.scroll_y = 0.0;
                    self.mark_script_dirty();
                    self.render();
                }
            }
            UiTarget::EdDone => {
                self.set_editing(false);
                self.render();
            }
        }
    }

    pub fn on_left_up(&mut self) {
        if self.active_drag.is_some() {
            self.active_drag = None;
            self.editor.dragging_text = false;
            self.editor.dragging_scroll = None;
            self.win_cmds.push(WinCmd::ReleaseMouse);
            self.render();
        }
    }

    fn apply_drag_at(&mut self, target: UiTarget, lx: f32, ly: f32, initial: bool) {
        match target {
            UiTarget::DockSpeedSlider(b) => {
                let t = slider_ratio_at(b.to_rect(), lx);
                let raw_level = 0.5 + t * 9.5;
                let snapped = (raw_level * 2.0).round() / 2.0;
                let lvl = if (raw_level - snapped).abs() < 0.08 {
                    snapped
                } else {
                    raw_level
                };
                self.config.speed_px_per_sec = level_to_px(lvl);
                self.mark_config_dirty();
            }
            UiTarget::PopFontSlider(b) => {
                let t = slider_ratio_at(b.to_rect(), lx);
                let next =
                    (AppConfig::MIN_FONT + t * (AppConfig::MAX_FONT - AppConfig::MIN_FONT)).round();
                if (next - self.config.font_size).abs() >= 0.5 {
                    self.config.font_size = next;
                    self.mark_config_dirty();
                }
            }
            UiTarget::PopBgSlider(b) => {
                let t = slider_ratio_at(b.to_rect(), lx);
                let pct = (t * 100.0).round();
                self.config.bg_opacity = (pct / 100.0).clamp(0.0, 1.0);
                self.config.is_transparent = pct <= 0.5;
                self.mark_config_dirty();
            }
            UiTarget::RightScrollbar(b) => {
                let track: RectF = b.to_rect();
                let vis_ratio = (self.player.viewport_extent
                    / (self.player.content_extent + self.player.viewport_extent).max(1.0))
                .clamp(0.12, 0.72);
                let thumb_h = (track.height() * vis_ratio).max(24.0);
                let travel = (track.height() - thumb_h).max(1.0);
                let ratio = ((ly - track.top - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
                self.player.seek_progress(ratio, self.config.direction);
            }
            UiTarget::PopScrollbar(b) => {
                let track = b.to_rect();
                let view_h = track.height().max(40.0);
                let max_s = (self.settings_content_h - view_h).max(0.0);
                if max_s > 0.5 {
                    let ratio = (view_h / self.settings_content_h).clamp(0.15, 0.85);
                    let thumb_h = (view_h * ratio).max(22.0);
                    let travel = (view_h - thumb_h).max(1.0);
                    let t = ((ly - track.top - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
                    self.settings_scroll_y = t * max_s;
                }
            }
            UiTarget::EdScrollbar => {
                self.editor.on_scrollbar_drag(ly, initial);
            }
            UiTarget::EdTextBox => {
                if initial {
                    let shift = is_key_down(VK_SHIFT.0);
                    self.editor
                        .on_mouse_down_text(self.history.text(), lx, ly, shift);
                } else {
                    self.editor.on_mouse_drag_text(self.history.text(), lx, ly);
                }
            }
            _ => {}
        }
    }

    pub fn on_mouse_wheel(&mut self, wheel_delta: i16) {
        let lines = (wheel_delta as f32) / 120.0;
        if self.is_editing {
            self.editor.on_wheel(lines);
            self.render();
            return;
        }

        if self.settings_open {
            let (ww, wh) = self.d2d.logical_size();
            let pr = compute_popover_rect(ww, wh, self.settings_content_h);
            if let Some((mx, my)) = self.pointer {
                if pr.contains(mx, my) {
                    let view_h = (pr.height() - 24.0).max(40.0);
                    let max_s = (self.settings_content_h - view_h).max(0.0);
                    self.settings_scroll_y =
                        (self.settings_scroll_y - lines * 32.0).clamp(0.0, max_s);
                    self.render();
                    return;
                }
            }
        }

        self.player.nudge(lines * 42.0, self.config.direction);
        self.render();
    }

    pub fn on_key_down(&mut self, vk: u16) {
        if self.is_editing {
            if vk == VK_ESCAPE.0 {
                self.set_editing(false);
                self.render();
                return;
            }
            let ctrl = is_key_down(VK_CONTROL.0);
            let shift = is_key_down(VK_SHIFT.0);
            let (redraw, mutated) = self.editor.on_key_down(
                vk,
                ctrl,
                shift,
                &mut self.history,
                self.hwnd_raw,
                Instant::now(),
            );
            if mutated {
                self.mark_script_dirty();
            }
            if redraw || mutated {
                self.render();
                self.editor.ensure_caret_visible(self.history.text());
                self.render();
            }
            return;
        }

        if vk == VK_ESCAPE.0 && self.settings_open {
            self.settings_open = false;
            self.render();
        } else if vk == VK_SPACE.0 {
            self.toggle_play();
            self.render();
        } else if vk == VK_UP.0 {
            self.config.adjust_speed(15.0);
            self.mark_config_dirty();
            self.render();
        } else if vk == VK_DOWN.0 {
            self.config.adjust_speed(-15.0);
            self.mark_config_dirty();
            self.render();
        } else if vk == VK_LEFT.0 {
            self.player
                .skip_seconds(-5.0, self.config.speed_px_per_sec, self.config.direction);
            self.render();
        } else if vk == VK_RIGHT.0 {
            self.player
                .skip_seconds(5.0, self.config.speed_px_per_sec, self.config.direction);
            self.render();
        } else if vk == b'R' as u16 {
            self.player.mark_reset();
            self.render();
        }
    }

    pub fn on_char(&mut self, ch: char) {
        if !self.is_editing || is_key_down(VK_CONTROL.0) {
            return;
        }
        if self.editor.on_char(ch, &mut self.history, Instant::now()) {
            self.mark_script_dirty();
            self.render();
            self.editor.ensure_caret_visible(self.history.text());
            self.render();
        }
    }
}

fn is_key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}
