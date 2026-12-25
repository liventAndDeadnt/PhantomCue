use crate::core::history::TextHistory;
use crate::platform::clipboard;
use crate::ui::d2d::{
    rgba, D2dRenderer, RectF, COL_ACCENT, COL_BORDER, COL_EDITOR_BOX, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY,
};
use std::time::Instant;
use windows::Win32::Foundation::BOOL;
use windows::Win32::Graphics::DirectWrite::{
    IDWriteTextLayout, DWRITE_HIT_TEST_METRICS, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
};

pub struct DirectWriteEditor {
    pub caret: usize,
    pub anchor: usize,
    pub scroll_y: f32,
    pub caret_visible: bool,
    pub focused: bool,
    pub dragging_text: bool,
    pub dragging_scroll: Option<f32>,
    cached_key: Option<(u64, u32)>,
    layout: Option<IDWriteTextLayout>,
    pub content_height: f32,
    last_box_rect: RectF,
}

impl Default for DirectWriteEditor {
    fn default() -> Self {
        Self {
            caret: 0,
            anchor: 0,
            scroll_y: 0.0,
            caret_visible: true,
            focused: true,
            dragging_text: false,
            dragging_scroll: None,
            cached_key: None,
            layout: None,
            content_height: 24.0,
            last_box_rect: RectF::new(12.0, 72.0, 640.0, 240.0),
        }
    }
}

impl DirectWriteEditor {
    pub fn clamp_cursors(&mut self, text: &str) {
        self.caret = snap_char_boundary(text, self.caret);
        self.anchor = snap_char_boundary(text, self.anchor);
    }

    pub fn selection_range(&self, text: &str) -> Option<(usize, usize)> {
        let a = snap_char_boundary(text, self.anchor);
        let b = snap_char_boundary(text, self.caret);
        if a == b {
            None
        } else if a < b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    fn ensure_layout(&mut self, d2d: &D2dRenderer, text: &str, revision: u64, wrap_w: f32) {
        let wrap_px = wrap_w.max(60.0).round() as u32;
        let key = (revision, wrap_px);
        if self.cached_key != Some(key) || self.layout.is_none() {
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                if let Ok(layout) =
                    d2d.dwrite
                        .CreateTextLayout(&wide, &d2d.fmt_editor, wrap_px as f32, 1_000_000.0)
                {
                    let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
                    let _ = layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 21.0, 16.8);
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = layout.GetMetrics(&mut m);
                    self.content_height = m.height.max(21.0);
                    self.layout = Some(layout);
                    self.cached_key = Some(key);
                }
            }
        }
    }

    pub fn text_inner_rect(box_rect: RectF) -> RectF {
        // Reserve dedicated 16px right gutter so scrollbar never overlaps text
        RectF::new(
            box_rect.left + 12.0,
            box_rect.top + 10.0,
            (box_rect.right - 18.0).max(box_rect.left + 40.0),
            (box_rect.bottom - 10.0).max(box_rect.top + 24.0),
        )
    }

    pub fn scrollbar_track_rect(box_rect: RectF) -> RectF {
        RectF::new(
            box_rect.right - 11.0,
            box_rect.top + 8.0,
            box_rect.right - 3.0,
            (box_rect.bottom - 8.0).max(box_rect.top + 24.0),
        )
    }

    pub fn max_scroll(&self, inner_h: f32) -> f32 {
        (self.content_height - inner_h + 18.0).max(0.0)
    }

    pub fn draw(
        &mut self,
        d2d: &D2dRenderer,
        history: &TextHistory,
        box_rect: RectF,
        scroll_hovered: bool,
    ) {
        self.last_box_rect = box_rect;
        let text = history.text();
        self.clamp_cursors(text);

        d2d.fill_rounded(box_rect, 6.0, COL_EDITOR_BOX);
        d2d.stroke_rounded(box_rect, 6.0, COL_BORDER, 1.0);

        let inner = Self::text_inner_rect(box_rect);
        self.ensure_layout(d2d, text, history.revision(), inner.width());

        let max_s = self.max_scroll(inner.height());
        self.scroll_y = self.scroll_y.clamp(0.0, max_s);

        d2d.push_clip(RectF::new(
            box_rect.left + 2.0,
            box_rect.top + 4.0,
            box_rect.right - 14.0,
            box_rect.bottom - 4.0,
        ));

        let draw_x = inner.left;
        let draw_y = inner.top - self.scroll_y;

        if let Some(ref layout) = self.layout {
            // 1. Selection highlight
            if let Some((sel_start, sel_end)) = self.selection_range(text) {
                let u16_start = utf8_to_utf16(text, sel_start);
                let u16_end = utf8_to_utf16(text, sel_end);
                let u16_len = u16_end.saturating_sub(u16_start);
                if u16_len > 0 {
                    unsafe {
                        let mut count = 0u32;
                        let _ = layout
                            .HitTestTextRange(u16_start, u16_len, draw_x, draw_y, None, &mut count);
                        if count > 0 {
                            let mut ranges =
                                vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
                            if layout
                                .HitTestTextRange(
                                    u16_start,
                                    u16_len,
                                    draw_x,
                                    draw_y,
                                    Some(&mut ranges),
                                    &mut count,
                                )
                                .is_ok()
                            {
                                let sel_col = rgba(52, 160, 198, 0.34);
                                for r in ranges.iter().take(count as usize) {
                                    let w = r.width.max(4.0);
                                    d2d.fill_rect(
                                        RectF::from_pos_size(r.left, r.top, w, r.height),
                                        sel_col,
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // 2. Placeholder or script text
            if text.is_empty() {
                d2d.draw_text(
                    "Type or paste your long script here, or click Open File...",
                    &d2d.fmt_editor,
                    RectF::from_pos_size(draw_x, inner.top, inner.width(), 40.0),
                    COL_TEXT_MUTED,
                    0,
                    false,
                );
            } else {
                d2d.draw_layout(draw_x, draw_y, layout, COL_TEXT_PRIMARY);
            }

            // 3. Blinking caret
            if self.focused && self.caret_visible {
                let u16_pos = utf8_to_utf16(text, self.caret);
                unsafe {
                    let mut cx = 0.0f32;
                    let mut cy = 0.0f32;
                    let mut m = DWRITE_HIT_TEST_METRICS::default();
                    if layout
                        .HitTestTextPosition(u16_pos, false, &mut cx, &mut cy, &mut m)
                        .is_ok()
                    {
                        let px = (draw_x + cx).round();
                        let py = draw_y + cy;
                        let ph = m.height.max(19.0);
                        d2d.draw_line(px, py + 1.0, px, py + ph - 1.0, COL_ACCENT, 1.6);
                    }
                }
            }
        }

        d2d.pop_clip();

        // 4. Dedicated solid gutter scrollbar (never overlaps text)
        if max_s > 0.5 {
            let track = Self::scrollbar_track_rect(box_rect);
            let track_vis = RectF::new(track.right - 5.0, track.top, track.right, track.bottom);
            d2d.fill_rounded(track_vis, 2.5, rgba(255, 255, 255, 0.06));

            let ratio = (inner.height() / (self.content_height + 18.0).max(1.0)).clamp(0.10, 0.85);
            let thumb_h = (track.height() * ratio).max(24.0);
            let travel = (track.height() - thumb_h).max(1.0);
            let thumb_y = track.top + (self.scroll_y / max_s) * travel;
            let thumb = RectF::from_pos_size(track_vis.left, thumb_y, track_vis.width(), thumb_h);
            let col = if scroll_hovered || self.dragging_scroll.is_some() {
                rgba(210, 210, 224, 0.85)
            } else {
                rgba(148, 148, 162, 0.55)
            };
            d2d.fill_rounded(thumb, 2.5, col);
        }
    }

    pub fn hit_test_offset(&self, text: &str, mx: f32, my: f32) -> usize {
        let Some(ref layout) = self.layout else {
            return text.len();
        };
        let inner = Self::text_inner_rect(self.last_box_rect);
        let rx = (mx - inner.left).max(0.0);
        let ry = (my - inner.top + self.scroll_y).max(0.0);
        unsafe {
            let mut trailing = BOOL::default();
            let mut inside = BOOL::default();
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestPoint(rx, ry, &mut trailing, &mut inside, &mut m)
                .is_ok()
            {
                let mut u16_idx = m.textPosition;
                if trailing.as_bool() {
                    u16_idx = u16_idx.saturating_add(m.length);
                }
                return utf16_to_utf8(text, u16_idx);
            }
        }
        text.len()
    }

    pub fn on_mouse_down_text(&mut self, text: &str, mx: f32, my: f32, shift: bool) {
        let idx = self.hit_test_offset(text, mx, my);
        self.caret = idx;
        if !shift {
            self.anchor = idx;
        }
        self.focused = true;
        self.caret_visible = true;
        self.dragging_text = true;
    }

    pub fn on_mouse_drag_text(&mut self, text: &str, mx: f32, my: f32) {
        if !self.dragging_text {
            return;
        }
        self.caret = self.hit_test_offset(text, mx, my);
        self.caret_visible = true;

        let inner = Self::text_inner_rect(self.last_box_rect);
        if my < inner.top {
            self.scroll_y = (self.scroll_y - 14.0).max(0.0);
        } else if my > inner.bottom {
            self.scroll_y = (self.scroll_y + 14.0).min(self.max_scroll(inner.height()));
        }
    }

    pub fn on_scrollbar_drag(&mut self, my: f32, is_initial_click: bool) {
        let inner = Self::text_inner_rect(self.last_box_rect);
        let max_s = self.max_scroll(inner.height());
        if max_s <= 0.5 {
            return;
        }
        let track = Self::scrollbar_track_rect(self.last_box_rect);
        let ratio = (inner.height() / (self.content_height + 18.0).max(1.0)).clamp(0.10, 0.85);
        let thumb_h = (track.height() * ratio).max(24.0);
        let travel = (track.height() - thumb_h).max(1.0);
        let thumb_y = track.top + (self.scroll_y / max_s) * travel;

        if is_initial_click {
            if my >= thumb_y && my <= thumb_y + thumb_h {
                self.dragging_scroll = Some(my - thumb_y);
            } else {
                self.dragging_scroll = Some(thumb_h * 0.5);
            }
        }
        let offset = self.dragging_scroll.unwrap_or(thumb_h * 0.5);
        let t = ((my - track.top - offset) / travel).clamp(0.0, 1.0);
        self.scroll_y = t * max_s;
    }

    pub fn on_wheel(&mut self, delta_lines: f32) {
        let inner = Self::text_inner_rect(self.last_box_rect);
        let max_s = self.max_scroll(inner.height());
        self.scroll_y = (self.scroll_y - delta_lines * 36.0).clamp(0.0, max_s);
    }

    pub fn ensure_caret_visible(&mut self, text: &str) {
        let Some(ref layout) = self.layout else {
            return;
        };
        let inner = Self::text_inner_rect(self.last_box_rect);
        let u16_pos = utf8_to_utf16(text, self.caret);
        unsafe {
            let mut cx = 0.0f32;
            let mut cy = 0.0f32;
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestTextPosition(u16_pos, false, &mut cx, &mut cy, &mut m)
                .is_ok()
            {
                let h = m.height.max(20.0);
                if cy < self.scroll_y {
                    self.scroll_y = cy.max(0.0);
                } else if cy + h > self.scroll_y + inner.height() {
                    self.scroll_y =
                        (cy + h - inner.height() + 6.0).min(self.max_scroll(inner.height()));
                }
            }
        }
    }

    fn replace_range(
        &mut self,
        history: &mut TextHistory,
        start: usize,
        end: usize,
        insert: &str,
        now: Instant,
        force_checkpoint: bool,
    ) -> bool {
        let cur = history.text();
        let start = snap_char_boundary(cur, start);
        let end = snap_char_boundary(cur, end).max(start);
        let mut next = String::with_capacity(cur.len() - (end - start) + insert.len());
        next.push_str(&cur[..start]);
        next.push_str(insert);
        next.push_str(&cur[end..]);
        let new_caret = start + insert.len();
        let changed = history.commit(next, now, force_checkpoint);
        self.caret = new_caret;
        self.anchor = new_caret;
        self.caret_visible = true;
        changed
    }

    pub fn on_char(&mut self, ch: char, history: &mut TextHistory, now: Instant) -> bool {
        if ch == '\u{8}' || ch == '\u{7f}' {
            return false;
        }
        let insert_owned: String;
        let insert: &str = if ch == '\r' || ch == '\n' {
            "\n"
        } else if ch == '\t' {
            "    "
        } else if ch.is_control() {
            return false;
        } else {
            insert_owned = ch.to_string();
            &insert_owned
        };

        self.clamp_cursors(history.text());
        let (s, e) = self
            .selection_range(history.text())
            .unwrap_or((self.caret, self.caret));
        let force = insert == "\n" || s != e;
        self.replace_range(history, s, e, insert, now, force)
    }

    /// Handles navigation, deletion, clipboard, and Undo/Redo shortcuts.
    /// Returns `(needs_redraw, text_mutated)`.
    pub fn on_key_down(
        &mut self,
        vk: u16,
        ctrl: bool,
        shift: bool,
        history: &mut TextHistory,
        hwnd: isize,
        now: Instant,
    ) -> (bool, bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RIGHT,
            VK_UP,
        };

        self.clamp_cursors(history.text());
        self.caret_visible = true;

        if ctrl {
            match vk as u8 {
                b'Z' => {
                    let changed = if shift {
                        history.redo()
                    } else {
                        history.undo()
                    };
                    if changed {
                        let len = history.text().len();
                        self.caret = snap_char_boundary(history.text(), self.caret.min(len));
                        self.anchor = self.caret;
                    }
                    return (true, changed);
                }
                b'Y' => {
                    let changed = history.redo();
                    if changed {
                        let len = history.text().len();
                        self.caret = snap_char_boundary(history.text(), self.caret.min(len));
                        self.anchor = self.caret;
                    }
                    return (true, changed);
                }
                b'A' => {
                    self.anchor = 0;
                    self.caret = history.text().len();
                    return (true, false);
                }
                b'C' => {
                    if let Some((s, e)) = self.selection_range(history.text()) {
                        clipboard::set_text(hwnd, &history.text()[s..e]);
                    }
                    return (false, false);
                }
                b'X' => {
                    if let Some((s, e)) = self.selection_range(history.text()) {
                        clipboard::set_text(hwnd, &history.text()[s..e]);
                        let mutated = self.replace_range(history, s, e, "", now, true);
                        return (true, mutated);
                    }
                    return (false, false);
                }
                b'V' => {
                    if let Some(clip) = clipboard::get_text(hwnd) {
                        if !clip.is_empty() {
                            let (s, e) = self
                                .selection_range(history.text())
                                .unwrap_or((self.caret, self.caret));
                            let mutated = self.replace_range(history, s, e, &clip, now, true);
                            return (true, mutated);
                        }
                    }
                    return (false, false);
                }
                _ => {}
            }
        }

        let text = history.text();

        if vk == VK_BACK.0 {
            if let Some((s, e)) = self.selection_range(text) {
                let m = self.replace_range(history, s, e, "", now, true);
                return (true, m);
            }
            if self.caret > 0 {
                let prev = if ctrl {
                    prev_word_boundary(text, self.caret)
                } else {
                    prev_char_boundary(text, self.caret)
                };
                let m = self.replace_range(history, prev, self.caret, "", now, ctrl);
                return (true, m);
            }
            return (false, false);
        }

        if vk == VK_DELETE.0 {
            if let Some((s, e)) = self.selection_range(text) {
                let m = self.replace_range(history, s, e, "", now, true);
                return (true, m);
            }
            if self.caret < text.len() {
                let next = if ctrl {
                    next_word_boundary(text, self.caret)
                } else {
                    next_char_boundary(text, self.caret)
                };
                let m = self.replace_range(history, self.caret, next, "", now, ctrl);
                return (true, m);
            }
            return (false, false);
        }

        if vk == VK_LEFT.0 {
            if !shift {
                if let Some((s, _)) = self.selection_range(text) {
                    self.caret = s;
                    self.anchor = s;
                    return (true, false);
                }
            }
            self.caret = if ctrl {
                prev_word_boundary(text, self.caret)
            } else {
                prev_char_boundary(text, self.caret)
            };
            if !shift {
                self.anchor = self.caret;
            }
            return (true, false);
        }

        if vk == VK_RIGHT.0 {
            if !shift {
                if let Some((_, e)) = self.selection_range(text) {
                    self.caret = e;
                    self.anchor = e;
                    return (true, false);
                }
            }
            self.caret = if ctrl {
                next_word_boundary(text, self.caret)
            } else {
                next_char_boundary(text, self.caret)
            };
            if !shift {
                self.anchor = self.caret;
            }
            return (true, false);
        }

        if vk == VK_UP.0 || vk == VK_DOWN.0 {
            if let Some(ref layout) = self.layout {
                let u16_pos = utf8_to_utf16(text, self.caret);
                unsafe {
                    let mut cx = 0.0f32;
                    let mut cy = 0.0f32;
                    let mut m = DWRITE_HIT_TEST_METRICS::default();
                    if layout
                        .HitTestTextPosition(u16_pos, false, &mut cx, &mut cy, &mut m)
                        .is_ok()
                    {
                        let target_y = if vk == VK_UP.0 {
                            (cy - 4.0).max(0.0)
                        } else {
                            cy + m.height + 4.0
                        };
                        let mut trailing = BOOL::default();
                        let mut inside = BOOL::default();
                        let mut hm = DWRITE_HIT_TEST_METRICS::default();
                        if layout
                            .HitTestPoint(cx, target_y, &mut trailing, &mut inside, &mut hm)
                            .is_ok()
                        {
                            let mut u16_new = hm.textPosition;
                            if trailing.as_bool() {
                                u16_new = u16_new.saturating_add(hm.length);
                            }
                            self.caret = utf16_to_utf8(text, u16_new);
                            if !shift {
                                self.anchor = self.caret;
                            }
                            return (true, false);
                        }
                    }
                }
            }
        }

        if vk == VK_HOME.0 {
            self.caret = if ctrl {
                0
            } else {
                text[..self.caret].rfind('\n').map(|i| i + 1).unwrap_or(0)
            };
            if !shift {
                self.anchor = self.caret;
            }
            return (true, false);
        }

        if vk == VK_END.0 {
            self.caret = if ctrl {
                text.len()
            } else {
                text[self.caret..]
                    .find('\n')
                    .map(|i| self.caret + i)
                    .unwrap_or(text.len())
            };
            if !shift {
                self.anchor = self.caret;
            }
            return (true, false);
        }

        if vk == VK_PRIOR.0 || vk == VK_NEXT.0 {
            let inner = Self::text_inner_rect(self.last_box_rect);
            let step = inner.height() * 0.85;
            if vk == VK_PRIOR.0 {
                self.scroll_y = (self.scroll_y - step).max(0.0);
            } else {
                self.scroll_y = (self.scroll_y + step).min(self.max_scroll(inner.height()));
            }
            return (true, false);
        }

        (false, false)
    }
}

pub fn snap_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let idx = snap_char_boundary(s, idx);
    s[..idx]
        .char_indices()
        .next_back()
        .map(|(i, _)| i)
        .unwrap_or(0)
}

pub fn next_char_boundary(s: &str, idx: usize) -> usize {
    let idx = snap_char_boundary(s, idx);
    let mut it = s[idx..].char_indices();
    let _ = it.next();
    it.next().map(|(off, _)| idx + off).unwrap_or(s.len())
}

fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut pos = snap_char_boundary(s, idx);
    while pos > 0 {
        let p = prev_char_boundary(s, pos);
        let ch = s[p..pos].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        pos = p;
    }
    while pos > 0 {
        let p = prev_char_boundary(s, pos);
        let ch = s[p..pos].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            break;
        }
        pos = p;
    }
    pos
}

fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut pos = snap_char_boundary(s, idx);
    while pos < s.len() {
        let ch = s[pos..].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            break;
        }
        pos += ch.len_utf8();
    }
    while pos < s.len() {
        let ch = s[pos..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

pub fn utf8_to_utf16(text: &str, byte_idx: usize) -> u32 {
    let end = snap_char_boundary(text, byte_idx);
    text[..end].encode_utf16().count() as u32
}

pub fn utf16_to_utf8(text: &str, utf16_target: u32) -> usize {
    let mut u16_acc = 0u32;
    for (byte_idx, ch) in text.char_indices() {
        if u16_acc >= utf16_target {
            return byte_idx;
        }
        u16_acc += ch.len_utf16() as u32;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_utf16_offset_roundtrip_handles_multibyte() {
        let s = "Hello 🚀 Dunia";
        for (byte_idx, _) in s.char_indices() {
            let u16_off = utf8_to_utf16(s, byte_idx);
            let back = utf16_to_utf8(s, u16_off);
            assert_eq!(back, byte_idx);
        }
        assert_eq!(utf16_to_utf8(s, utf8_to_utf16(s, s.len())), s.len());
    }
}
