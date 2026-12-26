use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use loganalysis_core::{CompiledStreamFilters, FilterRule, FilterTabData};

use crate::types::{FilterDropTarget, FilterEditState, FilterState};
use crate::workspace::apply_facet_filter_to_tab;
use crate::workspace::filters::{
    mark_tabs_modified, mark_tabs_saved, remap_editing_index_on_delete,
    remap_editing_index_on_duplicate, remap_index_after_move, reorder_filter_rule_in_tab,
    reset_modal_transient_fields, resolve_save_target_path,
};

/// Outcome of committing a filter tab rename inside [`FilterController::rename_tab`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabRenameOutcome {
    /// Target tab index no longer exists.
    NoSuchTab,
    /// Target tab already had the exact validated name (no dirty mark needed).
    Unchanged,
    /// Tab was renamed and marked modified; carries the committed name.
    Renamed(String),
}

/// Controller managing filter tabs, profile persistence generations, tab-rename modal state,
/// compiled stream filter caching, filter edit modal state, and dock search/drag/hover state.
///
/// Deliberately does not derive `Clone` to avoid accidentally cloning `Vec<FilterTabData>` or
/// aliasing `cancel_gen: Arc<AtomicU64>`; use [`Self::state`] for lightweight read-only snapshots.
#[derive(Debug)]
pub struct FilterController {
    // Tabs & Profile Persistence
    pub tabs: Vec<FilterTabData>,
    pub active_tab_index: usize,
    pub active_profile_path: Option<PathBuf>,
    pub profile_edit_gen: u64,
    pub profile_load_gen: u64,
    pub profile_save_gen: u64,

    // Tab Rename Modal
    pub is_tab_rename_modal_open: bool,
    pub tab_rename_index: Option<usize>,
    pub tab_rename_error: Option<String>,

    // Filtering & Stream Cache
    pub show_only_filtered: bool,
    pub cancel_gen: Arc<AtomicU64>,
    pub cached_stream_filters: Option<Arc<CompiledStreamFilters>>,

    // Edit Modal & Dock Search / Drag / Hover
    pub edit_modal: FilterEditState,
    pub search_query: String,
    pub drag_drop_target: Option<FilterDropTarget>,
    pub dragging_rule_index: Option<usize>,
    pub hovered_rule_id: Option<loganalysis_core::uuid::Uuid>,
}

impl Default for FilterController {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterController {
    /// Creates a new [`FilterController`] seeded with the default `"Default"` tab
    /// (`"Fatal"` and `"Exception"` rules).
    pub fn new() -> Self {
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

        Self::with_tabs(vec![default_tab])
    }

    /// Creates a [`FilterController`] initialized with the provided filter tabs.
    pub fn with_tabs(tabs: Vec<FilterTabData>) -> Self {
        Self {
            tabs,
            active_tab_index: 0,
            active_profile_path: None,
            profile_edit_gen: 0,
            profile_load_gen: 0,
            profile_save_gen: 0,
            is_tab_rename_modal_open: false,
            tab_rename_index: None,
            tab_rename_error: None,
            show_only_filtered: false,
            cancel_gen: Arc::new(AtomicU64::new(0)),
            cached_stream_filters: None,
            edit_modal: FilterEditState::default(),
            search_query: String::new(),
            drag_drop_target: None,
            dragging_rule_index: None,
            hovered_rule_id: None,
        }
    }

    /// Returns a shared reference to the currently active filter tab, if any.
    pub fn active_tab(&self) -> Option<&FilterTabData> {
        self.tabs.get(self.active_tab_index)
    }

    /// Returns a mutable reference to the currently active filter tab, if any.
    pub fn active_tab_mut(&mut self) -> Option<&mut FilterTabData> {
        self.tabs.get_mut(self.active_tab_index)
    }

    /// Returns disjoint mutable references to the active filter tab and the edit modal state.
    pub fn active_tab_and_edit_modal_mut(
        &mut self,
    ) -> (Option<&mut FilterTabData>, &mut FilterEditState) {
        (
            self.tabs.get_mut(self.active_tab_index),
            &mut self.edit_modal,
        )
    }

    /// Collects all active filter rules across enabled filter tabs in order.
    pub fn collect_active_flat_filters(&self) -> Vec<FilterRule> {
        let mut active_filters = Vec::new();
        for tab in &self.tabs {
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

    /// Invalidates the cached compiled stream filters.
    pub fn invalidate_stream_cache(&mut self) {
        self.cached_stream_filters = None;
    }

    /// Rebuilds and caches pre-compiled stream filters from active rules.
    pub fn rebuild_cached_stream_filters(&mut self) -> Arc<CompiledStreamFilters> {
        let active_filters = self.collect_active_flat_filters();
        let compiled = Arc::new(CompiledStreamFilters::new(&active_filters));
        self.cached_stream_filters = Some(Arc::clone(&compiled));
        compiled
    }

    /// Returns the cached compiled stream filters, building them on first demand.
    pub fn ensure_cached_stream_filters(&mut self) -> Arc<CompiledStreamFilters> {
        if let Some(existing) = &self.cached_stream_filters {
            return Arc::clone(existing);
        }
        self.rebuild_cached_stream_filters()
    }

    /// Increments the filter cancellation token and returns the new generation.
    pub fn abort_ongoing_filters(&self) -> u64 {
        self.cancel_gen.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Returns the current filter cancellation generation.
    pub fn current_cancel_gen(&self) -> u64 {
        self.cancel_gen.load(Ordering::SeqCst)
    }

    /// Toggles `show_only_filtered` and returns the new flag value.
    pub fn toggle_show_only_filtered(&mut self) -> bool {
        self.show_only_filtered = !self.show_only_filtered;
        self.show_only_filtered
    }

    /// Bumps `profile_edit_gen`, marks all tabs as modified, and invalidates cached stream filters.
    pub fn mark_tabs_modified(&mut self) {
        self.profile_edit_gen = self.profile_edit_gen.wrapping_add(1);
        mark_tabs_modified(&mut self.tabs);
        self.cached_stream_filters = None;
    }

    /// Records that the filter profile was saved or loaded from `path`, clearing `modified`.
    pub fn mark_profile_saved(&mut self, path: &Path) {
        mark_tabs_saved(&mut self.tabs, &mut self.active_profile_path, path);
    }

    /// Resolves the save destination path, returning `None` when a Save As prompt is needed.
    pub fn resolve_save_target_path(&self) -> Option<PathBuf> {
        resolve_save_target_path(
            self.active_profile_path.as_deref(),
            &self.tabs,
            self.active_tab_index,
        )
    }

    /// Replaces filter tabs with imported tabs, dismissing modals, bumping `profile_edit_gen`,
    /// clearing `active_profile_path` and `cached_stream_filters`, and returning the tab count.
    pub fn import_tabs(&mut self, mut tabs: Vec<FilterTabData>) -> usize {
        for tab in &mut tabs {
            tab.modified = false;
        }
        self.dismiss_edit_modal_if_open();
        self.dismiss_tab_rename_modal_if_open();
        self.profile_edit_gen = self.profile_edit_gen.wrapping_add(1);
        self.tabs = tabs;
        self.active_tab_index = 0;
        self.active_profile_path = None;
        self.cached_stream_filters = None;
        self.tabs.len()
    }

    /// Adds a rule to the active tab and marks tabs modified.
    pub fn add_rule_in_active_tab(&mut self, rule: FilterRule) -> bool {
        if let Some(tab) = self.tabs.get_mut(self.active_tab_index) {
            tab.filters.push(rule);
            self.mark_tabs_modified();
            true
        } else {
            false
        }
    }

    /// Toggles `rule.active` for `rule_idx` in the active tab and marks tabs modified.
    pub fn toggle_rule_active_in_active_tab(&mut self, rule_idx: usize) -> bool {
        if let Some(tab) = self.tabs.get_mut(self.active_tab_index) {
            if let Some(rule) = tab.filters.get_mut(rule_idx) {
                rule.active = !rule.active;
                self.mark_tabs_modified();
                return true;
            }
        }
        false
    }

    /// Deletes `rule_idx` from the active tab, remaps `edit_modal.editing_index`, and marks tabs
    /// modified. Returns `None` if no rule existed at `rule_idx`, or `Some(closed_edit_modal)`.
    pub fn delete_rule_in_active_tab(&mut self, rule_idx: usize) -> Option<bool> {
        self.hovered_rule_id = None;
        let tab = self.tabs.get_mut(self.active_tab_index)?;
        if rule_idx >= tab.filters.len() {
            return None;
        }
        tab.filters.remove(rule_idx);
        let closed_modal = remap_editing_index_on_delete(&mut self.edit_modal, rule_idx);
        self.mark_tabs_modified();
        Some(closed_modal)
    }

    /// Moves `rule_idx` one slot earlier in the active tab, remapping `edit_modal.editing_index`.
    pub fn move_rule_up_in_active_tab(&mut self, rule_idx: usize) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
            return false;
        };
        if rule_idx == 0 || rule_idx >= tab.filters.len() {
            return false;
        }
        tab.filters.swap(rule_idx, rule_idx - 1);
        if self.edit_modal.is_open {
            if self.edit_modal.editing_index == Some(rule_idx) {
                self.edit_modal.editing_index = Some(rule_idx - 1);
            } else if self.edit_modal.editing_index == Some(rule_idx - 1) {
                self.edit_modal.editing_index = Some(rule_idx);
            }
        }
        self.mark_tabs_modified();
        true
    }

    /// Moves `rule_idx` one slot later in the active tab, remapping `edit_modal.editing_index`.
    pub fn move_rule_down_in_active_tab(&mut self, rule_idx: usize) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
            return false;
        };
        if rule_idx.saturating_add(1) >= tab.filters.len() {
            return false;
        }
        tab.filters.swap(rule_idx, rule_idx + 1);
        if self.edit_modal.is_open {
            if self.edit_modal.editing_index == Some(rule_idx) {
                self.edit_modal.editing_index = Some(rule_idx + 1);
            } else if self.edit_modal.editing_index == Some(rule_idx + 1) {
                self.edit_modal.editing_index = Some(rule_idx);
            }
        }
        self.mark_tabs_modified();
        true
    }

    /// Reorders a rule inside the active tab from `from_idx` to `to_idx`, remapping
    /// `edit_modal.editing_index` and marking tabs modified.
    pub fn reorder_rule_in_active_tab(&mut self, from_idx: usize, to_idx: usize) -> bool {
        self.clear_drag_state_fields();
        let moved = self
            .tabs
            .get_mut(self.active_tab_index)
            .is_some_and(|tab| reorder_filter_rule_in_tab(tab, from_idx, to_idx));
        if moved {
            if self.edit_modal.is_open {
                if let Some(ed) = self.edit_modal.editing_index {
                    self.edit_modal.editing_index =
                        Some(remap_index_after_move(ed, from_idx, to_idx));
                }
            }
            self.mark_tabs_modified();
        }
        moved
    }

    /// Duplicates `rule_idx` in the active tab at `rule_idx + 1` with a fresh rule UUID,
    /// remapping `edit_modal.editing_index` and marking tabs modified.
    pub fn duplicate_rule_in_active_tab(&mut self, rule_idx: usize) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
            return false;
        };
        let Some(mut rule) = tab.filters.get(rule_idx).cloned() else {
            return false;
        };
        rule.id = FilterRule::default().id;
        tab.filters.insert(rule_idx + 1, rule);
        remap_editing_index_on_duplicate(&mut self.edit_modal, rule_idx);
        self.mark_tabs_modified();
        true
    }

    /// Saves the edit modal's rule into the active tab (updating `editing_index` or pushing a new
    /// active rule), closes the edit modal, resets transient modal fields, and marks tabs modified.
    /// Returns `false` if no active tab exists (leaving the modal open).
    pub fn save_modal_rule_in_active_tab(
        &mut self,
        pattern: String,
        bg_color: String,
        fg_color: String,
    ) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
            return false;
        };
        if let Some(idx) = self.edit_modal.editing_index {
            if let Some(existing) = tab.filters.get_mut(idx) {
                existing.text = pattern;
                existing.regex = self.edit_modal.is_regex;
                existing.case_sensitive = self.edit_modal.is_case_sensitive;
                existing.exclude = self.edit_modal.is_exclude;
                existing.bg_color = bg_color;
                existing.text_color = fg_color;
            }
        } else {
            let new_rule = FilterRule {
                text: pattern,
                regex: self.edit_modal.is_regex,
                case_sensitive: self.edit_modal.is_case_sensitive,
                exclude: self.edit_modal.is_exclude,
                bg_color,
                text_color: fg_color,
                active: true,
                ..Default::default()
            };
            tab.filters.push(new_rule);
        }
        self.edit_modal.is_open = false;
        reset_modal_transient_fields(&mut self.edit_modal);
        self.mark_tabs_modified();
        true
    }

    /// Adds or toggles a quick filter rule for `tag` in the active tab and marks tabs modified.
    pub fn apply_facet_filter_in_active_tab(
        &mut self,
        tag: &str,
        is_exclude: bool,
    ) -> Option<String> {
        let tab = self.tabs.get_mut(self.active_tab_index)?;
        let status = apply_facet_filter_to_tab(tab, tag, is_exclude);
        self.mark_tabs_modified();
        Some(status)
    }

    /// Adds a new empty filter tab, activates it, dismisses open modals, and marks tabs modified.
    pub fn add_tab(&mut self) -> String {
        self.clear_drag_state_fields();
        self.dismiss_edit_modal_if_open();
        self.dismiss_tab_rename_modal_if_open();
        let new_tab_name = format!("Tab {}", self.tabs.len() + 1);
        self.tabs.push(FilterTabData {
            name: new_tab_name.clone(),
            enabled: true,
            filters: Vec::new(),
            ..Default::default()
        });
        self.active_tab_index = self.tabs.len() - 1;
        self.mark_tabs_modified();
        new_tab_name
    }

    /// Deletes the active filter tab unless it is the last remaining tab.
    pub fn delete_active_tab(&mut self) -> Option<FilterTabData> {
        self.hovered_rule_id = None;
        if self.tabs.len() <= 1 || self.active_tab_index >= self.tabs.len() {
            return None;
        }
        self.dismiss_edit_modal_if_open();
        self.dismiss_tab_rename_modal_if_open();
        let removed = self.tabs.remove(self.active_tab_index);
        if self.active_tab_index >= self.tabs.len() {
            self.active_tab_index = self.tabs.len() - 1;
        }
        self.mark_tabs_modified();
        Some(removed)
    }

    /// Switches the active filter tab if `tab_idx` is in bounds, dismissing open modals.
    pub fn select_tab(&mut self, tab_idx: usize) -> bool {
        self.hovered_rule_id = None;
        if tab_idx < self.tabs.len() {
            self.dismiss_edit_modal_if_open();
            self.dismiss_tab_rename_modal_if_open();
            self.active_tab_index = tab_idx;
            true
        } else {
            false
        }
    }

    /// Toggles `enabled` on `tab_idx` and marks tabs modified.
    pub fn toggle_tab_enabled(&mut self, tab_idx: usize) -> bool {
        if let Some(tab) = self.tabs.get_mut(tab_idx) {
            tab.enabled = !tab.enabled;
            self.mark_tabs_modified();
            true
        } else {
            false
        }
    }

    /// Opens the tab rename modal for `tab_idx`, returning its current name if valid.
    pub fn open_tab_rename_modal(&mut self, tab_idx: usize) -> Option<String> {
        let current_name = self.tabs.get(tab_idx).map(|t| t.name.clone())?;
        self.clear_drag_state_fields();
        self.tab_rename_error = None;
        self.tab_rename_index = Some(tab_idx);
        self.is_tab_rename_modal_open = true;
        Some(current_name)
    }

    /// Commits a validated name onto `tab_idx`, returning a [`TabRenameOutcome`].
    pub fn rename_tab(&mut self, tab_idx: usize, validated_name: String) -> TabRenameOutcome {
        let Some(tab) = self.tabs.get_mut(tab_idx) else {
            return TabRenameOutcome::NoSuchTab;
        };
        if tab.name == validated_name {
            return TabRenameOutcome::Unchanged;
        }
        tab.name = validated_name.clone();
        self.mark_tabs_modified();
        TabRenameOutcome::Renamed(validated_name)
    }

    /// Closes the tab rename modal and returns `true` if any rename modal state was active.
    pub fn close_tab_rename_modal(&mut self) -> bool {
        if self.is_tab_rename_modal_open
            || self.tab_rename_index.is_some()
            || self.tab_rename_error.is_some()
        {
            self.is_tab_rename_modal_open = false;
            self.tab_rename_index = None;
            self.tab_rename_error = None;
            true
        } else {
            false
        }
    }

    /// Dismisses the tab rename modal only if currently open.
    pub fn dismiss_tab_rename_modal_if_open(&mut self) -> bool {
        if !self.is_tab_rename_modal_open {
            return false;
        }
        self.is_tab_rename_modal_open = false;
        self.tab_rename_index = None;
        self.tab_rename_error = None;
        true
    }

    /// Closes the filter edit modal and resets transient modal fields.
    pub fn close_edit_modal(&mut self) {
        self.edit_modal.is_open = false;
        reset_modal_transient_fields(&mut self.edit_modal);
    }

    /// Dismisses an open filter edit modal, clearing `editing_index` and bumping `profile_edit_gen`.
    pub fn dismiss_edit_modal_if_open(&mut self) -> bool {
        if !self.edit_modal.is_open {
            return false;
        }
        self.edit_modal.is_open = false;
        self.edit_modal.editing_index = None;
        reset_modal_transient_fields(&mut self.edit_modal);
        self.profile_edit_gen = self.profile_edit_gen.wrapping_add(1);
        true
    }

    /// Clears transient filter rule drag-and-drop and hover fields unconditionally.
    pub fn clear_drag_state_fields(&mut self) {
        self.drag_drop_target = None;
        self.dragging_rule_index = None;
        self.hovered_rule_id = None;
    }

    /// Clears active filter rule drag-and-drop state and returns `true` if drag state was active.
    pub fn clear_active_drag_state(&mut self) -> bool {
        if self.drag_drop_target.is_some() || self.dragging_rule_index.is_some() {
            self.clear_drag_state_fields();
            true
        } else {
            false
        }
    }

    /// Clears the filter dock rule search query and transient drag/hover fields.
    pub fn clear_search_query(&mut self) {
        self.search_query.clear();
        self.clear_drag_state_fields();
    }

    /// Returns a lightweight read-only snapshot of filter tabs, profile, modal, and dock state.
    pub fn state(&self) -> FilterState {
        let active_tab = self.active_tab();
        FilterState {
            tab_count: self.tabs.len(),
            active_tab_index: self.active_tab_index,
            active_tab_rule_count: active_tab.map(|t| t.filters.len()).unwrap_or(0),
            active_filter_count: active_tab
                .map(|t| t.filters.iter().filter(|f| f.active).count())
                .unwrap_or(0),
            active_filter_profile_path: self.active_profile_path.clone(),
            is_profile_modified: self.tabs.iter().any(|t| t.modified),
            is_tab_rename_modal_open: self.is_tab_rename_modal_open,
            tab_rename_index: self.tab_rename_index,
            tab_rename_error: self.tab_rename_error.clone(),
            show_only_filtered: self.show_only_filtered,
            is_filter_edit_modal_open: self.edit_modal.is_open,
            filter_edit_modal_editing_index: self.edit_modal.editing_index,
            filter_search_query: self.search_query.clone(),
            is_dragging_filter_rule: self.dragging_rule_index.is_some(),
            filter_drag_drop_target: self.drag_drop_target,
            hovered_filter_rule_id: self.hovered_rule_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{DropPosition, FilterDropTarget};

    #[test]
    fn test_filter_controller_new_default_and_state_snapshot() {
        let ctrl = FilterController::new();
        assert_eq!(ctrl.tabs.len(), 1);
        assert_eq!(ctrl.tabs[0].name, "Default");
        assert_eq!(ctrl.tabs[0].filters.len(), 2);
        assert_eq!(ctrl.tabs[0].filters[0].text, "Fatal");
        assert_eq!(ctrl.tabs[0].filters[0].bg_color, "Red");
        assert_eq!(ctrl.tabs[0].filters[0].text_color, "White");
        assert_eq!(ctrl.tabs[0].filters[1].text, "Exception");
        assert_eq!(ctrl.tabs[0].filters[1].bg_color, "Yellow");
        assert_eq!(ctrl.tabs[0].filters[1].text_color, "Black");

        let snap = ctrl.state();
        assert_eq!(snap, FilterState::default());
        assert_eq!(snap.tab_count, 1);
        assert_eq!(snap.active_tab_index, 0);
        assert_eq!(snap.active_tab_rule_count, 2);
        assert_eq!(snap.active_filter_count, 2);
        assert!(!snap.is_profile_modified);
        assert!(!snap.show_only_filtered);
        assert!(!snap.is_filter_edit_modal_open);
        assert!(!snap.is_tab_rename_modal_open);
    }

    #[test]
    fn test_filter_controller_borrow_safe_rule_mutations_and_modal_remapping() {
        let mut ctrl = FilterController::with_tabs(vec![FilterTabData {
            name: "Main".to_string(),
            enabled: true,
            filters: vec![
                FilterRule {
                    text: "A".to_string(),
                    active: true,
                    ..Default::default()
                },
                FilterRule {
                    text: "B".to_string(),
                    active: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }]);

        // Prime stream cache so we can verify invalidation across mutations
        let _ = ctrl.rebuild_cached_stream_filters();
        assert!(ctrl.cached_stream_filters.is_some());

        // Add rule C -> [A, B, C]
        assert!(ctrl.add_rule_in_active_tab(FilterRule {
            text: "C".to_string(),
            active: true,
            ..Default::default()
        }));
        assert_eq!(ctrl.profile_edit_gen, 1);
        assert!(ctrl.cached_stream_filters.is_none());

        // Open edit modal on index 1 ("B")
        ctrl.edit_modal.is_open = true;
        ctrl.edit_modal.editing_index = Some(1);

        // Toggle rule 0 ("A")
        let _ = ctrl.rebuild_cached_stream_filters();
        assert!(ctrl.toggle_rule_active_in_active_tab(0));
        assert!(!ctrl.tabs[0].filters[0].active);
        assert!(ctrl.cached_stream_filters.is_none());
        assert_eq!(ctrl.profile_edit_gen, 2);

        // Move rule 1 ("B") up -> [B, A, C], editing_index tracks B to 0
        assert!(ctrl.move_rule_up_in_active_tab(1));
        assert_eq!(ctrl.edit_modal.editing_index, Some(0));
        assert_eq!(ctrl.tabs[0].filters[0].text, "B");

        // Move rule 0 ("B") down -> [A, B, C], editing_index tracks B to 1
        assert!(ctrl.move_rule_down_in_active_tab(0));
        assert_eq!(ctrl.edit_modal.editing_index, Some(1));
        assert_eq!(ctrl.tabs[0].filters[1].text, "B");

        // Reorder rule 2 ("C") to 0 -> [C, A, B], editing_index shifts 1 -> 2
        assert!(ctrl.reorder_rule_in_active_tab(2, 0));
        assert_eq!(ctrl.edit_modal.editing_index, Some(2));
        assert_eq!(ctrl.tabs[0].filters[2].text, "B");

        // Duplicate rule 0 ("C") -> [C, C_dup, A, B], editing_index shifts 2 -> 3
        let orig_c_id = ctrl.tabs[0].filters[0].id;
        assert!(ctrl.duplicate_rule_in_active_tab(0));
        assert_eq!(ctrl.tabs[0].filters.len(), 4);
        assert_ne!(ctrl.tabs[0].filters[1].id, orig_c_id);
        assert_eq!(ctrl.edit_modal.editing_index, Some(3));

        // Delete rule 0 ("C") -> [C_dup, A, B], editing_index shifts 3 -> 2
        assert_eq!(ctrl.delete_rule_in_active_tab(0), Some(false));
        assert!(ctrl.edit_modal.is_open);
        assert_eq!(ctrl.edit_modal.editing_index, Some(2));

        // Delete currently edited rule 2 ("B") -> closes modal & clears hovered_rule_id
        ctrl.hovered_rule_id = Some(ctrl.tabs[0].filters[2].id);
        let _ = ctrl.rebuild_cached_stream_filters();
        assert_eq!(ctrl.delete_rule_in_active_tab(2), Some(true));
        assert!(!ctrl.edit_modal.is_open);
        assert_eq!(ctrl.edit_modal.editing_index, None);
        assert!(ctrl.hovered_rule_id.is_none());
        assert!(ctrl.cached_stream_filters.is_none());

        // Out-of-bounds delete returns None
        assert_eq!(ctrl.delete_rule_in_active_tab(99), None);
    }

    #[test]
    fn test_filter_controller_save_modal_rule_add_and_edit_paths() {
        let mut ctrl = FilterController::with_tabs(vec![FilterTabData {
            name: "Main".to_string(),
            enabled: true,
            filters: Vec::new(),
            ..Default::default()
        }]);

        let _ = ctrl.rebuild_cached_stream_filters();
        ctrl.edit_modal = FilterEditState {
            is_open: true,
            editing_index: None,
            is_regex: true,
            is_case_sensitive: true,
            is_exclude: false,
            pattern_error: Some("stale".to_string()),
            bg_hex_invalid: true,
            suggestions_open: true,
            suggestion_index: Some(0),
            ..Default::default()
        };

        // Add path
        assert!(ctrl.save_modal_rule_in_active_tab(
            "ERR_\\d+".to_string(),
            "Red".to_string(),
            "White".to_string(),
        ));
        assert!(!ctrl.edit_modal.is_open);
        assert!(!ctrl.edit_modal.bg_hex_invalid);
        assert!(ctrl.edit_modal.pattern_error.is_none());
        assert!(!ctrl.edit_modal.suggestions_open);
        assert!(ctrl.cached_stream_filters.is_none());
        assert_eq!(ctrl.tabs[0].filters.len(), 1);
        assert_eq!(ctrl.tabs[0].filters[0].text, "ERR_\\d+");
        assert!(ctrl.tabs[0].filters[0].regex);
        assert!(ctrl.tabs[0].filters[0].case_sensitive);
        assert!(ctrl.tabs[0].filters[0].active);

        // Edit path
        let _ = ctrl.rebuild_cached_stream_filters();
        ctrl.edit_modal = FilterEditState {
            is_open: true,
            editing_index: Some(0),
            is_regex: false,
            is_case_sensitive: false,
            is_exclude: true,
            fg_hex_invalid: true,
            ..Default::default()
        };
        assert!(ctrl.save_modal_rule_in_active_tab(
            "WARN".to_string(),
            "None".to_string(),
            "Yellow".to_string(),
        ));
        assert!(!ctrl.edit_modal.is_open);
        assert!(!ctrl.edit_modal.fg_hex_invalid);
        assert!(ctrl.cached_stream_filters.is_none());
        assert_eq!(ctrl.tabs[0].filters[0].text, "WARN");
        assert!(!ctrl.tabs[0].filters[0].regex);
        assert!(ctrl.tabs[0].filters[0].exclude);
        assert_eq!(ctrl.tabs[0].filters[0].bg_color, "None");
        assert_eq!(ctrl.tabs[0].filters[0].text_color, "Yellow");

        // Missing active tab returns false and leaves modal open
        ctrl.active_tab_index = 42;
        ctrl.edit_modal.is_open = true;
        assert!(!ctrl.save_modal_rule_in_active_tab(
            "NOOP".to_string(),
            "None".to_string(),
            "Default".to_string(),
        ));
        assert!(ctrl.edit_modal.is_open);
    }

    #[test]
    fn test_filter_controller_tab_lifecycle_rename_and_import_guard() {
        let mut ctrl = FilterController::new();
        assert_eq!(ctrl.delete_active_tab(), None);

        let added_name = ctrl.add_tab();
        assert_eq!(added_name, "Tab 2");
        assert_eq!(ctrl.tabs.len(), 2);
        assert_eq!(ctrl.active_tab_index, 1);
        assert_eq!(ctrl.profile_edit_gen, 1);

        // Open rename modal and test Unchanged, Renamed, and NoSuchTab
        assert_eq!(ctrl.open_tab_rename_modal(1), Some("Tab 2".to_string()));
        assert!(ctrl.is_tab_rename_modal_open);
        assert_eq!(
            ctrl.rename_tab(1, "Tab 2".to_string()),
            TabRenameOutcome::Unchanged
        );
        assert_eq!(ctrl.profile_edit_gen, 1);

        assert_eq!(
            ctrl.rename_tab(1, "Kernel".to_string()),
            TabRenameOutcome::Renamed("Kernel".to_string())
        );
        assert_eq!(ctrl.tabs[1].name, "Kernel");
        assert_eq!(ctrl.profile_edit_gen, 2);

        assert_eq!(
            ctrl.rename_tab(99, "Ghost".to_string()),
            TabRenameOutcome::NoSuchTab
        );
        assert!(ctrl.close_tab_rename_modal());
        assert!(!ctrl.is_tab_rename_modal_open);

        // Select tab dismisses open modals and clears hovered_rule_id
        ctrl.edit_modal.is_open = true;
        ctrl.hovered_rule_id = Some(ctrl.tabs[0].filters[0].id);
        assert!(ctrl.select_tab(0));
        assert_eq!(ctrl.active_tab_index, 0);
        assert!(!ctrl.edit_modal.is_open);
        assert!(ctrl.hovered_rule_id.is_none());
        assert!(!ctrl.select_tab(99));

        // Toggle tab enabled
        assert!(ctrl.toggle_tab_enabled(1));
        assert!(!ctrl.tabs[1].enabled);
        assert!(!ctrl.toggle_tab_enabled(99));

        // Delete active tab
        ctrl.hovered_rule_id = Some(ctrl.tabs[0].filters[0].id);
        let removed = ctrl.delete_active_tab().expect("delete active tab");
        assert_eq!(removed.name, "Default");
        assert_eq!(ctrl.tabs.len(), 1);
        assert_eq!(ctrl.active_tab_index, 0);
        assert!(ctrl.hovered_rule_id.is_none());

        // Last tab cannot be deleted
        assert_eq!(ctrl.delete_active_tab(), None);

        // Import tabs clears modified, resets active_tab_index=0 & active_profile_path=None,
        // dismisses open modals, invalidates stream cache, and bumps profile_edit_gen
        ctrl.active_profile_path = Some(PathBuf::from("/tmp/old_profile.json"));
        let _ = ctrl.rebuild_cached_stream_filters();
        ctrl.edit_modal.is_open = true;
        ctrl.is_tab_rename_modal_open = true;
        let edit_gen_before_import = ctrl.profile_edit_gen;

        let imported_count = ctrl.import_tabs(vec![
            FilterTabData {
                name: "Imported 1".to_string(),
                enabled: true,
                modified: true,
                filters: Vec::new(),
                ..Default::default()
            },
            FilterTabData {
                name: "Imported 2".to_string(),
                enabled: true,
                modified: true,
                filters: Vec::new(),
                ..Default::default()
            },
        ]);
        assert_eq!(imported_count, 2);
        assert_eq!(ctrl.active_tab_index, 0);
        assert_eq!(ctrl.active_profile_path, None);
        assert!(ctrl.cached_stream_filters.is_none());
        assert!(!ctrl.edit_modal.is_open);
        assert!(!ctrl.is_tab_rename_modal_open);
        assert!(ctrl.tabs.iter().all(|t| !t.modified));
        // 1 bump from dismiss_edit_modal_if_open + 1 unconditional bump in import_tabs
        assert_eq!(ctrl.profile_edit_gen, edit_gen_before_import + 2);
    }

    #[test]
    fn test_filter_controller_cache_cancel_and_drag_search_helpers() {
        let mut ctrl = FilterController::with_tabs(vec![
            FilterTabData {
                name: "Enabled".to_string(),
                enabled: true,
                filters: vec![
                    FilterRule {
                        text: "KeepMe".to_string(),
                        active: true,
                        ..Default::default()
                    },
                    FilterRule {
                        text: "DisabledRule".to_string(),
                        active: false,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            FilterTabData {
                name: "DisabledTab".to_string(),
                enabled: false,
                filters: vec![FilterRule {
                    text: "HiddenByTab".to_string(),
                    active: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        ]);

        // Cancellation token
        assert_eq!(ctrl.current_cancel_gen(), 0);
        assert_eq!(ctrl.abort_ongoing_filters(), 1);
        assert_eq!(ctrl.current_cancel_gen(), 1);

        // Active flat filter collection across enabled tabs & active rules
        let flat = ctrl.collect_active_flat_filters();
        assert_eq!(flat.len(), 1);
        assert_eq!(flat[0].text, "KeepMe");

        // Cache hit vs invalidation
        let built = ctrl.rebuild_cached_stream_filters();
        let hit = ctrl.ensure_cached_stream_filters();
        assert!(Arc::ptr_eq(&built, &hit));
        ctrl.invalidate_stream_cache();
        assert!(ctrl.cached_stream_filters.is_none());
        let rebuilt = ctrl.ensure_cached_stream_filters();
        assert!(!Arc::ptr_eq(&built, &rebuilt));

        // Drag state & search query helpers
        assert!(!ctrl.clear_active_drag_state());
        ctrl.dragging_rule_index = Some(0);
        ctrl.drag_drop_target = Some(FilterDropTarget {
            target_row_index: 0,
            position: DropPosition::Before,
        });
        assert!(ctrl.clear_active_drag_state());
        assert!(ctrl.dragging_rule_index.is_none());
        assert!(ctrl.drag_drop_target.is_none());
        assert!(!ctrl.clear_active_drag_state());

        ctrl.search_query = "Keep".to_string();
        ctrl.dragging_rule_index = Some(0);
        ctrl.hovered_rule_id = Some(ctrl.tabs[0].filters[0].id);
        ctrl.clear_search_query();
        assert!(ctrl.search_query.is_empty());
        assert!(ctrl.dragging_rule_index.is_none());
        assert!(ctrl.hovered_rule_id.is_none());
    }
}
