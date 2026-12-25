use crate::core::config::TextAlign;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, UpdateLayeredWindow, ULW_ALPHA};

#[derive(Debug, Clone, Copy, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn from_pos_size(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn center(self) -> (f32, f32) {
        (
            (self.left + self.right) * 0.5,
            (self.top + self.bottom) * 0.5,
        )
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

pub const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 1.0)
}

// Restrained dark utility palette (zero neon / zero visual clutter)
pub const COL_DOCK_BG: D2D1_COLOR_F = rgba(26, 26, 31, 0.94);
pub const COL_POPOVER_BG: D2D1_COLOR_F = rgb(22, 22, 27);
pub const COL_EDITOR_BOX: D2D1_COLOR_F = rgb(18, 18, 22);
pub const COL_SURFACE_IDLE: D2D1_COLOR_F = rgb(34, 34, 40);
pub const COL_SURFACE_HOVER: D2D1_COLOR_F = rgb(48, 48, 56);
pub const COL_SURFACE_ACTIVE: D2D1_COLOR_F = rgb(28, 54, 66);
pub const COL_BORDER: D2D1_COLOR_F = rgb(50, 50, 58);
pub const COL_BORDER_ACTIVE: D2D1_COLOR_F = rgb(56, 158, 196);
pub const COL_ACCENT: D2D1_COLOR_F = rgb(52, 160, 198);
pub const COL_ACCENT_HOVER: D2D1_COLOR_F = rgb(66, 174, 212);
pub const COL_DANGER: D2D1_COLOR_F = rgb(184, 64, 64);
pub const COL_TEXT_PRIMARY: D2D1_COLOR_F = rgb(242, 242, 246);
pub const COL_TEXT_SECONDARY: D2D1_COLOR_F = rgb(168, 168, 180);
pub const COL_TEXT_MUTED: D2D1_COLOR_F = rgb(112, 112, 124);
pub const COL_SHADOW: D2D1_COLOR_F = rgba(0, 0, 0, 0.85);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DockIcon {
    Edit,
    Settings,
    Restart,
    Play,
    Pause,
}

#[derive(Clone, Copy)]
pub enum WindowIcon {
    Minimize,
    Maximize(bool),
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScriptLayoutKey {
    revision: u64,
    font_tenths: u16,
    line_height_tenths: u16,
    wrap_px: u32,
    align: TextAlign,
    horizontal: bool,
}

/// Cached DirectWrite layout for the main teleprompter script (rebuilt only when inputs change).
pub struct ScriptLayoutCache {
    key: Option<ScriptLayoutKey>,
    pub layout: Option<IDWriteTextLayout>,
    pub content_extent: f32,
}

impl Default for ScriptLayoutCache {
    fn default() -> Self {
        Self {
            key: None,
            layout: None,
            content_extent: 0.0,
        }
    }
}

/// Lightweight software-rasterized Direct2D + DirectWrite surface backed by a single 32-bit ARGB
/// DIBSection and presented via `UpdateLayeredWindow` (avoids loading 40+ MB GPU D3D/OpenGL drivers).
pub struct D2dRenderer {
    #[allow(dead_code)]
    d2d_factory: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    pub rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    logo_bitmap: Option<ID2D1Bitmap>,

    // Reusable UI text formats (created once at startup)
    pub fmt_ui_10: IDWriteTextFormat,
    pub fmt_ui_11: IDWriteTextFormat,
    pub fmt_ui_12: IDWriteTextFormat,
    pub fmt_ui_12_bold: IDWriteTextFormat,
    pub fmt_mono_10: IDWriteTextFormat,
    pub fmt_mono_11: IDWriteTextFormat,
    pub fmt_mono_12: IDWriteTextFormat,
    pub fmt_editor: IDWriteTextFormat,

    mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    phys_w: i32,
    phys_h: i32,
    dpi: f32,
}

impl D2dRenderer {
    pub fn new(initial_dpi: f32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: initial_dpi,
                dpiY: initial_dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };

            let rt: ID2D1DCRenderTarget = d2d_factory
                .CreateDCRenderTarget(&props)
                .map_err(|e| format!("CreateDCRenderTarget failed: {e}"))?;

            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let brush = rt
                .CreateSolidColorBrush(&COL_TEXT_PRIMARY, None)
                .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))?;

            let logo_bitmap = create_logo_bitmap(&rt);

            let fmt_ui_10 = make_format(&dwrite, false, false, 10.5)?;
            let fmt_ui_11 = make_format(&dwrite, false, false, 11.5)?;
            let fmt_ui_12 = make_format(&dwrite, false, false, 12.0)?;
            let fmt_ui_12_bold = make_format(&dwrite, false, true, 12.5)?;
            let fmt_mono_10 = make_format(&dwrite, true, false, 10.5)?;
            let fmt_mono_11 = make_format(&dwrite, true, false, 11.0)?;
            let fmt_mono_12 = make_format(&dwrite, true, false, 12.0)?;
            let fmt_editor = make_format(&dwrite, false, false, 15.0)?;

            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.is_invalid() {
                return Err("CreateCompatibleDC failed".to_string());
            }

            Ok(Self {
                d2d_factory,
                dwrite,
                rt,
                brush,
                logo_bitmap,
                fmt_ui_10,
                fmt_ui_11,
                fmt_ui_12,
                fmt_ui_12_bold,
                fmt_mono_10,
                fmt_mono_11,
                fmt_mono_12,
                fmt_editor,
                mem_dc,
                dib: HBITMAP::default(),
                old_obj: HGDIOBJ::default(),
                phys_w: 0,
                phys_h: 0,
                dpi: initial_dpi,
            })
        }
    }

    pub fn scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5)
    }

    pub fn logical_size(&self) -> (f32, f32) {
        let s = self.scale();
        (self.phys_w as f32 / s, self.phys_h as f32 / s)
    }

    pub fn ensure_surface(&mut self, phys_w: i32, phys_h: i32, dpi: f32) -> bool {
        let phys_w = phys_w.max(1);
        let phys_h = phys_h.max(1);

        unsafe {
            if (dpi - self.dpi).abs() > 0.1 {
                self.dpi = dpi;
                self.rt.SetDpi(dpi, dpi);
            }

            if phys_w != self.phys_w || phys_h != self.phys_h || self.dib.is_invalid() {
                if !self.dib.is_invalid() {
                    if !self.old_obj.is_invalid() {
                        SelectObject(self.mem_dc, self.old_obj);
                        self.old_obj = HGDIOBJ::default();
                    }
                    let _ = DeleteObject(self.dib.into());
                    self.dib = HBITMAP::default();
                }

                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: phys_w,
                        biHeight: -phys_h, // top-down DIB
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };

                let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
                let Ok(hbmp) =
                    CreateDIBSection(Some(self.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                else {
                    return false;
                };

                self.old_obj = SelectObject(self.mem_dc, hbmp.into());
                self.dib = hbmp;
                self.phys_w = phys_w;
                self.phys_h = phys_h;
            }

            let sub_rect = RECT {
                left: 0,
                top: 0,
                right: phys_w,
                bottom: phys_h,
            };
            self.rt.BindDC(self.mem_dc, &sub_rect).is_ok()
        }
    }

    pub fn present_layered(&self, hwnd: HWND) {
        if self.phys_w <= 0 || self.phys_h <= 0 || self.dib.is_invalid() {
            return;
        }
        unsafe {
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_err() {
                return;
            }
            let dst_pt = POINT {
                x: wr.left,
                y: wr.top,
            };
            let size = SIZE {
                cx: self.phys_w,
                cy: self.phys_h,
            };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&dst_pt),
                Some(&size),
                Some(self.mem_dc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_script_layout<'a>(
        &self,
        cache: &'a mut ScriptLayoutCache,
        revision: u64,
        script: &str,
        horizontal_joined: Option<&str>,
        font_size: f32,
        line_height: f32,
        wrap_width: f32,
        align: TextAlign,
        horizontal: bool,
    ) -> Option<&'a IDWriteTextLayout> {
        let key = ScriptLayoutKey {
            revision,
            font_tenths: (font_size * 10.0).round() as u16,
            line_height_tenths: (line_height * 10.0).round() as u16,
            wrap_px: wrap_width.round() as u32,
            align,
            horizontal,
        };

        if cache.key != Some(key) || cache.layout.is_none() {
            let display_text = if horizontal {
                let s = horizontal_joined.unwrap_or("");
                if s.is_empty() {
                    "Empty script. Click the Edit icon below to write or load a script."
                } else {
                    s
                }
            } else if script.trim().is_empty() {
                "Empty script. Click the Edit icon below to write or load a script."
            } else {
                script
            };

            let wide: Vec<u16> = display_text.encode_utf16().collect();
            unsafe {
                let fmt = self
                    .dwrite
                    .CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        font_size,
                        w!("en-us"),
                    )
                    .ok()?;

                let max_w = if horizontal {
                    1_000_000.0
                } else {
                    wrap_width.max(60.0)
                };
                let layout = self
                    .dwrite
                    .CreateTextLayout(&wide, &fmt, max_w, 1_000_000.0)
                    .ok()?;

                if horizontal {
                    let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                } else {
                    let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
                    let line_px = (font_size * line_height).round().max(font_size);
                    let _ = layout.SetLineSpacing(
                        DWRITE_LINE_SPACING_METHOD_UNIFORM,
                        line_px,
                        line_px * 0.80,
                    );
                    let dwrite_align = match align {
                        TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                        TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    };
                    let _ = layout.SetTextAlignment(dwrite_align);
                }

                let mut metrics = DWRITE_TEXT_METRICS::default();
                let _ = layout.GetMetrics(&mut metrics);
                cache.content_extent = if horizontal {
                    metrics.widthIncludingTrailingWhitespace
                } else {
                    metrics.height
                };
                cache.layout = Some(layout);
                cache.key = Some(key);
            }
        }

        cache.layout.as_ref()
    }

    pub fn set_color(&self, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
        }
    }

    pub fn fill_rect(&self, rect: RectF, color: D2D1_COLOR_F) {
        self.set_color(color);
        unsafe {
            self.rt.FillRectangle(&rect.to_d2d(), &self.brush);
        }
    }

    pub fn stroke_rect(&self, rect: RectF, color: D2D1_COLOR_F, width: f32) {
        self.set_color(color);
        unsafe {
            self.rt
                .DrawRectangle(&rect.to_d2d(), &self.brush, width, None);
        }
    }

    pub fn fill_rounded(&self, rect: RectF, radius: f32, color: D2D1_COLOR_F) {
        self.set_color(color);
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.rt.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    pub fn stroke_rounded(&self, rect: RectF, radius: f32, color: D2D1_COLOR_F, width: f32) {
        self.set_color(color);
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.rt.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F) {
        self.set_color(color);
        let el = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.FillEllipse(&el, &self.brush);
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F, width: f32) {
        self.set_color(color);
        let el = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.DrawEllipse(&el, &self.brush, width, None);
        }
    }

    pub fn draw_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, color: D2D1_COLOR_F, width: f32) {
        self.set_color(color);
        unsafe {
            self.rt.DrawLine(
                D2D_POINT_2F { x: x0, y: y0 },
                D2D_POINT_2F { x: x1, y: y1 },
                &self.brush,
                width,
                None,
            );
        }
    }

    pub fn draw_logo(&self, rect: RectF) {
        if let Some(ref bmp) = self.logo_bitmap {
            unsafe {
                self.rt.DrawBitmap(
                    bmp,
                    Some(&rect.to_d2d()),
                    1.0,
                    windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    pub fn draw_text(
        &self,
        text: &str,
        fmt: &IDWriteTextFormat,
        rect: RectF,
        color: D2D1_COLOR_F,
        h_align: i32,
        v_center: bool,
    ) {
        if text.is_empty() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        self.set_color(color);
        unsafe {
            let align = match h_align {
                1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            };
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(if v_center {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            });
            self.rt.DrawText(
                &wide,
                fmt,
                &rect.to_d2d(),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn draw_layout(&self, x: f32, y: f32, layout: &IDWriteTextLayout, color: D2D1_COLOR_F) {
        self.set_color(color);
        unsafe {
            self.rt.DrawTextLayout(
                D2D_POINT_2F { x, y },
                layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    pub fn push_clip(&self, rect: RectF) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect.to_d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    /// Crisp 1.5px monochrome vector icon matching our minimal floating dock design.
    pub fn draw_dock_icon(&self, rect: RectF, icon: DockIcon, active: bool, hovered: bool) {
        if active {
            self.fill_rounded(rect, 5.0, COL_SURFACE_ACTIVE);
        } else if hovered {
            self.fill_rounded(rect, 5.0, COL_SURFACE_HOVER);
        }

        let fg = if active {
            COL_ACCENT
        } else if hovered {
            COL_TEXT_PRIMARY
        } else {
            rgb(218, 218, 226)
        };

        let (cx, cy) = rect.center();
        let sw = 1.5;

        match icon {
            DockIcon::Edit => {
                let l = cx - 5.5;
                let t = cy - 5.5;
                let r = cx + 5.5;
                let b = cy + 5.5;
                self.draw_line(cx + 0.5, t, l, t, fg, sw);
                self.draw_line(l, t, l, b, fg, sw);
                self.draw_line(l, b, r, b, fg, sw);
                self.draw_line(r, b, r, cy - 0.5, fg, sw);
                self.draw_line(cx - 1.2, cy + 1.2, cx + 5.8, cy - 5.8, fg, sw);
            }
            DockIcon::Settings => {
                self.stroke_circle(cx, cy, 3.8, fg, sw);
                self.stroke_circle(cx, cy, 1.5, fg, 1.2);
                for i in 0..8 {
                    let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let (sin, cos) = angle.sin_cos();
                    self.draw_line(
                        cx + cos * 4.2,
                        cy + sin * 4.2,
                        cx + cos * 6.4,
                        cy + sin * 6.4,
                        fg,
                        1.6,
                    );
                }
            }
            DockIcon::Restart => {
                let bx = cx - 4.8;
                self.draw_line(bx, cy - 5.2, bx, cy + 5.2, fg, sw);
                self.draw_line(cx - 2.2, cy, cx + 4.8, cy - 5.0, fg, sw);
                self.draw_line(cx + 4.8, cy - 5.0, cx + 4.8, cy + 5.0, fg, sw);
                self.draw_line(cx + 4.8, cy + 5.0, cx - 2.2, cy, fg, sw);
            }
            DockIcon::Play => {
                let lx = cx - 3.8;
                let rx = cx + 5.2;
                self.draw_line(lx, cy - 5.4, lx, cy + 5.4, fg, sw);
                self.draw_line(lx, cy + 5.4, rx, cy, fg, sw);
                self.draw_line(rx, cy, lx, cy - 5.4, fg, sw);
            }
            DockIcon::Pause => {
                self.draw_line(cx - 2.8, cy - 5.0, cx - 2.8, cy + 5.0, fg, 1.8);
                self.draw_line(cx + 2.8, cy - 5.0, cx + 2.8, cy + 5.0, fg, 1.8);
            }
        }
    }

    pub fn draw_window_icon(&self, rect: RectF, kind: WindowIcon, hovered: bool) {
        let is_close = matches!(kind, WindowIcon::Close);
        if hovered {
            let bg = if is_close {
                COL_DANGER
            } else {
                rgba(255, 255, 255, 0.09)
            };
            self.fill_rounded(rect, 3.0, bg);
        }
        let fg = if hovered {
            rgb(255, 255, 255)
        } else {
            COL_TEXT_SECONDARY
        };
        let (cx, cy) = rect.center();
        let sw = 1.2;
        match kind {
            WindowIcon::Minimize => {
                self.draw_line(cx - 4.5, cy + 1.0, cx + 4.5, cy + 1.0, fg, sw);
            }
            WindowIcon::Maximize(is_max) => {
                if is_max {
                    let front = RectF::from_pos_size(cx - 4.5, cy - 2.5, 7.0, 7.0);
                    self.stroke_rect(front, fg, sw);
                    self.draw_line(
                        front.left + 2.0,
                        front.top - 2.0,
                        front.right + 2.0,
                        front.top - 2.0,
                        fg,
                        sw,
                    );
                    self.draw_line(
                        front.right + 2.0,
                        front.top - 2.0,
                        front.right + 2.0,
                        front.bottom - 2.0,
                        fg,
                        sw,
                    );
                } else {
                    let sq = RectF::from_pos_size(cx - 4.2, cy - 4.2, 8.4, 8.4);
                    self.stroke_rect(sq, fg, sw);
                }
            }
            WindowIcon::Close => {
                let d = 4.0;
                self.draw_line(cx - d, cy - d, cx + d, cy + d, fg, sw);
                self.draw_line(cx + d, cy - d, cx - d, cy + d, fg, sw);
            }
        }
    }
}

impl Drop for D2dRenderer {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.dib.is_invalid() {
                    let _ = DeleteObject(self.dib.into());
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

unsafe fn make_format(
    dwrite: &IDWriteFactory,
    mono: bool,
    semibold: bool,
    size: f32,
) -> Result<IDWriteTextFormat, String> {
    let family = if mono { w!("Consolas") } else { w!("Segoe UI") };
    let weight = if semibold {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    dwrite
        .CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )
        .map_err(|e| format!("CreateTextFormat failed: {e}"))
}

/// Converts the embedded 32x32 straight-RGBA logo into premultiplied BGRA for Direct2D.
unsafe fn create_logo_bitmap(rt: &ID2D1DCRenderTarget) -> Option<ID2D1Bitmap> {
    const RAW_RGBA: &[u8] = include_bytes!("../../assets/logo_32.rgba");
    let mut bgra = [0u8; 32 * 32 * 4];
    for i in 0..(32 * 32) {
        let r = RAW_RGBA[i * 4] as u16;
        let g = RAW_RGBA[i * 4 + 1] as u16;
        let b = RAW_RGBA[i * 4 + 2] as u16;
        let a = RAW_RGBA[i * 4 + 3] as u16;
        bgra[i * 4] = ((b * a + 127) / 255) as u8;
        bgra[i * 4 + 1] = ((g * a + 127) / 255) as u8;
        bgra[i * 4 + 2] = ((r * a + 127) / 255) as u8;
        bgra[i * 4 + 3] = a as u8;
    }

    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };

    rt.CreateBitmap(
        D2D_SIZE_U {
            width: 32,
            height: 32,
        },
        Some(bgra.as_ptr() as *const core::ffi::c_void),
        32 * 4,
        &props,
    )
    .ok()
}
