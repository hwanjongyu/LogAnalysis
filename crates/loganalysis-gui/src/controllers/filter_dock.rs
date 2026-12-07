use gpui::{Pixels, Point};

use crate::types::FilterPanelPosition;

/// Default filter dock width in logical pixels when docked on the left or right.
pub const DEFAULT_FILTER_DOCK_WIDTH: f32 = 310.0;
/// Default filter dock height in logical pixels when docked at the bottom.
pub const DEFAULT_FILTER_DOCK_HEIGHT: f32 = 220.0;
/// Minimum allowed filter dock width in logical pixels.
pub const MIN_FILTER_DOCK_WIDTH: f32 = 180.0;
/// Maximum allowed filter dock width in logical pixels.
pub const MAX_FILTER_DOCK_WIDTH: f32 = 800.0;
/// Minimum allowed filter dock height in logical pixels.
pub const MIN_FILTER_DOCK_HEIGHT: f32 = 100.0;
/// Maximum allowed filter dock height in logical pixels.
pub const MAX_FILTER_DOCK_HEIGHT: f32 = 700.0;

/// Clamps filter dock width adjustment from `start_width + delta` to `[180.0, 800.0]`.
#[inline]
pub fn clamp_filter_dock_width(start_width: f32, delta: f32) -> f32 {
    (start_width + delta).clamp(MIN_FILTER_DOCK_WIDTH, MAX_FILTER_DOCK_WIDTH)
}

/// Clamps filter dock height adjustment from `start_height + delta` to `[100.0, 700.0]`.
#[inline]
pub fn clamp_filter_dock_height(start_height: f32, delta: f32) -> f32 {
    (start_height + delta).clamp(MIN_FILTER_DOCK_HEIGHT, MAX_FILTER_DOCK_HEIGHT)
}

/// Computes signed pixel resize delta for the active filter dock edge based on dock orientation.
#[inline]
pub fn compute_filter_dock_resize_delta(
    position: FilterPanelPosition,
    start_x: f32,
    current_x: f32,
    start_y: f32,
    current_y: f32,
) -> f32 {
    match position {
        FilterPanelPosition::Bottom => start_y - current_y,
        FilterPanelPosition::Left => current_x - start_x,
        FilterPanelPosition::Right => start_x - current_x,
    }
}

/// Returns `(DEFAULT_FILTER_DOCK_WIDTH, DEFAULT_FILTER_DOCK_HEIGHT)`.
#[inline]
pub fn default_filter_dock_size() -> (f32, f32) {
    (DEFAULT_FILTER_DOCK_WIDTH, DEFAULT_FILTER_DOCK_HEIGHT)
}

/// Controller managing Filter Dock layout, interactive resize drag, and Forensic Facets state.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterDockController {
    pub is_visible: bool,
    pub position: FilterPanelPosition,
    pub width: f32,
    pub height: f32,
    pub is_resizing: bool,
    pub drag_start_pos: Option<Point<Pixels>>,
    pub drag_start_size: f32,
    pub is_facets_visible: bool,
    pub facet_tags: Vec<(String, usize)>,
    pub has_auto_sampled_facets: bool,
}

impl Default for FilterDockController {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterDockController {
    /// Creates a new `FilterDockController` docked at the bottom with default dimensions.
    pub fn new() -> Self {
        let (width, height) = default_filter_dock_size();
        Self {
            is_visible: true,
            position: FilterPanelPosition::Bottom,
            width,
            height,
            is_resizing: false,
            drag_start_pos: None,
            drag_start_size: 0.0,
            is_facets_visible: true,
            facet_tags: Vec::new(),
            has_auto_sampled_facets: false,
        }
    }

    /// Toggles Filter Dock visibility and returns the updated visibility flag.
    pub fn toggle_visible(&mut self) -> bool {
        self.is_visible = !self.is_visible;
        self.is_visible
    }

    /// Toggles Forensic Facets bar visibility and returns the updated visibility flag.
    pub fn toggle_facets(&mut self) -> bool {
        self.is_facets_visible = !self.is_facets_visible;
        self.is_facets_visible
    }

    /// Cycles the Filter Dock position (`Bottom -> Left -> Right -> Bottom`) and returns the new position.
    pub fn cycle_position(&mut self) -> FilterPanelPosition {
        self.position = self.position.next();
        self.position
    }

    /// Begins an interactive dock splitter drag resize.
    pub fn start_resize(&mut self, pos: Point<Pixels>) {
        self.is_resizing = true;
        self.drag_start_pos = Some(pos);
        self.drag_start_size = if self.position == FilterPanelPosition::Bottom {
            self.height
        } else {
            self.width
        };
    }

    /// Updates width or height during interactive drag; returns `true` if dimension changed by `> 0.5px`.
    pub fn update_resize(&mut self, current_pos: Point<Pixels>) -> bool {
        if !self.is_resizing {
            return false;
        }
        let Some(start_pos) = self.drag_start_pos else {
            return false;
        };
        let start_x: f32 = start_pos.x.into();
        let current_x: f32 = current_pos.x.into();
        let start_y: f32 = start_pos.y.into();
        let current_y: f32 = current_pos.y.into();
        let delta =
            compute_filter_dock_resize_delta(self.position, start_x, current_x, start_y, current_y);
        match self.position {
            FilterPanelPosition::Bottom => {
                let new_height = clamp_filter_dock_height(self.drag_start_size, delta);
                if (self.height - new_height).abs() > 0.5 {
                    self.height = new_height;
                    true
                } else {
                    false
                }
            }
            FilterPanelPosition::Left | FilterPanelPosition::Right => {
                let new_width = clamp_filter_dock_width(self.drag_start_size, delta);
                if (self.width - new_width).abs() > 0.5 {
                    self.width = new_width;
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Ends any active dock splitter drag; returns `true` if resizing was active.
    pub fn stop_resize(&mut self) -> bool {
        if self.is_resizing {
            self.is_resizing = false;
            self.drag_start_pos = None;
            true
        } else {
            false
        }
    }

    /// Resets width (for side docks) or height (for bottom dock) to its default size.
    pub fn reset_size(&mut self) {
        let (default_width, default_height) = default_filter_dock_size();
        if self.position == FilterPanelPosition::Bottom {
            self.height = default_height;
        } else {
            self.width = default_width;
        }
    }

    /// Clears sampled facet tags and auto-sampling latch on source transition.
    pub fn reset_facets(&mut self) {
        self.facet_tags.clear();
        self.has_auto_sampled_facets = false;
    }

    /// Returns a read-only state snapshot of the filter dock & facets controller.
    pub fn state(&self) -> crate::types::FilterDockState {
        crate::types::FilterDockState {
            is_filter_dock_visible: self.is_visible,
            filter_panel_position: self.position,
            filter_dock_width: self.width,
            filter_dock_height: self.height,
            is_resizing_filter_dock: self.is_resizing,
            is_facets_visible: self.is_facets_visible,
            facet_tag_count: self.facet_tags.len(),
            has_auto_sampled_facets: self.has_auto_sampled_facets,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn test_filter_dock_controller_toggles_and_position_cycle() {
        let mut ctrl = FilterDockController::new();
        assert!(ctrl.is_visible);
        assert!(ctrl.is_facets_visible);
        assert_eq!(ctrl.position, FilterPanelPosition::Bottom);
        assert_eq!(ctrl.width, DEFAULT_FILTER_DOCK_WIDTH);
        assert_eq!(ctrl.height, DEFAULT_FILTER_DOCK_HEIGHT);
        assert_eq!(ctrl.state(), crate::types::FilterDockState::default());

        assert!(!ctrl.toggle_visible());
        assert!(ctrl.toggle_visible());

        assert!(!ctrl.toggle_facets());
        assert!(ctrl.toggle_facets());

        assert_eq!(ctrl.cycle_position(), FilterPanelPosition::Left);
        assert_eq!(ctrl.cycle_position(), FilterPanelPosition::Right);
        assert_eq!(ctrl.cycle_position(), FilterPanelPosition::Bottom);
    }

    #[test]
    fn test_filter_dock_controller_resize_all_positions_and_reset() {
        let mut ctrl = FilterDockController::new();
        assert!(!ctrl.update_resize(point(px(0.0), px(0.0))));
        assert!(!ctrl.stop_resize());

        // Bottom resize: dragging up increases height
        ctrl.start_resize(point(px(100.0), px(500.0)));
        assert!(ctrl.update_resize(point(px(100.0), px(420.0))));
        assert_eq!(ctrl.height, 300.0);
        assert!(ctrl.stop_resize());
        ctrl.reset_size();
        assert_eq!(ctrl.height, DEFAULT_FILTER_DOCK_HEIGHT);

        // Left resize: dragging right increases width
        ctrl.cycle_position();
        assert_eq!(ctrl.position, FilterPanelPosition::Left);
        ctrl.start_resize(point(px(310.0), px(100.0)));
        assert!(ctrl.update_resize(point(px(400.0), px(100.0))));
        assert_eq!(ctrl.width, 400.0);
        assert!(ctrl.stop_resize());
        ctrl.reset_size();
        assert_eq!(ctrl.width, DEFAULT_FILTER_DOCK_WIDTH);

        // Right resize: dragging left increases width, clamped at MAX
        ctrl.cycle_position();
        assert_eq!(ctrl.position, FilterPanelPosition::Right);
        ctrl.start_resize(point(px(900.0), px(100.0)));
        assert!(ctrl.update_resize(point(px(100.0), px(100.0))));
        assert_eq!(ctrl.width, MAX_FILTER_DOCK_WIDTH);
        assert!(ctrl.stop_resize());
    }

    #[test]
    fn test_filter_dock_controller_reset_facets() {
        let mut ctrl = FilterDockController::new();
        ctrl.facet_tags = vec![("ActivityManager".to_string(), 15)];
        ctrl.has_auto_sampled_facets = true;
        assert_eq!(ctrl.state().facet_tag_count, 1);

        ctrl.reset_facets();
        assert!(ctrl.facet_tags.is_empty());
        assert!(!ctrl.has_auto_sampled_facets);
        assert_eq!(ctrl.state().facet_tag_count, 0);
    }
}
