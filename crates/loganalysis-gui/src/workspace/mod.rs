mod adb;
mod bookmarks;
mod command_palette;
mod dock;
mod filters;
mod merged;
mod pattern_history;
pub(crate) mod persistence;
mod recent_files;
mod search;
mod selection;
mod split_view;
pub mod updater;

pub use dock::{
    apply_facet_filter_to_tab, clamp_filter_dock_height, clamp_filter_dock_width,
    compute_facet_tags, compute_filter_dock_resize_delta, default_filter_dock_size,
    DEFAULT_FILTER_DOCK_HEIGHT, DEFAULT_FILTER_DOCK_WIDTH, FACET_FILTER_PALETTE,
    MAX_FILTER_DOCK_HEIGHT, MAX_FILTER_DOCK_WIDTH, MIN_FILTER_DOCK_HEIGHT, MIN_FILTER_DOCK_WIDTH,
};
pub use filters::{
    compute_drop_target_index, remap_editing_index_on_delete, remap_editing_index_on_duplicate,
    remap_index_after_move, validate_filter_tab_name, validate_modal_hex_field,
    MAX_FILTER_TAB_NAME_CHARS,
};
pub use pattern_history::{PatternHistory, PatternHistoryEntry};
pub use recent_files::{
    load_recent_files_from_path, push_recent_path, remove_recent_path, save_recent_files_to_path,
    MAX_RECENT_FILES,
};
pub use selection::ActiveSelectedLine;
pub use split_view::probe_parent_timestamp;

pub use crate::controllers::line_detail::{
    clamp_line_detail_height, LineDetailCacheKey, DEFAULT_LINE_DETAIL_HEIGHT,
    MAX_LINE_DETAIL_HEIGHT, MIN_LINE_DETAIL_HEIGHT,
};
/// Horizontal keyboard scroll step in logical pixels for Left/Right arrow keys.
pub const H_SCROLL_STEP_PX: f32 = 40.0;
/// Accelerated horizontal keyboard scroll step in logical pixels when holding Shift.
pub const H_SCROLL_FAST_STEP_PX: f32 = 160.0;

use gpui::*;
use loganalysis_core::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::components::text_input::{TextInput, TextInputEvent};
use crate::controllers::{
    AdbController, BookmarkController, CommandPaletteController, FilterDockController,
    LineDetailController, SearchController, SplitViewController, UpdaterController,
    ViewportScrollController,
};
use crate::selection::SelectionModel;
use crate::theme::Theme;
use crate::types::{
    AdbStreamState, BookmarkDrawerState, CommandPaletteState, FilterDockState, FilterDropTarget,
    FilterEditState, InputFocusTarget, LineDetailState, SearchState, SplitViewState, UpdaterState,
    ViewportScrollState,
};

/// Default workspace visibility/mode flags applied on workspace initialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceDefaults {
    pub is_timeline_visible: bool,
    pub is_zen_mode: bool,
    pub full_line_display: bool,
}

/// Canonical default flags for newly initialized workspaces.
pub const WORKSPACE_DEFAULTS: WorkspaceDefaults = WorkspaceDefaults {
    is_timeline_visible: false,
    is_zen_mode: false,
    full_line_display: true,
};

pub struct LogAnalysisWorkspace {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) log_source: Option<Arc<ActiveLogSource>>,
    pub(crate) primary_source_truncated: bool,
    pub(crate) secondary_source_truncated: bool,
    pub(crate) primary_source_gen: u64,
    pub(crate) copy_generation: u64,
    pub(crate) filter_result: Option<Arc<FilterResult>>,
    pub(crate) filter_result_revision: u64,
    pub(crate) last_analytics_snapshot: Option<(u64, bool)>,
    pub(crate) analytics_rows_mirror: Option<adb::PagedAnalyticsRows>,
    pub(crate) heatmap_data: Option<Arc<HeatmapData>>,
    pub(crate) timeline_data: Option<Arc<EpsTimelineData>>,
    pub(crate) is_timeline_visible: bool,
    pub(crate) analytics_cancel_gen: Arc<AtomicU64>,
    pub(crate) scroll_handle: UniformListScrollHandle,
    pub(crate) selection: SelectionModel,
    pub(crate) theme: Theme,
    pub(crate) input_focus: InputFocusTarget,

    // Filter state
    pub(crate) filter_tabs: Vec<FilterTabData>,
    pub(crate) active_tab_index: usize,
    pub(crate) active_filter_profile_path: Option<std::path::PathBuf>,
    pub(crate) filter_profile_edit_gen: u64,
    pub(crate) filter_profile_load_gen: u64,
    pub(crate) filter_profile_save_gen: u64,
    pub(crate) is_tab_rename_modal_open: bool,
    pub(crate) tab_rename_index: Option<usize>,
    pub(crate) tab_rename_input: Entity<TextInput>,
    pub(crate) tab_rename_error: Option<String>,
    pub(crate) show_only_filtered: bool,
    pub(crate) filter_cancel_gen: Arc<AtomicU64>,
    pub(crate) cached_stream_filters: Option<Arc<CompiledStreamFilters>>,
    pub(crate) filter_edit_modal: FilterEditState,
    pub(crate) modal_pattern_input: Entity<TextInput>,
    pub(crate) modal_bg_hex_input: Entity<TextInput>,
    pub(crate) modal_fg_hex_input: Entity<TextInput>,
    pub(crate) filter_search_query: String,
    pub(crate) filter_rule_input: Entity<TextInput>,
    pub(crate) filter_rules_scroll_handle: ScrollHandle,
    pub(crate) filter_drag_drop_target: Option<FilterDropTarget>,
    pub(crate) dragging_filter_rule_index: Option<usize>,
    pub(crate) hovered_filter_rule_id: Option<loganalysis_core::uuid::Uuid>,

    // Search state
    pub(crate) search_ctrl: SearchController,
    pub(crate) find_input: Entity<TextInput>,

    // ADB state
    pub(crate) adb: AdbController,

    // Display & Status
    pub(crate) font_size: Pixels,
    pub(crate) status_text: SharedString,
    pub(crate) active_file_name: Option<SharedString>,
    pub(crate) recent_files: Vec<std::path::PathBuf>,
    pub(crate) recent_files_gen: u64,
    pub(crate) is_recent_workspaces_expanded: bool,
    pub(crate) recent_workspaces_scroll_handle: ScrollHandle,
    pub(crate) recent_workspaces_last_offset_y: f32,
    pub(crate) is_dragging_recent_scrollbar: bool,
    pub(crate) pattern_history: PatternHistory,
    pub(crate) pattern_history_gen: u64,
    pub(crate) is_dark_theme: bool,
    pub(crate) full_line_display: bool,
    pub(crate) viewport_scroll: ViewportScrollController,
    pub is_overflow_menu_open: bool,
    pub is_zen_mode: bool,

    // Line Detail Inspector state
    pub(crate) line_detail: LineDetailController,
    pub(crate) line_detail_scroll_handle: ScrollHandle,

    // Command Palette state
    pub(crate) command_palette: CommandPaletteController,
    pub(crate) palette_input: Entity<TextInput>,
    pub(crate) palette_scroll_handle: ScrollHandle,

    // Bookmark state
    pub(crate) bookmarks: BookmarkController,
    pub(crate) note_input: Entity<TextInput>,
    pub(crate) bookmark_drawer_scroll_handle: ScrollHandle,

    // Split View state
    pub(crate) split_view: SplitViewController,
    pub(crate) secondary_filter_cancel_gen: Arc<AtomicU64>,
    pub(crate) secondary_scroll_handle: UniformListScrollHandle,
    pub(crate) secondary_selection: SelectionModel,

    // Column View state
    pub(crate) is_column_view: bool,

    // Filter Dock & Facets state
    pub(crate) filter_dock: FilterDockController,

    // Auto-updater state
    pub(crate) updater: UpdaterController,
    pub(crate) update_notes_scroll_handle: ScrollHandle,
}

/// Priority action to execute when Escape key is pressed in the application,
/// evaluated in strict reverse z-order:
/// 1. Floating ephemeral menus (Overflow menu -> ADB device selector)
/// 2. Modals and drawers (Filter modal -> Note modal -> Tab rename modal -> Update modal -> Command palette -> Bookmark drawer)
/// 3. Collapsible bottom inspector (Line Detail)
/// 4. Active log row selection (Primary / Secondary)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    CloseOverflowMenu,
    CloseDeviceSelector,
    CloseFilterModal,
    CloseNoteModal,
    CloseTabRenameModal,
    CloseUpdateModal,
    CloseBookmarkDrawer,
    CloseCommandPalette,
    CloseLineDetail,
    ClearSelection,
    None,
}

/// Active overlay and selection flags evaluated in reverse z-order by [`determine_escape_action`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EscapeContext {
    pub is_overflow_menu_open: bool,
    pub is_device_selector_open: bool,
    pub is_filter_modal_open: bool,
    pub is_note_modal_open: bool,
    pub is_tab_rename_modal_open: bool,
    pub is_update_modal_open: bool,
    pub is_bookmark_drawer_open: bool,
    pub is_command_palette_open: bool,
    pub is_line_detail_open: bool,
    pub has_selection: bool,
}

/// Evaluates reverse z-order Escape dismissal priority across application UI elements.
pub fn determine_escape_action(ctx: EscapeContext) -> EscapeAction {
    if ctx.is_overflow_menu_open {
        EscapeAction::CloseOverflowMenu
    } else if ctx.is_device_selector_open {
        EscapeAction::CloseDeviceSelector
    } else if ctx.is_filter_modal_open {
        EscapeAction::CloseFilterModal
    } else if ctx.is_note_modal_open {
        EscapeAction::CloseNoteModal
    } else if ctx.is_tab_rename_modal_open {
        EscapeAction::CloseTabRenameModal
    } else if ctx.is_update_modal_open {
        EscapeAction::CloseUpdateModal
    } else if ctx.is_command_palette_open {
        EscapeAction::CloseCommandPalette
    } else if ctx.is_bookmark_drawer_open {
        EscapeAction::CloseBookmarkDrawer
    } else if ctx.is_line_detail_open {
        EscapeAction::CloseLineDetail
    } else if ctx.has_selection {
        EscapeAction::ClearSelection
    } else {
        EscapeAction::None
    }
}

/// Topmost active modal/drawer layer owning non-Escape workspace key dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModalKeyLayer {
    FilterEditModal,
    NoteEditModal,
    TabRenameModal,
    UpdateModal,
    CommandPalette,
    BookmarkDrawer,
    Workspace,
}

/// Resolves the topmost key-handling layer so upper modals never leak keys into lower drawers or the workspace.
pub(crate) fn resolve_modal_key_layer(
    is_filter_modal_open: bool,
    is_note_modal_open: bool,
    is_tab_rename_modal_open: bool,
    is_update_modal_open: bool,
    is_command_palette_open: bool,
    is_bookmark_drawer_open: bool,
) -> ModalKeyLayer {
    if is_filter_modal_open {
        ModalKeyLayer::FilterEditModal
    } else if is_note_modal_open {
        ModalKeyLayer::NoteEditModal
    } else if is_tab_rename_modal_open {
        ModalKeyLayer::TabRenameModal
    } else if is_update_modal_open {
        ModalKeyLayer::UpdateModal
    } else if is_command_palette_open {
        ModalKeyLayer::CommandPalette
    } else if is_bookmark_drawer_open {
        ModalKeyLayer::BookmarkDrawer
    } else {
        ModalKeyLayer::Workspace
    }
}

/// Pure helper returning `true` when any blocking modal dialog (`FilterEditModal`,
/// `NoteEditModal`, `TabRenameModal`, `CommandPalette`, or `UpdateModal`) is open.
pub(crate) fn is_blocking_modal_open(
    is_filter_modal_open: bool,
    is_note_modal_open: bool,
    is_tab_rename_modal_open: bool,
    is_command_palette_open: bool,
    is_update_modal_open: bool,
) -> bool {
    is_filter_modal_open
        || is_note_modal_open
        || is_tab_rename_modal_open
        || is_command_palette_open
        || is_update_modal_open
}

impl LogAnalysisWorkspace {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let default_tab = FilterTabData {
            name: "Default".to_string(),
            enabled: true,
            filters: vec![
                FilterRule {
                    text: "Fatal".to_string(),
                    bg_color: "Red".to_string(),
                    text_color: "White".to_string(),
                    active: true,
                    ..Default::default()
                },
                FilterRule {
                    text: "Exception".to_string(),
                    bg_color: "Yellow".to_string(),
                    text_color: "Black".to_string(),
                    active: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let modal_pattern_input = cx.new(|cx| TextInput::new("Type filter pattern...", cx));

        cx.subscribe(
            &modal_pattern_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    if !this.handle_suggestion_key("enter", false, cx) {
                        this.save_modal_filter(cx);
                    }
                }
                TextInputEvent::Cancel => {
                    if !this.handle_suggestion_key("escape", false, cx) {
                        this.close_filter_modal(cx);
                    }
                }
                TextInputEvent::Change => this.on_modal_pattern_changed(cx),
            },
        )
        .detach();

        let modal_bg_hex_input = cx.new(|cx| TextInput::new("#RRGGBB", cx));

        cx.subscribe(
            &modal_bg_hex_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.save_modal_filter(cx);
                }
                TextInputEvent::Cancel => {
                    this.close_filter_modal(cx);
                }
                TextInputEvent::Change => this.on_modal_bg_hex_changed(cx),
            },
        )
        .detach();

        let modal_fg_hex_input = cx.new(|cx| TextInput::new("#RRGGBB", cx));

        cx.subscribe(
            &modal_fg_hex_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.save_modal_filter(cx);
                }
                TextInputEvent::Cancel => {
                    this.close_filter_modal(cx);
                }
                TextInputEvent::Change => this.on_modal_fg_hex_changed(cx),
            },
        )
        .detach();

        let find_input = cx.new(|cx| TextInput::new("Type search query & press Enter...", cx));

        cx.subscribe(
            &find_input,
            |this, input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.search_ctrl.query = input.read(cx).text().to_string();
                    this.update_cached_search_matcher();
                    this.search(true, cx);
                }
                TextInputEvent::Cancel => {
                    this.close_search_bar(cx);
                }
                TextInputEvent::Change => {
                    this.search_ctrl.query = input.read(cx).text().to_string();
                    if this.search_ctrl.query.trim().is_empty() {
                        this.search_ctrl.match_status = None;
                    }
                    if !this.search_ctrl.query.is_empty() {
                        this.input_focus = InputFocusTarget::SearchBar;
                    }
                    this.update_cached_search_matcher();
                    cx.notify();
                }
            },
        )
        .detach();

        let filter_rule_input = cx.new(|cx| TextInput::new("Filter rules in tab...", cx));

        cx.subscribe(
            &filter_rule_input,
            |this, input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.input_focus = InputFocusTarget::None;
                    cx.notify();
                }
                TextInputEvent::Cancel => {
                    input.update(cx, |inp, cx| inp.set_text("", cx));
                    this.filter_search_query.clear();
                    this.clear_filter_drag_state_fields();
                    this.input_focus = InputFocusTarget::None;
                    cx.notify();
                }
                TextInputEvent::Change => {
                    this.filter_search_query = input.read(cx).text().to_string();
                    this.clear_filter_drag_state_fields();
                    if !this.filter_search_query.is_empty() {
                        this.input_focus = InputFocusTarget::FilterRuleSearch;
                    }
                    cx.notify();
                }
            },
        )
        .detach();

        let palette_input =
            cx.new(|cx| TextInput::new("Type a command or search (Esc to close)...", cx));

        cx.subscribe(
            &palette_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.submit_command_palette(None, cx);
                }
                TextInputEvent::Cancel => {
                    this.close_command_palette(cx);
                }
                TextInputEvent::Change => {
                    this.command_palette.reset_selection();
                    this.palette_scroll_handle.scroll_to_item(0);
                    cx.notify();
                }
            },
        )
        .detach();

        let note_input = cx.new(|cx| TextInput::new("Add triage note or root cause...", cx));

        cx.subscribe(
            &note_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.save_bookmark_note(cx);
                }
                TextInputEvent::Cancel => {
                    this.close_note_modal(cx);
                }
                TextInputEvent::Change => {}
            },
        )
        .detach();

        let tab_rename_input = cx.new(|cx| TextInput::new("Enter filter tab name...", cx));

        cx.subscribe(
            &tab_rename_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => {
                    this.save_tab_rename(cx);
                }
                TextInputEvent::Cancel => {
                    this.close_tab_rename_modal(cx);
                }
                TextInputEvent::Change => {
                    this.tab_rename_error = None;
                    cx.notify();
                }
            },
        )
        .detach();

        let mut split_view = SplitViewController::new();
        split_view.is_split_vertical = true;

        let mut workspace = Self {
            focus_handle: cx.focus_handle(),
            log_source: None,
            primary_source_truncated: false,
            secondary_source_truncated: false,
            primary_source_gen: 0,
            copy_generation: 0,
            filter_result: None,
            filter_result_revision: 0,
            last_analytics_snapshot: None,
            analytics_rows_mirror: None,
            heatmap_data: None,
            timeline_data: None,
            is_timeline_visible: WORKSPACE_DEFAULTS.is_timeline_visible,
            analytics_cancel_gen: Arc::new(AtomicU64::new(0)),
            scroll_handle: UniformListScrollHandle::new(),
            selection: SelectionModel::new(),
            theme: Theme::default(),
            input_focus: InputFocusTarget::None,

            filter_tabs: vec![default_tab],
            active_tab_index: 0,
            active_filter_profile_path: None,
            filter_profile_edit_gen: 0,
            filter_profile_load_gen: 0,
            filter_profile_save_gen: 0,
            is_tab_rename_modal_open: false,
            tab_rename_index: None,
            tab_rename_input,
            tab_rename_error: None,
            show_only_filtered: false,
            filter_cancel_gen: Arc::new(AtomicU64::new(0)),
            cached_stream_filters: None,
            filter_edit_modal: FilterEditState::default(),
            modal_pattern_input,
            modal_bg_hex_input,
            modal_fg_hex_input,
            filter_search_query: String::new(),
            filter_rule_input,
            filter_rules_scroll_handle: ScrollHandle::new(),
            filter_drag_drop_target: None,
            dragging_filter_rule_index: None,
            hovered_filter_rule_id: None,

            search_ctrl: SearchController::new(),
            find_input,

            adb: AdbController::new(),

            font_size: px(12.0),
            status_text: "Ready | Open a file or start ADB streaming".into(),
            active_file_name: None,
            recent_files: Vec::new(),
            recent_files_gen: 0,
            is_recent_workspaces_expanded: false,
            recent_workspaces_scroll_handle: ScrollHandle::new(),
            recent_workspaces_last_offset_y: 0.0,
            is_dragging_recent_scrollbar: false,
            pattern_history: PatternHistory::default(),
            pattern_history_gen: 0,
            is_dark_theme: false,
            full_line_display: WORKSPACE_DEFAULTS.full_line_display,
            viewport_scroll: ViewportScrollController::new(),
            is_overflow_menu_open: false,
            is_zen_mode: WORKSPACE_DEFAULTS.is_zen_mode,
            line_detail: LineDetailController::new(),
            line_detail_scroll_handle: ScrollHandle::new(),
            command_palette: CommandPaletteController::new(),
            palette_input,
            palette_scroll_handle: ScrollHandle::new(),
            bookmarks: BookmarkController::new(),
            note_input,
            bookmark_drawer_scroll_handle: ScrollHandle::new(),

            split_view,
            secondary_filter_cancel_gen: Arc::new(AtomicU64::new(0)),
            secondary_scroll_handle: UniformListScrollHandle::new(),
            secondary_selection: SelectionModel::new(),

            is_column_view: false,
            filter_dock: FilterDockController::new(),
            updater: UpdaterController::new(),
            update_notes_scroll_handle: ScrollHandle::new(),
        };
        workspace.load_recent_files_async(cx);
        workspace.load_pattern_history_async(cx);
        workspace.load_update_settings_and_maybe_check_async(cx);
        workspace
    }

    /// Returns a snapshot of ADB controller state.
    pub fn adb_state(&self) -> AdbStreamState {
        self.adb.state()
    }

    /// Returns a snapshot of bookmark drawer & note modal state.
    pub fn bookmark_drawer_state(&self) -> BookmarkDrawerState {
        self.bookmarks.state()
    }

    /// Returns a snapshot of search bar controller state.
    pub fn search_state(&self) -> SearchState {
        self.search_ctrl.state()
    }

    /// Returns a snapshot of dual-pane split-view state.
    pub fn split_view_state(&self) -> SplitViewState {
        self.split_view.state()
    }

    /// Returns a snapshot of Line Detail inspector controller state.
    pub fn line_detail_state(&self) -> LineDetailState {
        self.line_detail.state()
    }

    /// Returns a snapshot of Command Palette controller state.
    pub fn command_palette_state(&self) -> CommandPaletteState {
        self.command_palette.state()
    }

    /// Returns a snapshot of Filter Dock & Forensic Facets controller state.
    pub fn filter_dock_state(&self) -> FilterDockState {
        self.filter_dock.state()
    }

    /// Returns a snapshot of Stage 1 Auto-Updater controller state.
    pub fn updater_state(&self) -> UpdaterState {
        self.updater.state()
    }

    /// Returns a snapshot of primary and secondary viewport scroll controller state.
    pub fn viewport_scroll_state(&self) -> ViewportScrollState {
        self.viewport_scroll.state()
    }

    /// Collects all active filter rules across enabled filter tabs.
    pub(crate) fn collect_active_flat_filters(&self) -> Vec<FilterRule> {
        let mut active_filters = Vec::new();
        for tab in &self.filter_tabs {
            if tab.enabled {
                for rule in &tab.filters {
                    if rule.active {
                        active_filters.push(rule.clone());
                    }
                }
            }
        }
        active_filters
    }

    /// Rebuilds and caches pre-compiled stream filters from active rules.
    pub(crate) fn rebuild_cached_stream_filters(&mut self) -> Arc<CompiledStreamFilters> {
        let active_filters = self.collect_active_flat_filters();
        let compiled = Arc::new(CompiledStreamFilters::new(&active_filters));
        self.cached_stream_filters = Some(Arc::clone(&compiled));
        compiled
    }

    /// Returns the cached compiled stream filters, building them on first demand.
    pub(crate) fn ensure_cached_stream_filters(&mut self) -> Arc<CompiledStreamFilters> {
        if let Some(existing) = &self.cached_stream_filters {
            return Arc::clone(existing);
        }
        self.rebuild_cached_stream_filters()
    }

    /// Prompts user to select a log file using native OS file dialog attached to window
    pub fn prompt_open_file(&mut self, parent: Option<&Window>, cx: &mut Context<Self>) {
        let base_dialog = crate::dialogs::build_open_log_dialog_base();
        let dialog = crate::dialogs::prepare_dialog_with_parent(base_dialog, parent);

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            async move {
                let dialog = crate::dialogs::resolve_dialog_for_display(dialog, &bg_executor).await;

                let file = dialog.pick_file().await;
                if let Some(handle) = file {
                    let path = handle.path().to_path_buf();
                    let _ = this.update(&mut async_cx, |workspace, cx| {
                        workspace.open_file(&path, cx);
                    });
                }
            }
        })
        .detach();
    }

    /// Advances and returns the monotonic primary source generation token.
    pub(crate) fn advance_primary_source_gen(&mut self) -> u64 {
        next_source_generation(&mut self.primary_source_gen)
    }

    /// Stops any live ADB stream (`[INV-06]`), advances `primary_source_gen`, clears primary source
    /// metadata, and synchronously resets derived analytics/search state before spawning an async open.
    pub(crate) fn begin_primary_source_transition(&mut self, cx: &mut Context<Self>) -> u64 {
        if self.adb.is_streaming {
            self.stop_adb_stream(cx);
        }
        let gen_id = self.advance_primary_source_gen();
        self.log_source = None;
        self.primary_source_truncated = false;
        self.active_file_name = None;
        self.reset_derived_log_state();
        gen_id
    }

    /// Loads a log file using FileLogBuffer asynchronously on the background executor and executes filtering
    pub fn open_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let open_gen = self.begin_primary_source_transition(cx);
        let path_buf = path.to_path_buf();
        let file_name: SharedString = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
            .into();

        self.status_text = format!("Opening log file {:?}...", file_name).into();
        cx.notify();

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            let path_for_bg = path_buf.clone();

            async move {
                let open_result = bg_executor
                    .spawn(async move { FileLogBuffer::open(&path_for_bg) })
                    .await;

                let _ = this.update(&mut async_cx, |workspace, cx| {
                    if !is_source_generation_current(workspace.primary_source_gen, open_gen) {
                        return;
                    }
                    match open_result {
                        Ok(buf) => {
                            let arc_buf = Arc::new(ActiveLogSource::File(buf));
                            workspace.primary_source_truncated = false;
                            workspace.log_source = Some(arc_buf.clone());
                            workspace.active_file_name = Some(file_name);
                            workspace.add_recent_file_async(path_buf.clone(), cx);
                            workspace.refresh_facet_tags_async(cx);
                            workspace.status_text = format!(
                                "Loaded {} lines from {:?}",
                                arc_buf.line_count(),
                                path_buf
                            )
                            .into();
                            workspace.reapply_filters(cx);
                        }
                        Err(e) => {
                            workspace.status_text = format!("Failed to open file: {}", e).into();
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    /// Checks if an mmap-backed source has shrunk on disk below its mapped byte length.
    /// When detected, logs a warning once per truncation transition, surfaces a recovery hint in `status_text`,
    /// notifies the UI, and returns `true` so callers abort before reading potentially invalidated memory mappings.
    pub(crate) fn handle_truncated_source_if_detected(
        &mut self,
        source: &ActiveLogSource,
        is_secondary: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_latched = if is_secondary {
            self.secondary_source_truncated
        } else {
            self.primary_source_truncated
        };
        if !was_latched && !source.is_truncated_on_disk() {
            return false;
        }
        if is_secondary {
            self.secondary_source_truncated = true;
        } else {
            self.primary_source_truncated = true;
        }
        if !was_latched {
            let pane_label = if is_secondary { "secondary" } else { "primary" };
            crate::logging::log_event(
                "WARN",
                &format!("Detected on-disk truncation for {pane_label} mmap source; aborting read"),
            );
        }
        self.status_text = if is_secondary {
            "⚠ Secondary source file was truncated on disk — reopen the secondary file".into()
        } else {
            "⚠ Source file was truncated on disk — reopen/reload the file to read safely".into()
        };
        cx.notify();
        true
    }

    /// Re-evaluates active filters in the background using Rayon
    pub fn reapply_filters(&mut self, cx: &mut Context<Self>) {
        self.reapply_filters_with_resume_baseline(None, cx);
    }

    /// Re-evaluates active filters in the background, optionally updating `unseen_live_lines`
    /// from the exact post-flush filtered delta when resuming from a paused ADB stream.
    pub(crate) fn reapply_filters_with_resume_baseline(
        &mut self,
        resume_baseline: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.search_ctrl.abort_ongoing_searches();
        if self.split_view.is_split_view && self.split_view.secondary_log_source.is_some() {
            self.reapply_secondary_filters(cx);
        }

        let compiled = self.rebuild_cached_stream_filters();

        let Some(source) = self.log_source.clone() else {
            self.adb.pending_resume_unseen_gen = None;
            self.adb.pending_full_reapply_gen = None;
            return;
        };
        if self.handle_truncated_source_if_detected(&source, false, cx) {
            self.adb.pending_resume_unseen_gen = None;
            self.adb.pending_full_reapply_gen = None;
            return;
        }

        let active_filters = compiled.rules().to_vec();
        let generation = self.filter_cancel_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if resume_baseline.is_some() {
            self.adb.pending_resume_unseen_gen = Some(generation);
        } else {
            self.adb.pending_resume_unseen_gen = None;
        }
        let token = self.filter_cancel_gen.clone();
        let show_only = self.show_only_filtered;
        let include_timeline = self.is_timeline_visible;
        let is_streaming_source = matches!(&*source, ActiveLogSource::Stream(_));
        if is_streaming_source {
            self.adb.pending_full_reapply_gen = Some(generation);
        } else {
            self.adb.pending_full_reapply_gen = None;
        }

        let snapshot_len = source.line_count();
        let snapshot_trimmed = source.total_trimmed();
        let compiled_for_ui = Arc::clone(&compiled);

        let source_for_bg = source.clone();
        let source_for_ui = source.clone();

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();

            async move {
                let result = bg_executor
                    .spawn(async move {
                        let res = execute_filtering(
                            &*source_for_bg,
                            &active_filters,
                            show_only,
                            Some(&token),
                            generation,
                        )?;
                        let heatmap = HeatmapData::compute(
                            &*source_for_bg,
                            &res.visible_indices,
                            &res.visible_styles,
                            200,
                        );
                        let timeline = if include_timeline {
                            Some(EpsTimelineData::compute(
                                &*source_for_bg,
                                &res.visible_indices,
                                &res.visible_styles,
                                80,
                            ))
                        } else {
                            None
                        };
                        let mirror = if is_streaming_source {
                            Some(adb::PagedAnalyticsRows::rebuild_from_filter_result(
                                &res,
                                snapshot_trimmed,
                            ))
                        } else {
                            None
                        };
                        Some((res, heatmap, timeline, mirror))
                    })
                    .await;

                if let Some((res, heatmap, timeline, mut mirror)) = result {
                    let _ = this.update(&mut async_cx, |workspace, cx| {
                        // Check if a newer generation superseded this task
                        if workspace.filter_cancel_gen.load(Ordering::SeqCst) != generation {
                            if workspace.adb.pending_full_reapply_gen == Some(generation) {
                                workspace.adb.pending_full_reapply_gen = None;
                            }
                            return;
                        }

                        let pre_reconcile_visible_len = res.visible_indices.len();
                        let mut final_res = res;
                        let Some(src) = workspace.log_source.clone() else {
                            if workspace.adb.pending_full_reapply_gen == Some(generation) {
                                workspace.adb.pending_full_reapply_gen = None;
                            }
                            return;
                        };
                        if workspace.adb.pending_full_reapply_gen == Some(generation) {
                            workspace.adb.pending_full_reapply_gen = None;
                        }
                        if let Some(baseline) = resume_baseline {
                            if workspace.adb.pending_resume_unseen_gen == Some(generation) {
                                workspace.adb.pending_resume_unseen_gen = None;
                                if workspace.adb.is_streaming && !workspace.adb.auto_scroll {
                                    let newly_visible = adb::compute_resume_unseen_delta(
                                        pre_reconcile_visible_len,
                                        baseline,
                                    );
                                    workspace.adb.record_unseen_live_lines(newly_visible);
                                }
                            }
                        }

                        let caught_up = reconcile_snapshot_filter_result(
                            &mut final_res,
                            &src,
                            snapshot_len,
                            snapshot_trimmed,
                            &compiled_for_ui,
                            show_only,
                        );
                        if caught_up {
                            if let Some(ref mut m) = mirror {
                                let current_total_trimmed = src.total_trimmed();
                                m.trim_before(current_total_trimmed);
                                let surviving_len = m.len();
                                m.append_batch(&final_res, surviving_len, current_total_trimmed);
                            }
                        }

                        workspace
                            .analytics_cancel_gen
                            .fetch_add(1, Ordering::SeqCst);
                        workspace.filter_result = Some(Arc::new(final_res));
                        workspace.filter_result_revision =
                            workspace.filter_result_revision.wrapping_add(1);
                        workspace.analytics_rows_mirror = mirror;
                        workspace.heatmap_data = Some(Arc::new(heatmap));
                        workspace.timeline_data = if workspace.is_timeline_visible {
                            timeline.map(Arc::new)
                        } else {
                            None
                        };
                        if caught_up
                            || (workspace.is_timeline_visible && workspace.timeline_data.is_none())
                        {
                            workspace.last_analytics_snapshot = None;
                            workspace.update_analytics_data_async(cx);
                        } else {
                            workspace.last_analytics_snapshot = Some((
                                workspace.filter_result_revision,
                                workspace.is_timeline_visible,
                            ));
                        }

                        // Viewport anchor preservation (or bottom-follow during live ADB auto-scroll)
                        if workspace.adb.is_streaming && workspace.adb.auto_scroll {
                            preserve_selection_anchor_only(
                                &mut workspace.selection,
                                workspace.filter_result.as_deref(),
                            );
                            workspace.adb.clear_unseen_live_lines();
                            workspace.scroll_primary_to_latest_bottom();
                        } else {
                            preserve_selection_after_filter(
                                &mut workspace.selection,
                                workspace.filter_result.as_deref(),
                                &workspace.scroll_handle,
                            );
                        }
                        workspace.reset_line_detail_scroll_if_line_changed();

                        let visible_count = workspace
                            .filter_result
                            .as_ref()
                            .map(|r| r.visible_indices.len())
                            .unwrap_or(0);
                        let total_count = workspace
                            .log_source
                            .as_ref()
                            .map(|s| s.line_count())
                            .unwrap_or_else(|| source_for_ui.line_count());
                        workspace.status_text = format!(
                            "Visible: {} / {} lines ({} matched)",
                            visible_count,
                            total_count,
                            workspace
                                .filter_result
                                .as_ref()
                                .map(|r| r.total_matched_lines)
                                .unwrap_or(0)
                        )
                        .into();
                        cx.notify();
                    });
                } else {
                    let _ = this.update(&mut async_cx, |workspace, _| {
                        if workspace.adb.pending_full_reapply_gen == Some(generation)
                            && workspace.filter_cancel_gen.load(Ordering::SeqCst) == generation
                        {
                            workspace.adb.pending_full_reapply_gen = None;
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Toggles "Show Only Filtered" mode (Ctrl+H) with anchor preservation
    pub fn toggle_filtered_only(&mut self, cx: &mut Context<Self>) {
        self.show_only_filtered = !self.show_only_filtered;
        self.reapply_filters(cx);
    }
    /// Handles Escape key dismissal using reverse z-order priority.
    /// Returns `true` if the Escape key was consumed.
    pub fn handle_escape(&mut self, cx: &mut Context<Self>) -> bool {
        // An open suggestion dropdown consumes Escape before the modal closes.
        if self.handle_suggestion_key("escape", false, cx) {
            return true;
        }
        let has_selection = !self.selection.is_empty()
            || (self.split_view.is_split_view && !self.secondary_selection.is_empty());
        match determine_escape_action(EscapeContext {
            is_overflow_menu_open: self.is_overflow_menu_open,
            is_device_selector_open: self.adb.is_device_selector_open,
            is_filter_modal_open: self.filter_edit_modal.is_open,
            is_note_modal_open: self.bookmarks.is_note_modal_open,
            is_tab_rename_modal_open: self.is_tab_rename_modal_open,
            is_update_modal_open: self.updater.is_modal_open,
            is_bookmark_drawer_open: self.bookmarks.is_drawer_open,
            is_command_palette_open: self.command_palette.is_open,
            is_line_detail_open: self.line_detail.is_open,
            has_selection,
        }) {
            EscapeAction::CloseOverflowMenu => {
                self.close_overflow_menu(cx);
                true
            }
            EscapeAction::CloseDeviceSelector => {
                self.close_device_selector(cx);
                true
            }
            EscapeAction::CloseFilterModal => {
                self.close_filter_modal(cx);
                true
            }
            EscapeAction::CloseNoteModal => {
                self.close_note_modal(cx);
                true
            }
            EscapeAction::CloseTabRenameModal => {
                self.close_tab_rename_modal(cx);
                true
            }
            EscapeAction::CloseUpdateModal => {
                self.close_update_modal(cx);
                true
            }
            EscapeAction::CloseBookmarkDrawer => {
                self.close_bookmark_drawer(cx);
                true
            }
            EscapeAction::CloseCommandPalette => {
                self.close_command_palette(cx);
                true
            }
            EscapeAction::CloseLineDetail => {
                self.close_line_detail(cx);
                true
            }
            EscapeAction::ClearSelection => {
                self.clear_selection(cx);
                true
            }
            EscapeAction::None => {
                if self.is_zen_mode {
                    self.toggle_zen_mode(cx);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Returns `true` when any blocking modal dialog (`filter_edit_modal`, `note_modal`,
    /// `tab_rename_modal`, `command_palette`, or `update_modal`) is currently open.
    pub(crate) fn has_blocking_modal_open(&self) -> bool {
        is_blocking_modal_open(
            self.filter_edit_modal.is_open,
            self.bookmarks.is_note_modal_open,
            self.is_tab_rename_modal_open,
            self.command_palette.is_open,
            self.updater.is_modal_open,
        )
    }

    /// Returns `true` when any workspace `TextInput` currently holds window focus.
    pub(crate) fn has_any_text_input_focus(&self, window: &Window, cx: &App) -> bool {
        self.modal_pattern_input
            .read(cx)
            .focus_handle
            .is_focused(window)
            || self
                .modal_bg_hex_input
                .read(cx)
                .focus_handle
                .is_focused(window)
            || self
                .modal_fg_hex_input
                .read(cx)
                .focus_handle
                .is_focused(window)
            || self.note_input.read(cx).focus_handle.is_focused(window)
            || self
                .tab_rename_input
                .read(cx)
                .focus_handle
                .is_focused(window)
            || self.find_input.read(cx).focus_handle.is_focused(window)
            || self.palette_input.read(cx).focus_handle.is_focused(window)
            || self
                .filter_rule_input
                .read(cx)
                .focus_handle
                .is_focused(window)
    }

    /// Handles keyboard events across application components
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();

        // Handle Escape key dismissal using reverse z-order priority
        if key == "escape" && self.handle_escape(cx) {
            return;
        }

        // Suggestion dropdown gets first claim on navigation/selection keys only while pattern input is focused.
        if self.filter_edit_modal.is_open
            && self.input_focus == InputFocusTarget::ModalPattern
            && self.handle_suggestion_key(key, event.keystroke.modifiers.shift, cx)
        {
            return;
        }

        // Cycle focus between modal Pattern / BG Hex / FG Hex inputs on Tab / Shift+Tab.
        if self.filter_edit_modal.is_open
            && key == "tab"
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform
        {
            self.filter_edit_modal.suggestions_open = false;
            self.filter_edit_modal.suggestion_index = None;
            let next_target = crate::modals::filter_edit_modal::cycle_modal_focus_target(
                self.input_focus,
                event.keystroke.modifiers.shift,
            );
            self.input_focus = next_target;
            match next_target {
                InputFocusTarget::ModalPattern => {
                    window.focus(&self.modal_pattern_input.read(cx).focus_handle);
                }
                InputFocusTarget::ModalBgHex => {
                    window.focus(&self.modal_bg_hex_input.read(cx).focus_handle);
                }
                InputFocusTarget::ModalFgHex => {
                    window.focus(&self.modal_fg_hex_input.read(cx).focus_handle);
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        match resolve_modal_key_layer(
            self.filter_edit_modal.is_open,
            self.bookmarks.is_note_modal_open,
            self.is_tab_rename_modal_open,
            self.updater.is_modal_open,
            self.command_palette.is_open,
            self.bookmarks.is_drawer_open,
        ) {
            ModalKeyLayer::FilterEditModal => {
                // Handle Enter fallback when focus is on non-input elements inside the filter modal
                if key == "enter" {
                    self.save_modal_filter(cx);
                }
            }
            ModalKeyLayer::NoteEditModal => {
                if key == "enter" {
                    self.save_bookmark_note(cx);
                }
            }
            ModalKeyLayer::TabRenameModal => {
                if key == "enter" {
                    self.save_tab_rename(cx);
                }
            }
            ModalKeyLayer::UpdateModal => {}
            ModalKeyLayer::CommandPalette => {}
            ModalKeyLayer::BookmarkDrawer => {
                if key == "up" {
                    if let Some(next) = crate::modals::command_palette::step_list_selection(
                        self.bookmarks.drawer_selected_index,
                        self.bookmarks.len(),
                        false,
                    ) {
                        self.bookmarks.drawer_selected_index = next;
                        self.bookmark_drawer_scroll_handle.scroll_to_item(next);
                        cx.notify();
                    }
                } else if key == "down" {
                    if let Some(next) = crate::modals::command_palette::step_list_selection(
                        self.bookmarks.drawer_selected_index,
                        self.bookmarks.len(),
                        true,
                    ) {
                        self.bookmarks.drawer_selected_index = next;
                        self.bookmark_drawer_scroll_handle.scroll_to_item(next);
                        cx.notify();
                    }
                } else if key == "enter" {
                    if let Some(b) = self
                        .bookmarks
                        .items()
                        .get(self.bookmarks.drawer_selected_index)
                    {
                        let src_idx = b.source_idx;
                        self.jump_to_bookmark_source_idx(src_idx, cx);
                        self.close_bookmark_drawer(cx);
                    }
                } else if key == "delete" || key == "backspace" {
                    if let Some(b) = self
                        .bookmarks
                        .items()
                        .get(self.bookmarks.drawer_selected_index)
                    {
                        let src_idx = b.source_idx;
                        let line_num = b.line_number;
                        self.bookmarks.remove(src_idx);
                        self.bookmarks.drawer_selected_index =
                            crate::modals::bookmark_drawer::clamp_drawer_selected_index(
                                self.bookmarks.drawer_selected_index,
                                self.bookmarks.len(),
                            );
                        if !self.bookmarks.is_empty() {
                            self.bookmark_drawer_scroll_handle
                                .scroll_to_item(self.bookmarks.drawer_selected_index);
                        }
                        self.status_text = format!("Removed bookmark on line {line_num}").into();
                        cx.notify();
                    }
                }
            }
            ModalKeyLayer::Workspace => {
                // Navigate log lines with Up/Down arrows and scroll horizontally with Left/Right/Home/End
                if self.input_focus == InputFocusTarget::None
                    && !self.has_any_text_input_focus(window, cx)
                {
                    let is_sec =
                        self.split_view.is_split_view && self.split_view.active_pane_is_secondary;
                    let no_nav_mods = !event.keystroke.modifiers.control
                        && !event.keystroke.modifiers.platform
                        && !event.keystroke.modifiers.alt;
                    let shift = event.keystroke.modifiers.shift;
                    if (key == "up" || key == "down") && no_nav_mods {
                        let direction_down = key == "down";
                        let (total_rows, sel_row, range_anchor, anchor_is_selected) = if is_sec {
                            let total = self
                                .split_view
                                .secondary_filter_result
                                .as_ref()
                                .map_or(0, |r| r.visible_indices.len());
                            let anchor_sel = self
                                .secondary_selection
                                .range_anchor_row
                                .is_some_and(|r| self.secondary_selection.is_row_selected(r));
                            (
                                total,
                                self.secondary_selection.selected_row,
                                self.secondary_selection.range_anchor_row,
                                anchor_sel,
                            )
                        } else {
                            let total = self
                                .filter_result
                                .as_ref()
                                .map_or(0, |r| r.visible_indices.len());
                            let anchor_sel = self
                                .selection
                                .range_anchor_row
                                .is_some_and(|r| self.selection.is_row_selected(r));
                            (
                                total,
                                self.selection.selected_row,
                                self.selection.range_anchor_row,
                                anchor_sel,
                            )
                        };

                        if let Some((anchor_row, new_row)) = compute_keyboard_step_target(
                            sel_row,
                            range_anchor,
                            anchor_is_selected,
                            total_rows,
                            direction_down,
                        ) {
                            let src_idx_opt = if is_sec {
                                self.split_view
                                    .secondary_filter_result
                                    .as_ref()
                                    .and_then(|r| r.visible_indices.get(new_row).copied())
                            } else {
                                self.filter_result
                                    .as_ref()
                                    .and_then(|r| r.visible_indices.get(new_row).copied())
                            };
                            if let Some(src_idx) = src_idx_opt {
                                if shift {
                                    self.extend_selection_range(
                                        is_sec, anchor_row, new_row, src_idx, cx,
                                    );
                                } else if is_sec {
                                    self.select_secondary_log_row(new_row, src_idx, cx);
                                } else {
                                    self.select_log_row(new_row, src_idx, cx);
                                }

                                if !is_sec
                                    && direction_down
                                    && should_snap_auto_scroll_on_down_key(
                                        self.adb.is_streaming,
                                        shift,
                                        new_row,
                                        total_rows,
                                    )
                                {
                                    self.adb.auto_scroll = true;
                                    self.adb.clear_unseen_live_lines();
                                    self.scroll_handle
                                        .scroll_to_item_strict(new_row, ScrollStrategy::Bottom);
                                    cx.notify();
                                } else if is_sec {
                                    self.secondary_scroll_handle
                                        .scroll_to_item_strict(new_row, ScrollStrategy::Center);
                                } else {
                                    self.scroll_handle
                                        .scroll_to_item_strict(new_row, ScrollStrategy::Center);
                                }
                            }
                        }
                    } else if self.full_line_display
                        && no_nav_mods
                        && matches!(key, "left" | "right" | "home" | "end")
                    {
                        let handle = if is_sec {
                            &self.secondary_scroll_handle
                        } else {
                            &self.scroll_handle
                        };
                        let step = if event.keystroke.modifiers.shift {
                            H_SCROLL_FAST_STEP_PX
                        } else {
                            H_SCROLL_STEP_PX
                        };
                        let state = handle.0.borrow();
                        let max_x: f32 = state.base_handle.max_offset().width.into();
                        let cur = state.base_handle.offset();
                        let cur_x: f32 = cur.x.into();
                        let next_x = match key {
                            "left" => crate::components::log_view::clamp_horizontal_scroll_x(
                                cur_x + step,
                                max_x,
                            ),
                            "right" => crate::components::log_view::clamp_horizontal_scroll_x(
                                cur_x - step,
                                max_x,
                            ),
                            "home" => 0.0,
                            "end" => crate::components::log_view::clamp_horizontal_scroll_x(
                                -max_x, max_x,
                            ),
                            _ => cur_x,
                        };
                        let changed = (next_x - cur_x).abs() > 0.01;
                        if changed {
                            state.base_handle.set_offset(point(px(next_x), cur.y));
                        }
                        drop(state);
                        if changed {
                            cx.notify();
                        }
                    }
                }
            }
        }
    }

    /// Refreshes the status line text based on current selection or system state
    pub fn refresh_status_line(&mut self, cx: &mut Context<Self>) {
        let resolved = selection::resolve_active_selection_pane(
            self.split_view.is_split_view,
            self.split_view.active_pane_is_secondary,
            &self.selection,
            self.filter_result.as_deref(),
            (!self.primary_source_truncated)
                .then_some(self.log_source.as_deref())
                .flatten(),
            &self.secondary_selection,
            self.split_view.secondary_filter_result.as_deref(),
            (!self.secondary_source_truncated)
                .then_some(self.split_view.secondary_log_source.as_deref())
                .flatten(),
        )
        .map(|(is_secondary_pane, sel, res, _src)| {
            (
                is_secondary_pane,
                resolve_status_source_idx(sel, Some(res)),
                sel.selected_row,
                sel.selected_count(),
            )
        });

        if let Some((is_secondary_pane, status_source_idx, selected_row, selected_count)) = resolved
        {
            let (src_opt, filter_res_opt) = if is_secondary_pane {
                (
                    self.split_view.secondary_log_source.clone(),
                    self.split_view.secondary_filter_result.clone(),
                )
            } else {
                (self.log_source.clone(), self.filter_result.clone())
            };
            if let Some(src) = src_opt {
                if self.handle_truncated_source_if_detected(&src, is_secondary_pane, cx) {
                    return;
                }
                if let Some(source_idx) = status_source_idx {
                    let compiled = self.ensure_cached_stream_filters();
                    if src.get_raw_line(source_idx).is_some() {
                        let mut base = resolve_status_line_for_selection(
                            source_idx,
                            selected_row,
                            &src,
                            filter_res_opt.as_deref(),
                            &compiled,
                        );
                        if self.split_view.is_split_view && is_secondary_pane {
                            base = format!("Pane B • {base}");
                        }
                        self.status_text =
                            format_multi_select_status_line(base, selected_count).into();
                        cx.notify();
                        return;
                    }
                }
            }
        }

        if let Some(fname) = &self.active_file_name {
            self.status_text = format!("Loaded {}", fname).into();
        } else if self.adb.is_streaming {
            if self.adb.is_paused {
                self.status_text = "ADB streaming PAUSED".into();
            } else {
                self.status_text = "Streaming live ADB logcat...".into();
            }
        } else {
            self.status_text = "Ready".into();
        }
        cx.notify();
    }

    /// Clears currently loaded logs (Ctrl+K)
    pub fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.begin_primary_source_transition(cx);
        self.status_text = "Logs cleared".into();
        cx.notify();
    }

    /// Adjusts font size (Zoom in/out)
    pub fn zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        let current: f32 = self.font_size.into();
        let new_size = (current + delta).clamp(8.0, 28.0);
        self.font_size = px(new_size);
        self.status_text = format!("Font size: {:.0}px", new_size).into();
        cx.notify();
    }

    /// Resets font size back to default 12px (Ctrl+0 / Cmd+0)
    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.font_size = px(12.0);
        self.status_text = "Font size reset to default (12px)".into();
        cx.notify();
    }

    /// Scrolls the log viewport based on mouse vertical position in the scrollbar track
    pub fn scroll_to_ratio_from_mouse_y(&mut self, mouse_y: Pixels, cx: &mut Context<Self>) {
        let row_count = self
            .filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0);

        if let Some((target_top_idx, max_top_idx)) =
            scroll_handle_to_mouse_y(&self.scroll_handle, row_count, self.font_size, mouse_y)
        {
            self.viewport_scroll.primary_last_clamped_scroll_y.set(
                crate::components::log_view::read_clamped_vertical_scroll_y(&self.scroll_handle),
            );
            if self.adb.is_streaming {
                if target_top_idx >= max_top_idx {
                    self.adb.auto_scroll = true;
                    self.adb.clear_unseen_live_lines();
                } else {
                    self.adb.auto_scroll = false;
                }
            }
            cx.notify();
        }
    }

    /// Scrolls the secondary log viewport based on mouse vertical position in the scrollbar track
    pub fn scroll_secondary_to_ratio_from_mouse_y(
        &mut self,
        mouse_y: Pixels,
        cx: &mut Context<Self>,
    ) {
        let row_count = self
            .split_view
            .secondary_filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0);

        if scroll_handle_to_mouse_y(
            &self.secondary_scroll_handle,
            row_count,
            self.font_size,
            mouse_y,
        )
        .is_some()
        {
            self.viewport_scroll.secondary_last_clamped_scroll_y.set(
                crate::components::log_view::read_clamped_vertical_scroll_y(
                    &self.secondary_scroll_handle,
                ),
            );
            cx.notify();
        }
    }

    /// Scrolls the primary or secondary log viewport horizontally based on pointer X coordinate.
    pub(crate) fn scroll_h_to_mouse_x(
        &self,
        is_primary: bool,
        mouse_x: Pixels,
        cx: &mut Context<Self>,
    ) {
        if !self.full_line_display {
            return;
        }
        let handle = if is_primary {
            &self.scroll_handle
        } else {
            &self.secondary_scroll_handle
        };
        let track_cell = self.viewport_scroll.h_track_bounds_cell(is_primary);

        let snapshot = crate::components::log_view::read_h_scroll_render_snapshot(handle, true);
        let Some(metrics) = crate::components::log_view::compute_horizontal_scrollbar_metrics(
            snapshot.viewport_width,
            snapshot.content_width,
            snapshot.clamped_scroll_x,
        ) else {
            return;
        };

        let captured_bounds = track_cell.get();
        let state = handle.0.borrow();
        let effective_bounds = if captured_bounds.size.width > px(0.0) {
            captured_bounds
        } else {
            state.base_handle.bounds()
        };
        let track_left: f32 = effective_bounds.origin.x.into();
        let track_width: f32 = effective_bounds.size.width.into();
        if track_width <= 0.0 {
            drop(state);
            return;
        }

        let next_x = crate::components::log_view::scroll_x_from_mouse_x(
            mouse_x.into(),
            track_left,
            track_width,
            metrics.thumb_width,
            self.viewport_scroll.h_scrollbar_drag_grab_offset,
            metrics.max_scroll_x,
        );
        let cur = state.base_handle.offset();
        let cur_x: f32 = cur.x.into();
        let changed = (next_x - cur_x).abs() > 0.01;
        if changed {
            state.base_handle.set_offset(point(px(next_x), cur.y));
        }
        drop(state);
        if changed {
            cx.notify();
        }
    }

    /// Scrolls the Welcome Screen recent workspaces list based on pointer Y coordinate.
    pub fn scroll_recent_workspaces_to_mouse_y(&mut self, mouse_y: Pixels, cx: &mut Context<Self>) {
        let bounds = self.recent_workspaces_scroll_handle.bounds();
        let track_top: f32 = bounds.origin.y.into();
        let track_height: f32 = bounds.size.height.into();
        let max_scroll_y: f32 = self
            .recent_workspaces_scroll_handle
            .max_offset()
            .height
            .into();
        if track_height <= 0.0 || max_scroll_y <= 0.0 {
            return;
        }
        let target_y = crate::components::log_view::compute_recent_scroll_offset_from_mouse_y(
            mouse_y.into(),
            track_top,
            track_height,
            max_scroll_y,
        );
        self.recent_workspaces_scroll_handle
            .set_offset(point(px(0.0), px(target_y)));
        self.recent_workspaces_last_offset_y = target_y;
        cx.notify();
    }

    /// Clears all active vertical/horizontal scrollbar drag flags, returning `true` if any changed.
    pub(crate) fn clear_scrollbar_drag_flags(&mut self) -> bool {
        clear_all_scrollbar_drag_flags(
            &mut self.viewport_scroll,
            &mut self.is_dragging_recent_scrollbar,
        )
    }

    /// Toggles between Light and Dark theme (Ctrl+U / F10)
    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.is_dark_theme = !self.is_dark_theme;
        self.theme = if self.is_dark_theme {
            Theme::dark()
        } else {
            Theme::light()
        };
        self.status_text = if self.is_dark_theme {
            "Switched to Dark Theme".into()
        } else {
            "Switched to Light Theme".into()
        };
        cx.notify();
    }

    /// Toggles full line display mode (horizontal scroll / truncate)
    pub fn toggle_full_line_display(&mut self, cx: &mut Context<Self>) {
        self.full_line_display = !self.full_line_display;
        if !self.full_line_display {
            reset_horizontal_scroll_offset(&self.scroll_handle);
            reset_horizontal_scroll_offset(&self.secondary_scroll_handle);
            self.viewport_scroll.reset_horizontal_drag();
        }
        self.status_text = if self.full_line_display {
            "Full Line Display: ON (Horizontal scroll enabled)".into()
        } else {
            "Full Line Display: OFF (Truncated)".into()
        };
        cx.notify();
    }

    /// Opens the collapsible Line Detail inspector panel (idempotent).
    pub fn open_line_detail(&mut self, cx: &mut Context<Self>) {
        if self.line_detail.open() {
            self.reset_line_detail_scroll_if_line_changed();
            cx.notify();
        }
    }

    /// Closes the collapsible Line Detail inspector panel while preserving selection.
    pub fn close_line_detail(&mut self, cx: &mut Context<Self>) {
        if self.line_detail.close() {
            cx.notify();
        }
    }

    /// Toggles the collapsible Line Detail inspector panel (`Ctrl+Shift+D`).
    pub fn toggle_line_detail(&mut self, cx: &mut Context<Self>) {
        if self.line_detail.is_open {
            self.close_line_detail(cx);
            self.status_text = "Line Detail Inspector: Closed".into();
        } else {
            self.line_detail.open();
            self.reset_line_detail_scroll_if_line_changed();
            self.status_text = "Line Detail Inspector: Open".into();
        }
        cx.notify();
    }

    /// Toggles JSON pretty-printing inside the Line Detail inspector and resets scroll to top.
    pub fn toggle_line_detail_json_pretty(&mut self, cx: &mut Context<Self>) {
        self.line_detail.toggle_json_pretty();
        self.line_detail_scroll_handle.set_offset(Point::default());
        self.ensure_line_detail_cache();
        cx.notify();
    }

    /// Starts interactive height resizing of the Line Detail panel from mouse position.
    pub fn start_resizing_line_detail(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.line_detail.start_resize(pos);
        cx.notify();
    }

    /// Updates Line Detail panel height during vertical splitter mouse drag.
    pub fn update_resizing_line_detail(
        &mut self,
        current_pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.line_detail.update_resize(current_pos) {
            cx.notify();
        }
    }

    /// Finishes interactive height resizing of the Line Detail panel.
    pub fn stop_resizing_line_detail(&mut self, cx: &mut Context<Self>) {
        if self.line_detail.stop_resize() {
            cx.notify();
        }
    }

    /// Resets the Line Detail panel height to the default `160.0px`.
    pub fn reset_line_detail_height(&mut self, cx: &mut Context<Self>) {
        self.line_detail.reset_height();
        cx.notify();
    }

    /// Resets the Line Detail scroll position and cache when the inspected physical line changes.
    pub(crate) fn reset_line_detail_scroll_if_line_changed(&mut self) {
        let next_key = self
            .resolve_active_selected_line()
            .map(|sel| (sel.is_secondary_pane, sel.abs_source_idx));
        if self.line_detail.sync_inspected_key(next_key) {
            self.line_detail_scroll_handle.set_offset(Point::default());
        }
    }

    /// Ensures the cached formatted Line Detail payload matches the currently selected line and JSON mode.
    pub(crate) fn ensure_line_detail_cache(&mut self) {
        let Some(active) = self.resolve_active_selected_line() else {
            self.line_detail.clear_cache();
            return;
        };
        self.line_detail.ensure_cache(
            active.is_secondary_pane,
            active.abs_source_idx,
            active.line_text.as_ref(),
        );
    }

    /// Scrolls the primary log viewport to the latest visible row if non-empty.
    pub(crate) fn scroll_primary_to_latest_bottom(&self) {
        if let Some(res) = &self.filter_result {
            let count = res.visible_indices.len();
            if count > 0 {
                self.scroll_handle
                    .scroll_to_item(count - 1, ScrollStrategy::Bottom);
            }
        }
    }

    /// Shifts the pinned primary vertical scroll offset toward `0.0` when `dropped_visible`
    /// rows are drained from the front of the streaming ring buffer.
    pub(crate) fn adjust_primary_scroll_on_trim(&mut self, dropped_visible: usize) {
        if dropped_visible == 0 || self.adb.auto_scroll {
            return;
        }
        let row_h = crate::components::log_view::log_row_height_px(f32::from(self.font_size));
        let cur_y =
            crate::components::log_view::read_clamped_vertical_scroll_y(&self.scroll_handle);
        let next_y =
            crate::components::log_view::compute_trimmed_scroll_y(cur_y, dropped_visible, row_h);
        let state = self.scroll_handle.0.borrow();
        let cur = state.base_handle.offset();
        state.base_handle.set_offset(point(cur.x, px(next_y)));
        drop(state);
        self.viewport_scroll
            .primary_last_clamped_scroll_y
            .set(next_y);
    }

    /// Sets ADB smart auto-scroll state, jumping to the latest visible line and clearing
    /// unseen line counts when enabled.
    pub fn set_adb_auto_scroll(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.adb.auto_scroll = enabled;
        if enabled {
            self.adb.clear_unseen_live_lines();
            self.scroll_primary_to_latest_bottom();
            self.status_text = "Auto-scroll: ON (Following latest)".into();
        } else {
            self.status_text = "Auto-scroll: PINNED (Inspection mode)".into();
        }
        cx.notify();
    }

    /// Unpins live ADB auto-scroll when the user navigates or selects a row for inspection,
    /// without overwriting caller status text or triggering redundant notifications.
    pub fn pause_adb_auto_scroll_for_inspection(&mut self) {
        if self.adb.is_streaming && self.adb.auto_scroll {
            self.adb.auto_scroll = false;
        }
    }

    /// Jumps the primary log viewport to the latest visible row and resumes live ADB auto-scroll.
    pub fn jump_to_latest_log(&mut self, cx: &mut Context<Self>) {
        self.adb.clear_unseen_live_lines();
        self.adb.auto_scroll = true;
        self.scroll_primary_to_latest_bottom();
        let row_count = self
            .filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0);
        self.status_text = if self.adb.is_streaming {
            "Following latest ADB logs".into()
        } else if row_count > 0 {
            format!("Jumped to latest log line ({row_count} visible)").into()
        } else {
            "No log lines to jump to".into()
        };
        cx.notify();
    }

    /// Toggles smart auto-scroll for streaming
    pub fn toggle_auto_scroll(&mut self, cx: &mut Context<Self>) {
        let next = !self.adb.auto_scroll;
        self.set_adb_auto_scroll(next, cx);
    }

    /// Cycles filter panel dock position through Bottom -> Left -> Right -> Bottom
    pub fn toggle_filter_panel_position(&mut self, cx: &mut Context<Self>) {
        self.clear_filter_drag_state_fields();
        let next_pos = self.filter_dock.cycle_position();
        self.status_text = next_pos.status_message().into();
        cx.notify();
    }

    /// Toggles the floating overflow menu
    pub fn toggle_overflow_menu(&mut self, cx: &mut Context<Self>) {
        self.is_overflow_menu_open = !self.is_overflow_menu_open;
        if self.is_overflow_menu_open {
            self.adb.is_device_selector_open = false;
        }
        cx.notify();
    }

    /// Closes the floating overflow menu if open
    pub fn close_overflow_menu(&mut self, cx: &mut Context<Self>) {
        if self.is_overflow_menu_open {
            self.is_overflow_menu_open = false;
            cx.notify();
        }
    }

    /// Returns human-readable buffer memory footprint and storage mechanism
    pub fn get_buffer_memory_display(&self) -> (String, &'static str) {
        format_source_memory_display(self.log_source.as_deref())
    }
    /// Clears derived analytics, selection, bookmarks, facet scan flag, and cancels in-flight background work when switching primary log sources.
    pub(crate) fn reset_derived_log_state(&mut self) {
        self.copy_generation = self.copy_generation.wrapping_add(1);
        reset_derived_controllers_and_tokens(
            &self.filter_cancel_gen,
            &self.analytics_cancel_gen,
            &mut self.search_ctrl,
            &mut self.selection,
            &mut self.bookmarks,
            &mut self.adb,
            &mut self.filter_dock,
        );
        self.filter_result = None;
        self.filter_result_revision = self.filter_result_revision.wrapping_add(1);
        self.last_analytics_snapshot = None;
        self.analytics_rows_mirror = None;
        self.heatmap_data = None;
        self.timeline_data = None;
        self.scroll_handle
            .0
            .borrow()
            .base_handle
            .set_offset(Point::default());
        self.viewport_scroll.reset_primary();
        self.line_detail.reset_for_source_switch();
        self.line_detail_scroll_handle.set_offset(Point::default());
    }

    /// Asynchronously recomputes heatmap density and EPS timeline data off the UI thread.
    pub(crate) fn update_analytics_data_async(&mut self, cx: &mut Context<Self>) {
        if let Some(src_ref) = self.log_source.clone() {
            if self.handle_truncated_source_if_detected(&src_ref, false, cx) {
                return;
            }
        }
        self.spawn_and_apply_stream_analytics(cx);
    }

    /// Toggles the Throughput & EPS Timeline Sparkline ribbon (Ctrl+Shift+T)
    pub fn toggle_eps_timeline(&mut self, cx: &mut Context<Self>) {
        self.is_timeline_visible = !self.is_timeline_visible;
        if self.is_timeline_visible && self.timeline_data.is_none() {
            self.update_analytics_data_async(cx);
        }
        self.status_text = if self.is_timeline_visible {
            "Throughput Timeline Ribbon: ON".into()
        } else {
            "Throughput Timeline Ribbon: OFF".into()
        };
        cx.notify();
    }

    /// Alias for toggle_eps_timeline (Ctrl+Shift+T)
    pub fn toggle_timeline(&mut self, cx: &mut Context<Self>) {
        self.toggle_eps_timeline(cx);
    }

    /// Toggles Zen Focus Mode (F11 / Ctrl+Shift+Z / Cmd+Shift+Z)
    pub fn toggle_zen_mode(&mut self, cx: &mut Context<Self>) {
        self.clear_filter_drag_state_fields();
        self.is_zen_mode = !self.is_zen_mode;
        self.status_text = if self.is_zen_mode {
            "Zen Focus Mode: ON (F11 to exit)".into()
        } else {
            "Zen Focus Mode: OFF".into()
        };
        cx.notify();
    }
    /// Toggles Structured Column Grid View vs Raw Monospace View (Ctrl+G / Cmd+G)
    pub fn toggle_column_view(&mut self, cx: &mut Context<Self>) {
        self.is_column_view = !self.is_column_view;
        self.status_text = if self.is_column_view {
            "Structured Column Grid View: ON".into()
        } else {
            "Structured Column Grid View: OFF (Raw Monospace)".into()
        };
        cx.notify();
    }

    /// Toggles whether the Welcome Screen recent workspaces shelf is expanded to show all entries.
    pub fn toggle_recent_workspaces_expanded(&mut self, cx: &mut Context<Self>) {
        self.is_recent_workspaces_expanded = !self.is_recent_workspaces_expanded;
        if !self.is_recent_workspaces_expanded {
            self.recent_workspaces_scroll_handle
                .set_offset(Point::default());
            self.recent_workspaces_last_offset_y = 0.0;
            self.is_dragging_recent_scrollbar = false;
        }
        cx.notify();
    }

    /// Adds a quick filter rule for a specific tag
    pub fn add_quick_tag_filter(&mut self, tag: &str, cx: &mut Context<Self>) {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return;
        }
        let rule = FilterRule {
            text: trimmed.to_string(),
            regex: false,
            case_sensitive: true,
            exclude: false,
            bg_color: "Cyan".to_string(),
            text_color: "Black".to_string(),
            active: true,
            ..Default::default()
        };
        self.add_filter_rule(rule, cx);
        self.status_text = format!("Added quick filter for tag: {}", trimmed).into();
    }
}

/// Formats a byte count uniformly into human-readable `KB`, `MB`, or `GB`.
pub fn format_byte_size(bytes: usize) -> String {
    const MB: usize = 1024 * 1024;
    const GB: usize = 1024 * 1024 * 1024;
    if bytes < MB {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < GB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    }
}

/// Formats human-readable buffer memory footprint and storage backend label for an optional [`ActiveLogSource`].
pub fn format_source_memory_display(source: Option<&ActiveLogSource>) -> (String, &'static str) {
    match source {
        Some(src) => (
            format_byte_size(src.byte_size()),
            src.storage_backend_label(),
        ),
        None => ("0 MB".to_string(), "Idle"),
    }
}

/// Computes `(anchor_row, new_lead_row)` for `Up`/`Down` or `Shift+Up`/`Shift+Down`
/// keyboard steps, clamping out-of-bounds indices to `total_rows - 1`.
pub(crate) fn compute_keyboard_step_target(
    selected_row: Option<usize>,
    range_anchor_row: Option<usize>,
    anchor_is_selected: bool,
    total_rows: usize,
    direction_down: bool,
) -> Option<(usize, usize)> {
    if total_rows == 0 {
        return None;
    }
    let max_row = total_rows - 1;
    let anchor = range_anchor_row
        .filter(|_| anchor_is_selected)
        .or(selected_row)
        .unwrap_or(0)
        .min(max_row);
    let new_lead = if direction_down {
        selected_row
            .map(|r| r.saturating_add(1))
            .unwrap_or(0)
            .min(max_row)
    } else {
        selected_row.unwrap_or(0).min(max_row).saturating_sub(1)
    };
    Some((anchor, new_lead))
}

/// Appends `" | N lines selected"` to the status line when `selected_count > 1`.
pub(crate) fn format_multi_select_status_line(base: String, selected_count: usize) -> String {
    if selected_count > 1 {
        format!("{base} | {selected_count} lines selected")
    } else {
        base
    }
}

/// Returns `true` when pressing `Down` to `new_row` in a primary streaming pane reaches
/// the latest visible row and should snap auto-scroll back on.
pub(crate) fn should_snap_auto_scroll_on_down_row(
    is_streaming: bool,
    new_row: usize,
    total_rows: usize,
) -> bool {
    is_streaming && total_rows > 0 && new_row.saturating_add(1) >= total_rows
}

/// Returns `true` when pressing `Down` (without `Shift`) should snap primary ADB auto-scroll back on.
pub(crate) fn should_snap_auto_scroll_on_down_key(
    is_streaming: bool,
    shift: bool,
    target_row: usize,
    total_rows: usize,
) -> bool {
    !shift && should_snap_auto_scroll_on_down_row(is_streaming, target_row, total_rows)
}

/// Computes `(target_top_idx, max_top_idx)` for a vertical scrollbar mouse Y position,
/// or `None` when the list is empty or track height is non-positive.
pub(crate) fn compute_scrollbar_target_top_idx(
    mouse_y: f32,
    track_top: f32,
    track_height: f32,
    row_count: usize,
    font_size_f32: f32,
) -> Option<(usize, usize)> {
    if row_count == 0 || !track_height.is_finite() || track_height <= 0.0 {
        return None;
    }

    let relative_y = if mouse_y.is_finite() && track_top.is_finite() {
        (mouse_y - track_top).clamp(0.0, track_height)
    } else {
        0.0
    };
    let ratio = (relative_y / track_height).clamp(0.0, 1.0);
    let row_height_f32 = crate::components::log_view::log_row_height_px(font_size_f32);
    if !row_height_f32.is_finite() || row_height_f32 <= 0.0 {
        return None;
    }
    let visible_items = (track_height / row_height_f32).floor() as usize;
    let max_top_idx = row_count.saturating_sub(visible_items.max(1));
    let target_top_idx = ((ratio * max_top_idx as f32).round() as usize).min(max_top_idx);
    Some((target_top_idx, max_top_idx))
}

fn scroll_handle_to_mouse_y(
    handle: &UniformListScrollHandle,
    row_count: usize,
    font_size: Pixels,
    mouse_y: Pixels,
) -> Option<(usize, usize)> {
    let bounds = handle.0.borrow().base_handle.bounds();
    let track_top: f32 = bounds.origin.y.into();
    let track_height: f32 = bounds.size.height.into();
    let mouse_y_f32: f32 = mouse_y.into();
    let font_size_f32: f32 = font_size.into();

    let (target_top_idx, max_top_idx) = compute_scrollbar_target_top_idx(
        mouse_y_f32,
        track_top,
        track_height,
        row_count,
        font_size_f32,
    )?;

    handle.scroll_to_item_strict(target_top_idx, ScrollStrategy::Top);
    Some((target_top_idx, max_top_idx))
}

/// Resets horizontal scroll offset (`offset.x = 0.0`) while preserving vertical scroll offset.
pub(crate) fn reset_horizontal_scroll_offset(handle: &UniformListScrollHandle) {
    let state = handle.0.borrow();
    let cur = state.base_handle.offset();
    if !cur.x.is_zero() {
        state.base_handle.set_offset(point(px(0.0), cur.y));
    }
    drop(state);
}

/// Resolves the visible source line index corresponding to `selection.selected_row`
/// for status-bar attribution without reading a hidden sticky `anchor_source_idx`.
pub(crate) fn resolve_status_source_idx(
    selection: &SelectionModel,
    filter_result: Option<&FilterResult>,
) -> Option<usize> {
    filter_result.and_then(|res| {
        crate::selection::resolve_selected_source_idx(&res.visible_indices, selection.selected_row)
    })
}

/// Preserves or clears `selection` using nearest-anchor lookup without modifying viewport scroll.
pub(crate) fn preserve_selection_anchor_only(
    selection: &mut SelectionModel,
    filter_result: Option<&FilterResult>,
) -> Option<usize> {
    let Some(anchor) = selection.anchor_source_idx else {
        selection.clear();
        return None;
    };
    let Some(res) = filter_result else {
        selection.clear();
        return None;
    };
    if let Some(new_row) = find_nearest_anchor_row(&res.visible_indices, anchor) {
        selection.selected_row = Some(new_row);
        selection.range_anchor_row = Some(new_row);
        selection.selected_ranges.clear();
        selection.selected_ranges.push((new_row, new_row));
        Some(new_row)
    } else {
        selection.clear();
        None
    }
}

/// Preserves or clears `selection` using nearest-anchor lookup after a background filter pass completes.
pub(crate) fn preserve_selection_after_filter(
    selection: &mut SelectionModel,
    filter_result: Option<&FilterResult>,
    scroll_handle: &UniformListScrollHandle,
) {
    if let Some(new_row) = preserve_selection_anchor_only(selection, filter_result) {
        scroll_handle.scroll_to_item(new_row, ScrollStrategy::Center);
    }
}

/// Advances and returns a monotonic async load generation token.
#[inline]
pub(crate) fn next_source_generation(slot: &mut u64) -> u64 {
    *slot = slot.wrapping_add(1);
    *slot
}

/// Returns `true` iff an async load completion's generation still matches the active slot.
#[inline]
pub(crate) fn is_source_generation_current(current: u64, expected: u64) -> bool {
    current == expected
}

/// Returns `true` when an ADB stream should perform its one-shot initial facet tag scan.
#[inline]
pub(crate) fn should_auto_sample_facets(
    has_auto_sampled_facets: bool,
    facet_tags_empty: bool,
    line_count: usize,
) -> bool {
    !has_auto_sampled_facets && facet_tags_empty && line_count >= 100
}

/// Clears all active viewport and recent-workspaces scrollbar drag flags eagerly,
/// returning `true` if any drag state was active.
pub(crate) fn clear_all_scrollbar_drag_flags(
    viewport_scroll: &mut ViewportScrollController,
    is_dragging_recent_scrollbar: &mut bool,
) -> bool {
    let cleared_viewport = viewport_scroll.clear_drag_flags();
    let cleared_recent = std::mem::take(is_dragging_recent_scrollbar);
    cleared_viewport || cleared_recent
}

/// Resets derived controllers, selection, bookmarks, facet scan flag, and cancellation tokens
/// when switching primary log sources.
pub(crate) fn reset_derived_controllers_and_tokens(
    filter_cancel_gen: &AtomicU64,
    analytics_cancel_gen: &AtomicU64,
    search_ctrl: &mut SearchController,
    selection: &mut SelectionModel,
    bookmarks: &mut BookmarkController,
    adb: &mut AdbController,
    filter_dock: &mut FilterDockController,
) {
    filter_cancel_gen.fetch_add(1, Ordering::Relaxed);
    search_ctrl.abort_ongoing_searches();
    analytics_cancel_gen.fetch_add(1, Ordering::SeqCst);
    selection.clear();
    search_ctrl.match_status = None;
    bookmarks.clear();
    bookmarks.close_drawer();
    bookmarks.close_note_modal();
    filter_dock.reset_facets();
    adb.is_paused = false;
    adb.pending_full_reapply_gen = None;
    adb.clear_paused_buffer();
    adb.clear_unseen_live_lines();
}

/// Resolves the status bar description for the currently selected line using precompiled filters
/// and last-match rule precedence without compiling matchers on the UI thread.
pub(crate) fn resolve_status_line_for_selection(
    source_idx: usize,
    selected_row: Option<usize>,
    source: &ActiveLogSource,
    filter_result: Option<&FilterResult>,
    compiled: &CompiledStreamFilters,
) -> String {
    let last_flat_idx = if let (Some(sel_row), Some(filter_res)) = (selected_row, filter_result) {
        if filter_res.visible_indices.get(sel_row) == Some(&source_idx) {
            filter_res
                .visible_filter_matches
                .get(sel_row)
                .and_then(|matches| matches.last().copied())
        } else {
            resolve_last_flat_match(source, source_idx, compiled)
        }
    } else {
        resolve_last_flat_match(source, source_idx, compiled)
    };

    if let Some(rule) = last_flat_idx.and_then(|idx| compiled.rules().get(idx)) {
        let count = filter_result
            .map(|r| r.count_for_rule(&rule.id))
            .unwrap_or(0);
        format!(
            "Line {} | Matched Rule: '{}' ({}) | {} matches in tab",
            source_idx + 1,
            rule.text,
            rule.bg_color,
            count
        )
    } else {
        format!("Line {} | No filter rule match", source_idx + 1)
    }
}

fn resolve_last_flat_match(
    source: &ActiveLogSource,
    source_idx: usize,
    compiled: &CompiledStreamFilters,
) -> Option<usize> {
    if source.is_truncated_on_disk() {
        return None;
    }
    let raw_line = source.get_raw_line(source_idx)?;
    let mut matched_indices = smallvec::SmallVec::<[usize; 8]>::new();
    compiled
        .matcher()
        .find_matches(raw_line, compiled.prepared(), &mut matched_indices);
    matched_indices
        .last()
        .map(|&p_idx| compiled.prepared()[p_idx].flat_index)
}

/// Reconciles a background-filtered snapshot result against the live `ActiveLogSource`
/// so lines appended or ring-buffer-trimmed while background filtering ran are reflected accurately.
fn reconcile_snapshot_filter_result(
    final_res: &mut FilterResult,
    live_src: &ActiveLogSource,
    snapshot_len: usize,
    snapshot_trimmed: usize,
    compiled: &CompiledStreamFilters,
    show_only: bool,
) -> bool {
    let current_len = live_src.line_count();
    let delta_trimmed = live_src.head_trimmed_since(snapshot_trimmed);
    let catchup_start = snapshot_len.saturating_sub(delta_trimmed);
    if current_len > catchup_start || delta_trimmed > 0 {
        compiled.append_streaming_batch(
            final_res,
            live_src,
            catchup_start..current_len,
            delta_trimmed,
            show_only,
        );
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::reconcile_snapshot_filter_result;
    use loganalysis_core::{
        execute_filtering, ActiveLogSource, CompiledStreamFilters, FilterRule, LogSource,
        StreamLogBuffer,
    };

    #[test]
    fn test_reconcile_snapshot_filter_result_with_append_and_trim() {
        let mut stream = StreamLogBuffer::new(5, 2);
        stream.append_chunk(vec![
            "01-01 00:00:00.000 1 1 E Tag: snap_0".to_string(),
            "01-01 00:00:01.000 1 1 I Tag: snap_1".to_string(),
            "01-01 00:00:02.000 1 1 E Tag: snap_2".to_string(),
            "01-01 00:00:03.000 1 1 I Tag: snap_3".to_string(),
        ]);
        assert_eq!(stream.total_trimmed(), 0);

        let filters = vec![FilterRule {
            text: "E Tag:".to_string(),
            regex: false,
            case_sensitive: true,
            exclude: false,
            active: true,
            ..Default::default()
        }];
        let compiled = CompiledStreamFilters::new(&filters);

        // Snapshot before streaming mutations
        let snapshot_len = stream.line_count();
        let snapshot_trimmed = stream.total_trimmed();
        let mut snapshot_res = execute_filtering(&stream, &filters, true, None, 1).unwrap();
        assert_eq!(snapshot_res.visible_indices, vec![0, 2]);

        // Stream appends 3 more lines (total 7) and trims 2 leading lines (capacity 5, trim_batch 2)
        stream.append_chunk(vec![
            "01-01 00:00:04.000 1 1 E Tag: live_4".to_string(),
            "01-01 00:00:05.000 1 1 I Tag: live_5".to_string(),
            "01-01 00:00:06.000 1 1 E Tag: live_6".to_string(),
        ]);
        assert_eq!(stream.trim_if_needed(), Some(2));
        assert_eq!(stream.total_trimmed(), 2);
        assert_eq!(stream.head_trimmed_since(snapshot_trimmed), 2);
        assert_eq!(stream.line_count(), 5);

        let live_src = ActiveLogSource::Stream(stream);
        let caught_up = reconcile_snapshot_filter_result(
            &mut snapshot_res,
            &live_src,
            snapshot_len,
            snapshot_trimmed,
            &compiled,
            true,
        );
        assert!(caught_up);

        // Surviving lines in live_src:
        // [0] snap_2 (matched), [1] snap_3, [2] live_4 (matched), [3] live_5, [4] live_6 (matched)
        assert_eq!(snapshot_res.visible_indices, vec![0, 2, 4]);
        assert_eq!(snapshot_res.total_matched_lines, 3);
    }

    #[test]
    fn test_resolve_status_line_uses_last_match_and_skips_empty_inactive() {
        use super::resolve_status_line_for_selection;
        use loganalysis_core::FilterTabData;

        let mut stream = StreamLogBuffer::new(100, 10);
        stream.append_chunk(vec![
            "01-01 00:00:00.000 1 1 E Tag: Fatal failure".to_string(),
            "01-01 00:00:01.000 1 1 I Tag: Normal startup".to_string(),
        ]);
        let src = ActiveLogSource::Stream(stream);

        let mut tabs = vec![
            FilterTabData {
                name: "Tab1".into(),
                enabled: true,
                filters: vec![
                    FilterRule {
                        text: "".into(), // empty rule must never match
                        bg_color: "White".into(),
                        active: true,
                        ..Default::default()
                    },
                    FilterRule {
                        text: "Fatal".into(),
                        bg_color: "Red".into(),
                        active: true,
                        ..Default::default()
                    },
                    FilterRule {
                        text: "failure".into(),
                        bg_color: "Orange".into(),
                        active: true,
                        ..Default::default()
                    },
                    FilterRule {
                        text: "failure".into(),
                        bg_color: "Purple".into(),
                        active: false, // inactive must be skipped
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            FilterTabData {
                name: "DisabledTab".into(),
                enabled: false,
                filters: vec![FilterRule {
                    text: "Fatal".into(),
                    bg_color: "Blue".into(),
                    active: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            FilterTabData {
                name: "Tab2".into(),
                enabled: true,
                filters: vec![FilterRule {
                    text: "Tag:".into(),
                    bg_color: "Green".into(),
                    active: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];

        let mut active_rules = Vec::new();
        for tab in &tabs {
            if tab.enabled {
                for r in &tab.filters {
                    if r.active {
                        active_rules.push(r.clone());
                    }
                }
            }
        }
        let compiled = CompiledStreamFilters::new(&active_rules);
        let filter_res = execute_filtering(&src, &active_rules, false, None, 0).unwrap();

        // Fast path with FilterResult: last matching active rule across enabled tabs is 'Tag:' (Green)
        let status_fast =
            resolve_status_line_for_selection(0, Some(0), &src, Some(&filter_res), &compiled);
        assert_eq!(
            status_fast,
            "Line 1 | Matched Rule: 'Tag:' (Green) | 2 matches in tab"
        );

        // Without Tab2, last matching active rule in Tab1 is 'failure' (Orange)
        tabs.pop();
        let tab1_rules: Vec<FilterRule> = tabs
            .iter()
            .filter(|t| t.enabled)
            .flat_map(|t| t.filters.iter().filter(|r| r.active).cloned())
            .collect();
        let compiled_tab1 = CompiledStreamFilters::new(&tab1_rules);
        let filter_res_tab1 = execute_filtering(&src, &tab1_rules, false, None, 0).unwrap();

        // Fallback path without FilterResult: still uses last-match precedence and ignores empty/inactive/disabled
        let status_fallback =
            resolve_status_line_for_selection(0, None, &src, None, &compiled_tab1);
        assert_eq!(
            status_fallback,
            "Line 1 | Matched Rule: 'failure' (Orange) | 0 matches in tab"
        );

        // Unmatched line (never matched by empty rule)
        let status_none = resolve_status_line_for_selection(
            1,
            Some(1),
            &src,
            Some(&filter_res_tab1),
            &compiled_tab1,
        );
        assert_eq!(status_none, "Line 2 | No filter rule match");
    }

    #[test]
    fn test_derived_state_reset_source_gen_and_facet_auto_sampling() {
        use super::{
            is_source_generation_current, next_source_generation,
            reset_derived_controllers_and_tokens, should_auto_sample_facets,
        };
        use crate::controllers::{
            AdbController, BookmarkController, FilterDockController, SearchController,
        };
        use crate::selection::SelectionModel;
        use loganalysis_core::LineSeverity;
        use std::sync::atomic::{AtomicU64, Ordering};

        let filter_gen = AtomicU64::new(4);
        let analytics_gen = AtomicU64::new(2);
        let mut search_ctrl = SearchController::new();
        search_ctrl.match_status = Some("Line 9".to_string());
        let search_token = search_ctrl.cancel_gen.clone();
        let initial_search_gen = search_token.load(Ordering::SeqCst);

        // [INV-02-A] / [HIGH-1]: aborting searches increments search_ctrl.cancel_gen without touching filter_cancel_gen
        search_ctrl.abort_ongoing_searches();
        assert_eq!(search_token.load(Ordering::SeqCst), initial_search_gen + 1);
        assert_eq!(filter_gen.load(Ordering::Relaxed), 4);

        let mut selection = SelectionModel::new();
        selection.select(3, 12);

        let mut bookmarks = BookmarkController::new();
        bookmarks.toggle_bookmark(12, "err".into(), LineSeverity::Error);
        bookmarks.toggle_drawer();
        bookmarks.open_note_modal(12);

        let mut adb = AdbController::new();
        adb.is_paused = true;
        adb.pending_full_reapply_gen = Some(99);
        adb.paused_line_count = 5;
        adb.paused_buffer.push_back(vec!["buffered".into()]);

        let mut filter_dock = FilterDockController::new();
        filter_dock.facet_tags = vec![("Tag".to_string(), 3)];
        filter_dock.has_auto_sampled_facets = true;

        reset_derived_controllers_and_tokens(
            &filter_gen,
            &analytics_gen,
            &mut search_ctrl,
            &mut selection,
            &mut bookmarks,
            &mut adb,
            &mut filter_dock,
        );

        // [HIGH-1]: reset invalidates search_ctrl.cancel_gen and clears match_status
        assert_eq!(search_token.load(Ordering::SeqCst), initial_search_gen + 2);
        assert_eq!(search_ctrl.match_status, None);
        assert_eq!(filter_gen.load(Ordering::Relaxed), 5);
        assert_eq!(analytics_gen.load(Ordering::SeqCst), 3);

        // [HIGH-4]: ADB pause, pending_full_reapply_gen, and buffer cleared on reset
        assert!(!adb.is_paused);
        assert_eq!(adb.pending_full_reapply_gen, None);
        assert_eq!(adb.paused_line_count, 0);
        assert!(adb.paused_buffer.is_empty());

        // [LOW-8f]: auto-sampled facets flag and facet tags cleared on reset and gated until reset
        assert!(!filter_dock.has_auto_sampled_facets);
        assert!(filter_dock.facet_tags.is_empty());
        assert!(!should_auto_sample_facets(
            filter_dock.has_auto_sampled_facets,
            true,
            99
        ));
        assert!(should_auto_sample_facets(
            filter_dock.has_auto_sampled_facets,
            true,
            100
        ));
        filter_dock.has_auto_sampled_facets = true;
        assert!(!should_auto_sample_facets(
            filter_dock.has_auto_sampled_facets,
            true,
            25_000
        ));

        // [HIGH-3]: monotonic source generation rejects stale completions
        let mut primary_gen = 0u64;
        let open_a = next_source_generation(&mut primary_gen);
        let open_b = next_source_generation(&mut primary_gen);
        assert!(!is_source_generation_current(primary_gen, open_a));
        assert!(is_source_generation_current(primary_gen, open_b));
    }

    #[test]
    fn test_format_byte_size_and_source_memory_display() {
        use super::{format_byte_size, format_source_memory_display};
        use loganalysis_core::{FileLogBuffer, MergedLogBuffer};
        use std::io::Write;
        use tempfile::NamedTempFile;

        assert_eq!(format_byte_size(0), "0.0 KB");
        assert_eq!(format_byte_size(512 * 1024), "512.0 KB");
        assert_eq!(format_byte_size(16 * 1024 * 1024), "16.0 MB");
        assert_eq!(format_byte_size(2 * 1024 * 1024 * 1024), "2.00 GB");

        assert_eq!(
            format_source_memory_display(None),
            ("0 MB".to_string(), "Idle")
        );

        let mut tmp_file = NamedTempFile::new().expect("create temp log file");
        writeln!(tmp_file, "11-06 18:00:00.000 100 100 I Tag: line one").unwrap();
        tmp_file.flush().unwrap();

        let file_buf = FileLogBuffer::open(tmp_file.path()).unwrap();
        let file_src = ActiveLogSource::File(file_buf);
        let (file_mem, file_backend) = format_source_memory_display(Some(&file_src));
        assert_eq!(file_backend, "Heap");
        assert!(file_mem.ends_with("KB"));

        let mmap_buf = FileLogBuffer::open_mmap(tmp_file.path()).unwrap();
        let mmap_src = ActiveLogSource::File(mmap_buf);
        let (mmap_mem, mmap_backend) = format_source_memory_display(Some(&mmap_src));
        assert_eq!(mmap_backend, "MMap");
        assert!(mmap_mem.ends_with("KB"));

        let mut stream_buf = StreamLogBuffer::new(100, 10);
        stream_buf.append_chunk(vec!["line a".into(), "line b".into()]);
        let stream_src = ActiveLogSource::Stream(stream_buf);
        assert_eq!(
            format_source_memory_display(Some(&stream_src)),
            (format_byte_size(2 * 128), "Heap")
        );

        let merged_buf = MergedLogBuffer::open_multiple(&[tmp_file.path().to_path_buf()]).unwrap();
        let merged_src = ActiveLogSource::Merged(merged_buf);
        assert_eq!(
            format_source_memory_display(Some(&merged_src)),
            (format_byte_size(128), "Merged")
        );
    }

    #[test]
    fn test_clamp_line_detail_height_and_secondary_filter_anchor_preservation() {
        use super::{
            clamp_line_detail_height, preserve_selection_after_filter,
            reset_horizontal_scroll_offset, DEFAULT_LINE_DETAIL_HEIGHT, MAX_LINE_DETAIL_HEIGHT,
            MIN_LINE_DETAIL_HEIGHT, WORKSPACE_DEFAULTS,
        };
        use crate::selection::SelectionModel;
        use gpui::{point, px, UniformListScrollHandle};
        use loganalysis_core::FilterResult;

        let defaults = std::hint::black_box(WORKSPACE_DEFAULTS);
        assert!(defaults.full_line_display);
        assert_eq!(DEFAULT_LINE_DETAIL_HEIGHT, 160.0);
        assert_eq!(MIN_LINE_DETAIL_HEIGHT, 90.0);
        assert_eq!(MAX_LINE_DETAIL_HEIGHT, 420.0);
        assert_eq!(clamp_line_detail_height(160.0, 40.0), 200.0);
        assert_eq!(clamp_line_detail_height(90.0, 0.0), 90.0);
        assert_eq!(clamp_line_detail_height(420.0, 0.0), 420.0);
        assert_eq!(clamp_line_detail_height(160.0, -500.0), 90.0);
        assert_eq!(clamp_line_detail_height(160.0, 900.0), 420.0);
        assert_eq!(clamp_line_detail_height(160.0, f32::NAN), 160.0);
        assert_eq!(clamp_line_detail_height(160.0, f32::INFINITY), 160.0);
        assert_eq!(clamp_line_detail_height(160.0, f32::NEG_INFINITY), 160.0);
        assert_eq!(clamp_line_detail_height(f32::NAN, 10.0), 160.0);

        // Anchor preservation when secondary filter narrows visible_indices
        let handle = UniformListScrollHandle::new();
        handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(-240.0), px(-120.0)));
        reset_horizontal_scroll_offset(&handle);
        let reset_off = handle.0.borrow().base_handle.offset();
        assert_eq!(f32::from(reset_off.x), 0.0);
        assert_eq!(f32::from(reset_off.y), -120.0);

        // No-op when horizontal offset is already 0.0 preserves vertical offset
        reset_horizontal_scroll_offset(&handle);
        let after_noop = handle.0.borrow().base_handle.offset();
        assert_eq!(f32::from(after_noop.x), 0.0);
        assert_eq!(f32::from(after_noop.y), -120.0);

        let mut sec_sel = SelectionModel::new();
        // No anchor -> no-op
        preserve_selection_after_filter(&mut sec_sel, None, &handle);
        assert_eq!(sec_sel.selected_row, None);

        sec_sel.select(5, 25);

        let narrowed = FilterResult {
            visible_indices: vec![10, 20, 30, 40],
            ..Default::default()
        };
        preserve_selection_after_filter(&mut sec_sel, Some(&narrowed), &handle);
        assert_eq!(sec_sel.selected_row, Some(2)); // 30 is nearest >= 25
        assert_eq!(sec_sel.anchor_source_idx, Some(25));

        // Empty filter result clears secondary_selection
        let empty = FilterResult {
            visible_indices: vec![],
            ..Default::default()
        };
        preserve_selection_after_filter(&mut sec_sel, Some(&empty), &handle);
        assert_eq!(sec_sel.selected_row, None);
        assert_eq!(sec_sel.anchor_source_idx, None);

        // None filter result also clears selection
        sec_sel.select(1, 10);
        preserve_selection_after_filter(&mut sec_sel, None, &handle);
        assert_eq!(sec_sel.selected_row, None);
        assert_eq!(sec_sel.anchor_source_idx, None);
    }

    #[test]
    fn test_resolve_modal_key_layer_isolates_upper_modals_from_bookmark_drawer() {
        use super::{resolve_modal_key_layer, ModalKeyLayer};

        assert_eq!(
            resolve_modal_key_layer(false, false, false, false, false, false),
            ModalKeyLayer::Workspace
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, false, false, false, true),
            ModalKeyLayer::BookmarkDrawer
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, false, false, true, false),
            ModalKeyLayer::CommandPalette
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, false, false, true, true),
            ModalKeyLayer::CommandPalette
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, false, true, false, false),
            ModalKeyLayer::UpdateModal
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, false, true, true, true),
            ModalKeyLayer::UpdateModal
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, true, false, false, false),
            ModalKeyLayer::TabRenameModal
        );
        assert_eq!(
            resolve_modal_key_layer(false, false, true, true, true, true),
            ModalKeyLayer::TabRenameModal
        );
        assert_eq!(
            resolve_modal_key_layer(false, true, false, false, false, false),
            ModalKeyLayer::NoteEditModal
        );
        assert_eq!(
            resolve_modal_key_layer(false, true, false, false, false, true),
            ModalKeyLayer::NoteEditModal
        );
        assert_eq!(
            resolve_modal_key_layer(false, true, true, true, true, true),
            ModalKeyLayer::NoteEditModal
        );
        assert_eq!(
            resolve_modal_key_layer(true, false, false, false, false, false),
            ModalKeyLayer::FilterEditModal
        );
        assert_eq!(
            resolve_modal_key_layer(true, false, false, false, false, true),
            ModalKeyLayer::FilterEditModal
        );
        assert_eq!(
            resolve_modal_key_layer(true, true, true, true, true, true),
            ModalKeyLayer::FilterEditModal
        );
    }

    #[test]
    fn test_determine_escape_action_and_modal_key_layer_parity() {
        use super::{
            determine_escape_action, resolve_modal_key_layer, EscapeAction, EscapeContext,
            ModalKeyLayer,
        };

        for filter_open in [false, true] {
            for note_open in [false, true] {
                for tab_rename_open in [false, true] {
                    for update_open in [false, true] {
                        for palette_open in [false, true] {
                            for drawer_open in [false, true] {
                                let layer = resolve_modal_key_layer(
                                    filter_open,
                                    note_open,
                                    tab_rename_open,
                                    update_open,
                                    palette_open,
                                    drawer_open,
                                );
                                let esc = determine_escape_action(EscapeContext {
                                    is_filter_modal_open: filter_open,
                                    is_note_modal_open: note_open,
                                    is_tab_rename_modal_open: tab_rename_open,
                                    is_update_modal_open: update_open,
                                    is_command_palette_open: palette_open,
                                    is_bookmark_drawer_open: drawer_open,
                                    ..Default::default()
                                });

                                let expected_esc = match layer {
                                    ModalKeyLayer::FilterEditModal => {
                                        EscapeAction::CloseFilterModal
                                    }
                                    ModalKeyLayer::NoteEditModal => EscapeAction::CloseNoteModal,
                                    ModalKeyLayer::TabRenameModal => {
                                        EscapeAction::CloseTabRenameModal
                                    }
                                    ModalKeyLayer::UpdateModal => EscapeAction::CloseUpdateModal,
                                    ModalKeyLayer::CommandPalette => {
                                        EscapeAction::CloseCommandPalette
                                    }
                                    ModalKeyLayer::BookmarkDrawer => {
                                        EscapeAction::CloseBookmarkDrawer
                                    }
                                    ModalKeyLayer::Workspace => EscapeAction::None,
                                };
                                assert_eq!(
                                    esc, expected_esc,
                                    "parity mismatch for ({filter_open}, {note_open}, {tab_rename_open}, {update_open}, {palette_open}, {drawer_open})"
                                );
                            }
                        }
                    }
                }
            }
        }

        // Explicitly confirm blocking CommandPalette precedes non-blocking BookmarkDrawer
        assert_eq!(
            resolve_modal_key_layer(false, false, false, false, true, true),
            ModalKeyLayer::CommandPalette
        );
        assert_eq!(
            determine_escape_action(EscapeContext {
                is_command_palette_open: true,
                is_bookmark_drawer_open: true,
                ..Default::default()
            }),
            EscapeAction::CloseCommandPalette
        );
    }

    #[test]
    fn test_is_blocking_modal_open_combinations() {
        use super::is_blocking_modal_open;

        for filter_open in [false, true] {
            for note_open in [false, true] {
                for tab_rename_open in [false, true] {
                    for palette_open in [false, true] {
                        for update_open in [false, true] {
                            let expected = filter_open
                                || note_open
                                || tab_rename_open
                                || palette_open
                                || update_open;
                            assert_eq!(
                                is_blocking_modal_open(
                                    filter_open,
                                    note_open,
                                    tab_rename_open,
                                    palette_open,
                                    update_open
                                ),
                                expected,
                                "mismatch for ({filter_open}, {note_open}, {tab_rename_open}, {palette_open}, {update_open})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_compute_scrollbar_target_top_idx_pin_vs_bottom_snap() {
        use super::compute_scrollbar_target_top_idx;

        assert_eq!(
            compute_scrollbar_target_top_idx(100.0, 0.0, 400.0, 0, 12.0),
            None
        );
        assert_eq!(
            compute_scrollbar_target_top_idx(100.0, 0.0, 0.0, 500, 12.0),
            None
        );
        assert_eq!(
            compute_scrollbar_target_top_idx(100.0, 0.0, -10.0, 500, 12.0),
            None
        );

        // Upper/middle track clicks produce target_top_idx < max_top_idx (pinning auto_scroll)
        let (mid_top, max_top) =
            compute_scrollbar_target_top_idx(100.0, 0.0, 400.0, 500, 12.0).unwrap();
        assert!(max_top > 0);
        assert!(mid_top < max_top);

        // Bottom of track produces target_top_idx >= max_top_idx (snapping back to auto_scroll)
        let (bot_top, bot_max) =
            compute_scrollbar_target_top_idx(400.0, 0.0, 400.0, 500, 12.0).unwrap();
        assert_eq!(bot_top, bot_max);

        // Non-overflowing list (row_count <= visible_items) returns (0, 0)
        assert_eq!(
            compute_scrollbar_target_top_idx(10.0, 0.0, 400.0, 5, 12.0),
            Some((0, 0))
        );
    }

    #[test]
    fn test_down_navigation_snap_back_contract() {
        use super::should_snap_auto_scroll_on_down_row;

        assert!(!should_snap_auto_scroll_on_down_row(false, 9, 10));
        assert!(!should_snap_auto_scroll_on_down_row(true, 0, 0));
        assert!(!should_snap_auto_scroll_on_down_row(true, 8, 10));
        assert!(should_snap_auto_scroll_on_down_row(true, 9, 10));
        assert!(should_snap_auto_scroll_on_down_row(true, 0, 1));
    }

    #[test]
    fn test_resolve_last_flat_match_mmap_truncation_guard() {
        use super::resolve_last_flat_match;
        use loganalysis_core::FileLogBuffer;
        use std::io::Write;
        use tempfile::NamedTempFile;

        let mut tmp = NamedTempFile::new().expect("create multi-page temp log");
        let mut total_bytes = 0usize;
        for i in 0..500 {
            let payload = if i == 400 {
                "Fatal crash on later page"
            } else {
                "Normal background tick"
            };
            let line = format!(
                "11-06 18:00:{:02}.{:03} 1000 1000 I StatusTag: {payload} {i:04}\n",
                (i / 100) % 60,
                i % 1000
            );
            total_bytes += line.len();
            tmp.write_all(line.as_bytes()).expect("write logcat line");
        }
        tmp.flush().expect("flush temp log");
        assert!(
            total_bytes > 16 * 1024,
            "fixture must exceed 16 KiB (>4 OS pages), got {total_bytes} bytes"
        );

        let src = ActiveLogSource::File(FileLogBuffer::open_mmap(tmp.path()).expect("open_mmap"));
        assert!(!src.is_truncated_on_disk());

        let rules = vec![FilterRule {
            text: "Fatal crash".to_string(),
            active: true,
            ..Default::default()
        }];
        let compiled = CompiledStreamFilters::new(&rules);

        assert_eq!(resolve_last_flat_match(&src, 400, &compiled), Some(0));
        assert_eq!(resolve_last_flat_match(&src, 10, &compiled), None);

        #[cfg(unix)]
        {
            tmp.as_file().set_len(0).expect("truncate temp log");
            tmp.as_file().sync_all().expect("sync truncated log");
            assert!(src.is_truncated_on_disk());

            assert_eq!(resolve_last_flat_match(&src, 400, &compiled), None);
        }
    }

    #[test]
    fn test_compute_keyboard_step_target() {
        use super::compute_keyboard_step_target;

        // Empty list
        assert_eq!(
            compute_keyboard_step_target(None, None, false, 0, true),
            None
        );
        assert_eq!(
            compute_keyboard_step_target(Some(0), Some(0), true, 0, false),
            None
        );

        // Initialization when None
        assert_eq!(
            compute_keyboard_step_target(None, None, false, 10, true),
            Some((0, 0))
        );
        assert_eq!(
            compute_keyboard_step_target(None, None, false, 10, false),
            Some((0, 0))
        );

        // Anchor preservation on Shift+Up / Shift+Down
        assert_eq!(
            compute_keyboard_step_target(Some(5), Some(2), true, 10, true),
            Some((2, 6))
        );
        assert_eq!(
            compute_keyboard_step_target(Some(5), Some(2), true, 10, false),
            Some((2, 4))
        );

        // Fallback to selected_row when anchor_is_selected == false
        assert_eq!(
            compute_keyboard_step_target(Some(5), Some(2), false, 10, true),
            Some((5, 6))
        );

        // Clamping at 0 and total_rows - 1, including out-of-bounds selected_row/anchor
        assert_eq!(
            compute_keyboard_step_target(Some(0), Some(3), true, 10, false),
            Some((3, 0))
        );
        assert_eq!(
            compute_keyboard_step_target(Some(9), Some(3), true, 10, true),
            Some((3, 9))
        );
        assert_eq!(
            compute_keyboard_step_target(Some(50), Some(40), true, 10, false),
            Some((9, 8))
        );
        assert_eq!(
            compute_keyboard_step_target(Some(50), Some(40), true, 10, true),
            Some((9, 9))
        );
    }

    #[test]
    fn test_preserve_selection_anchor_only_collapses_multiselect() {
        use super::preserve_selection_anchor_only;
        use crate::selection::SelectionModel;
        use loganalysis_core::FilterResult;

        let res = FilterResult {
            visible_indices: vec![10, 20, 30, 40],
            ..Default::default()
        };

        // Multi-select collapses to [(new_row, new_row)] and resets range_anchor_row
        let mut sel = SelectionModel::new();
        sel.select_range(0, 3, 25);
        assert_eq!(sel.selected_count(), 4);
        let mapped = preserve_selection_anchor_only(&mut sel, Some(&res));
        assert_eq!(mapped, Some(2));
        assert_eq!(sel.selected_row, Some(2));
        assert_eq!(sel.range_anchor_row, Some(2));
        assert_eq!(sel.selected_ranges, vec![(2, 2)]);
        assert_eq!(sel.selected_count(), 1);

        // Clears completely when anchor_source_idx == None
        let mut no_anchor = SelectionModel {
            selected_row: Some(1),
            anchor_source_idx: None,
            range_anchor_row: Some(0),
            selected_ranges: vec![(0, 2)],
        };
        assert_eq!(
            preserve_selection_anchor_only(&mut no_anchor, Some(&res)),
            None
        );
        assert!(no_anchor.is_empty());
        assert_eq!(no_anchor.range_anchor_row, None);
        assert!(no_anchor.selected_ranges.is_empty());

        // Clears completely when filter_result is None
        assert_eq!(preserve_selection_anchor_only(&mut sel, None), None);
        assert!(sel.is_empty());
    }

    #[test]
    fn test_resolve_status_source_idx_follows_snapped_visible_row_without_overwriting_anchor() {
        use super::{preserve_selection_anchor_only, resolve_status_source_idx};
        use crate::selection::SelectionModel;
        use loganalysis_core::FilterResult;

        let res = FilterResult {
            visible_indices: vec![10, 20, 30, 40],
            ..Default::default()
        };

        let mut sel = SelectionModel::new();
        sel.select(5, 25);
        assert_eq!(
            preserve_selection_anchor_only(&mut sel, Some(&res)),
            Some(2)
        );
        // Sticky anchor remains 25 so toggling the filter off snaps back to the original line,
        // while status attribution resolves the snapped visible row (visible_indices[2] == 30).
        assert_eq!(sel.anchor_source_idx, Some(25));
        assert_eq!(resolve_status_source_idx(&sel, Some(&res)), Some(30));
        assert_eq!(resolve_status_source_idx(&sel, None), None);
    }

    #[test]
    fn test_should_snap_auto_scroll_only_without_shift() {
        use super::should_snap_auto_scroll_on_down_key;

        assert!(should_snap_auto_scroll_on_down_key(true, false, 9, 10));
        assert!(!should_snap_auto_scroll_on_down_key(true, true, 9, 10));
        assert!(!should_snap_auto_scroll_on_down_key(true, false, 8, 10));
        assert!(!should_snap_auto_scroll_on_down_key(false, false, 9, 10));
    }

    #[test]
    fn test_clear_all_scrollbar_drag_flags_clears_recent_even_when_viewport_active() {
        use super::clear_all_scrollbar_drag_flags;
        use crate::controllers::ViewportScrollController;

        let mut viewport_scroll = ViewportScrollController::new();
        let mut is_dragging_recent = false;

        // Nothing active -> returns false
        assert!(!clear_all_scrollbar_drag_flags(
            &mut viewport_scroll,
            &mut is_dragging_recent
        ));
        assert!(!is_dragging_recent);

        // Both viewport_scroll and is_dragging_recent_scrollbar active -> clears BOTH (no short-circuit)
        viewport_scroll.start_vertical_drag(true);
        viewport_scroll.start_horizontal_drag(false, 14.0);
        is_dragging_recent = true;
        assert!(clear_all_scrollbar_drag_flags(
            &mut viewport_scroll,
            &mut is_dragging_recent
        ));
        assert!(!viewport_scroll.is_dragging_vertical(true));
        assert!(!viewport_scroll.is_dragging_horizontal(false));
        assert_eq!(viewport_scroll.h_scrollbar_drag_grab_offset, None);
        assert!(!is_dragging_recent);

        // Only is_dragging_recent_scrollbar active -> clears it and returns true
        is_dragging_recent = true;
        assert!(clear_all_scrollbar_drag_flags(
            &mut viewport_scroll,
            &mut is_dragging_recent
        ));
        assert!(!is_dragging_recent);

        // Subsequent call -> returns false
        assert!(!clear_all_scrollbar_drag_flags(
            &mut viewport_scroll,
            &mut is_dragging_recent
        ));
    }
}
