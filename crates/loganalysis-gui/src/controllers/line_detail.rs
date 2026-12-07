use gpui::{Pixels, Point};

use crate::components::log_view::{
    format_line_detail_text, LineDetailFormatted, LINE_DETAIL_RENDER_MAX_BYTES,
};

/// Default height in logical pixels of the collapsible Line Detail inspector panel.
pub const DEFAULT_LINE_DETAIL_HEIGHT: f32 = 160.0;
/// Minimum allowed height in logical pixels of the collapsible Line Detail inspector panel.
pub const MIN_LINE_DETAIL_HEIGHT: f32 = 90.0;
/// Maximum allowed height in logical pixels of the collapsible Line Detail inspector panel.
pub const MAX_LINE_DETAIL_HEIGHT: f32 = 420.0;

/// Clamps Line Detail inspector panel height adjustment from `start_height + delta` to `[90.0, 420.0]`.
#[inline]
pub fn clamp_line_detail_height(start_height: f32, delta: f32) -> f32 {
    let sum = start_height + delta;
    if !sum.is_finite() {
        return DEFAULT_LINE_DETAIL_HEIGHT;
    }
    sum.clamp(MIN_LINE_DETAIL_HEIGHT, MAX_LINE_DETAIL_HEIGHT)
}

/// Cache key identifying a formatted Line Detail payload for a specific line and JSON mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineDetailCacheKey {
    pub is_secondary: bool,
    pub abs_source_idx: usize,
    pub pretty_json: bool,
    pub line_len: usize,
}

/// Controller managing collapsible Line Detail inspector state, resize drag, and formatting cache.
#[derive(Clone, Debug, PartialEq)]
pub struct LineDetailController {
    pub is_open: bool,
    pub height: f32,
    pub is_resizing: bool,
    pub drag_start_pos: Option<Point<Pixels>>,
    pub drag_start_height: f32,
    pub is_json_pretty: bool,
    pub inspected_key: Option<(bool, usize)>,
    pub cached: Option<(LineDetailCacheKey, LineDetailFormatted)>,
}

impl Default for LineDetailController {
    fn default() -> Self {
        Self::new()
    }
}

impl LineDetailController {
    /// Creates a new `LineDetailController` with default panel dimensions and JSON pretty-printing enabled.
    pub fn new() -> Self {
        Self {
            is_open: false,
            height: DEFAULT_LINE_DETAIL_HEIGHT,
            is_resizing: false,
            drag_start_pos: None,
            drag_start_height: DEFAULT_LINE_DETAIL_HEIGHT,
            is_json_pretty: true,
            inspected_key: None,
            cached: None,
        }
    }

    /// Opens the inspector if closed; returns `true` when visibility changed.
    pub fn open(&mut self) -> bool {
        if !self.is_open {
            self.is_open = true;
            true
        } else {
            false
        }
    }

    /// Closes the inspector and cancels any active resize drag; returns `true` if state changed.
    pub fn close(&mut self) -> bool {
        if self.is_open || self.is_resizing {
            self.is_open = false;
            self.is_resizing = false;
            self.drag_start_pos = None;
            true
        } else {
            false
        }
    }

    /// Toggles JSON pretty-printing and invalidates the formatted payload cache.
    pub fn toggle_json_pretty(&mut self) -> bool {
        self.is_json_pretty = !self.is_json_pretty;
        self.cached = None;
        self.is_json_pretty
    }

    /// Begins an interactive vertical splitter drag resize.
    pub fn start_resize(&mut self, pos: Point<Pixels>) {
        self.is_resizing = true;
        self.drag_start_pos = Some(pos);
        self.drag_start_height = self.height;
    }

    /// Updates height during vertical splitter drag; returns `true` when height changed by `> 0.5px`.
    pub fn update_resize(&mut self, current_pos: Point<Pixels>) -> bool {
        if !self.is_resizing {
            return false;
        }
        let Some(start_pos) = self.drag_start_pos else {
            return false;
        };
        let start_y: f32 = start_pos.y.into();
        let current_y: f32 = current_pos.y.into();
        let new_height = clamp_line_detail_height(self.drag_start_height, start_y - current_y);
        if (self.height - new_height).abs() > 0.5 {
            self.height = new_height;
            true
        } else {
            false
        }
    }

    /// Ends any active vertical splitter drag; returns `true` if resizing was active.
    pub fn stop_resize(&mut self) -> bool {
        if self.is_resizing {
            self.is_resizing = false;
            self.drag_start_pos = None;
            true
        } else {
            false
        }
    }

    /// Resets panel height to [`DEFAULT_LINE_DETAIL_HEIGHT`].
    pub fn reset_height(&mut self) {
        self.height = DEFAULT_LINE_DETAIL_HEIGHT;
    }

    /// Updates `inspected_key` and clears `cached` if the inspected line changed.
    /// Returns `true` when the key changed (callers should reset `line_detail_scroll_handle`).
    pub fn sync_inspected_key(&mut self, next_key: Option<(bool, usize)>) -> bool {
        if self.inspected_key != next_key {
            self.inspected_key = next_key;
            self.cached = None;
            true
        } else {
            false
        }
    }

    /// Clears only the formatted line cache.
    pub fn clear_cache(&mut self) {
        self.cached = None;
    }

    /// Clears inspected key and formatted cache on primary source reset.
    pub fn reset_for_source_switch(&mut self) {
        self.inspected_key = None;
        self.cached = None;
    }

    /// Populates `cached` when absent or stale for the given physical line and `is_json_pretty` flag.
    pub fn ensure_cache(&mut self, is_secondary: bool, abs_source_idx: usize, line_text: &str) {
        let key = LineDetailCacheKey {
            is_secondary,
            abs_source_idx,
            pretty_json: self.is_json_pretty,
            line_len: line_text.len(),
        };
        if self
            .cached
            .as_ref()
            .is_some_and(|(cached_key, _)| *cached_key == key)
        {
            return;
        }
        let formatted =
            format_line_detail_text(line_text, self.is_json_pretty, LINE_DETAIL_RENDER_MAX_BYTES);
        self.cached = Some((key, formatted));
    }

    /// Returns a read-only state snapshot of the Line Detail inspector controller.
    pub fn state(&self) -> crate::types::LineDetailState {
        crate::types::LineDetailState {
            is_line_detail_open: self.is_open,
            line_detail_height: self.height,
            is_resizing_line_detail: self.is_resizing,
            is_line_detail_json_pretty: self.is_json_pretty,
            line_detail_inspected_key: self.inspected_key,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn test_line_detail_controller_new_and_default_state() {
        let ctrl = LineDetailController::new();
        assert!(!ctrl.is_open);
        assert_eq!(ctrl.height, DEFAULT_LINE_DETAIL_HEIGHT);
        assert!(!ctrl.is_resizing);
        assert!(ctrl.drag_start_pos.is_none());
        assert_eq!(ctrl.drag_start_height, DEFAULT_LINE_DETAIL_HEIGHT);
        assert!(ctrl.is_json_pretty);
        assert!(ctrl.inspected_key.is_none());
        assert!(ctrl.cached.is_none());
        assert_eq!(ctrl.state(), crate::types::LineDetailState::default());
    }

    #[test]
    fn test_line_detail_controller_open_close_and_cancel_resize() {
        let mut ctrl = LineDetailController::new();
        assert!(ctrl.open());
        assert!(!ctrl.open());
        assert!(ctrl.is_open);

        ctrl.start_resize(point(px(100.0), px(300.0)));
        assert!(ctrl.is_resizing);
        assert!(ctrl.drag_start_pos.is_some());

        assert!(ctrl.close());
        assert!(!ctrl.is_open);
        assert!(!ctrl.is_resizing);
        assert!(ctrl.drag_start_pos.is_none());
        assert!(!ctrl.close());
    }

    #[test]
    fn test_line_detail_controller_resize_clamping_and_reset() {
        let mut ctrl = LineDetailController::new();
        assert!(!ctrl.update_resize(point(px(0.0), px(100.0))));
        assert!(!ctrl.stop_resize());

        ctrl.start_resize(point(px(10.0), px(400.0)));
        // Dragging upwards increases height (400 - 340 = +60 -> 220)
        assert!(ctrl.update_resize(point(px(10.0), px(340.0))));
        assert_eq!(ctrl.height, 220.0);

        // Sub-0.5px jitter does not report change
        assert!(!ctrl.update_resize(point(px(10.0), px(339.8))));

        // Clamped to MAX_LINE_DETAIL_HEIGHT
        assert!(ctrl.update_resize(point(px(10.0), px(0.0))));
        assert_eq!(ctrl.height, MAX_LINE_DETAIL_HEIGHT);

        // Clamped to MIN_LINE_DETAIL_HEIGHT
        assert!(ctrl.update_resize(point(px(10.0), px(900.0))));
        assert_eq!(ctrl.height, MIN_LINE_DETAIL_HEIGHT);

        assert!(ctrl.stop_resize());
        assert!(!ctrl.is_resizing);

        ctrl.reset_height();
        assert_eq!(ctrl.height, DEFAULT_LINE_DETAIL_HEIGHT);
    }

    #[test]
    fn test_line_detail_controller_toggle_json_sync_and_cache() {
        let mut ctrl = LineDetailController::new();
        let line = r#"INFO req {"a":1,"b":2}"#;

        ctrl.ensure_cache(false, 42, line);
        assert!(ctrl.cached.is_some());
        let first_text = ctrl.cached.as_ref().unwrap().1.display_text.clone();

        // Calling ensure_cache with identical key keeps existing entry
        ctrl.ensure_cache(false, 42, line);
        assert_eq!(ctrl.cached.as_ref().unwrap().1.display_text, first_text);

        // Toggling JSON pretty mode clears cache and reformats cleanly
        assert!(!ctrl.toggle_json_pretty());
        assert!(ctrl.cached.is_none());
        ctrl.ensure_cache(false, 42, line);
        assert!(ctrl.cached.is_some());

        // sync_inspected_key invalidates cache only when key changes
        assert!(ctrl.sync_inspected_key(Some((false, 42))));
        assert!(ctrl.cached.is_none());
        ctrl.ensure_cache(false, 42, line);
        assert!(!ctrl.sync_inspected_key(Some((false, 42))));
        assert!(ctrl.cached.is_some());

        ctrl.reset_for_source_switch();
        assert!(ctrl.inspected_key.is_none());
        assert!(ctrl.cached.is_none());
    }
}
