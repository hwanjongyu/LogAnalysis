use std::cell::Cell;
use std::rc::Rc;

use gpui::{Bounds, Pixels};

/// Controller managing primary and secondary log viewport scrollbar drag flags,
/// horizontal grab offset, prepainted track bounds, and last clamped vertical scroll offsets.
///
/// Uses `Rc<Cell<_>>` for values updated inside GPUI `on_children_prepainted` closures
/// (making this controller `!Send + !Sync`, matching UI-thread GPUI workspace ownership).
/// Deliberately does not derive `Clone` to avoid accidental shallow `Rc<Cell<_>>` aliasing;
/// use [`Self::state`] for value snapshots.
#[derive(Debug)]
pub struct ViewportScrollController {
    pub is_dragging_scrollbar: bool,
    pub is_dragging_secondary_scrollbar: bool,
    pub is_dragging_h_scrollbar: bool,
    pub is_dragging_secondary_h_scrollbar: bool,
    pub h_scrollbar_drag_grab_offset: Option<f32>,
    pub h_scrollbar_track_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub secondary_h_scrollbar_track_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub primary_last_clamped_scroll_y: Rc<Cell<f32>>,
    pub secondary_last_clamped_scroll_y: Rc<Cell<f32>>,
}

impl Default for ViewportScrollController {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportScrollController {
    /// Creates a new `ViewportScrollController` with all drag flags cleared and zeroed cells.
    pub fn new() -> Self {
        Self {
            is_dragging_scrollbar: false,
            is_dragging_secondary_scrollbar: false,
            is_dragging_h_scrollbar: false,
            is_dragging_secondary_h_scrollbar: false,
            h_scrollbar_drag_grab_offset: None,
            h_scrollbar_track_bounds: Rc::new(Cell::new(Bounds::default())),
            secondary_h_scrollbar_track_bounds: Rc::new(Cell::new(Bounds::default())),
            primary_last_clamped_scroll_y: Rc::new(Cell::new(0.0)),
            secondary_last_clamped_scroll_y: Rc::new(Cell::new(0.0)),
        }
    }

    /// Returns `true` when the vertical scrollbar for the given pane (`is_primary`) is actively dragged.
    #[inline]
    pub fn is_dragging_vertical(&self, is_primary: bool) -> bool {
        if is_primary {
            self.is_dragging_scrollbar
        } else {
            self.is_dragging_secondary_scrollbar
        }
    }

    /// Returns `true` when the horizontal scrollbar for the given pane (`is_primary`) is actively dragged.
    #[inline]
    pub fn is_dragging_horizontal(&self, is_primary: bool) -> bool {
        if is_primary {
            self.is_dragging_h_scrollbar
        } else {
            self.is_dragging_secondary_h_scrollbar
        }
    }

    /// Begins vertical scrollbar thumb/track dragging for the primary or secondary pane.
    #[inline]
    pub fn start_vertical_drag(&mut self, is_primary: bool) {
        if is_primary {
            self.is_dragging_scrollbar = true;
        } else {
            self.is_dragging_secondary_scrollbar = true;
        }
    }

    /// Begins horizontal scrollbar thumb/track dragging for the primary or secondary pane.
    #[inline]
    pub fn start_horizontal_drag(&mut self, is_primary: bool, grab_offset: f32) {
        self.h_scrollbar_drag_grab_offset = Some(grab_offset);
        if is_primary {
            self.is_dragging_h_scrollbar = true;
        } else {
            self.is_dragging_secondary_h_scrollbar = true;
        }
    }

    /// Returns the shared horizontal scrollbar track bounds cell for the given pane.
    #[inline]
    pub fn h_track_bounds_cell(&self, is_primary: bool) -> &Rc<Cell<Bounds<Pixels>>> {
        if is_primary {
            &self.h_scrollbar_track_bounds
        } else {
            &self.secondary_h_scrollbar_track_bounds
        }
    }

    /// Returns the shared last-clamped vertical scroll offset cell for the given pane.
    #[inline]
    pub fn last_clamped_scroll_y_cell(&self, is_primary: bool) -> &Rc<Cell<f32>> {
        if is_primary {
            &self.primary_last_clamped_scroll_y
        } else {
            &self.secondary_last_clamped_scroll_y
        }
    }

    /// Clears all primary and secondary vertical/horizontal scrollbar drag flags and grab offset.
    /// Returns `true` if any drag state was active.
    pub fn clear_drag_flags(&mut self) -> bool {
        let had_drag = self.is_dragging_scrollbar
            || self.is_dragging_secondary_scrollbar
            || self.is_dragging_h_scrollbar
            || self.is_dragging_secondary_h_scrollbar
            || self.h_scrollbar_drag_grab_offset.is_some();
        if had_drag {
            self.is_dragging_scrollbar = false;
            self.is_dragging_secondary_scrollbar = false;
            self.is_dragging_h_scrollbar = false;
            self.is_dragging_secondary_h_scrollbar = false;
            self.h_scrollbar_drag_grab_offset = None;
        }
        had_drag
    }

    /// Resets horizontal drag flags and grab offset (e.g., when disabling full-line horizontal scrolling).
    pub fn reset_horizontal_drag(&mut self) {
        self.is_dragging_h_scrollbar = false;
        self.is_dragging_secondary_h_scrollbar = false;
        self.h_scrollbar_drag_grab_offset = None;
    }

    /// Resets primary viewport clamped scroll offset and active primary drag state on source transition.
    pub fn reset_primary(&mut self) {
        self.primary_last_clamped_scroll_y.set(0.0);
        self.is_dragging_scrollbar = false;
        self.is_dragging_h_scrollbar = false;
        self.h_scrollbar_drag_grab_offset = None;
    }

    /// Resets secondary viewport clamped scroll offset and active secondary drag state on split close/load.
    pub fn reset_secondary(&mut self) {
        self.secondary_last_clamped_scroll_y.set(0.0);
        self.is_dragging_secondary_scrollbar = false;
        self.is_dragging_secondary_h_scrollbar = false;
        self.h_scrollbar_drag_grab_offset = None;
    }

    /// Returns a read-only value snapshot of the viewport scroll controller.
    pub fn state(&self) -> crate::types::ViewportScrollState {
        crate::types::ViewportScrollState {
            is_dragging_scrollbar: self.is_dragging_scrollbar,
            is_dragging_secondary_scrollbar: self.is_dragging_secondary_scrollbar,
            is_dragging_h_scrollbar: self.is_dragging_h_scrollbar,
            is_dragging_secondary_h_scrollbar: self.is_dragging_secondary_h_scrollbar,
            h_scrollbar_drag_grab_offset: self.h_scrollbar_drag_grab_offset,
            h_scrollbar_track_bounds: self.h_scrollbar_track_bounds.get(),
            secondary_h_scrollbar_track_bounds: self.secondary_h_scrollbar_track_bounds.get(),
            primary_last_clamped_scroll_y: self.primary_last_clamped_scroll_y.get(),
            secondary_last_clamped_scroll_y: self.secondary_last_clamped_scroll_y.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ViewportScrollController;
    use crate::types::ViewportScrollState;
    use gpui::{point, px, size, Bounds};

    #[test]
    fn test_viewport_scroll_controller_new_and_default_state() {
        let ctrl = ViewportScrollController::new();
        let default_ctrl = ViewportScrollController::default();

        assert!(!ctrl.is_dragging_vertical(true));
        assert!(!ctrl.is_dragging_vertical(false));
        assert!(!ctrl.is_dragging_horizontal(true));
        assert!(!ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert_eq!(ctrl.h_track_bounds_cell(true).get(), Bounds::default());
        assert_eq!(ctrl.h_track_bounds_cell(false).get(), Bounds::default());
        assert_eq!(ctrl.last_clamped_scroll_y_cell(true).get(), 0.0);
        assert_eq!(ctrl.last_clamped_scroll_y_cell(false).get(), 0.0);

        assert_eq!(ctrl.state(), ViewportScrollState::default());
        assert_eq!(default_ctrl.state(), ViewportScrollState::default());
    }

    #[test]
    fn test_viewport_scroll_controller_start_and_clear_drag_flags() {
        let mut ctrl = ViewportScrollController::new();
        assert!(!ctrl.clear_drag_flags());

        // Single primary vertical flag
        ctrl.start_vertical_drag(true);
        assert!(ctrl.is_dragging_vertical(true));
        assert!(!ctrl.is_dragging_vertical(false));
        assert!(ctrl.clear_drag_flags());
        assert!(!ctrl.is_dragging_vertical(true));
        assert!(!ctrl.clear_drag_flags());

        // Single secondary vertical flag
        ctrl.start_vertical_drag(false);
        assert!(!ctrl.is_dragging_vertical(true));
        assert!(ctrl.is_dragging_vertical(false));
        assert!(ctrl.clear_drag_flags());
        assert!(!ctrl.is_dragging_vertical(false));
        assert!(!ctrl.clear_drag_flags());

        // Single primary horizontal flag + grab offset
        ctrl.start_horizontal_drag(true, 12.5);
        assert!(ctrl.is_dragging_horizontal(true));
        assert!(!ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, Some(12.5));
        assert!(ctrl.clear_drag_flags());
        assert!(!ctrl.is_dragging_horizontal(true));
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert!(!ctrl.clear_drag_flags());

        // Single secondary horizontal flag + grab offset
        ctrl.start_horizontal_drag(false, 24.0);
        assert!(!ctrl.is_dragging_horizontal(true));
        assert!(ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, Some(24.0));
        assert!(ctrl.clear_drag_flags());
        assert!(!ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert!(!ctrl.clear_drag_flags());

        // Orphan grab offset alone still triggers clear_drag_flags() == true
        ctrl.h_scrollbar_drag_grab_offset = Some(3.0);
        assert!(ctrl.clear_drag_flags());
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert!(!ctrl.clear_drag_flags());
    }

    #[test]
    fn test_viewport_scroll_controller_reset_primary_secondary_and_horizontal() {
        let mut ctrl = ViewportScrollController::new();

        // Populate both primary and secondary state
        ctrl.start_vertical_drag(true);
        ctrl.start_vertical_drag(false);
        ctrl.start_horizontal_drag(true, 18.0);
        ctrl.start_horizontal_drag(false, 22.0);
        ctrl.last_clamped_scroll_y_cell(true).set(-120.0);
        ctrl.last_clamped_scroll_y_cell(false).set(-340.0);

        // reset_primary clears primary V/H flags, primary clamped Y, and grab offset while preserving secondary flags & clamped Y
        ctrl.reset_primary();
        assert!(!ctrl.is_dragging_vertical(true));
        assert!(!ctrl.is_dragging_horizontal(true));
        assert_eq!(ctrl.last_clamped_scroll_y_cell(true).get(), 0.0);
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert!(ctrl.is_dragging_vertical(false));
        assert!(ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.last_clamped_scroll_y_cell(false).get(), -340.0);

        // Re-populate primary state, then reset_secondary
        ctrl.start_vertical_drag(true);
        ctrl.start_horizontal_drag(true, 9.5);
        ctrl.last_clamped_scroll_y_cell(true).set(-80.0);
        ctrl.reset_secondary();
        assert!(!ctrl.is_dragging_vertical(false));
        assert!(!ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.last_clamped_scroll_y_cell(false).get(), 0.0);
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert!(ctrl.is_dragging_vertical(true));
        assert!(ctrl.is_dragging_horizontal(true));
        assert_eq!(ctrl.last_clamped_scroll_y_cell(true).get(), -80.0);

        // reset_horizontal_drag clears both horizontal flags and grab offset, preserving vertical drag flags and clamped Y cells
        ctrl.start_vertical_drag(false);
        ctrl.start_horizontal_drag(false, 15.0);
        ctrl.last_clamped_scroll_y_cell(false).set(-55.0);
        ctrl.reset_horizontal_drag();
        assert!(!ctrl.is_dragging_horizontal(true));
        assert!(!ctrl.is_dragging_horizontal(false));
        assert_eq!(ctrl.h_scrollbar_drag_grab_offset, None);
        assert!(ctrl.is_dragging_vertical(true));
        assert!(ctrl.is_dragging_vertical(false));
        assert_eq!(ctrl.last_clamped_scroll_y_cell(true).get(), -80.0);
        assert_eq!(ctrl.last_clamped_scroll_y_cell(false).get(), -55.0);
    }

    #[test]
    fn test_viewport_scroll_controller_shared_cell_aliasing_across_resets() {
        let mut ctrl = ViewportScrollController::new();
        let primary_y_alias = ctrl.last_clamped_scroll_y_cell(true).clone();
        let secondary_y_alias = ctrl.last_clamped_scroll_y_cell(false).clone();
        let primary_bounds_alias = ctrl.h_track_bounds_cell(true).clone();
        let secondary_bounds_alias = ctrl.h_track_bounds_cell(false).clone();

        let sample_bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(300.0), px(12.0)));
        primary_y_alias.set(-250.0);
        secondary_y_alias.set(-500.0);
        primary_bounds_alias.set(sample_bounds);
        secondary_bounds_alias.set(sample_bounds);

        assert_eq!(ctrl.last_clamped_scroll_y_cell(true).get(), -250.0);
        assert_eq!(ctrl.last_clamped_scroll_y_cell(false).get(), -500.0);
        assert_eq!(ctrl.h_track_bounds_cell(true).get(), sample_bounds);
        assert_eq!(ctrl.h_track_bounds_cell(false).get(), sample_bounds);

        ctrl.reset_primary();
        assert_eq!(primary_y_alias.get(), 0.0);
        assert_eq!(secondary_y_alias.get(), -500.0);

        ctrl.reset_secondary();
        assert_eq!(secondary_y_alias.get(), 0.0);

        // Verify track bounds Rc cells remain shared across resets
        let updated_bounds = Bounds::new(point(px(40.0), px(60.0)), size(px(420.0), px(14.0)));
        ctrl.h_track_bounds_cell(true).set(updated_bounds);
        ctrl.h_track_bounds_cell(false).set(updated_bounds);
        assert_eq!(primary_bounds_alias.get(), updated_bounds);
        assert_eq!(secondary_bounds_alias.get(), updated_bounds);
    }
}
