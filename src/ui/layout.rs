use crate::core::config::{AppConfig, ScrollDirection, TextAlign};
use crate::core::history::TextHistory;
use crate::core::player::{format_timecode, to_horizontal_text, PlayerState};
use crate::ui::d2d::{
    rgb, rgba, D2dRenderer, DockIcon, RectF, ScriptLayoutCache, WindowIcon, COL_ACCENT,
    COL_ACCENT_HOVER, COL_BORDER, COL_BORDER_ACTIVE, COL_DANGER, COL_DOCK_BG, COL_POPOVER_BG,
    COL_SHADOW, COL_SURFACE_ACTIVE, COL_SURFACE_HOVER, COL_SURFACE_IDLE, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use crate::ui::editor::DirectWriteEditor;
use std::path::Path;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTarget {
    WinClose,
    WinMaximize,
    WinMinimize,
    RetryStealth,
    DragBar,

    Canvas,
    RightScrollbar(RectFBounds),

    DockEdit,
    DockSettings,
    DockSpeedSlider(RectFBounds),
    DockRestart,
    DockPlayPause,

    PopBody,
    PopScrollbar(RectFBounds),
    PopFontSlider(RectFBounds),
    PopBgSlider(RectFBounds),
    PopDir(ScrollDirection),
    PopAlign(TextAlign),
    PopGuide,
    PopLoop,
    PopStealth,
    PopGhost,
    PopPin,
    PopZen,
    PopTaskbar,
    PopSnapWebcam,

    EdUndo,
    EdRedo,
    EdOpenFile,
    EdWatchToggle,
    EdUnlink,
    EdClear,
    EdDone,
    EdTextBox,
    EdScrollbar,
}

/// Integer-quantized bounds stored inside `UiTarget` so `PartialEq`/`Eq` stay trivial for slider tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectFBounds {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl RectFBounds {
    pub fn from_rect(rect: RectF) -> Self {
        Self {
            l: (rect.left * 10.0).round() as i32,
            t: (rect.top * 10.0).round() as i32,
            r: (rect.right * 10.0).round() as i32,
            b: (rect.bottom * 10.0).round() as i32,
        }
    }

    pub fn to_rect(self) -> RectF {
        RectF::new(
            self.l as f32 / 10.0,
            self.t as f32 / 10.0,
            self.r as f32 / 10.0,
            self.b as f32 / 10.0,
        )
    }
}

pub struct HitZone {
    pub rect: RectF,
    pub target: UiTarget,
    pub tooltip: Option<&'static str>,
}

#[derive(Default)]
pub struct HitList {
    zones: Vec<HitZone>,
}

impl HitList {
    pub fn clear(&mut self) {
        self.zones.clear();
    }

    pub fn push(&mut self, rect: RectF, target: UiTarget, tooltip: Option<&'static str>) {
        self.zones.push(HitZone {
            rect,
            target,
            tooltip,
        });
    }

    /// Top-most registered element wins (reverse iteration matches visual z-order).
    pub fn hit(&self, x: f32, y: f32) -> Option<&HitZone> {
        self.zones.iter().rev().find(|z| z.rect.contains(x, y))
    }
}

pub fn px_to_level(px_per_sec: f32) -> f32 {
    (px_per_sec / 30.0).clamp(0.5, 10.0)
}

pub fn level_to_px(level: f32) -> f32 {
    (level * 30.0).clamp(AppConfig::MIN_SPEED, AppConfig::MAX_SPEED)
}

pub struct FrameState<'a> {
    pub config: &'a AppConfig,
    pub history: &'a TextHistory,
    pub player: &'a mut PlayerState,
    pub script_cache: &'a mut ScriptLayoutCache,
    pub horiz_cache: &'a mut Option<(u64, String)>,
    pub editor: &'a mut DirectWriteEditor,
    pub is_editing: bool,
    pub settings_open: bool,
    pub settings_scroll_y: &'a mut f32,
    pub settings_content_h: &'a mut f32,
    pub is_maximized: bool,
    pub ghost_enabled: bool,
    pub stealth_verified: bool,
    pub stealth_error: Option<&'a str>,
    pub pointer: Option<(f32, f32)>,
    pub active_drag: Option<UiTarget>,
}

pub fn render_frame(d2d: &D2dRenderer, st: &mut FrameState<'_>, hits: &mut HitList) {
    hits.clear();
    let (win_w, win_h) = d2d.logical_size();
    if win_w < 10.0 || win_h < 10.0 {
        return;
    }

    let pointer_in_win = st.pointer.is_some();
    let zen_hidden = !st.is_editing
        && !st.settings_open
        && st.config.zen_mode
        && st.player.is_playing
        && !pointer_in_win;

    // Clear layered background with exact per-pixel alpha.
    // When transparent (0%) and Ghost Mode is OFF, use alpha 1/255 (visually invisible)
    // so the user can still hover/double-click/wheel-scroll over empty space.
    let raw_alpha = if st.is_editing {
        246u8
    } else {
        st.config.effective_bg_alpha()
    };
    let clear_a = if raw_alpha == 0 {
        if st.ghost_enabled {
            0.0
        } else {
            1.0 / 255.0
        }
    } else {
        (raw_alpha as f32) / 255.0
    };

    let hit_floor_a = if st.ghost_enabled { 0.0 } else { 1.0 / 255.0 };
    unsafe {
        d2d.rt.BeginDraw();
        d2d.rt.Clear(Some(&rgba(0, 0, 0, hit_floor_a)));
    }

    let corner_r = if st.is_maximized { 0.0 } else { 7.0 };
    if corner_r > 0.0 {
        d2d.fill_rounded(
            RectF::new(0.0, 0.0, win_w, win_h),
            corner_r,
            rgba(14, 14, 17, clear_a),
        );
    } else {
        d2d.fill_rect(
            RectF::new(0.0, 0.0, win_w, win_h),
            rgba(14, 14, 17, clear_a),
        );
    }

    // Determine currently hovered target from pointer (computed dynamically as we draw? Better:
    // draw bottom-to-top and check hover directly against rect + popup occlusion!).
    let pop_rect = if !st.is_editing && !zen_hidden && st.settings_open {
        Some(compute_popover_rect(win_w, win_h, *st.settings_content_h))
    } else {
        None
    };

    let ptr_pos = st.pointer;
    let is_hovered = move |r: RectF, blocked_by_pop: bool| -> bool {
        let Some((mx, my)) = ptr_pos else {
            return false;
        };
        if blocked_by_pop {
            if let Some(pr) = pop_rect {
                if pr.contains(mx, my) {
                    return false;
                }
            }
        }
        r.contains(mx, my)
    };

    // 1. Main Area: Script Editor OR Cached Teleprompter Viewport
    if st.is_editing {
        draw_editor_view(d2d, st, hits, win_w, win_h, &is_hovered);
    } else {
        draw_prompter_viewport(
            d2d,
            st,
            hits,
            win_w,
            win_h,
            raw_alpha,
            zen_hidden,
            &is_hovered,
        );
    }

    // 2. Minimal Top Overlay Strip
    if !zen_hidden {
        draw_top_overlay(d2d, st, hits, win_w, &is_hovered);
    }

    // 3. Minimal Centered Floating Bottom Dock
    if !st.is_editing && !zen_hidden {
        draw_floating_dock(d2d, st, hits, win_w, win_h, &is_hovered);
    }

    // 4. Solid Opaque Settings Popover
    if let Some(pr) = pop_rect {
        draw_settings_popover(d2d, st, hits, pr);
    }

    // 5. Outer subtle window border & bottom-right resize grip
    if !st.player.is_playing || pointer_in_win || raw_alpha > 20 || st.is_editing {
        let border_a = if raw_alpha == 0 { 0.22 } else { 0.34 };
        let br = RectF::new(0.5, 0.5, win_w - 0.5, win_h - 0.5);
        if corner_r > 0.0 {
            d2d.stroke_rounded(br, corner_r, rgba(88, 88, 100, border_a), 1.0);
        } else {
            d2d.stroke_rect(br, rgba(88, 88, 100, border_a), 1.0);
        }
    }
    if !st.ghost_enabled
        && !st.is_maximized
        && !zen_hidden
        && (!st.player.is_playing || pointer_in_win)
    {
        let grip = rgba(155, 155, 168, 0.38);
        for off in [4.5, 8.5] {
            d2d.draw_line(
                win_w - off,
                win_h - 2.0,
                win_w - 2.0,
                win_h - off,
                grip,
                1.2,
            );
        }
    }

    // 6. Quiet hover tooltip
    if st.active_drag.is_none() {
        if let Some((mx, my)) = st.pointer {
            if let Some(zone) = hits.hit(mx, my) {
                if let Some(tip) = zone.tooltip {
                    draw_tooltip(d2d, tip, mx, my, win_w, win_h);
                }
            }
        }
    }

    unsafe {
        let _ = d2d.rt.EndDraw(None, None);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_prompter_viewport(
    d2d: &D2dRenderer,
    st: &mut FrameState<'_>,
    hits: &mut HitList,
    win_w: f32,
    win_h: f32,
    bg_alpha: u8,
    zen_hidden: bool,
    is_hovered: &dyn Fn(RectF, bool) -> bool,
) {
    let horizontal = st.config.direction.is_horizontal();
    let scroll_reserve = if horizontal { 0.0 } else { 20.0 };
    let canvas_rect = RectF::new(0.0, 0.0, (win_w - scroll_reserve).max(40.0), win_h);
    hits.push(canvas_rect, UiTarget::Canvas, None);

    let h_margin = st
        .config
        .h_margin
        .clamp(14.0, (canvas_rect.width() * 0.35).max(14.0));
    let wrap_w = if horizontal {
        0.0
    } else {
        (canvas_rect.width() - h_margin * 2.0).max(80.0)
    };

    let rev = st.history.revision();
    if horizontal {
        let needs_rebuild = st
            .horiz_cache
            .as_ref()
            .map(|(r, _)| *r != rev)
            .unwrap_or(true);
        if needs_rebuild {
            *st.horiz_cache = Some((rev, to_horizontal_text(st.history.text())));
        }
    }
    let horiz_ref = st.horiz_cache.as_ref().map(|(_, s)| s.as_str());

    let _ = d2d.ensure_script_layout(
        st.script_cache,
        rev,
        st.history.text(),
        horiz_ref,
        st.config.font_size,
        st.config.line_height,
        wrap_w,
        st.config.text_align,
        horizontal,
    );

    let content_extent = st.script_cache.content_extent;
    let viewport_extent = if horizontal { win_w } else { win_h };
    st.player
        .update_metrics(st.config.direction, content_extent, viewport_extent);

    // Subtle eye-line reading guide at 30% height
    if !horizontal && st.config.show_reading_guide {
        let gy = (win_h * 0.30).round();
        d2d.draw_line(
            12.0,
            gy,
            canvas_rect.right - 12.0,
            gy,
            rgba(52, 160, 198, 0.22),
            1.0,
        );
        d2d.draw_line(2.0, gy, 8.0, gy, rgba(52, 160, 198, 0.60), 2.0);
    }

    if let Some(ref layout) = st.script_cache.layout {
        let (dx, dy) = if horizontal {
            let y = (win_h - st.config.font_size * 1.35) * 0.5;
            (st.player.position, y)
        } else {
            (h_margin, st.player.position)
        };

        // Single IDWriteTextLayout draws both crisp drop-shadow and foreground with zero duplicate layout
        if bg_alpha < 140 {
            d2d.draw_layout(dx + 1.3, dy + 1.3, layout, COL_SHADOW);
            d2d.draw_layout(dx - 0.8, dy + 0.8, layout, COL_SHADOW);
        }
        d2d.draw_layout(dx, dy, layout, COL_TEXT_PRIMARY);
    }

    // Right-edge slim scrubbable scrollbar
    if !zen_hidden && !horizontal && content_extent > 10.0 {
        let top = 34.0;
        let bottom = (win_h - 12.0).max(top + 24.0);
        let hit_rect = RectF::new(win_w - 14.0, top, win_w - 1.0, bottom);
        let bounds = RectFBounds::from_rect(hit_rect);
        let target = UiTarget::RightScrollbar(bounds);
        hits.push(hit_rect, target, None);

        let active = is_hovered(hit_rect, true)
            || matches!(st.active_drag, Some(UiTarget::RightScrollbar(_)));
        let track_h = (bottom - top).max(1.0);
        let vis_ratio =
            (viewport_extent / (content_extent + viewport_extent).max(1.0)).clamp(0.12, 0.72);
        let thumb_h = (track_h * vis_ratio).max(24.0);
        let travel = (track_h - thumb_h).max(1.0);
        let thumb_y = top + st.player.progress(st.config.direction) * travel;

        let bar_w = if active { 6.0 } else { 4.5 };
        let bar_x = win_w - 3.5 - bar_w;
        d2d.fill_rounded(
            RectF::from_pos_size(bar_x, top, bar_w, track_h),
            3.0,
            rgba(255, 255, 255, 0.06),
        );
        let thumb_col = if active {
            rgba(214, 214, 226, 0.86)
        } else {
            rgba(150, 150, 164, 0.56)
        };
        d2d.fill_rounded(
            RectF::from_pos_size(bar_x, thumb_y, bar_w, thumb_h),
            3.0,
            thumb_col,
        );
    } else if zen_hidden {
        let prog = st.player.progress(st.config.direction);
        let bw = win_w * prog;
        if bw > 0.5 {
            d2d.fill_rect(
                RectF::new(0.0, win_h - 2.0, bw, win_h),
                rgba(52, 160, 198, 0.60),
            );
        }
    }
}

fn draw_top_overlay(
    d2d: &D2dRenderer,
    st: &FrameState<'_>,
    hits: &mut HitList,
    win_w: f32,
    is_hovered: &dyn Fn(RectF, bool) -> bool,
) {
    let bar_h = 30.0;
    let drag_rect = RectF::new(0.0, 0.0, (win_w - 94.0).max(20.0), bar_h);
    hits.push(drag_rect, UiTarget::DragBar, None);

    d2d.draw_logo(RectF::from_pos_size(10.0, 7.5, 15.0, 15.0));

    let title = if st.is_editing {
        "PhantomCue  Editor"
    } else {
        "PhantomCue"
    };
    let title_w = if st.is_editing { 118.0 } else { 74.0 };
    d2d.draw_text(
        title,
        &d2d.fmt_ui_11,
        RectF::from_pos_size(31.0, 0.0, title_w, bar_h),
        COL_TEXT_MUTED,
        0,
        true,
    );

    let mut status_x = 31.0 + title_w + 4.0;
    if st.stealth_error.is_some() {
        let badge = RectF::from_pos_size(status_x, 6.0, 62.0, 18.0);
        d2d.fill_rounded(badge, 3.0, COL_DANGER);
        d2d.draw_text(
            "EXPOSED",
            &d2d.fmt_ui_10,
            badge,
            rgb(255, 255, 255),
            1,
            true,
        );
        hits.push(
            badge,
            UiTarget::RetryStealth,
            Some("Capture exclusion failed. Click to retry."),
        );
        status_x += 68.0;
    } else {
        let dot_hit = RectF::from_pos_size(status_x, 8.0, 14.0, 14.0);
        let (dcx, dcy) = dot_hit.center();
        if st.config.stealth_enabled && st.stealth_verified {
            d2d.fill_circle(dcx, dcy, 3.2, COL_ACCENT);
        } else {
            d2d.stroke_circle(dcx, dcy, 3.2, COL_TEXT_MUTED, 1.2);
        }
        status_x += 18.0;
    }

    if st.ghost_enabled {
        d2d.draw_text(
            "Ghost ON (Ctrl+Shift+G)",
            &d2d.fmt_ui_10,
            RectF::from_pos_size(status_x, 0.0, 150.0, bar_h),
            COL_TEXT_PRIMARY,
            0,
            true,
        );
    }

    // Top-right window controls (_, [], X)
    let close_r = RectF::from_pos_size(win_w - 32.0, 3.0, 28.0, 24.0);
    let max_r = RectF::from_pos_size(win_w - 62.0, 3.0, 28.0, 24.0);
    let min_r = RectF::from_pos_size(win_w - 92.0, 3.0, 28.0, 24.0);

    d2d.draw_window_icon(min_r, WindowIcon::Minimize, is_hovered(min_r, false));
    d2d.draw_window_icon(
        max_r,
        WindowIcon::Maximize(st.is_maximized),
        is_hovered(max_r, false),
    );
    d2d.draw_window_icon(close_r, WindowIcon::Close, is_hovered(close_r, false));

    hits.push(
        min_r,
        UiTarget::WinMinimize,
        Some("Hide to System Tray (Ctrl+Shift+H)"),
    );
    hits.push(
        max_r,
        UiTarget::WinMaximize,
        Some(if st.is_maximized {
            "Restore"
        } else {
            "Maximize"
        }),
    );
    hits.push(close_r, UiTarget::WinClose, Some("Quit"));
}

fn draw_floating_dock(
    d2d: &D2dRenderer,
    st: &FrameState<'_>,
    hits: &mut HitList,
    win_w: f32,
    win_h: f32,
    is_hovered: &dyn Fn(RectF, bool) -> bool,
) {
    let slider_w = (win_w - 250.0).clamp(90.0, 150.0);
    let dock_w = 20.0 + 30.0 + 6.0 + 30.0 + 10.0 + slider_w + 6.0 + 28.0 + 6.0 + 30.0 + 6.0 + 30.0;
    let dock_h = 40.0;
    let dock_x = ((win_w - dock_w) * 0.5).round();
    let dock_y = (win_h - 14.0 - dock_h).round();
    let dock_rect = RectF::from_pos_size(dock_x, dock_y, dock_w, dock_h);

    d2d.fill_rounded(dock_rect, 8.0, COL_DOCK_BG);
    d2d.stroke_rounded(dock_rect, 8.0, COL_BORDER, 1.0);

    let mut cx = dock_x + 10.0;
    let btn_y = dock_y + 6.0;

    let edit_r = RectF::from_pos_size(cx, btn_y, 30.0, 28.0);
    d2d.draw_dock_icon(edit_r, DockIcon::Edit, false, is_hovered(edit_r, false));
    hits.push(edit_r, UiTarget::DockEdit, Some("Edit script or open file"));
    cx += 36.0;

    let set_r = RectF::from_pos_size(cx, btn_y, 30.0, 28.0);
    d2d.draw_dock_icon(
        set_r,
        DockIcon::Settings,
        st.settings_open,
        is_hovered(set_r, false),
    );
    hits.push(set_r, UiTarget::DockSettings, Some("Settings"));
    cx += 40.0;

    // Speed slider (0.5 .. 10.0)
    let slider_r = RectF::from_pos_size(cx, dock_y + 9.0, slider_w, 22.0);
    let level = px_to_level(st.config.speed_px_per_sec);
    let slider_active =
        is_hovered(slider_r, false) || matches!(st.active_drag, Some(UiTarget::DockSpeedSlider(_)));
    draw_slim_slider(d2d, slider_r, level, 0.5, 10.0, slider_active);
    hits.push(
        slider_r,
        UiTarget::DockSpeedSlider(RectFBounds::from_rect(slider_r)),
        Some("Scroll speed (Up/Down or Ctrl+Shift+Up/Down)"),
    );
    cx += slider_w + 6.0;

    let level_txt = if (level - level.round()).abs() < 0.05 {
        format!("{:.0}", level.round())
    } else {
        format!("{level:.1}")
    };
    d2d.draw_text(
        &level_txt,
        &d2d.fmt_mono_12,
        RectF::from_pos_size(cx, dock_y, 28.0, dock_h),
        COL_TEXT_PRIMARY,
        1,
        true,
    );
    cx += 34.0;

    let rst_r = RectF::from_pos_size(cx, btn_y, 30.0, 28.0);
    d2d.draw_dock_icon(rst_r, DockIcon::Restart, false, is_hovered(rst_r, false));
    hits.push(
        rst_r,
        UiTarget::DockRestart,
        Some("Restart from beginning (R or Ctrl+Shift+R)"),
    );
    cx += 36.0;

    let play_r = RectF::from_pos_size(cx, btn_y, 30.0, 28.0);
    let play_icon = if st.player.is_playing {
        DockIcon::Pause
    } else {
        DockIcon::Play
    };
    d2d.draw_dock_icon(
        play_r,
        play_icon,
        st.player.is_playing,
        is_hovered(play_r, false),
    );
    hits.push(
        play_r,
        UiTarget::DockPlayPause,
        Some("Play / Pause (Space or Ctrl+Shift+Space)"),
    );
}

pub fn compute_popover_rect(win_w: f32, win_h: f32, desired_content_h: f32) -> RectF {
    let pop_w = 300.0_f32.min((win_w - 24.0).max(230.0));
    let max_h = (win_h - 98.0).max(110.0);
    let wanted_h = (desired_content_h + 24.0).max(160.0);
    let pop_h = wanted_h.min(max_h);
    let x = ((win_w - pop_w) * 0.5).round();
    let y = (win_h - 62.0 - pop_h).max(32.0).round();
    RectF::from_pos_size(x, y, pop_w, pop_h)
}

fn draw_settings_popover(
    d2d: &D2dRenderer,
    st: &mut FrameState<'_>,
    hits: &mut HitList,
    pop_rect: RectF,
) {
    d2d.fill_rounded(pop_rect, 8.0, COL_POPOVER_BG);
    d2d.stroke_rounded(pop_rect, 8.0, COL_BORDER, 1.0);
    hits.push(pop_rect, UiTarget::PopBody, None);

    let view_top = pop_rect.top + 12.0;
    let view_bottom = pop_rect.bottom - 12.0;
    let view_h = (view_bottom - view_top).max(40.0);

    // Total logical height of settings items
    let show_vert_opts = !st.config.direction.is_horizontal();
    let content_h = if show_vert_opts { 456.0 } else { 400.0 };
    *st.settings_content_h = content_h;

    let max_scroll = (content_h - view_h).max(0.0);
    *st.settings_scroll_y = st.settings_scroll_y.clamp(0.0, max_scroll);
    let needs_scroll = max_scroll > 0.5;

    // Dedicated right gutter when scrollable so scrollbar NEVER touches text or switches
    let pad_l = pop_rect.left + 12.0;
    let pad_r = if needs_scroll {
        pop_rect.right - 20.0
    } else {
        pop_rect.right - 12.0
    };
    let cw = (pad_r - pad_l).max(160.0);

    let clip = RectF::new(
        pop_rect.left + 2.0,
        view_top,
        pop_rect.right - 2.0,
        view_bottom,
    );
    d2d.push_clip(clip);

    let pointer = st.pointer;
    let in_clip = |r: RectF| -> bool {
        let Some((mx, my)) = pointer else {
            return false;
        };
        clip.contains(mx, my) && r.contains(mx, my)
    };
    let mut push_clipped = |r: RectF, target: UiTarget| {
        let top = r.top.max(clip.top);
        let bot = r.bottom.min(clip.bottom);
        if bot > top {
            hits.push(RectF::new(r.left, top, r.right, bot), target, None);
        }
    };

    let mut y = view_top - *st.settings_scroll_y;

    // Header + elapsed / total / WPM
    d2d.draw_text(
        "Settings",
        &d2d.fmt_ui_12_bold,
        RectF::from_pos_size(pad_l, y, 80.0, 18.0),
        COL_TEXT_PRIMARY,
        0,
        true,
    );
    let elapsed = format_timecode(
        st.player
            .elapsed_seconds(st.config.speed_px_per_sec, st.config.direction),
    );
    let total = format_timecode(st.player.total_seconds(st.config.speed_px_per_sec));
    let wpm = st
        .player
        .estimated_wpm(st.history.word_count(), st.config.speed_px_per_sec);
    let meta = if wpm > 0 {
        format!("{elapsed} / {total} ({wpm} WPM)")
    } else {
        format!("{elapsed} / {total}")
    };
    d2d.draw_text(
        &meta,
        &d2d.fmt_mono_10,
        RectF::from_pos_size(pad_l + 75.0, y, cw - 75.0, 18.0),
        COL_TEXT_MUTED,
        2,
        true,
    );
    y += 23.0;
    d2d.draw_line(pad_l, y, pad_r, y, COL_BORDER, 1.0);
    y += 8.0;

    // Font Size
    d2d.draw_text(
        "Font Size",
        &d2d.fmt_ui_12,
        RectF::from_pos_size(pad_l, y, 120.0, 18.0),
        COL_TEXT_PRIMARY,
        0,
        true,
    );
    d2d.draw_text(
        &format!("{:.0} pt", st.config.font_size),
        &d2d.fmt_mono_11,
        RectF::from_pos_size(pad_l, y, cw, 18.0),
        COL_TEXT_SECONDARY,
        2,
        true,
    );
    y += 18.0;
    let font_r = RectF::from_pos_size(pad_l, y, cw, 20.0);
    let font_act = in_clip(font_r) || matches!(st.active_drag, Some(UiTarget::PopFontSlider(_)));
    draw_slim_slider(
        d2d,
        font_r,
        st.config.font_size,
        AppConfig::MIN_FONT,
        AppConfig::MAX_FONT,
        font_act,
    );
    push_clipped(
        font_r,
        UiTarget::PopFontSlider(RectFBounds::from_rect(font_r)),
    );
    y += 24.0;

    // Background Opacity
    let op_pct = if st.config.is_transparent {
        0.0
    } else {
        st.config.bg_opacity * 100.0
    };
    let op_txt = if op_pct <= 0.5 {
        "Transparent".to_string()
    } else {
        format!("{op_pct:.0}%")
    };
    d2d.draw_text(
        "Background",
        &d2d.fmt_ui_12,
        RectF::from_pos_size(pad_l, y, 120.0, 18.0),
        COL_TEXT_PRIMARY,
        0,
        true,
    );
    d2d.draw_text(
        &op_txt,
        &d2d.fmt_mono_11,
        RectF::from_pos_size(pad_l, y, cw, 18.0),
        COL_TEXT_SECONDARY,
        2,
        true,
    );
    y += 18.0;
    let bg_r = RectF::from_pos_size(pad_l, y, cw, 20.0);
    let bg_act = in_clip(bg_r) || matches!(st.active_drag, Some(UiTarget::PopBgSlider(_)));
    draw_slim_slider(d2d, bg_r, op_pct, 0.0, 100.0, bg_act);
    push_clipped(bg_r, UiTarget::PopBgSlider(RectFBounds::from_rect(bg_r)));
    y += 26.0;

    // Direction segmented row
    d2d.draw_text(
        "Direction",
        &d2d.fmt_ui_12,
        RectF::from_pos_size(pad_l, y, 80.0, 22.0),
        COL_TEXT_PRIMARY,
        0,
        true,
    );
    let mut bx = pad_r;
    for dir in ScrollDirection::all().into_iter().rev() {
        let bw = match dir {
            ScrollDirection::Up => 30.0,
            ScrollDirection::Down => 44.0,
            ScrollDirection::Left => 36.0,
            ScrollDirection::Right => 42.0,
        };
        bx -= bw;
        let br = RectF::from_pos_size(bx, y, bw, 22.0);
        draw_seg_btn(
            d2d,
            br,
            dir.label(),
            st.config.direction == dir,
            in_clip(br),
        );
        push_clipped(br, UiTarget::PopDir(dir));
        bx -= 4.0;
    }
    y += 28.0;

    if show_vert_opts {
        d2d.draw_text(
            "Alignment",
            &d2d.fmt_ui_12,
            RectF::from_pos_size(pad_l, y, 90.0, 22.0),
            COL_TEXT_PRIMARY,
            0,
            true,
        );
        let center_r = RectF::from_pos_size(pad_r - 50.0, y, 50.0, 22.0);
        let left_r = RectF::from_pos_size(pad_r - 92.0, y, 38.0, 22.0);
        draw_seg_btn(
            d2d,
            left_r,
            TextAlign::Left.label(),
            st.config.text_align == TextAlign::Left,
            in_clip(left_r),
        );
        draw_seg_btn(
            d2d,
            center_r,
            TextAlign::Center.label(),
            st.config.text_align == TextAlign::Center,
            in_clip(center_r),
        );
        push_clipped(left_r, UiTarget::PopAlign(TextAlign::Left));
        push_clipped(center_r, UiTarget::PopAlign(TextAlign::Center));
        y += 28.0;

        let sw_r = draw_switch_row(
            d2d,
            pad_l,
            pad_r,
            y,
            "Reading Guide",
            None,
            st.config.show_reading_guide,
            &in_clip,
        );
        push_clipped(sw_r, UiTarget::PopGuide);
        y += 26.0;
    }

    let sw_loop = draw_switch_row(
        d2d,
        pad_l,
        pad_r,
        y,
        "Loop Playback",
        None,
        st.config.loop_scroll,
        &in_clip,
    );
    push_clipped(sw_loop, UiTarget::PopLoop);
    y += 26.0;

    d2d.draw_line(pad_l, y, pad_r, y, COL_BORDER, 1.0);
    y += 8.0;

    let stealth_note = if st.stealth_error.is_some() {
        Some(("EXPOSED", COL_DANGER))
    } else if st.config.stealth_enabled && st.stealth_verified {
        Some(("Verified", COL_ACCENT))
    } else {
        None
    };
    let sw_st = draw_switch_row(
        d2d,
        pad_l,
        pad_r,
        y,
        "Hide from Capture",
        stealth_note,
        st.config.stealth_enabled && st.stealth_error.is_none(),
        &in_clip,
    );
    push_clipped(sw_st, UiTarget::PopStealth);
    y += 26.0;

    let sw_gh = draw_switch_row(
        d2d,
        pad_l,
        pad_r,
        y,
        "Ghost Click-Through",
        Some(("Ctrl+Shift+G", COL_TEXT_MUTED)),
        st.ghost_enabled,
        &in_clip,
    );
    push_clipped(sw_gh, UiTarget::PopGhost);
    y += 26.0;

    let sw_pin = draw_switch_row(
        d2d,
        pad_l,
        pad_r,
        y,
        "Always on Top",
        None,
        st.config.always_on_top,
        &in_clip,
    );
    push_clipped(sw_pin, UiTarget::PopPin);
    y += 26.0;

    let sw_zen = draw_switch_row(
        d2d,
        pad_l,
        pad_r,
        y,
        "Auto-Hide Controls",
        None,
        st.config.zen_mode,
        &in_clip,
    );
    push_clipped(sw_zen, UiTarget::PopZen);
    y += 26.0;

    let sw_tb = draw_switch_row(
        d2d,
        pad_l,
        pad_r,
        y,
        "Hide from Taskbar",
        None,
        st.config.hide_from_taskbar,
        &in_clip,
    );
    push_clipped(sw_tb, UiTarget::PopTaskbar);
    y += 28.0;

    let snap_r = RectF::from_pos_size(pad_l, y, cw, 24.0);
    draw_flat_btn(
        d2d,
        snap_r,
        "Snap Below Webcam",
        false,
        true,
        in_clip(snap_r),
    );
    push_clipped(snap_r, UiTarget::PopSnapWebcam);
    y += 30.0;

    // Explicit Global Shortcuts table
    d2d.draw_text(
        "Global Shortcuts",
        &d2d.fmt_ui_11,
        RectF::from_pos_size(pad_l, y, cw, 16.0),
        COL_TEXT_SECONDARY,
        0,
        true,
    );
    y += 18.0;
    for (keys, desc) in [
        ("Ctrl+Shift+Space", "Play / Pause"),
        ("Ctrl+Shift+Up / Down", "Speed +/-"),
        ("Ctrl+Shift+Left / Right", "Skip -5s / +5s"),
        ("Ctrl+Shift+R", "Restart"),
        ("Ctrl+Shift+G", "Ghost Click-Through"),
        ("Ctrl+Shift+H", "Hide / Show"),
    ] {
        d2d.draw_text(
            keys,
            &d2d.fmt_mono_10,
            RectF::from_pos_size(pad_l, y, cw, 15.0),
            COL_TEXT_PRIMARY,
            0,
            true,
        );
        d2d.draw_text(
            desc,
            &d2d.fmt_ui_10,
            RectF::from_pos_size(pad_l, y, cw, 15.0),
            COL_TEXT_MUTED,
            2,
            true,
        );
        y += 15.5;
    }

    d2d.pop_clip();

    // Dedicated solid right-gutter scrollbar for Settings popover
    if needs_scroll {
        let sb_hit = RectF::new(
            pop_rect.right - 13.0,
            view_top,
            pop_rect.right - 3.0,
            view_bottom,
        );
        let bounds = RectFBounds::from_rect(sb_hit);
        hits.push(sb_hit, UiTarget::PopScrollbar(bounds), None);

        let sb_vis = RectF::new(
            pop_rect.right - 8.5,
            view_top,
            pop_rect.right - 4.0,
            view_bottom,
        );
        d2d.fill_rounded(sb_vis, 2.2, rgba(255, 255, 255, 0.06));

        let ratio = (view_h / content_h).clamp(0.15, 0.85);
        let thumb_h = (view_h * ratio).max(22.0);
        let travel = (view_h - thumb_h).max(1.0);
        let thumb_y = view_top + (*st.settings_scroll_y / max_scroll) * travel;
        let active = st
            .pointer
            .map(|(mx, my)| sb_hit.contains(mx, my))
            .unwrap_or(false)
            || matches!(st.active_drag, Some(UiTarget::PopScrollbar(_)));
        let col = if active {
            rgba(214, 214, 226, 0.86)
        } else {
            rgba(150, 150, 164, 0.56)
        };
        d2d.fill_rounded(
            RectF::from_pos_size(sb_vis.left, thumb_y, sb_vis.width(), thumb_h),
            2.2,
            col,
        );
    }
}

fn draw_editor_view(
    d2d: &D2dRenderer,
    st: &mut FrameState<'_>,
    hits: &mut HitList,
    win_w: f32,
    win_h: f32,
    is_hovered: &dyn Fn(RectF, bool) -> bool,
) {
    let tb_y = 34.0;
    let mut x = 12.0;

    let undo_r = RectF::from_pos_size(x, tb_y, 46.0, 24.0);
    let can_u = st.history.can_undo();
    draw_flat_btn(
        d2d,
        undo_r,
        "Undo",
        false,
        can_u,
        can_u && is_hovered(undo_r, false),
    );
    if can_u {
        hits.push(undo_r, UiTarget::EdUndo, Some("Undo (Ctrl+Z)"));
    }
    x += 52.0;

    let redo_r = RectF::from_pos_size(x, tb_y, 46.0, 24.0);
    let can_r = st.history.can_redo();
    draw_flat_btn(
        d2d,
        redo_r,
        "Redo",
        false,
        can_r,
        can_r && is_hovered(redo_r, false),
    );
    if can_r {
        hits.push(
            redo_r,
            UiTarget::EdRedo,
            Some("Redo (Ctrl+Y or Ctrl+Shift+Z)"),
        );
    }
    x += 52.0;

    let open_r = RectF::from_pos_size(x, tb_y, 70.0, 24.0);
    draw_flat_btn(
        d2d,
        open_r,
        "Open File",
        false,
        true,
        is_hovered(open_r, false),
    );
    hits.push(open_r, UiTarget::EdOpenFile, Some("Load .txt or .md file"));
    x += 76.0;

    if let Some(ref path_str) = st.config.linked_file {
        let watch_r = RectF::from_pos_size(x, tb_y, 82.0, 24.0);
        draw_seg_btn(
            d2d,
            watch_r,
            "Auto-Reload",
            st.config.watch_file,
            is_hovered(watch_r, false),
        );
        hits.push(
            watch_r,
            UiTarget::EdWatchToggle,
            Some("Reload automatically when saved externally"),
        );
        x += 88.0;

        let un_r = RectF::from_pos_size(x, tb_y, 52.0, 24.0);
        draw_flat_btn(d2d, un_r, "Unlink", false, true, is_hovered(un_r, false));
        hits.push(un_r, UiTarget::EdUnlink, Some("Disconnect linked file"));
        x += 58.0;

        let name = Path::new(path_str)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path_str);
        if x + 160.0 < win_w {
            d2d.draw_text(
                name,
                &d2d.fmt_ui_11,
                RectF::from_pos_size(x, tb_y, (win_w - x - 190.0).max(40.0), 24.0),
                COL_TEXT_MUTED,
                0,
                true,
            );
        }
    } else {
        let clr_r = RectF::from_pos_size(x, tb_y, 48.0, 24.0);
        draw_flat_btn(d2d, clr_r, "Clear", false, true, is_hovered(clr_r, false));
        hits.push(
            clr_r,
            UiTarget::EdClear,
            Some("Clear text (can be undone with Ctrl+Z)"),
        );
    }

    // Right side: Done button + word count
    let done_r = RectF::from_pos_size(win_w - 64.0, tb_y, 52.0, 24.0);
    draw_flat_btn(d2d, done_r, "Done", true, true, is_hovered(done_r, false));
    hits.push(
        done_r,
        UiTarget::EdDone,
        Some("Return to teleprompter (preserves reading position)"),
    );

    let words = st.history.word_count();
    let est_secs = (words as f32 / 140.0) * 60.0;
    let info = format!("{words} words ({})", format_timecode(est_secs));
    if win_w > 380.0 {
        d2d.draw_text(
            &info,
            &d2d.fmt_mono_11,
            RectF::from_pos_size((win_w - 220.0).max(x), tb_y, 148.0, 24.0),
            COL_TEXT_SECONDARY,
            2,
            true,
        );
    }

    let box_rect = RectF::new(
        12.0,
        66.0,
        (win_w - 12.0).max(80.0),
        (win_h - 12.0).max(96.0),
    );
    let sb_rect = DirectWriteEditor::scrollbar_track_rect(box_rect);
    let sb_hover = is_hovered(sb_rect, false);

    st.editor.draw(d2d, st.history, box_rect, sb_hover);

    let text_hit = RectF::new(
        box_rect.left,
        box_rect.top,
        box_rect.right - 14.0,
        box_rect.bottom,
    );
    hits.push(text_hit, UiTarget::EdTextBox, None);
    hits.push(sb_rect, UiTarget::EdScrollbar, None);
}

fn draw_slim_slider(d2d: &D2dRenderer, rect: RectF, val: f32, min: f32, max: f32, active: bool) {
    let pad = 6.0;
    let tl = rect.left + pad;
    let tr = (rect.right - pad).max(tl + 1.0);
    let tw = tr - tl;
    let t = ((val - min) / (max - min).max(0.0001)).clamp(0.0, 1.0);
    let (_, cy) = rect.center();
    let tx = tl + t * tw;

    d2d.fill_rounded(RectF::new(tl, cy - 1.5, tr, cy + 1.5), 1.5, rgb(62, 62, 72));
    if tx > tl + 0.5 {
        d2d.fill_rounded(RectF::new(tl, cy - 1.5, tx, cy + 1.5), 1.5, COL_ACCENT);
    }
    let r = if active { 6.2 } else { 5.3 };
    d2d.fill_circle(
        tx,
        cy,
        r,
        if active { COL_ACCENT_HOVER } else { COL_ACCENT },
    );
    d2d.stroke_circle(tx, cy, r, rgba(255, 255, 255, 0.18), 1.0);
}

pub fn slider_ratio_at(track_rect: RectF, mx: f32) -> f32 {
    let pad = 6.0;
    let tl = track_rect.left + pad;
    let tr = (track_rect.right - pad).max(tl + 1.0);
    ((mx - tl) / (tr - tl)).clamp(0.0, 1.0)
}

fn draw_flat_btn(
    d2d: &D2dRenderer,
    rect: RectF,
    label: &str,
    primary: bool,
    enabled: bool,
    hovered: bool,
) {
    let fill = if !enabled {
        rgba(34, 34, 40, 0.45)
    } else if primary {
        if hovered {
            COL_ACCENT_HOVER
        } else {
            COL_ACCENT
        }
    } else if hovered {
        COL_SURFACE_HOVER
    } else {
        COL_SURFACE_IDLE
    };
    d2d.fill_rounded(rect, 4.0, fill);
    if !primary {
        d2d.stroke_rounded(rect, 4.0, COL_BORDER, 1.0);
    }
    let fg = if !enabled {
        COL_TEXT_MUTED
    } else if primary {
        rgb(255, 255, 255)
    } else {
        COL_TEXT_PRIMARY
    };
    d2d.draw_text(label, &d2d.fmt_ui_11, rect, fg, 1, true);
}

fn draw_seg_btn(d2d: &D2dRenderer, rect: RectF, label: &str, active: bool, hovered: bool) {
    let fill = if active {
        COL_SURFACE_ACTIVE
    } else if hovered {
        COL_SURFACE_HOVER
    } else {
        COL_SURFACE_IDLE
    };
    let border = if active {
        COL_BORDER_ACTIVE
    } else {
        COL_BORDER
    };
    let fg = if active {
        COL_TEXT_PRIMARY
    } else {
        COL_TEXT_SECONDARY
    };
    d2d.fill_rounded(rect, 4.0, fill);
    d2d.stroke_rounded(rect, 4.0, border, 1.0);
    d2d.draw_text(label, &d2d.fmt_ui_11, rect, fg, 1, true);
}

#[allow(clippy::too_many_arguments)]
fn draw_switch_row(
    d2d: &D2dRenderer,
    left: f32,
    right: f32,
    y: f32,
    label: &str,
    note: Option<(&str, D2D1_COLOR_F)>,
    checked: bool,
    in_clip: &dyn Fn(RectF) -> bool,
) -> RectF {
    let row_h = 20.0;
    d2d.draw_text(
        label,
        &d2d.fmt_ui_12,
        RectF::from_pos_size(left, y, 150.0, row_h),
        COL_TEXT_PRIMARY,
        0,
        true,
    );
    if let Some((txt, col)) = note {
        d2d.draw_text(
            txt,
            &d2d.fmt_ui_10,
            RectF::from_pos_size(left + 128.0, y, (right - left - 166.0).max(30.0), row_h),
            col,
            2,
            true,
        );
    }

    let sw_r = RectF::from_pos_size(right - 30.0, y + 2.0, 30.0, 16.0);
    let hov = in_clip(sw_r);
    let bg = if checked {
        COL_ACCENT
    } else if hov {
        rgb(64, 64, 74)
    } else {
        rgb(50, 50, 58)
    };
    d2d.fill_rounded(sw_r, 8.0, bg);
    let knob_x = if checked {
        sw_r.right - 8.0
    } else {
        sw_r.left + 8.0
    };
    d2d.fill_circle(knob_x, sw_r.top + 8.0, 5.8, rgb(255, 255, 255));
    RectF::new(left, y, right, y + row_h)
}

fn draw_tooltip(d2d: &D2dRenderer, tip: &str, mx: f32, my: f32, win_w: f32, win_h: f32) {
    let est_w = ((tip.len() as f32) * 6.2 + 18.0).clamp(56.0, (win_w - 12.0).max(60.0));
    let th = 22.0;
    let tx = (mx - est_w * 0.5).clamp(6.0, (win_w - est_w - 6.0).max(6.0));
    let ty = if my > win_h * 0.5 {
        (my - th - 10.0).max(4.0)
    } else {
        (my + 18.0).min((win_h - th - 4.0).max(4.0))
    };
    let tr = RectF::from_pos_size(tx, ty, est_w, th);
    d2d.fill_rounded(tr, 4.0, rgb(18, 18, 22));
    d2d.stroke_rounded(tr, 4.0, COL_BORDER, 1.0);
    d2d.draw_text(tip, &d2d.fmt_ui_10, tr, COL_TEXT_PRIMARY, 1, true);
}
