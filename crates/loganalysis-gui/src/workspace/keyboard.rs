use gpui::*;

use super::{LogAnalysisWorkspace, H_SCROLL_FAST_STEP_PX, H_SCROLL_STEP_PX};
use crate::types::InputFocusTarget;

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
    CloseCommandPalette,
    CloseBookmarkDrawer,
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
    pub is_command_palette_open: bool,
    pub is_bookmark_drawer_open: bool,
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

impl LogAnalysisWorkspace {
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
            is_filter_modal_open: self.filters.edit_modal.is_open,
            is_note_modal_open: self.bookmarks.is_note_modal_open,
            is_tab_rename_modal_open: self.filters.is_tab_rename_modal_open,
            is_update_modal_open: self.updater.is_modal_open,
            is_command_palette_open: self.command_palette.is_open,
            is_bookmark_drawer_open: self.bookmarks.is_drawer_open,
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
            EscapeAction::CloseCommandPalette => {
                self.close_command_palette(cx);
                true
            }
            EscapeAction::CloseBookmarkDrawer => {
                self.close_bookmark_drawer(cx);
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
            self.filters.edit_modal.is_open,
            self.bookmarks.is_note_modal_open,
            self.filters.is_tab_rename_modal_open,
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
        if self.filters.edit_modal.is_open
            && self.input_focus == InputFocusTarget::ModalPattern
            && self.handle_suggestion_key(key, event.keystroke.modifiers.shift, cx)
        {
            return;
        }

        // Cycle focus between modal Pattern / BG Hex / FG Hex inputs on Tab / Shift+Tab.
        if self.filters.edit_modal.is_open
            && key == "tab"
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform
        {
            self.filters.edit_modal.suggestions_open = false;
            self.filters.edit_modal.suggestion_index = None;
            let next_target = crate::modals::filter_edit_modal::cycle_modal_focus_target(
                self.input_focus,
                event.keystroke.modifiers.shift,
            );
            self.input_focus = next_target;
            match next_target {
                InputFocusTarget::ModalPattern => {
                    let fh = self.modal_pattern_input.read(cx).focus_handle.clone();
                    window.focus(&fh, cx);
                }
                InputFocusTarget::ModalBgHex => {
                    let fh = self.modal_bg_hex_input.read(cx).focus_handle.clone();
                    window.focus(&fh, cx);
                }
                InputFocusTarget::ModalFgHex => {
                    let fh = self.modal_fg_hex_input.read(cx).focus_handle.clone();
                    window.focus(&fh, cx);
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        match resolve_modal_key_layer(
            self.filters.edit_modal.is_open,
            self.bookmarks.is_note_modal_open,
            self.filters.is_tab_rename_modal_open,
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
                        let max_x: f32 = state.base_handle.max_offset().x.into();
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
}
