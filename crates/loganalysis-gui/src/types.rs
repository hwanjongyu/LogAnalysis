/// Docking orientation for the filter rule management panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FilterPanelPosition {
    Left,
    #[default]
    Bottom,
    Right,
}

impl FilterPanelPosition {
    /// Returns the next dock position in the cycle `Bottom -> Left -> Right -> Bottom`.
    pub const fn next(self) -> Self {
        match self {
            Self::Bottom => Self::Left,
            Self::Left => Self::Right,
            Self::Right => Self::Bottom,
        }
    }

    /// Returns `true` when the filter panel is docked horizontally on a side (`Left` or `Right`).
    pub const fn is_side(self) -> bool {
        match self {
            Self::Left | Self::Right => true,
            Self::Bottom => false,
        }
    }

    /// Returns the compact overflow menu label representing the current dock position.
    pub const fn menu_label(self) -> &'static str {
        match self {
            Self::Bottom => "Dock: Bottom",
            Self::Left => "Dock: Left",
            Self::Right => "Dock: Right",
        }
    }

    /// Returns the status bar feedback text announced after docking to this position.
    pub const fn status_message(self) -> &'static str {
        match self {
            Self::Bottom => "Filter Panel docked to BOTTOM",
            Self::Left => "Filter Panel docked to LEFT",
            Self::Right => "Filter Panel docked to RIGHT",
        }
    }
}

/// Target text input currently receiving keyboard events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InputFocusTarget {
    #[default]
    None,
    SearchBar,
    FilterRuleSearch,
    ModalPattern,
    ModalBgHex,
    ModalFgHex,
    CommandPalette,
    BookmarkNote,
    TabRename,
}

/// Transient state for the Filter Add/Edit Modal Dialog.
#[derive(Clone, Debug, Default)]
pub struct FilterEditState {
    pub is_open: bool,
    pub editing_index: Option<usize>, // None = Add new, Some = Edit existing
    pub is_regex: bool,
    pub is_case_sensitive: bool,
    pub is_exclude: bool,
    pub bg_color_name: String,
    pub fg_color_name: String,
    /// Whether the inline custom background `#RRGGBB` input currently holds an invalid non-empty value.
    pub bg_hex_invalid: bool,
    /// Whether the inline custom foreground `#RRGGBB` input currently holds an invalid non-empty value.
    pub fg_hex_invalid: bool,
    /// Hex text last set programmatically in the BG hex input so `Change` handlers preserve named colors.
    pub programmatic_bg_hex: Option<String>,
    /// Hex text last set programmatically in the FG hex input so `Change` handlers preserve named colors.
    pub programmatic_fg_hex: Option<String>,
    /// Whether the pattern history suggestion dropdown is visible.
    pub suggestions_open: bool,
    /// Highlighted dropdown row, if any.
    pub suggestion_index: Option<usize>,
    /// Text last set programmatically (modal open / suggestion pick); changes equal to it do not reopen the dropdown.
    pub programmatic_text: Option<String>,
    /// Inline validation error message for the modal pattern / regex input, if any.
    pub pattern_error: Option<String>,
}

/// Read-only state snapshot of [`crate::controllers::FilterController`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterState {
    pub tab_count: usize,
    pub active_tab_index: usize,
    pub active_tab_rule_count: usize,
    pub active_filter_count: usize,
    pub active_filter_profile_path: Option<std::path::PathBuf>,
    pub is_profile_modified: bool,
    pub is_tab_rename_modal_open: bool,
    pub tab_rename_index: Option<usize>,
    pub tab_rename_error: Option<String>,
    pub show_only_filtered: bool,
    pub is_filter_edit_modal_open: bool,
    pub filter_edit_modal_editing_index: Option<usize>,
    pub filter_search_query: String,
    pub is_dragging_filter_rule: bool,
    pub filter_drag_drop_target: Option<FilterDropTarget>,
    pub hovered_filter_rule_id: Option<loganalysis_core::uuid::Uuid>,
}

impl Default for FilterState {
    fn default() -> Self {
        crate::controllers::FilterController::new().state()
    }
}

/// Sub-state for Dual-Pane Split View and Lockstep Correlation.
#[derive(Clone, Debug, Default)]
pub struct SplitViewState {
    pub is_split_view: bool,
    pub is_split_vertical: bool,
    pub is_scroll_synced: bool,
    pub secondary_file_name: Option<gpui::SharedString>,
}

/// Sub-state for ADB device connectivity and live log streaming telemetry.
#[derive(Clone, Debug, Default)]
pub struct AdbStreamState {
    pub selected_device: Option<String>,
    pub is_device_selector_open: bool,
    pub is_scanning_adb: bool,
    pub is_streaming: bool,
    pub is_stream_paused: bool,
    pub auto_scroll: bool,
    pub unseen_live_lines: usize,
    pub paused_stream_line_count: usize,
}

/// Sub-state for Log search and Find bar widget.
#[derive(Clone, Debug, Default)]
pub struct SearchState {
    pub search_query: String,
    pub is_search_visible: bool,
    pub is_search_regex: bool,
    pub is_search_case_sensitive: bool,
    pub search_match_status: Option<String>,
}

/// Sub-state for Bookmark Navigation and Note Editing Drawer.
#[derive(Clone, Debug, Default)]
pub struct BookmarkDrawerState {
    pub is_bookmark_drawer_open: bool,
    pub bookmark_drawer_selected_index: usize,
    pub is_note_modal_open: bool,
    pub note_editing_source_idx: Option<usize>,
}

/// Sub-state for collapsible Line Detail inspector panel.
#[derive(Clone, Debug, PartialEq)]
pub struct LineDetailState {
    pub is_line_detail_open: bool,
    pub line_detail_height: f32,
    pub is_resizing_line_detail: bool,
    pub is_line_detail_json_pretty: bool,
    pub line_detail_inspected_key: Option<(bool, usize)>,
}

impl Default for LineDetailState {
    fn default() -> Self {
        crate::controllers::LineDetailController::new().state()
    }
}

/// Sub-state for Command Palette modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandPaletteState {
    pub is_command_palette_open: bool,
    pub palette_selected_index: usize,
}

/// Sub-state for Filter Dock layout, resize, and Forensic Facets.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterDockState {
    pub is_filter_dock_visible: bool,
    pub filter_panel_position: FilterPanelPosition,
    pub filter_dock_width: f32,
    pub filter_dock_height: f32,
    pub is_resizing_filter_dock: bool,
    pub is_facets_visible: bool,
    pub facet_tag_count: usize,
    pub has_auto_sampled_facets: bool,
}

impl Default for FilterDockState {
    fn default() -> Self {
        crate::controllers::FilterDockController::new().state()
    }
}

/// Sub-state for Stage 1 Auto-Updater checks, modal, and toast dismissal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdaterState {
    pub settings_loaded: bool,
    pub auto_check_updates: bool,
    pub skipped_version: Option<String>,
    pub check_state: crate::workspace::updater::UpdateCheckState,
    pub is_update_modal_open: bool,
    pub dismissed_update_toast_tag: Option<String>,
}

/// Sub-state snapshot for primary and secondary log viewport scrollbars.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportScrollState {
    pub is_dragging_scrollbar: bool,
    pub is_dragging_secondary_scrollbar: bool,
    pub is_dragging_h_scrollbar: bool,
    pub is_dragging_secondary_h_scrollbar: bool,
    pub h_scrollbar_drag_grab_offset: Option<f32>,
    pub h_scrollbar_track_bounds: gpui::Bounds<gpui::Pixels>,
    pub secondary_h_scrollbar_track_bounds: gpui::Bounds<gpui::Pixels>,
    pub primary_last_clamped_scroll_y: f32,
    pub secondary_last_clamped_scroll_y: f32,
}

/// Drag payload transferred while reordering filter rules inside the Filter Dock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraggedFilterRule {
    pub tab_index: usize,
    pub source_index: usize,
    pub rule_id: loganalysis_core::uuid::Uuid,
    pub pattern: gpui::SharedString,
    pub is_exclude: bool,
    pub bg_color: String,
    pub text_color: String,
}

/// Insertion side relative to a hovered filter row during drag-and-drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropPosition {
    Before,
    After,
}

/// Active drop indicator target during filter rule drag-and-drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterDropTarget {
    pub target_row_index: usize,
    pub position: DropPosition,
}
