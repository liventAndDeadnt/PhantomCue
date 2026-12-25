use crate::core::config::ScrollDirection;

/// Video-like teleprompter playback state, decoupled from UI rendering for deterministic testing.
#[derive(Debug, Clone)]
pub struct PlayerState {
    pub position: f32,
    pub is_playing: bool,
    pub content_extent: f32,
    pub viewport_extent: f32,
    needs_initial_reset: bool,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            position: 20.0,
            is_playing: false,
            content_extent: 0.0,
            viewport_extent: 0.0,
            needs_initial_reset: true,
        }
    }
}

impl PlayerState {
    pub fn mark_reset(&mut self) {
        self.needs_initial_reset = true;
    }

    pub fn update_metrics(
        &mut self,
        direction: ScrollDirection,
        content_extent: f32,
        viewport_extent: f32,
    ) {
        self.content_extent = content_extent.max(0.0);
        self.viewport_extent = viewport_extent.max(0.0);
        if self.needs_initial_reset && self.viewport_extent > 1.0 {
            self.reset(direction);
        }
    }

    pub fn reset(&mut self, direction: ScrollDirection) {
        self.position = Self::start_position(direction, self.viewport_extent);
        self.needs_initial_reset = false;
    }

    /// Position where the beginning of the script is immediately visible near the reading guide.
    pub fn start_position(direction: ScrollDirection, viewport_extent: f32) -> f32 {
        match direction {
            ScrollDirection::Up => (viewport_extent * 0.28).max(16.0),
            ScrollDirection::Down => 16.0,
            ScrollDirection::Left => 24.0,
            ScrollDirection::Right => 24.0,
        }
    }

    /// Terminal position where reading the entire script finishes cleanly.
    pub fn end_position(
        direction: ScrollDirection,
        content_extent: f32,
        viewport_extent: f32,
    ) -> f32 {
        let start = Self::start_position(direction, viewport_extent);
        let travel = content_extent.max(1.0);
        match direction {
            ScrollDirection::Up | ScrollDirection::Left => start - travel,
            ScrollDirection::Down | ScrollDirection::Right => start + travel,
        }
    }

    pub fn travel_distance(&self) -> f32 {
        self.content_extent.max(1.0)
    }

    /// Returns normalized playback progress in `0.0..=1.0`.
    pub fn progress(&self, direction: ScrollDirection) -> f32 {
        if self.content_extent <= 1.0 || self.viewport_extent <= 1.0 {
            return 0.0;
        }
        let start = Self::start_position(direction, self.viewport_extent);
        let travel = self.travel_distance();
        let moved = match direction {
            ScrollDirection::Up | ScrollDirection::Left => start - self.position,
            ScrollDirection::Down | ScrollDirection::Right => self.position - start,
        };
        (moved / travel).clamp(0.0, 1.0)
    }

    /// Seeks directly to a normalized timeline position `0.0..=1.0`.
    pub fn seek_progress(&mut self, ratio: f32, direction: ScrollDirection) {
        let ratio = ratio.clamp(0.0, 1.0);
        let start = Self::start_position(direction, self.viewport_extent);
        let travel = self.travel_distance();
        self.position = match direction {
            ScrollDirection::Up | ScrollDirection::Left => start - ratio * travel,
            ScrollDirection::Down | ScrollDirection::Right => start + ratio * travel,
        };
        self.needs_initial_reset = false;
    }

    /// Skips forward (positive) or backward (negative) by `seconds` at the active scroll speed.
    pub fn skip_seconds(
        &mut self,
        seconds: f32,
        speed_px_per_sec: f32,
        direction: ScrollDirection,
    ) {
        let delta_px = seconds * speed_px_per_sec.max(1.0);
        let start = Self::start_position(direction, self.viewport_extent);
        let end = Self::end_position(direction, self.content_extent, self.viewport_extent);
        self.position = match direction {
            ScrollDirection::Up | ScrollDirection::Left => {
                (self.position - delta_px).clamp(end, start)
            }
            ScrollDirection::Down | ScrollDirection::Right => {
                (self.position + delta_px).clamp(start, end)
            }
        };
        self.needs_initial_reset = false;
    }

    /// Nudges scroll position by raw pointer wheel delta along the active axis.
    pub fn nudge(&mut self, delta: f32, direction: ScrollDirection) {
        let start = Self::start_position(direction, self.viewport_extent);
        let end = Self::end_position(direction, self.content_extent, self.viewport_extent);
        let (min_p, max_p) = if end < start {
            (end, start)
        } else {
            (start, end)
        };
        self.position = (self.position + delta).clamp(min_p, max_p);
        self.needs_initial_reset = false;
    }

    pub fn total_seconds(&self, speed_px_per_sec: f32) -> f32 {
        if self.content_extent <= 1.0 {
            return 0.0;
        }
        self.content_extent / speed_px_per_sec.max(1.0)
    }

    pub fn elapsed_seconds(&self, speed_px_per_sec: f32, direction: ScrollDirection) -> f32 {
        self.progress(direction) * self.total_seconds(speed_px_per_sec)
    }

    pub fn estimated_wpm(&self, word_count: usize, speed_px_per_sec: f32) -> u32 {
        let total = self.total_seconds(speed_px_per_sec);
        if word_count == 0 || total < 0.5 {
            return 0;
        }
        ((word_count as f32) / (total / 60.0)).round() as u32
    }

    /// Advances playback by `dt` seconds. Returns `true` if position updated.
    pub fn step(
        &mut self,
        dt: f32,
        speed_px_per_sec: f32,
        direction: ScrollDirection,
        looping: bool,
    ) -> bool {
        if !self.is_playing || dt <= 0.0 || self.viewport_extent <= 0.0 {
            return false;
        }

        let safe_dt = dt.min(0.08);
        let delta = speed_px_per_sec.max(0.0) * safe_dt;
        let end = Self::end_position(direction, self.content_extent, self.viewport_extent);

        match direction {
            ScrollDirection::Up | ScrollDirection::Left => {
                self.position -= delta;
                if self.position <= end {
                    if looping {
                        self.position = self.viewport_extent;
                    } else {
                        self.position = end;
                        self.is_playing = false;
                    }
                }
            }
            ScrollDirection::Down | ScrollDirection::Right => {
                self.position += delta;
                if self.position >= end {
                    if looping {
                        self.position = -self.content_extent;
                    } else {
                        self.position = end;
                        self.is_playing = false;
                    }
                }
            }
        }
        true
    }
}

/// Joins multi-line script for horizontal ticker mode using clean slash spacing.
pub fn to_horizontal_text(script: &str) -> String {
    script
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("   /   ")
}

pub fn format_timecode(secs: f32) -> String {
    let total = secs.max(0.0).round() as u32;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_and_progress_are_consistent() {
        let mut p = PlayerState::default();
        p.update_metrics(ScrollDirection::Up, 500.0, 200.0);
        assert!((p.progress(ScrollDirection::Up) - 0.0).abs() < 0.001);

        p.seek_progress(0.5, ScrollDirection::Up);
        assert!((p.progress(ScrollDirection::Up) - 0.5).abs() < 0.001);

        p.seek_progress(1.0, ScrollDirection::Up);
        assert!((p.progress(ScrollDirection::Up) - 1.0).abs() < 0.001);
    }

    #[test]
    fn skip_seconds_moves_by_expected_distance() {
        let mut p = PlayerState::default();
        p.update_metrics(ScrollDirection::Up, 1000.0, 200.0);
        p.skip_seconds(5.0, 50.0, ScrollDirection::Up);
        assert!((p.progress(ScrollDirection::Up) - 0.25).abs() < 0.001);

        p.skip_seconds(-5.0, 50.0, ScrollDirection::Up);
        assert!((p.progress(ScrollDirection::Up) - 0.0).abs() < 0.001);
    }

    #[test]
    fn stops_at_end_when_not_looping_and_wraps_when_looping() {
        let mut p = PlayerState::default();
        p.update_metrics(ScrollDirection::Up, 100.0, 200.0);
        p.seek_progress(0.95, ScrollDirection::Up);
        p.is_playing = true;

        p.step(0.08, 100.0, ScrollDirection::Up, false);
        assert!(!p.is_playing);
        assert!((p.progress(ScrollDirection::Up) - 1.0).abs() < 0.001);

        p.is_playing = true;
        p.step(0.05, 100.0, ScrollDirection::Up, true);
        assert!(p.is_playing);
        assert_eq!(p.position, 200.0);
    }

    #[test]
    fn timecode_and_horizontal_format() {
        assert_eq!(format_timecode(0.0), "00:00");
        assert_eq!(format_timecode(75.2), "01:15");
        assert_eq!(
            to_horizontal_text("Line 1\n\n Line 2 "),
            "Line 1   /   Line 2"
        );
    }
}
