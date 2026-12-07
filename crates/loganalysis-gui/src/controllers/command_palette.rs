/// Controller managing Command Palette modal visibility and list selection index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandPaletteController {
    pub is_open: bool,
    pub selected_index: usize,
}

impl CommandPaletteController {
    /// Creates a closed `CommandPaletteController` with selection at index `0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the palette and resets list selection to index `0`.
    pub fn open(&mut self) {
        self.is_open = true;
        self.selected_index = 0;
    }

    /// Closes the palette.
    pub fn close(&mut self) {
        self.is_open = false;
    }

    /// Resets the highlighted command row to index `0`.
    pub fn reset_selection(&mut self) {
        self.selected_index = 0;
    }

    /// Returns a read-only state snapshot of the command palette controller.
    pub fn state(&self) -> crate::types::CommandPaletteState {
        crate::types::CommandPaletteState {
            is_command_palette_open: self.is_open,
            palette_selected_index: self.selected_index,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_palette_controller_lifecycle() {
        let mut ctrl = CommandPaletteController::new();
        assert!(!ctrl.is_open);
        assert_eq!(ctrl.selected_index, 0);
        assert_eq!(ctrl.state(), crate::types::CommandPaletteState::default());

        ctrl.selected_index = 4;
        ctrl.open();
        assert!(ctrl.is_open);
        assert_eq!(ctrl.selected_index, 0);

        ctrl.selected_index = 7;
        ctrl.reset_selection();
        assert_eq!(ctrl.selected_index, 0);

        ctrl.selected_index = 3;
        ctrl.close();
        assert!(!ctrl.is_open);
        let snap = ctrl.state();
        assert!(!snap.is_command_palette_open);
        assert_eq!(snap.palette_selected_index, 3);
    }
}
