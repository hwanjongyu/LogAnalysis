use loganalysis_core::{BookmarkManager, LineSeverity};

/// Controller managing bookmarks, drawer visibility, and line annotations.
#[derive(Default)]
pub struct BookmarkController {
    pub manager: BookmarkManager,
    pub is_drawer_open: bool,
    pub drawer_selected_index: usize,
    pub is_note_modal_open: bool,
    pub note_editing_source_idx: Option<usize>,
}

impl BookmarkController {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toggles the bookmark drawer open or closed.
    pub fn toggle_drawer(&mut self) -> bool {
        self.is_drawer_open = !self.is_drawer_open;
        self.is_drawer_open
    }

    /// Closes the bookmark drawer.
    pub fn close_drawer(&mut self) {
        self.is_drawer_open = false;
    }

    /// Opens the note editor modal for a specific log source line.
    pub fn open_note_modal(&mut self, source_idx: usize) {
        self.note_editing_source_idx = Some(source_idx);
        self.is_note_modal_open = true;
    }

    /// Closes the note editor modal.
    pub fn close_note_modal(&mut self) {
        self.is_note_modal_open = false;
        self.note_editing_source_idx = None;
    }

    /// Toggles bookmark at a given source index, clamping `drawer_selected_index` on removal.
    pub fn toggle_bookmark(
        &mut self,
        source_idx: usize,
        text: String,
        severity: LineSeverity,
    ) -> bool {
        let added = self.manager.toggle(source_idx, text, severity);
        if !added {
            self.drawer_selected_index =
                crate::modals::bookmark_drawer::clamp_drawer_selected_index(
                    self.drawer_selected_index,
                    self.manager.len(),
                );
        }
        added
    }

    /// Clears all bookmarks.
    pub fn clear(&mut self) {
        self.manager.clear();
        self.drawer_selected_index = 0;
    }

    /// Shifts bookmark indices on ring-buffer head trim, clamps `drawer_selected_index`,
    /// and updates or closes the note editor modal if its target line was shifted or trimmed.
    ///
    /// Returns `true` if an open note editor modal was closed because its target line was
    /// trimmed away (so callers can reset `InputFocusTarget::BookmarkNote`).
    pub fn shift_on_trim(&mut self, trimmed: usize) -> bool {
        self.manager.shift_on_trim(trimmed);
        self.drawer_selected_index = if self.manager.is_empty() {
            0
        } else {
            self.drawer_selected_index.min(self.manager.len() - 1)
        };
        match self.note_editing_source_idx {
            Some(idx) if idx < trimmed => {
                self.close_note_modal();
                true
            }
            Some(idx) => {
                self.note_editing_source_idx = Some(idx - trimmed);
                false
            }
            None => false,
        }
    }

    /// Returns a read-only state snapshot of the bookmark drawer and note modal controller.
    pub fn state(&self) -> crate::types::BookmarkDrawerState {
        crate::types::BookmarkDrawerState {
            is_bookmark_drawer_open: self.is_drawer_open,
            bookmark_drawer_selected_index: self.drawer_selected_index,
            is_note_modal_open: self.is_note_modal_open,
            note_editing_source_idx: self.note_editing_source_idx,
        }
    }
}

impl std::ops::Deref for BookmarkController {
    type Target = BookmarkManager;

    fn deref(&self) -> &Self::Target {
        &self.manager
    }
}

impl std::ops::DerefMut for BookmarkController {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.manager
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bookmark_controller_lifecycle() {
        let mut controller = BookmarkController::new();
        assert!(!controller.is_drawer_open);
        assert!(!controller.is_note_modal_open);

        controller.toggle_drawer();
        assert!(controller.is_drawer_open);

        controller.open_note_modal(42);
        assert!(controller.is_note_modal_open);
        assert_eq!(controller.note_editing_source_idx, Some(42));

        controller.close_note_modal();
        assert!(!controller.is_note_modal_open);
        assert!(controller.note_editing_source_idx.is_none());

        let added = controller.toggle_bookmark(10, "test".into(), LineSeverity::Error);
        assert!(added);
        assert_eq!(controller.manager.len(), 1);

        controller.clear();
        assert_eq!(controller.manager.len(), 0);
    }

    #[test]
    fn test_bookmark_controller_shift_on_trim_shifts_modal_and_clamps_drawer() {
        let mut controller = BookmarkController::new();
        assert!(controller.toggle_bookmark(5, "a".into(), LineSeverity::Normal));
        assert!(controller.toggle_bookmark(25, "b".into(), LineSeverity::Warning));
        assert!(controller.toggle_bookmark(50, "c".into(), LineSeverity::Error));
        controller.drawer_selected_index = 2;
        controller.open_note_modal(50);

        // Trimming 20 lines drops index 5, shifts 25->5 and 50->30, clamps drawer 2->1, keeps modal open
        let closed = controller.shift_on_trim(20);
        assert!(!closed);
        assert!(controller.is_note_modal_open);
        assert_eq!(controller.note_editing_source_idx, Some(30));
        assert_eq!(controller.manager.len(), 2);
        assert_eq!(controller.drawer_selected_index, 1);

        // Boundary: idx == trimmed (30 == 30) stays open and shifts to Some(0)
        let closed_boundary = controller.shift_on_trim(30);
        assert!(!closed_boundary);
        assert!(controller.is_note_modal_open);
        assert_eq!(controller.note_editing_source_idx, Some(0));
        assert_eq!(controller.manager.len(), 1);
        assert_eq!(controller.drawer_selected_index, 0);

        // trimmed == 0 clamps out-of-bounds drawer_selected_index without closing modal
        controller.drawer_selected_index = 4;
        assert!(!controller.shift_on_trim(0));
        assert_eq!(controller.drawer_selected_index, 0);
        assert_eq!(controller.note_editing_source_idx, Some(0));
    }

    #[test]
    fn test_bookmark_controller_shift_on_trim_closes_trimmed_modal_and_resets_empty_drawer() {
        let mut controller = BookmarkController::new();
        assert!(controller.toggle_bookmark(10, "a".into(), LineSeverity::Normal));
        assert!(controller.toggle_bookmark(19, "b".into(), LineSeverity::Warning));
        assert!(controller.toggle_bookmark(40, "c".into(), LineSeverity::Error));
        controller.drawer_selected_index = 2;
        controller.open_note_modal(19);

        // Boundary: idx < trimmed (19 == trimmed - 1) closes modal and returns true
        let closed = controller.shift_on_trim(20);
        assert!(closed);
        assert!(!controller.is_note_modal_open);
        assert_eq!(controller.note_editing_source_idx, None);
        assert_eq!(controller.manager.len(), 1);
        assert_eq!(controller.drawer_selected_index, 0);

        // Trimming remaining bookmark with note_editing_source_idx == None returns false and resets drawer to 0
        controller.drawer_selected_index = 3;
        let closed_all = controller.shift_on_trim(25);
        assert!(!closed_all);
        assert!(controller.manager.is_empty());
        assert_eq!(controller.drawer_selected_index, 0);
        assert!(!controller.is_note_modal_open);
        assert_eq!(controller.note_editing_source_idx, None);
    }
}
