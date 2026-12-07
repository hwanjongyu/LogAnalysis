use gpui::*;
use loganalysis_core::*;

use super::persistence::{global_filter_save_registry, write_file_atomically, PathSaveSlot};
use super::LogAnalysisWorkspace;
use crate::types::{DropPosition, FilterEditState, InputFocusTarget};

pub const MAX_FILTER_PROFILE_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_FILTER_TAB_NAME_CHARS: usize = 64;

/// Serializes writes targeting the same normalized path and skips superseded saves (`Ok(false)`).
pub(crate) fn save_filters_serialized_with(
    path: &std::path::Path,
    json_bytes: &[u8],
    save_gen: u64,
    slot: &PathSaveSlot,
) -> std::io::Result<bool> {
    slot.save_if_current(path, save_gen, |p| write_file_atomically(p, json_bytes))
}

/// Validates and trims a filter tab name, rejecting empty/whitespace and names exceeding 64 chars.
pub fn validate_filter_tab_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Tab name cannot be empty".to_string());
    }
    if trimmed.chars().count() > MAX_FILTER_TAB_NAME_CHARS {
        return Err(format!(
            "Tab name must be {MAX_FILTER_TAB_NAME_CHARS} characters or fewer"
        ));
    }
    Ok(trimmed.to_string())
}

/// Returns `true` only if neither edits nor profile loads occurred since the save snapshot was captured.
#[inline]
pub(crate) fn should_mark_profile_clean(
    current_edit_gen: u64,
    snapshot_edit_gen: u64,
    current_load_gen: u64,
    snapshot_load_gen: u64,
) -> bool {
    current_edit_gen == snapshot_edit_gen && current_load_gen == snapshot_load_gen
}

/// Reads a filter profile JSON file up to `MAX_FILTER_PROFILE_BYTES` to prevent OOM on oversized files.
pub fn read_filter_profile_bounded(path: &std::path::Path) -> std::io::Result<String> {
    super::persistence::read_to_string_bounded(path, MAX_FILTER_PROFILE_BYTES as usize)
}

/// Validates a filter rule pattern before saving.
/// When `is_regex` is true, validates syntax, DFA size limits, and ReDoS nested-repetition rules
/// identically to `loganalysis_core::CompiledMatcher`.
pub fn validate_filter_pattern(
    pattern: &str,
    is_regex: bool,
    is_case_sensitive: bool,
) -> Result<(), String> {
    if pattern.trim().is_empty() {
        return Err("Filter pattern cannot be empty".to_string());
    }
    if is_regex {
        loganalysis_core::CompiledMatcher::new(pattern, is_case_sensitive, true).map_err(|e| {
            match e {
                loganalysis_core::FilterError::InvalidRegex(msg) => {
                    format!("Invalid filter regex: {msg}")
                }
                other => format!("Invalid filter regex: {other}"),
            }
        })?;
    }
    Ok(())
}

/// Validates a modal custom `#RRGGBB` hex input field before saving a filter rule.
/// Empty strings are valid (representing theme default `"None"` / `"Default"`).
pub fn validate_modal_hex_field(raw: &str, is_bg: bool) -> Result<(), String> {
    match crate::modals::filter_edit_modal::parse_custom_hex_input(raw) {
        crate::modals::filter_edit_modal::HexInputParse::Empty
        | crate::modals::filter_edit_modal::HexInputParse::Valid { .. } => Ok(()),
        crate::modals::filter_edit_modal::HexInputParse::Invalid => Err(if is_bg {
            "Invalid background hex color (expected #RRGGBB)".to_string()
        } else {
            "Invalid text hex color (expected #RRGGBB)".to_string()
        }),
    }
}

/// Validates that imported filter tabs are non-empty so `active_tab_index` stays in bounds,
/// and deduplicates any duplicate [`FilterRule::id`] UUIDs across tabs.
pub(crate) fn apply_imported_filter_tabs(
    mut tabs: Vec<FilterTabData>,
) -> Result<Vec<FilterTabData>, String> {
    if tabs.is_empty() {
        return Err("Filter profile contains no tabs".to_string());
    }
    loganalysis_core::deduplicate_filter_tab_ids(&mut tabs);
    Ok(tabs)
}

/// Marks all filter tabs as having unsaved edits (`modified = true`).
pub(crate) fn mark_tabs_modified(tabs: &mut [FilterTabData]) {
    for tab in tabs {
        tab.modified = true;
    }
}

/// Records that the filter profile was saved or loaded from `path`, clearing `modified`
/// and associating all tabs with `path`.
pub(crate) fn mark_tabs_saved(
    tabs: &mut [FilterTabData],
    active_filter_profile_path: &mut Option<std::path::PathBuf>,
    path: &std::path::Path,
) {
    let path_str = path.to_string_lossy().to_string();
    *active_filter_profile_path = Some(path.to_path_buf());
    for tab in tabs {
        tab.file_path = Some(path_str.clone());
        tab.modified = false;
    }
}

/// Resolves the destination path for `SaveFilters`, returning `None` when a Save As prompt is needed.
pub(crate) fn resolve_save_target_path(
    active_filter_profile_path: Option<&std::path::Path>,
    tabs: &[FilterTabData],
    active_tab_index: usize,
) -> Option<std::path::PathBuf> {
    active_filter_profile_path
        .map(std::path::Path::to_path_buf)
        .or_else(|| {
            tabs.get(active_tab_index)
                .and_then(|t| t.file_path.as_ref().map(std::path::PathBuf::from))
        })
}

/// Computes the final destination index in `Vec<FilterRule>` after removing `source_index`
/// and inserting at `target_row_index` (`Before` / `After`). Returns `None` for no-op or invalid bounds.
pub fn compute_drop_target_index(
    source_index: usize,
    target_row_index: usize,
    position: DropPosition,
    len: usize,
) -> Option<usize> {
    if len <= 1 || source_index >= len || target_row_index >= len {
        return None;
    }
    let raw_insert = match position {
        DropPosition::Before => target_row_index,
        DropPosition::After => target_row_index + 1,
    };
    let dest_index = if raw_insert > source_index {
        raw_insert - 1
    } else {
        raw_insert
    };
    if dest_index == source_index || dest_index >= len {
        None
    } else {
        Some(dest_index)
    }
}

/// Remaps a tracked row index (e.g. `FilterEditState::editing_index`) after moving an item
/// from `from_idx` to `to_idx`.
#[inline]
pub fn remap_index_after_move(tracked_idx: usize, from_idx: usize, to_idx: usize) -> usize {
    if tracked_idx == from_idx {
        to_idx
    } else if from_idx < to_idx && (from_idx + 1..=to_idx).contains(&tracked_idx) {
        tracked_idx - 1
    } else if from_idx > to_idx && (to_idx..from_idx).contains(&tracked_idx) {
        tracked_idx + 1
    } else {
        tracked_idx
    }
}

fn reset_modal_transient_fields(modal: &mut FilterEditState) {
    modal.bg_hex_invalid = false;
    modal.fg_hex_invalid = false;
    modal.programmatic_bg_hex = None;
    modal.programmatic_fg_hex = None;
    modal.pattern_error = None;
    modal.suggestions_open = false;
    modal.suggestion_index = None;
}

/// Updates `FilterEditState::editing_index` when rule at `deleted_idx` is removed.
/// Returns `true` if the currently edited rule was deleted and the modal was closed
/// (caller should reset `input_focus = InputFocusTarget::None`).
pub fn remap_editing_index_on_delete(modal: &mut FilterEditState, deleted_idx: usize) -> bool {
    if !modal.is_open {
        return false;
    }
    match modal.editing_index {
        Some(ed) if ed == deleted_idx => {
            modal.is_open = false;
            modal.editing_index = None;
            reset_modal_transient_fields(modal);
            true
        }
        Some(ed) if ed > deleted_idx => {
            modal.editing_index = Some(ed - 1);
            false
        }
        _ => false,
    }
}

/// Updates `FilterEditState::editing_index` when rule at `duplicated_idx` is duplicated at `duplicated_idx + 1`.
pub fn remap_editing_index_on_duplicate(modal: &mut FilterEditState, duplicated_idx: usize) {
    if modal.is_open {
        if let Some(ed) = modal.editing_index {
            if ed > duplicated_idx {
                modal.editing_index = Some(ed + 1);
            }
        }
    }
}

/// Reorders a rule inside `tab.filters` from `from_idx` to `to_idx`, marking `tab.modified = true`.
/// Returns `false` if indices are equal or out of bounds.
pub(crate) fn reorder_filter_rule_in_tab(
    tab: &mut FilterTabData,
    from_idx: usize,
    to_idx: usize,
) -> bool {
    if from_idx == to_idx || from_idx >= tab.filters.len() || to_idx >= tab.filters.len() {
        return false;
    }
    let rule = tab.filters.remove(from_idx);
    tab.filters.insert(to_idx, rule);
    tab.modified = true;
    true
}

/// Synchronizes a modal hex `TextInput` with `color_name` using `programmatic_hex`
/// to prevent `TextInputEvent::Change` from overwriting named colors.
fn sync_modal_hex_field(
    input: &Entity<crate::components::text_input::TextInput>,
    color_name: &str,
    is_bg: bool,
    hex_invalid: &mut bool,
    programmatic_hex: &mut Option<String>,
    cx: &mut Context<LogAnalysisWorkspace>,
) {
    let desired =
        crate::modals::filter_edit_modal::format_hex_input_for_color_spec(color_name, is_bg);
    *hex_invalid = false;
    if input.read(cx).text() != desired {
        *programmatic_hex = Some(desired.clone());
        input.update(cx, |inp, cx| inp.set_text(&desired, cx));
    } else {
        *programmatic_hex = None;
    }
}

/// Applies a text update on one of the modal hex inputs to `modal`, guarding against
/// programmatic sync loops and preserving prior valid colors across intermediate invalid keystrokes.
fn apply_modal_hex_change(modal: &mut FilterEditState, text: &str, is_bg: bool) -> bool {
    if !modal.is_open {
        return false;
    }
    let (programmatic_hex, color_name, hex_invalid, empty_fallback) = if is_bg {
        (
            &mut modal.programmatic_bg_hex,
            &mut modal.bg_color_name,
            &mut modal.bg_hex_invalid,
            "None",
        )
    } else {
        (
            &mut modal.programmatic_fg_hex,
            &mut modal.fg_color_name,
            &mut modal.fg_hex_invalid,
            "Default",
        )
    };
    if programmatic_hex.as_deref() == Some(text) {
        *programmatic_hex = None;
        return false;
    }
    *programmatic_hex = None;
    modal.suggestions_open = false;
    modal.suggestion_index = None;
    match crate::modals::filter_edit_modal::parse_custom_hex_input(text) {
        crate::modals::filter_edit_modal::HexInputParse::Empty => {
            *color_name = empty_fallback.to_string();
            *hex_invalid = false;
        }
        crate::modals::filter_edit_modal::HexInputParse::Valid { normalized, .. } => {
            *color_name = normalized;
            *hex_invalid = false;
        }
        crate::modals::filter_edit_modal::HexInputParse::Invalid => {
            *hex_invalid = true;
        }
    }
    true
}

/// Processes a `TextInputEvent::Change` on one of the modal hex inputs, returning `true`
/// when workspace state changed and needs a UI refresh.
fn handle_modal_hex_changed(
    modal: &mut FilterEditState,
    input: &Entity<crate::components::text_input::TextInput>,
    is_bg: bool,
    cx: &App,
) -> bool {
    if !modal.is_open {
        return false;
    }
    let text = input.read(cx).text();
    apply_modal_hex_change(modal, &text, is_bg)
}

fn normalize_modal_hex_color_spec(spec: &str) -> String {
    match crate::modals::filter_edit_modal::parse_custom_hex_input(spec) {
        crate::modals::filter_edit_modal::HexInputParse::Valid { normalized, .. } => normalized,
        _ => spec.to_string(),
    }
}

impl LogAnalysisWorkspace {
    /// Synchronizes `modal_bg_hex_input` with `filter_edit_modal.bg_color_name`.
    pub(crate) fn sync_modal_bg_hex_input(&mut self, cx: &mut Context<Self>) {
        sync_modal_hex_field(
            &self.modal_bg_hex_input,
            &self.filter_edit_modal.bg_color_name,
            true,
            &mut self.filter_edit_modal.bg_hex_invalid,
            &mut self.filter_edit_modal.programmatic_bg_hex,
            cx,
        );
    }

    /// Synchronizes `modal_fg_hex_input` with `filter_edit_modal.fg_color_name`.
    pub(crate) fn sync_modal_fg_hex_input(&mut self, cx: &mut Context<Self>) {
        sync_modal_hex_field(
            &self.modal_fg_hex_input,
            &self.filter_edit_modal.fg_color_name,
            false,
            &mut self.filter_edit_modal.fg_hex_invalid,
            &mut self.filter_edit_modal.programmatic_fg_hex,
            cx,
        );
    }

    /// Handles user edits in the modal background `#RRGGBB` hex input.
    pub(crate) fn on_modal_bg_hex_changed(&mut self, cx: &mut Context<Self>) {
        if handle_modal_hex_changed(
            &mut self.filter_edit_modal,
            &self.modal_bg_hex_input,
            true,
            cx,
        ) {
            cx.notify();
        }
    }

    /// Handles user edits in the modal foreground `#RRGGBB` hex input.
    pub(crate) fn on_modal_fg_hex_changed(&mut self, cx: &mut Context<Self>) {
        if handle_modal_hex_changed(
            &mut self.filter_edit_modal,
            &self.modal_fg_hex_input,
            false,
            cx,
        ) {
            cx.notify();
        }
    }

    /// Clears transient filter rule drag-and-drop fields without scheduling a UI refresh.
    pub(crate) fn clear_filter_drag_state_fields(&mut self) {
        self.filter_drag_drop_target = None;
        self.dragging_filter_rule_index = None;
        self.hovered_filter_rule_id = None;
    }

    /// Clears active filter rule drag-and-drop state and notifies the UI if anything changed.
    pub fn clear_filter_drag_state(&mut self, cx: &mut Context<Self>) {
        if self.filter_drag_drop_target.is_some() || self.dragging_filter_rule_index.is_some() {
            self.clear_filter_drag_state_fields();
            cx.notify();
        }
    }

    pub(crate) fn mark_filter_tabs_modified(&mut self) {
        self.filter_profile_edit_gen = self.filter_profile_edit_gen.wrapping_add(1);
        mark_tabs_modified(&mut self.filter_tabs);
    }

    pub(crate) fn set_filter_profile_saved(&mut self, path: &std::path::Path) {
        mark_tabs_saved(
            &mut self.filter_tabs,
            &mut self.active_filter_profile_path,
            path,
        );
    }

    /// Dismisses an open filter edit modal when switching tabs or replacing the profile so stale
    /// `editing_index` values cannot overwrite rules on the new tab/profile.
    pub(crate) fn dismiss_filter_edit_modal_if_open(&mut self) {
        if !self.filter_edit_modal.is_open {
            return;
        }
        self.filter_edit_modal.is_open = false;
        self.filter_edit_modal.editing_index = None;
        reset_modal_transient_fields(&mut self.filter_edit_modal);
        if matches!(
            self.input_focus,
            InputFocusTarget::ModalPattern
                | InputFocusTarget::ModalBgHex
                | InputFocusTarget::ModalFgHex
        ) {
            self.input_focus = InputFocusTarget::None;
        }
        self.filter_profile_edit_gen = self.filter_profile_edit_gen.wrapping_add(1);
    }

    /// Imports filter profile JSON supporting all 3 legacy Python formats
    pub fn import_filters_json(
        &mut self,
        json_str: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.clear_filter_drag_state(cx);
        let parsed = parse_filters_json(json_str).map_err(|e| e.to_string())?;
        let mut tabs = apply_imported_filter_tabs(parsed)?;
        for tab in &mut tabs {
            tab.modified = false;
        }
        self.dismiss_filter_edit_modal_if_open();
        self.dismiss_tab_rename_modal_if_open();
        self.filter_profile_edit_gen = self.filter_profile_edit_gen.wrapping_add(1);
        self.filter_tabs = tabs;
        self.active_tab_index = 0;
        self.active_filter_profile_path = None;
        self.reapply_filters(cx);
        self.status_text = format!("Imported {} filter tabs", self.filter_tabs.len()).into();
        Ok(())
    }

    /// Exports active filter tabs to JSON string
    pub fn export_filters_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.filter_tabs).map_err(|e| e.to_string())
    }

    pub fn add_filter_rule(&mut self, rule: FilterRule, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            tab.filters.push(rule);
            self.mark_filter_tabs_modified();
            cx.notify();
            self.reapply_filters(cx);
        }
    }

    /// Toggles active state of a specific rule
    pub fn toggle_rule_active(&mut self, rule_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            if let Some(rule) = tab.filters.get_mut(rule_idx) {
                rule.active = !rule.active;
                self.mark_filter_tabs_modified();
                cx.notify();
                self.reapply_filters(cx);
            }
        }
    }

    /// Deletes a rule from active tab
    pub fn delete_rule(&mut self, rule_idx: usize, cx: &mut Context<Self>) {
        self.hovered_filter_rule_id = None;
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            if rule_idx < tab.filters.len() {
                tab.filters.remove(rule_idx);
                if remap_editing_index_on_delete(&mut self.filter_edit_modal, rule_idx) {
                    self.input_focus = InputFocusTarget::None;
                }
                self.mark_filter_tabs_modified();
                cx.notify();
                self.reapply_filters(cx);
            }
        }
    }

    /// Moves a rule up in the active tab (earlier evaluation; lower precedence in last-match-wins)
    pub fn move_rule_up(&mut self, rule_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            if rule_idx > 0 && rule_idx < tab.filters.len() {
                tab.filters.swap(rule_idx, rule_idx - 1);
                if self.filter_edit_modal.is_open {
                    if self.filter_edit_modal.editing_index == Some(rule_idx) {
                        self.filter_edit_modal.editing_index = Some(rule_idx - 1);
                    } else if self.filter_edit_modal.editing_index == Some(rule_idx - 1) {
                        self.filter_edit_modal.editing_index = Some(rule_idx);
                    }
                }
                self.mark_filter_tabs_modified();
                cx.notify();
                self.reapply_filters(cx);
            }
        }
    }

    /// Moves a rule down in the active tab (later evaluation; higher precedence in last-match-wins)
    pub fn move_rule_down(&mut self, rule_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            if rule_idx + 1 < tab.filters.len() {
                tab.filters.swap(rule_idx, rule_idx + 1);
                if self.filter_edit_modal.is_open {
                    if self.filter_edit_modal.editing_index == Some(rule_idx) {
                        self.filter_edit_modal.editing_index = Some(rule_idx + 1);
                    } else if self.filter_edit_modal.editing_index == Some(rule_idx + 1) {
                        self.filter_edit_modal.editing_index = Some(rule_idx);
                    }
                }
                self.mark_filter_tabs_modified();
                cx.notify();
                self.reapply_filters(cx);
            }
        }
    }

    /// Reorders a rule in the active tab from `from_idx` to `to_idx` (last-match-wins precedence).
    pub fn reorder_filter_rule(&mut self, from_idx: usize, to_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state_fields();
        let moved = self
            .filter_tabs
            .get_mut(self.active_tab_index)
            .is_some_and(|tab| reorder_filter_rule_in_tab(tab, from_idx, to_idx));
        if moved {
            if self.filter_edit_modal.is_open {
                if let Some(ed) = self.filter_edit_modal.editing_index {
                    self.filter_edit_modal.editing_index =
                        Some(remap_index_after_move(ed, from_idx, to_idx));
                }
            }
            self.mark_filter_tabs_modified();
            cx.notify();
            self.reapply_filters(cx);
        } else {
            cx.notify();
        }
    }

    /// Duplicates a rule in active tab
    pub fn duplicate_rule(&mut self, rule_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            if let Some(mut rule) = tab.filters.get(rule_idx).cloned() {
                rule.id = FilterRule::default().id;
                tab.filters.insert(rule_idx + 1, rule);
                remap_editing_index_on_duplicate(&mut self.filter_edit_modal, rule_idx);
                self.mark_filter_tabs_modified();
                cx.notify();
                self.reapply_filters(cx);
            }
        }
    }

    /// Opens modal to add new filter rule
    pub fn open_add_filter_modal(&mut self, cx: &mut Context<Self>) {
        self.clear_filter_drag_state_fields();
        self.is_overflow_menu_open = false;
        self.adb.is_device_selector_open = false;
        self.command_palette.close();
        self.bookmarks.is_note_modal_open = false;
        self.bookmarks.note_editing_source_idx = None;
        self.dismiss_tab_rename_modal_if_open();
        self.updater.is_modal_open = false;
        self.modal_pattern_input.update(cx, |input, cx| {
            input.clear(cx);
        });
        self.filter_edit_modal = FilterEditState {
            is_open: true,
            editing_index: None,
            is_regex: false,
            is_case_sensitive: false,
            is_exclude: false,
            bg_color_name: "Yellow".to_string(),
            fg_color_name: "Black".to_string(),
            programmatic_text: Some(String::new()),
            ..Default::default()
        };
        self.sync_modal_bg_hex_input(cx);
        self.sync_modal_fg_hex_input(cx);
        self.input_focus = InputFocusTarget::ModalPattern;
        cx.notify();
    }

    /// Opens modal to edit existing filter rule
    pub fn open_edit_filter_modal(&mut self, rule_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        self.is_overflow_menu_open = false;
        self.adb.is_device_selector_open = false;
        self.command_palette.close();
        self.bookmarks.is_note_modal_open = false;
        self.bookmarks.note_editing_source_idx = None;
        self.dismiss_tab_rename_modal_if_open();
        self.updater.is_modal_open = false;
        if let Some(tab) = self.filter_tabs.get(self.active_tab_index) {
            if let Some(rule) = tab.filters.get(rule_idx) {
                let pattern = rule.text.clone();
                let bg_color_name = rule.bg_color.clone();
                let fg_color_name = rule.text_color.clone();
                self.modal_pattern_input.update(cx, |input, cx| {
                    input.set_text(&pattern, cx);
                });
                self.filter_edit_modal = FilterEditState {
                    is_open: true,
                    editing_index: Some(rule_idx),
                    is_regex: rule.regex,
                    is_case_sensitive: rule.case_sensitive,
                    is_exclude: rule.exclude,
                    bg_color_name,
                    fg_color_name,
                    programmatic_text: Some(pattern.clone()),
                    ..Default::default()
                };
                self.sync_modal_bg_hex_input(cx);
                self.sync_modal_fg_hex_input(cx);
                self.input_focus = InputFocusTarget::ModalPattern;
                cx.notify();
            }
        }
    }

    /// Closes filter edit modal
    pub fn close_filter_modal(&mut self, cx: &mut Context<Self>) {
        self.filter_edit_modal.is_open = false;
        reset_modal_transient_fields(&mut self.filter_edit_modal);
        self.input_focus = InputFocusTarget::None;
        cx.notify();
    }

    /// Saves filter from modal into tab
    pub fn save_modal_filter(&mut self, cx: &mut Context<Self>) {
        if !self.filter_edit_modal.is_open {
            return;
        }
        self.clear_filter_drag_state(cx);
        let pattern = self.modal_pattern_input.read(cx).text().trim().to_string();
        if let Err(err) = validate_filter_pattern(
            &pattern,
            self.filter_edit_modal.is_regex,
            self.filter_edit_modal.is_case_sensitive,
        ) {
            self.filter_edit_modal.pattern_error = Some(err.clone());
            self.filter_edit_modal.suggestions_open = false;
            self.filter_edit_modal.suggestion_index = None;
            self.status_text = err.into();
            cx.notify();
            return;
        }
        self.filter_edit_modal.pattern_error = None;

        let bg_hex_text = self.modal_bg_hex_input.read(cx).text();
        let bg_hex_err = validate_modal_hex_field(&bg_hex_text, true)
            .err()
            .or_else(|| {
                self.filter_edit_modal
                    .bg_hex_invalid
                    .then(|| "Invalid background hex color (expected #RRGGBB)".to_string())
            });
        if let Some(err) = bg_hex_err {
            self.filter_edit_modal.bg_hex_invalid = true;
            self.filter_edit_modal.suggestions_open = false;
            self.filter_edit_modal.suggestion_index = None;
            self.status_text = err.into();
            self.input_focus = InputFocusTarget::ModalBgHex;
            cx.notify();
            return;
        }

        let fg_hex_text = self.modal_fg_hex_input.read(cx).text();
        let fg_hex_err = validate_modal_hex_field(&fg_hex_text, false)
            .err()
            .or_else(|| {
                self.filter_edit_modal
                    .fg_hex_invalid
                    .then(|| "Invalid text hex color (expected #RRGGBB)".to_string())
            });
        if let Some(err) = fg_hex_err {
            self.filter_edit_modal.fg_hex_invalid = true;
            self.filter_edit_modal.suggestions_open = false;
            self.filter_edit_modal.suggestion_index = None;
            self.status_text = err.into();
            self.input_focus = InputFocusTarget::ModalFgHex;
            cx.notify();
            return;
        }

        let bg_color = normalize_modal_hex_color_spec(&self.filter_edit_modal.bg_color_name);
        let fg_color = normalize_modal_hex_color_spec(&self.filter_edit_modal.fg_color_name);

        let (hist_regex, hist_case) = (
            self.filter_edit_modal.is_regex,
            self.filter_edit_modal.is_case_sensitive,
        );
        let hist_pattern = pattern.clone();
        if let Some(tab) = self.filter_tabs.get_mut(self.active_tab_index) {
            if let Some(idx) = self.filter_edit_modal.editing_index {
                if let Some(existing) = tab.filters.get_mut(idx) {
                    existing.text = pattern;
                    existing.regex = self.filter_edit_modal.is_regex;
                    existing.case_sensitive = self.filter_edit_modal.is_case_sensitive;
                    existing.exclude = self.filter_edit_modal.is_exclude;
                    existing.bg_color = bg_color;
                    existing.text_color = fg_color;
                }
            } else {
                let new_rule = FilterRule {
                    text: pattern,
                    regex: self.filter_edit_modal.is_regex,
                    case_sensitive: self.filter_edit_modal.is_case_sensitive,
                    exclude: self.filter_edit_modal.is_exclude,
                    bg_color,
                    text_color: fg_color,
                    active: true,
                    ..Default::default()
                };
                tab.filters.push(new_rule);
            }
            self.filter_edit_modal.is_open = false;
            reset_modal_transient_fields(&mut self.filter_edit_modal);
            self.input_focus = InputFocusTarget::None;
            self.record_pattern_history(&hist_pattern, hist_regex, hist_case, cx);
            self.mark_filter_tabs_modified();
            cx.notify();
            self.reapply_filters(cx);
        }
    }

    fn save_filters_to_path_async(
        &mut self,
        path: std::path::PathBuf,
        json_str: String,
        cx: &mut Context<Self>,
    ) {
        let edit_gen = self.filter_profile_edit_gen;
        let load_gen = self.filter_profile_load_gen;
        self.filter_profile_save_gen = self.filter_profile_save_gen.wrapping_add(1);
        let ui_save_gen = self.filter_profile_save_gen;
        let (slot, save_gen) = global_filter_save_registry().next_generation_for(&path);

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            let path_for_bg = path.clone();
            let json_bytes = json_str.into_bytes();

            async move {
                let write_res = bg_executor
                    .spawn(async move {
                        save_filters_serialized_with(&path_for_bg, &json_bytes, save_gen, &slot)
                    })
                    .await;

                let _ = this.update(&mut async_cx, |workspace, cx| {
                    match write_res {
                        Ok(true) => {
                            if should_mark_profile_clean(
                                workspace.filter_profile_edit_gen,
                                edit_gen,
                                workspace.filter_profile_load_gen,
                                load_gen,
                            ) && workspace.filter_profile_save_gen == ui_save_gen
                            {
                                workspace.set_filter_profile_saved(&path);
                            }
                            workspace.status_text = format!("Saved filters to {:?}", path).into();
                        }
                        Ok(false) => {
                            return;
                        }
                        Err(e) => {
                            workspace.status_text = format!("Save failed: {}", e).into();
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Saves filter profiles directly to the active profile path if known, or falls back to Save As dialog.
    pub fn save_filters(&mut self, parent: Option<&Window>, cx: &mut Context<Self>) {
        let target_path = resolve_save_target_path(
            self.active_filter_profile_path.as_deref(),
            &self.filter_tabs,
            self.active_tab_index,
        );

        if let Some(path) = target_path {
            let Ok(json_str) = self.export_filters_json() else {
                self.status_text = "Failed to serialize filters".into();
                cx.notify();
                return;
            };
            self.save_filters_to_path_async(path, json_str, cx);
        } else {
            self.prompt_save_filters(parent, cx);
        }
    }

    /// Prompts user to save filter profiles to a JSON file atomically with filters (Save As)
    pub fn prompt_save_filters(&mut self, parent: Option<&Window>, cx: &mut Context<Self>) {
        let dialog = crate::dialogs::prepare_dialog_with_parent(
            crate::dialogs::build_save_filters_dialog_base(),
            parent,
        );

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            async move {
                let dialog = crate::dialogs::resolve_dialog_for_display(dialog, &bg_executor).await;
                let Some(handle) = dialog.save_file().await else {
                    return;
                };

                let path = handle.path().to_path_buf();
                let _ = this.update(&mut async_cx, |workspace, cx| {
                    match workspace.export_filters_json() {
                        Ok(json_str) => {
                            workspace.save_filters_to_path_async(path, json_str, cx);
                        }
                        Err(_) => {
                            workspace.status_text = "Failed to serialize filters".into();
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    /// Loads filter profiles asynchronously from a specific file path on disk
    pub fn load_filters_from_path(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let path_buf = path.to_path_buf();
        self.filter_profile_load_gen = self.filter_profile_load_gen.wrapping_add(1);
        let load_gen = self.filter_profile_load_gen;
        let edit_gen = self.filter_profile_edit_gen;
        self.status_text = "Loading filter profile...".into();
        cx.notify();

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            async move {
                let path_clone = path_buf.clone();
                let read_res = bg_executor
                    .spawn(async move { read_filter_profile_bounded(&path_clone) })
                    .await;

                let _ = this.update(&mut async_cx, |workspace, cx| {
                    if workspace.filter_profile_load_gen != load_gen
                        || workspace.filter_profile_edit_gen != edit_gen
                    {
                        return;
                    }
                    match read_res {
                        Ok(content) => match workspace.import_filters_json(&content, cx) {
                            Ok(_) => {
                                workspace.set_filter_profile_saved(&path_buf);
                                let fname =
                                    path_buf.file_name().unwrap_or_default().to_string_lossy();
                                workspace.status_text =
                                    format!("✓ Loaded filter profile: {}", fname).into();
                                crate::logging::log_event(
                                    "INFO",
                                    &format!("Loaded filter profile from {:?}", path_buf),
                                );
                            }
                            Err(e) => {
                                workspace.status_text =
                                    format!("Failed to parse profile JSON: {}", e).into();
                                crate::logging::log_event(
                                    "WARN",
                                    &format!(
                                        "Failed to parse filter profile from {:?}: {}",
                                        path_buf, e
                                    ),
                                );
                            }
                        },
                        Err(e) => {
                            workspace.status_text = format!("Failed to read file: {}", e).into();
                            crate::logging::log_event(
                                "WARN",
                                &format!(
                                    "Failed to read filter profile file {:?}: {}",
                                    path_buf, e
                                ),
                            );
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Prompts user to select and load a filter profile JSON file with modal file dialog
    pub fn prompt_load_filters(&mut self, parent: Option<&Window>, cx: &mut Context<Self>) {
        let dialog_load_gen = self.filter_profile_load_gen;
        let dialog = crate::dialogs::prepare_dialog_with_parent(
            crate::dialogs::build_load_filters_dialog_base(),
            parent,
        );

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            async move {
                let dialog = crate::dialogs::resolve_dialog_for_display(dialog, &bg_executor).await;
                let file = dialog.pick_file().await;

                if let Some(handle) = file {
                    let path = handle.path().to_path_buf();
                    let _ = this.update(&mut async_cx, |workspace, cx| {
                        if workspace.filter_profile_load_gen == dialog_load_gen {
                            workspace.load_filters_from_path(&path, cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Adds a new filter tab (Ctrl+T)
    pub fn add_filter_tab(&mut self, cx: &mut Context<Self>) {
        self.clear_filter_drag_state_fields();
        self.dismiss_filter_edit_modal_if_open();
        self.dismiss_tab_rename_modal_if_open();
        let new_tab_name = format!("Tab {}", self.filter_tabs.len() + 1);
        self.filter_tabs.push(FilterTabData {
            name: new_tab_name.clone(),
            enabled: true,
            filters: Vec::new(),
            ..Default::default()
        });
        self.active_tab_index = self.filter_tabs.len() - 1;
        self.mark_filter_tabs_modified();
        self.reapply_filters(cx);
        self.status_text = format!("Added new filter tab: {}", new_tab_name).into();
        cx.notify();
    }

    /// Deletes the current filter tab (Ctrl+D)
    pub fn delete_current_tab(&mut self, cx: &mut Context<Self>) {
        self.hovered_filter_rule_id = None;
        self.clear_filter_drag_state(cx);
        if self.filter_tabs.len() <= 1 {
            self.status_text = "Cannot delete the last remaining filter tab".into();
            cx.notify();
            return;
        }

        self.dismiss_filter_edit_modal_if_open();
        self.dismiss_tab_rename_modal_if_open();
        let removed = self.filter_tabs.remove(self.active_tab_index);
        if self.active_tab_index >= self.filter_tabs.len() {
            self.active_tab_index = self.filter_tabs.len() - 1;
        }
        self.mark_filter_tabs_modified();
        self.reapply_filters(cx);
        self.status_text = format!("Deleted filter tab: {}", removed.name).into();
        cx.notify();
    }

    /// Dismisses the tab rename modal without notifying (for mutual exclusivity and tab mutations).
    pub(crate) fn dismiss_tab_rename_modal_if_open(&mut self) {
        if !self.is_tab_rename_modal_open {
            return;
        }
        self.is_tab_rename_modal_open = false;
        self.tab_rename_index = None;
        self.tab_rename_error = None;
        if self.input_focus == InputFocusTarget::TabRename {
            self.input_focus = InputFocusTarget::None;
        }
    }

    /// Opens the floating Tab Rename modal for `tab_idx`, pre-filling and selecting the current name.
    pub fn open_tab_rename_modal_for_index(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let Some(current_name) = self.filter_tabs.get(tab_idx).map(|t| t.name.clone()) else {
            return;
        };

        self.clear_filter_drag_state_fields();
        self.is_overflow_menu_open = false;
        self.adb.is_device_selector_open = false;
        self.command_palette.close();
        self.bookmarks.is_note_modal_open = false;
        self.bookmarks.note_editing_source_idx = None;
        self.updater.is_modal_open = false;
        if self.filter_edit_modal.is_open {
            self.close_filter_modal(cx);
        }

        self.tab_rename_input.update(cx, |input, cx| {
            input.set_text(&current_name, cx);
            input.select_all_text(cx);
        });
        self.tab_rename_error = None;
        self.tab_rename_index = Some(tab_idx);
        self.is_tab_rename_modal_open = true;
        self.input_focus = InputFocusTarget::TabRename;
        cx.notify();
    }

    /// Opens the Tab Rename modal for the currently active filter tab (Ctrl+R).
    pub fn rename_current_tab(&mut self, cx: &mut Context<Self>) {
        self.open_tab_rename_modal_for_index(self.active_tab_index, cx);
    }

    /// Closes the Tab Rename modal cleanly.
    pub fn close_tab_rename_modal(&mut self, cx: &mut Context<Self>) {
        if self.is_tab_rename_modal_open
            || self.tab_rename_index.is_some()
            || self.tab_rename_error.is_some()
        {
            self.is_tab_rename_modal_open = false;
            self.tab_rename_index = None;
            self.tab_rename_error = None;
            if self.input_focus == InputFocusTarget::TabRename {
                self.input_focus = InputFocusTarget::None;
            }
            cx.notify();
        }
    }

    /// Validates and commits the new tab name from the Tab Rename modal.
    pub fn save_tab_rename(&mut self, cx: &mut Context<Self>) {
        if !self.is_tab_rename_modal_open {
            return;
        }
        let raw = self.tab_rename_input.read(cx).text();
        let validated = match validate_filter_tab_name(&raw) {
            Ok(name) => name,
            Err(err) => {
                self.tab_rename_error = Some(err);
                self.input_focus = InputFocusTarget::TabRename;
                cx.notify();
                return;
            }
        };

        let Some(tab_idx) = self.tab_rename_index else {
            self.close_tab_rename_modal(cx);
            return;
        };
        let Some(tab) = self.filter_tabs.get_mut(tab_idx) else {
            self.close_tab_rename_modal(cx);
            return;
        };

        if tab.name == validated {
            self.close_tab_rename_modal(cx);
            return;
        }

        tab.name = validated.clone();
        self.mark_filter_tabs_modified();
        self.status_text = format!("Renamed tab to: {}", validated).into();
        self.close_tab_rename_modal(cx);
    }

    /// Toggles active state of a whole tab
    pub fn toggle_tab_enabled(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        self.clear_filter_drag_state(cx);
        if let Some(tab) = self.filter_tabs.get_mut(tab_idx) {
            tab.enabled = !tab.enabled;
            self.mark_filter_tabs_modified();
            self.reapply_filters(cx);
            cx.notify();
        }
    }

    /// Switches active filter tab
    pub fn select_tab(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        self.hovered_filter_rule_id = None;
        self.clear_filter_drag_state(cx);
        if tab_idx < self.filter_tabs.len() {
            self.dismiss_filter_edit_modal_if_open();
            self.dismiss_tab_rename_modal_if_open();
            self.active_tab_index = tab_idx;
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "filters_tests.rs"]
mod tests;
