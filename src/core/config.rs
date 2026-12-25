use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

impl ScrollDirection {
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }

    pub fn all() -> [Self; 4] {
        [Self::Up, Self::Down, Self::Left, Self::Right]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
}

impl TextAlign {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Center => "Center",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "center" => Some(Self::Center),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppConfig {
    pub speed_px_per_sec: f32,
    pub font_size: f32,
    pub line_height: f32,
    pub h_margin: f32,
    pub direction: ScrollDirection,
    pub text_align: TextAlign,
    pub bg_opacity: f32,
    pub is_transparent: bool,
    pub always_on_top: bool,
    pub stealth_enabled: bool,
    pub hide_from_taskbar: bool,
    pub zen_mode: bool,
    pub loop_scroll: bool,
    pub show_reading_guide: bool,
    pub watch_file: bool,
    pub linked_file: Option<String>,
    pub window_pos: Option<[f32; 2]>,
    pub window_size: [f32; 2],
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            speed_px_per_sec: 60.0,
            font_size: 28.0,
            line_height: 1.35,
            h_margin: 24.0,
            direction: ScrollDirection::Up,
            text_align: TextAlign::Left,
            bg_opacity: 0.92,
            is_transparent: false,
            always_on_top: true,
            stealth_enabled: true,
            hide_from_taskbar: true,
            zen_mode: true,
            loop_scroll: false,
            show_reading_guide: true,
            watch_file: true,
            linked_file: None,
            window_pos: None,
            window_size: [680.0, 260.0],
        }
    }
}

impl AppConfig {
    pub const MIN_SPEED: f32 = 10.0;
    pub const MAX_SPEED: f32 = 360.0;
    pub const MIN_FONT: f32 = 14.0;
    pub const MAX_FONT: f32 = 72.0;
    pub const MIN_LINE_HEIGHT: f32 = 1.05;
    pub const MAX_LINE_HEIGHT: f32 = 2.0;
    pub const MIN_MARGIN: f32 = 8.0;
    pub const MAX_MARGIN: f32 = 96.0;

    pub fn default_script() -> String {
        String::from(
            "PhantomCue is ready.\n\n\
             Click the Edit icon below to write or paste your script, or open a .txt / .md file from your computer.\n\n\
             Press Play (or Space) to start scrolling, adjust the speed with the slider, or drag the right scrollbar to jump anywhere in your script.\n\n\
             Open Settings (the gear icon) to customize font size, background opacity, capture exclusion, and Ghost click-through mode.",
        )
    }

    pub fn effective_bg_alpha(&self) -> u8 {
        if self.is_transparent {
            0
        } else {
            (self.bg_opacity.clamp(0.0, 1.0) * 255.0).round() as u8
        }
    }

    pub fn adjust_speed(&mut self, delta: f32) {
        self.speed_px_per_sec =
            (self.speed_px_per_sec + delta).clamp(Self::MIN_SPEED, Self::MAX_SPEED);
    }

    pub fn data_dir() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join("PhantomCue");
            }
        }
        PathBuf::from(".")
    }

    pub fn config_path() -> PathBuf {
        let dir = Self::data_dir();
        if dir == std::path::Path::new(".") {
            PathBuf::from("phantomcue_config.ini")
        } else {
            dir.join("config.ini")
        }
    }

    pub fn script_path() -> PathBuf {
        let dir = Self::data_dir();
        if dir == std::path::Path::new(".") {
            PathBuf::from("phantomcue_script.txt")
        } else {
            dir.join("script.txt")
        }
    }

    pub fn load() -> Self {
        match fs::read_to_string(Self::config_path()) {
            Ok(raw) => Self::parse_ini(&raw),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let _ = fs::write(path, self.to_ini());
    }

    pub fn load_script(&self) -> String {
        if let Some(ref linked) = self.linked_file {
            if let Ok(text) = fs::read_to_string(linked) {
                return text;
            }
        }
        fs::read_to_string(Self::script_path()).unwrap_or_else(|_| Self::default_script())
    }

    pub fn save_script(text: &str) {
        let path = Self::script_path();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let _ = fs::write(path, text);
    }

    pub fn to_ini(&self) -> String {
        let mut out = String::with_capacity(512);
        out.push_str(&format!("speed_px_per_sec={:.2}\n", self.speed_px_per_sec));
        out.push_str(&format!("font_size={:.2}\n", self.font_size));
        out.push_str(&format!("line_height={:.2}\n", self.line_height));
        out.push_str(&format!("h_margin={:.2}\n", self.h_margin));
        out.push_str(&format!("direction={}\n", self.direction.as_str()));
        out.push_str(&format!("text_align={}\n", self.text_align.as_str()));
        out.push_str(&format!("bg_opacity={:.3}\n", self.bg_opacity));
        out.push_str(&format!("is_transparent={}\n", self.is_transparent));
        out.push_str(&format!("always_on_top={}\n", self.always_on_top));
        out.push_str(&format!("stealth_enabled={}\n", self.stealth_enabled));
        out.push_str(&format!("hide_from_taskbar={}\n", self.hide_from_taskbar));
        out.push_str(&format!("zen_mode={}\n", self.zen_mode));
        out.push_str(&format!("loop_scroll={}\n", self.loop_scroll));
        out.push_str(&format!("show_reading_guide={}\n", self.show_reading_guide));
        out.push_str(&format!("watch_file={}\n", self.watch_file));
        if let Some(ref f) = self.linked_file {
            out.push_str(&format!("linked_file={}\n", f.replace(['\r', '\n'], "")));
        }
        if let Some([x, y]) = self.window_pos {
            out.push_str(&format!("window_x={:.1}\n", x));
            out.push_str(&format!("window_y={:.1}\n", y));
        }
        out.push_str(&format!("window_w={:.1}\n", self.window_size[0]));
        out.push_str(&format!("window_h={:.1}\n", self.window_size[1]));
        out
    }

    pub fn parse_ini(raw: &str) -> Self {
        let mut cfg = Self::default();
        let mut wx: Option<f32> = None;
        let mut wy: Option<f32> = None;

        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let val = val.trim();

            match key {
                "speed_px_per_sec" => {
                    if let Ok(v) = val.parse::<f32>() {
                        cfg.speed_px_per_sec = v.clamp(Self::MIN_SPEED, Self::MAX_SPEED);
                    }
                }
                "font_size" => {
                    if let Ok(v) = val.parse::<f32>() {
                        cfg.font_size = v.clamp(Self::MIN_FONT, Self::MAX_FONT);
                    }
                }
                "line_height" => {
                    if let Ok(v) = val.parse::<f32>() {
                        cfg.line_height = v.clamp(Self::MIN_LINE_HEIGHT, Self::MAX_LINE_HEIGHT);
                    }
                }
                "h_margin" => {
                    if let Ok(v) = val.parse::<f32>() {
                        cfg.h_margin = v.clamp(Self::MIN_MARGIN, Self::MAX_MARGIN);
                    }
                }
                "direction" => {
                    if let Some(d) = ScrollDirection::parse(val) {
                        cfg.direction = d;
                    }
                }
                "text_align" => {
                    if let Some(a) = TextAlign::parse(val) {
                        cfg.text_align = a;
                    }
                }
                "bg_opacity" => {
                    if let Ok(v) = val.parse::<f32>() {
                        cfg.bg_opacity = v.clamp(0.0, 1.0);
                    }
                }
                "is_transparent" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.is_transparent = v;
                    }
                }
                "always_on_top" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.always_on_top = v;
                    }
                }
                "stealth_enabled" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.stealth_enabled = v;
                    }
                }
                "hide_from_taskbar" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.hide_from_taskbar = v;
                    }
                }
                "zen_mode" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.zen_mode = v;
                    }
                }
                "loop_scroll" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.loop_scroll = v;
                    }
                }
                "show_reading_guide" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.show_reading_guide = v;
                    }
                }
                "watch_file" => {
                    if let Ok(v) = val.parse::<bool>() {
                        cfg.watch_file = v;
                    }
                }
                "linked_file" => {
                    if !val.is_empty() {
                        cfg.linked_file = Some(val.to_string());
                    }
                }
                "window_x" => {
                    if let Ok(v) = val.parse::<f32>() {
                        if v.is_finite() {
                            wx = Some(v);
                        }
                    }
                }
                "window_y" => {
                    if let Ok(v) = val.parse::<f32>() {
                        if v.is_finite() {
                            wy = Some(v);
                        }
                    }
                }
                "window_w" => {
                    if let Ok(v) = val.parse::<f32>() {
                        if v.is_finite() {
                            cfg.window_size[0] = v.clamp(360.0, 3840.0);
                        }
                    }
                }
                "window_h" => {
                    if let Ok(v) = val.parse::<f32>() {
                        if v.is_finite() {
                            cfg.window_size[1] = v.clamp(150.0, 2160.0);
                        }
                    }
                }
                _ => {}
            }
        }

        if let (Some(x), Some(y)) = (wx, wy) {
            cfg.window_pos = Some([x, y]);
        }

        cfg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_roundtrip_preserves_values() {
        let cfg = AppConfig {
            speed_px_per_sec: 112.5,
            font_size: 34.0,
            line_height: 1.5,
            h_margin: 32.0,
            direction: ScrollDirection::Left,
            text_align: TextAlign::Center,
            bg_opacity: 0.65,
            is_transparent: true,
            always_on_top: false,
            stealth_enabled: true,
            hide_from_taskbar: false,
            zen_mode: false,
            loop_scroll: true,
            show_reading_guide: false,
            watch_file: false,
            linked_file: Some(r"C:\Notes\demo.md".to_string()),
            window_pos: Some([120.0, 48.0]),
            window_size: [720.0, 310.0],
        };

        let raw = cfg.to_ini();
        let parsed = AppConfig::parse_ini(&raw);
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn malformed_ini_falls_back_safely() {
        let parsed = AppConfig::parse_ini("speed_px_per_sec=abc\nfont_size=9999\nunknown=123\n");
        assert_eq!(
            parsed.speed_px_per_sec,
            AppConfig::default().speed_px_per_sec
        );
        assert_eq!(parsed.font_size, AppConfig::MAX_FONT);
    }
}
