use gpui::*;
use loganalysis_core::*;
use std::fs::OpenOptions;

use super::LogAnalysisWorkspace;
use crate::types::{DropPosition, FilterEditState, InputFocusTarget};

pub const MAX_FILTER_PROFILE_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_FILTER_TAB_NAME_CHARS: usize = 64;

static TEMP_FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Per-path serialization slot preventing concurrent writes to the same file while
/// allowing independent save destinations to complete without cancelling one another.
pub(crate) struct PathSaveSlot {
    lock: std::sync::Mutex<()>,
    latest_gen: std::sync::atomic::AtomicU64,
}

impl PathSaveSlot {
    fn new() -> Self {
        Self {
            lock: std::sync::Mutex::new(()),
            latest_gen: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

/// Process-wide registry mapping lexically normalized destination paths to [`PathSaveSlot`]s.
#[derive(Default)]
pub(crate) struct FilterProfileSaveRegistry {
    slots: std::sync::Mutex<
        std::collections::HashMap<std::path::PathBuf, std::sync::Arc<PathSaveSlot>>,
    >,
}

/// Purely lexical path normalization safe for UI-thread execution (`[INV-02-B]`):
/// prepends `std::env::current_dir()` only when relative and collapses `.` / `..` components
/// without performing any filesystem I/O or `canonicalize()`.
pub(crate) fn normalize_save_key(path: &std::path::Path) -> std::path::PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut normalized = std::path::PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => match normalized.components().next_back() {
                Some(std::path::Component::Normal(_)) => {
                    normalized.pop();
                }
                Some(std::path::Component::RootDir | std::path::Component::Prefix(_)) => {}
                _ => normalized.push(comp),
            },
            other => normalized.push(other),
        }
    }
    normalized
}

impl FilterProfileSaveRegistry {
    /// Returns the per-path slot and advances its monotonic save generation.
    pub(crate) fn next_generation_for(
        &self,
        path: &std::path::Path,
    ) -> (std::sync::Arc<PathSaveSlot>, u64) {
        let key = normalize_save_key(path);
        let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 64 {
            map.retain(|existing_key, slot| {
                existing_key == &key
                    || std::sync::Arc::strong_count(slot) > 1
                    || slot.lock.try_lock().is_err()
            });
        }
        let slot = map
            .entry(key)
            .or_insert_with(|| std::sync::Arc::new(PathSaveSlot::new()))
            .clone();
        drop(map);
        let save_gen = slot
            .latest_gen
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        (slot, save_gen)
    }
}

static FILTER_PROFILE_SAVE_REGISTRY: std::sync::OnceLock<FilterProfileSaveRegistry> =
    std::sync::OnceLock::new();

pub(crate) fn global_filter_save_registry() -> &'static FilterProfileSaveRegistry {
    FILTER_PROFILE_SAVE_REGISTRY.get_or_init(FilterProfileSaveRegistry::default)
}

/// Serializes writes targeting the same normalized path and skips superseded saves (`Ok(false)`).
pub(crate) fn save_filters_serialized_with(
    path: &std::path::Path,
    json_bytes: &[u8],
    save_gen: u64,
    slot: &PathSaveSlot,
) -> std::io::Result<bool> {
    let _guard = slot.lock.lock().unwrap_or_else(|e| e.into_inner());
    if slot.latest_gen.load(std::sync::atomic::Ordering::SeqCst) != save_gen {
        return Ok(false);
    }
    write_file_atomically(path, json_bytes).map(|()| true)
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

/// Builds a unique hidden temporary file path adjacent to `target` for crash-safe atomic writes.
pub fn build_unique_temp_path(target: &std::path::Path) -> std::path::PathBuf {
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("temp");
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let unique_nanos = nanos.wrapping_add(seq as u128);
    target.with_file_name(format!(".{file_name}.{pid}.{unique_nanos}.tmp"))
}

/// Atomically replaces `to` with `from` across platforms (including Windows where `std::fs::rename`
/// fails if the destination file already exists unless `MOVEFILE_REPLACE_EXISTING` is passed).
pub fn atomic_replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(
                lpExistingFileName: *const u16,
                lpNewFileName: *const u16,
                dwFlags: u32,
            ) -> i32;
        }
        let from_wide: Vec<u16> = from
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let to_wide: Vec<u16> = to
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `from_wide` and `to_wide` are valid null-terminated UTF-16 `Vec<u16>` buffers
        // that remain alive and unmutated across the synchronous Win32 `MoveFileExW` call.
        let res = unsafe {
            MoveFileExW(
                from_wide.as_ptr(),
                to_wide.as_ptr(),
                MOVEFILE_REPLACE_EXISTING,
            )
        };
        if res == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(from, to)
    }
}

/// Reads a filter profile JSON file up to `MAX_FILTER_PROFILE_BYTES` to prevent OOM on oversized files.
pub fn read_filter_profile_bounded(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let meta_len = file.metadata()?.len();
    if meta_len > MAX_FILTER_PROFILE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "Filter profile exceeds maximum size ({meta_len} > {MAX_FILTER_PROFILE_BYTES} bytes)"
            ),
        ));
    }
    let mut bytes = Vec::with_capacity((meta_len as usize).min(1024 * 1024));
    file.take(MAX_FILTER_PROFILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILTER_PROFILE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Filter profile exceeds maximum size ({MAX_FILTER_PROFILE_BYTES} bytes)"),
        ));
    }
    String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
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

/// Atomically writes `bytes` to `path` via a unique adjacent temporary file (`O_EXCL` + `0o600` on Unix),
/// creating missing parent directories and removing temp artifacts on failure.
pub(crate) fn write_file_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    const MAX_TEMP_ATTEMPTS: usize = 8;
    let mut last_err = None;
    for _ in 0..MAX_TEMP_ATTEMPTS {
        let tmp_path = build_unique_temp_path(path);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&tmp_path) {
            Ok(mut file) => {
                let res = file
                    .write_all(bytes)
                    .and_then(|_| file.flush())
                    .and_then(|_| {
                        drop(file);
                        atomic_replace_file(&tmp_path, path)
                    });
                if res.is_err() {
                    let _ = std::fs::remove_file(&tmp_path);
                }
                return res;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "Failed to create unique temporary file after bounded attempts",
        )
    }))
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
        self.is_command_palette_open = false;
        self.bookmarks.is_note_modal_open = false;
        self.bookmarks.note_editing_source_idx = None;
        self.dismiss_tab_rename_modal_if_open();
        self.is_update_modal_open = false;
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
        self.is_command_palette_open = false;
        self.bookmarks.is_note_modal_open = false;
        self.bookmarks.note_editing_source_idx = None;
        self.dismiss_tab_rename_modal_if_open();
        self.is_update_modal_open = false;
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
        self.is_command_palette_open = false;
        self.bookmarks.is_note_modal_open = false;
        self.bookmarks.note_editing_source_idx = None;
        self.is_update_modal_open = false;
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
mod tests {
    use super::{
        atomic_replace_file, build_unique_temp_path, read_filter_profile_bounded,
        validate_filter_pattern, validate_modal_hex_field, MAX_FILTER_PROFILE_BYTES,
    };

    #[test]
    fn test_build_unique_temp_path() {
        let target = std::path::Path::new("/tmp/filters.json");
        let p1 = build_unique_temp_path(target);
        let p2 = build_unique_temp_path(target);
        assert_ne!(p1, p2);
        assert_eq!(p1.parent(), target.parent());
        let name = p1.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(".filters.json."));
        assert!(name.ends_with(".tmp"));
    }

    #[test]
    fn test_read_filter_profile_bounded() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let ok_path = dir.path().join("ok_filter_profile.json");
        std::fs::write(&ok_path, "{\"tabs\":[]}").unwrap();
        let content = read_filter_profile_bounded(&ok_path).unwrap();
        assert_eq!(content, "{\"tabs\":[]}");

        let oversized_path = dir.path().join("oversized_filter_profile.json");
        let file = std::fs::File::create(&oversized_path).unwrap();
        file.set_len(MAX_FILTER_PROFILE_BYTES + 1).unwrap();
        let err = read_filter_profile_bounded(&oversized_path).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn test_atomic_replace_file_overwrites_existing() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let target = dir.path().join("atomic_replace_target.json");
        let tmp1 = build_unique_temp_path(&target);
        let tmp2 = build_unique_temp_path(&target);

        std::fs::write(&tmp1, b"first").unwrap();
        atomic_replace_file(&tmp1, &target).unwrap();
        assert!(!tmp1.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"first");

        std::fs::write(&tmp2, b"second").unwrap();
        atomic_replace_file(&tmp2, &target).unwrap();
        assert!(!tmp2.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"second");
    }

    #[test]
    fn test_validate_filter_pattern_rejects_empty_and_whitespace() {
        for empty in ["", "   ", "\t\n"] {
            assert!(
                validate_filter_pattern(empty, false, false).is_err(),
                "Literal empty/whitespace '{empty:?}' should be rejected"
            );
            assert!(
                validate_filter_pattern(empty, true, false).is_err(),
                "Regex empty/whitespace '{empty:?}' should be rejected"
            );
            assert!(
                validate_filter_pattern(empty, true, true).is_err(),
                "Case-sensitive regex empty/whitespace '{empty:?}' should be rejected"
            );
        }
    }

    #[test]
    fn test_validate_filter_pattern_rejects_invalid_regex_syntax() {
        for invalid in ["[unclosed", "(abc"] {
            let err = validate_filter_pattern(invalid, true, false)
                .expect_err("Invalid regex syntax should be rejected");
            assert!(
                err.contains("Invalid filter regex:"),
                "Expected 'Invalid filter regex:' in error, got: {err}"
            );
        }
    }

    #[test]
    fn test_validate_filter_pattern_rejects_redos_nested_repetition() {
        let err = validate_filter_pattern("(?=(a+)+)b", true, false)
            .expect_err("ReDoS lookaround nested repetition should be rejected");
        assert!(
            err.contains("Invalid filter regex:"),
            "Expected 'Invalid filter regex:' in error, got: {err}"
        );
        assert!(
            err.contains("ReDoS"),
            "Expected ReDoS protection message, got: {err}"
        );
    }

    #[test]
    fn test_validate_filter_pattern_accepts_valid_regex_and_literal_brackets() {
        assert_eq!(
            validate_filter_pattern(r"^E/.*timeout\d+$", true, false),
            Ok(())
        );
        assert_eq!(validate_filter_pattern("[ERROR", false, false), Ok(()));
        assert_eq!(validate_filter_pattern("foo(", false, true), Ok(()));
    }

    #[test]
    fn test_apply_imported_filter_tabs_rejects_empty() {
        assert!(super::apply_imported_filter_tabs(Vec::new()).is_err());
        let non_empty = vec![loganalysis_core::FilterTabData::default()];
        assert_eq!(
            super::apply_imported_filter_tabs(non_empty).unwrap().len(),
            1
        );
    }

    #[test]
    fn test_filter_tab_dirty_and_save_target_transitions() {
        use super::{mark_tabs_modified, mark_tabs_saved, resolve_save_target_path};
        use loganalysis_core::FilterTabData;
        use std::path::{Path, PathBuf};

        let mut tabs = vec![
            FilterTabData {
                name: "Tab1".into(),
                ..Default::default()
            },
            FilterTabData {
                name: "Tab2".into(),
                ..Default::default()
            },
        ];
        let mut active_path: Option<PathBuf> = None;

        // 1. Fresh tabs have no saved path -> SaveFilters falls back to Save As prompt
        assert!(tabs.iter().all(|t| !t.modified && t.file_path.is_none()));
        assert_eq!(
            resolve_save_target_path(active_path.as_deref(), &tabs, 0),
            None
        );

        // 2. Editing marks all tabs dirty while still lacking a saved path
        mark_tabs_modified(&mut tabs);
        assert!(tabs.iter().all(|t| t.modified));
        assert_eq!(
            resolve_save_target_path(active_path.as_deref(), &tabs, 0),
            None
        );

        // 3. SaveFiltersAs / load_filters_from_path records path and clears dirty flags
        let path1 = Path::new("/tmp/automotive_profile.json");
        mark_tabs_saved(&mut tabs, &mut active_path, path1);
        assert_eq!(active_path.as_deref(), Some(path1));
        assert!(
            tabs.iter()
                .all(|t| !t.modified
                    && t.file_path.as_deref() == Some("/tmp/automotive_profile.json"))
        );
        assert_eq!(
            resolve_save_target_path(active_path.as_deref(), &tabs, 0),
            Some(path1.to_path_buf())
        );

        // 4. Subsequent edit sets modified = true while keeping target path for direct SaveFilters
        mark_tabs_modified(&mut tabs);
        assert!(tabs.iter().all(|t| t.modified));
        assert_eq!(
            resolve_save_target_path(active_path.as_deref(), &tabs, 1),
            Some(path1.to_path_buf())
        );

        // 5. Fallback to tab.file_path when active_filter_profile_path is None, and SaveFiltersAs rebinds path
        active_path = None;
        assert_eq!(
            resolve_save_target_path(active_path.as_deref(), &tabs, 0),
            Some(path1.to_path_buf())
        );
        let path2 = Path::new("/tmp/automotive_profile_v2.json");
        mark_tabs_saved(&mut tabs, &mut active_path, path2);
        assert_eq!(active_path.as_deref(), Some(path2));
        assert!(tabs
            .iter()
            .all(|t| !t.modified
                && t.file_path.as_deref() == Some("/tmp/automotive_profile_v2.json")));
    }

    #[test]
    fn test_compute_drop_target_index_all_directions_and_noops() {
        use super::compute_drop_target_index;
        use crate::types::DropPosition;

        // Forward moves (earlier -> later)
        assert_eq!(
            compute_drop_target_index(0, 1, DropPosition::After, 4),
            Some(1)
        );
        assert_eq!(
            compute_drop_target_index(0, 2, DropPosition::Before, 4),
            Some(1)
        );
        assert_eq!(
            compute_drop_target_index(0, 3, DropPosition::After, 4),
            Some(3)
        );
        assert_eq!(
            compute_drop_target_index(1, 3, DropPosition::Before, 4),
            Some(2)
        );

        // Backward moves (later -> earlier)
        assert_eq!(
            compute_drop_target_index(3, 0, DropPosition::Before, 4),
            Some(0)
        );
        assert_eq!(
            compute_drop_target_index(3, 1, DropPosition::Before, 4),
            Some(1)
        );
        assert_eq!(
            compute_drop_target_index(2, 0, DropPosition::After, 4),
            Some(1)
        );

        // 2-element swaps and boundary no-ops
        assert_eq!(
            compute_drop_target_index(0, 1, DropPosition::After, 2),
            Some(1)
        );
        assert_eq!(
            compute_drop_target_index(1, 0, DropPosition::Before, 2),
            Some(0)
        );
        assert_eq!(
            compute_drop_target_index(0, 1, DropPosition::Before, 2),
            None
        );
        assert_eq!(
            compute_drop_target_index(1, 0, DropPosition::After, 2),
            None
        );

        // Self and adjacent no-ops (including list endpoints)
        assert_eq!(
            compute_drop_target_index(0, 0, DropPosition::Before, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(3, 3, DropPosition::After, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(0, 1, DropPosition::Before, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(3, 2, DropPosition::After, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(1, 1, DropPosition::Before, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(1, 1, DropPosition::After, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(1, 0, DropPosition::After, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(1, 2, DropPosition::Before, 4),
            None
        );

        // Empty, single-item, and out-of-bounds
        assert_eq!(
            compute_drop_target_index(0, 0, DropPosition::Before, 0),
            None
        );
        assert_eq!(
            compute_drop_target_index(0, 0, DropPosition::After, 1),
            None
        );
        assert_eq!(
            compute_drop_target_index(4, 1, DropPosition::Before, 4),
            None
        );
        assert_eq!(
            compute_drop_target_index(1, 4, DropPosition::Before, 4),
            None
        );
    }

    #[test]
    fn test_remap_index_after_move_and_duplicate() {
        use super::{remap_editing_index_on_duplicate, remap_index_after_move};
        use crate::types::FilterEditState;

        // Move forward: 1 -> 3 (including unchanged indices outside range)
        assert_eq!(remap_index_after_move(0, 1, 3), 0);
        assert_eq!(remap_index_after_move(1, 1, 3), 3);
        assert_eq!(remap_index_after_move(2, 1, 3), 1);
        assert_eq!(remap_index_after_move(3, 1, 3), 2);
        assert_eq!(remap_index_after_move(4, 1, 3), 4);
        assert_eq!(remap_index_after_move(99, 1, 3), 99);

        // Move backward: 3 -> 1 (including unchanged indices outside range)
        assert_eq!(remap_index_after_move(0, 3, 1), 0);
        assert_eq!(remap_index_after_move(1, 3, 1), 2);
        assert_eq!(remap_index_after_move(2, 3, 1), 3);
        assert_eq!(remap_index_after_move(3, 3, 1), 1);
        assert_eq!(remap_index_after_move(4, 3, 1), 4);
        assert_eq!(remap_index_after_move(99, 3, 1), 99);

        // No-op move (from == to) leaves any tracked index unchanged
        assert_eq!(remap_index_after_move(0, 2, 2), 0);
        assert_eq!(remap_index_after_move(2, 2, 2), 2);
        assert_eq!(remap_index_after_move(5, 2, 2), 5);

        // Duplicate remapping
        let mut modal_after = FilterEditState {
            is_open: true,
            editing_index: Some(3),
            ..Default::default()
        };
        remap_editing_index_on_duplicate(&mut modal_after, 1);
        assert_eq!(modal_after.editing_index, Some(4));

        let mut modal_same = FilterEditState {
            is_open: true,
            editing_index: Some(1),
            ..Default::default()
        };
        remap_editing_index_on_duplicate(&mut modal_same, 1);
        assert_eq!(modal_same.editing_index, Some(1));

        let mut modal_closed = FilterEditState {
            is_open: false,
            editing_index: Some(3),
            ..Default::default()
        };
        remap_editing_index_on_duplicate(&mut modal_closed, 1);
        assert_eq!(modal_closed.editing_index, Some(3));
    }

    #[test]
    fn test_remap_editing_index_on_delete_all_four_branches() {
        use super::remap_editing_index_on_delete;
        use crate::types::FilterEditState;

        // 1. Deleted the rule currently being edited -> closes modal, clears editing_index and hex state, returns true
        let mut modal_same = FilterEditState {
            is_open: true,
            editing_index: Some(2),
            bg_hex_invalid: true,
            fg_hex_invalid: true,
            programmatic_bg_hex: Some("#112233".into()),
            programmatic_fg_hex: Some("#445566".into()),
            ..Default::default()
        };
        assert!(remap_editing_index_on_delete(&mut modal_same, 2));
        assert!(!modal_same.is_open);
        assert_eq!(modal_same.editing_index, None);
        assert!(!modal_same.bg_hex_invalid);
        assert!(!modal_same.fg_hex_invalid);
        assert_eq!(modal_same.programmatic_bg_hex, None);
        assert_eq!(modal_same.programmatic_fg_hex, None);

        // 2. Deleted an earlier rule -> shifts editing_index down by 1, keeps open
        let mut modal_after = FilterEditState {
            is_open: true,
            editing_index: Some(3),
            ..Default::default()
        };
        assert!(!remap_editing_index_on_delete(&mut modal_after, 1));
        assert!(modal_after.is_open);
        assert_eq!(modal_after.editing_index, Some(2));

        // 3. Deleted a later rule -> leaves editing_index unchanged
        let mut modal_before = FilterEditState {
            is_open: true,
            editing_index: Some(1),
            ..Default::default()
        };
        assert!(!remap_editing_index_on_delete(&mut modal_before, 3));
        assert!(modal_before.is_open);
        assert_eq!(modal_before.editing_index, Some(1));

        // 4. Add mode (editing_index == None) or closed modal -> no change
        let mut modal_none = FilterEditState {
            is_open: true,
            editing_index: None,
            ..Default::default()
        };
        assert!(!remap_editing_index_on_delete(&mut modal_none, 0));
        assert!(modal_none.is_open);
        assert_eq!(modal_none.editing_index, None);

        let mut modal_closed = FilterEditState {
            is_open: false,
            editing_index: Some(2),
            ..Default::default()
        };
        assert!(!remap_editing_index_on_delete(&mut modal_closed, 2));
        assert_eq!(modal_closed.editing_index, Some(2));
    }

    #[test]
    fn test_reorder_filter_rule_vec_mutation_and_tab_modified() {
        use super::reorder_filter_rule_in_tab;
        use loganalysis_core::{FilterRule, FilterTabData};

        let mut tab = FilterTabData {
            name: "Main".into(),
            enabled: true,
            modified: false,
            filters: vec![
                FilterRule {
                    text: "A".into(),
                    ..Default::default()
                },
                FilterRule {
                    text: "B".into(),
                    ..Default::default()
                },
                FilterRule {
                    text: "C".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let id_a = tab.filters[0].id;
        let id_b = tab.filters[1].id;
        let id_c = tab.filters[2].id;

        // Invalid moves leave vector untouched and modified == false
        assert!(!reorder_filter_rule_in_tab(&mut tab, 1, 1));
        assert!(!reorder_filter_rule_in_tab(&mut tab, 0, 3));
        assert!(!reorder_filter_rule_in_tab(&mut tab, 3, 0));
        assert!(!reorder_filter_rule_in_tab(&mut tab, 3, 5));
        assert!(!tab.modified);
        assert_eq!(
            tab.filters
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "B", "C"]
        );

        // Forward move: 0 -> 2 => [B, C, A] (preserving rule UUIDs)
        assert!(reorder_filter_rule_in_tab(&mut tab, 0, 2));
        assert!(tab.modified);
        assert_eq!(
            tab.filters
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            vec!["B", "C", "A"]
        );
        assert_eq!(
            tab.filters.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![id_b, id_c, id_a]
        );

        // Backward move: 2 -> 0 => [A, B, C]
        tab.modified = false;
        assert!(reorder_filter_rule_in_tab(&mut tab, 2, 0));
        assert!(tab.modified);
        assert_eq!(
            tab.filters
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "B", "C"]
        );
        assert_eq!(
            tab.filters.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![id_a, id_b, id_c]
        );

        // Empty and single-rule tabs reject all moves cleanly
        let mut empty_tab = FilterTabData::default();
        assert!(!reorder_filter_rule_in_tab(&mut empty_tab, 0, 0));
        assert!(!reorder_filter_rule_in_tab(&mut empty_tab, 0, 1));
        assert!(!empty_tab.modified);

        let mut single_tab = FilterTabData {
            filters: vec![FilterRule {
                text: "Only".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!reorder_filter_rule_in_tab(&mut single_tab, 0, 0));
        assert!(!reorder_filter_rule_in_tab(&mut single_tab, 0, 1));
        assert!(!single_tab.modified);
    }

    #[test]
    fn test_validate_modal_hex_field() {
        assert_eq!(validate_modal_hex_field("", true), Ok(()));
        assert_eq!(validate_modal_hex_field("   ", false), Ok(()));
        assert_eq!(validate_modal_hex_field("#1A2B3C", true), Ok(()));
        assert_eq!(validate_modal_hex_field("1a2b3c", false), Ok(()));
        assert_eq!(validate_modal_hex_field("  #00ffaa  ", true), Ok(()));
        assert_eq!(validate_modal_hex_field("#000000", false), Ok(()));
        assert_eq!(validate_modal_hex_field("FFFFFF", true), Ok(()));

        for invalid in [
            "#", "#123", "#12345", "#1234567", "#12345G", "#12Z", "+12345", "#+12345", "-12345",
            "Red",
        ] {
            let bg_err = validate_modal_hex_field(invalid, true)
                .expect_err("Invalid BG hex should be rejected");
            assert!(
                bg_err.contains("background hex color"),
                "Unexpected BG hex error for '{invalid}': {bg_err}"
            );
            let fg_err = validate_modal_hex_field(invalid, false)
                .expect_err("Invalid FG hex should be rejected");
            assert!(
                fg_err.contains("text hex color"),
                "Unexpected FG hex error for '{invalid}': {fg_err}"
            );
        }
    }

    #[test]
    fn test_apply_modal_hex_change_loop_guard_and_state_transitions() {
        use super::{apply_modal_hex_change, normalize_modal_hex_color_spec};
        use crate::types::FilterEditState;

        // Closed modal ignores hex input events
        let mut closed = FilterEditState {
            is_open: false,
            bg_color_name: "Yellow".into(),
            ..Default::default()
        };
        assert!(!apply_modal_hex_change(&mut closed, "#112233", true));
        assert_eq!(closed.bg_color_name, "Yellow");

        // Programmatic sync loop guard preserves named colors and legacy names
        let mut modal = FilterEditState {
            is_open: true,
            bg_color_name: "Yellow".into(),
            fg_color_name: "Magenta".into(),
            programmatic_bg_hex: Some("#FFFF00".into()),
            programmatic_fg_hex: Some(String::new()),
            suggestions_open: true,
            suggestion_index: Some(0),
            ..Default::default()
        };
        assert!(!apply_modal_hex_change(&mut modal, "#FFFF00", true));
        assert_eq!(modal.bg_color_name, "Yellow");
        assert_eq!(modal.programmatic_bg_hex, None);
        assert!(modal.suggestions_open);

        assert!(!apply_modal_hex_change(&mut modal, "", false));
        assert_eq!(modal.fg_color_name, "Magenta");
        assert_eq!(modal.programmatic_fg_hex, None);

        // User typing valid hex normalizes uppercase, clears invalid flag, dismisses suggestions
        assert!(apply_modal_hex_change(&mut modal, "1a2b3c", true));
        assert_eq!(modal.bg_color_name, "#1A2B3C");
        assert!(!modal.bg_hex_invalid);
        assert!(!modal.suggestions_open);
        assert_eq!(modal.suggestion_index, None);

        assert!(apply_modal_hex_change(&mut modal, "  #fde68a ", false));
        assert_eq!(modal.fg_color_name, "#FDE68A");
        assert!(!modal.fg_hex_invalid);

        // Partial/invalid hex sets invalid flag while preserving prior valid color (no preview flicker)
        assert!(apply_modal_hex_change(&mut modal, "#12Z", true));
        assert!(modal.bg_hex_invalid);
        assert_eq!(modal.bg_color_name, "#1A2B3C");

        assert!(apply_modal_hex_change(&mut modal, "#", false));
        assert!(modal.fg_hex_invalid);
        assert_eq!(modal.fg_color_name, "#FDE68A");

        // Clearing hex text reverts to None / Default and clears invalid flag
        assert!(apply_modal_hex_change(&mut modal, "", true));
        assert_eq!(modal.bg_color_name, "None");
        assert!(!modal.bg_hex_invalid);

        assert!(apply_modal_hex_change(&mut modal, "   ", false));
        assert_eq!(modal.fg_color_name, "Default");
        assert!(!modal.fg_hex_invalid);

        // Normalization preserves named/legacy specs and canonicalizes hex literals
        assert_eq!(normalize_modal_hex_color_spec("#1a2b3c"), "#1A2B3C");
        assert_eq!(normalize_modal_hex_color_spec("abcdef"), "#ABCDEF");
        assert_eq!(normalize_modal_hex_color_spec("Yellow"), "Yellow");
        assert_eq!(normalize_modal_hex_color_spec("None"), "None");
        assert_eq!(normalize_modal_hex_color_spec("Magenta"), "Magenta");
    }

    #[test]
    fn test_apply_imported_filter_tabs_deduplicates_duplicate_uuids() {
        use loganalysis_core::{FilterRule, FilterTabData};
        use std::collections::HashSet;

        let shared_id = FilterRule::default().id;
        let unique_id = FilterRule::default().id;
        let tabs = vec![
            FilterTabData {
                name: "Tab1".into(),
                filters: vec![
                    FilterRule {
                        id: shared_id,
                        text: "first".into(),
                        ..Default::default()
                    },
                    FilterRule {
                        id: shared_id,
                        text: "second".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            FilterTabData {
                name: "Tab2".into(),
                filters: vec![
                    FilterRule {
                        id: shared_id,
                        text: "third".into(),
                        ..Default::default()
                    },
                    FilterRule {
                        id: unique_id,
                        text: "unique".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ];

        let deduped = super::apply_imported_filter_tabs(tabs).unwrap();
        assert_eq!(deduped[0].filters[0].id, shared_id);
        assert_eq!(deduped[1].filters[1].id, unique_id);
        let all_ids: HashSet<_> = deduped
            .iter()
            .flat_map(|t| t.filters.iter().map(|r| r.id))
            .collect();
        assert_eq!(all_ids.len(), 4);
    }

    #[test]
    fn test_should_mark_profile_clean_rejects_concurrent_edits_or_loads() {
        use super::should_mark_profile_clean;

        assert!(should_mark_profile_clean(3, 3, 2, 2));
        assert!(!should_mark_profile_clean(4, 3, 2, 2));
        assert!(!should_mark_profile_clean(3, 3, 3, 2));
        assert!(!should_mark_profile_clean(4, 3, 3, 2));
    }

    #[test]
    fn test_filter_edit_state_pattern_error_default_remap_and_validation() {
        use super::{remap_editing_index_on_delete, validate_filter_pattern};
        use crate::types::FilterEditState;

        let default_state = FilterEditState::default();
        assert_eq!(default_state.pattern_error, None);

        // Deleting a non-edited rule preserves pattern_error
        let mut modal_other = FilterEditState {
            is_open: true,
            editing_index: Some(2),
            pattern_error: Some("Invalid regex".to_string()),
            ..Default::default()
        };
        assert!(!remap_editing_index_on_delete(&mut modal_other, 0));
        assert_eq!(modal_other.editing_index, Some(1));
        assert_eq!(modal_other.pattern_error.as_deref(), Some("Invalid regex"));

        // Deleting the currently edited rule closes modal and clears pattern_error
        assert!(remap_editing_index_on_delete(&mut modal_other, 1));
        assert!(!modal_other.is_open);
        assert_eq!(modal_other.pattern_error, None);

        // Validation error messages & acceptance
        assert!(validate_filter_pattern("", false, false).is_err());
        let unclosed = validate_filter_pattern("[unclosed", true, true).unwrap_err();
        assert!(!unclosed.is_empty());
        assert!(validate_filter_pattern("(?=(a+)+)b", true, true).is_err());
        assert!(validate_filter_pattern("(?=a{300})b", true, true).is_err());
        assert!(validate_filter_pattern(r"ERROR\[\d+\]", true, true).is_ok());
        assert!(validate_filter_pattern("ERROR", false, false).is_ok());
    }

    #[test]
    fn test_validate_filter_tab_name() {
        use super::{validate_filter_tab_name, MAX_FILTER_TAB_NAME_CHARS};

        assert!(validate_filter_tab_name("").is_err());
        assert!(validate_filter_tab_name("   \t\n  ").is_err());
        assert_eq!(
            validate_filter_tab_name("  Network Errors  "),
            Ok("Network Errors".to_string())
        );

        let exact_ascii = "a".repeat(MAX_FILTER_TAB_NAME_CHARS);
        assert_eq!(validate_filter_tab_name(&exact_ascii), Ok(exact_ascii));

        let exact_cjk = "가".repeat(MAX_FILTER_TAB_NAME_CHARS);
        assert_eq!(validate_filter_tab_name(&exact_cjk), Ok(exact_cjk));

        let too_long_ascii = "a".repeat(MAX_FILTER_TAB_NAME_CHARS + 1);
        assert!(validate_filter_tab_name(&too_long_ascii).is_err());

        let too_long_cjk = "한".repeat(MAX_FILTER_TAB_NAME_CHARS + 1);
        assert!(validate_filter_tab_name(&too_long_cjk).is_err());
    }

    #[test]
    fn test_per_path_save_coordinator_independent_paths_and_same_path_supersede() {
        use super::{normalize_save_key, save_filters_serialized_with, FilterProfileSaveRegistry};
        use std::sync::{Arc, Barrier};

        let dir = tempfile::TempDir::new().expect("create temp dir");
        let path_a = dir.path().join("a.json");
        let path_a_dot = dir.path().join(".").join("a.json");
        let path_b = dir.path().join("b.json");

        assert_eq!(normalize_save_key(&path_a), normalize_save_key(&path_a_dot));
        assert_ne!(normalize_save_key(&path_a), normalize_save_key(&path_b));

        let registry = FilterProfileSaveRegistry::default();
        let (slot_a, gen_a1) = registry.next_generation_for(&path_a);
        let (slot_b, gen_b1) = registry.next_generation_for(&path_b);
        assert_eq!(gen_a1, 1);
        assert_eq!(gen_b1, 1);
        assert!(!Arc::ptr_eq(&slot_a, &slot_b));

        // Independent paths run concurrently and BOTH succeed (neither cancels the other).
        let barrier = Arc::new(Barrier::new(2));
        let (res_a, res_b) = std::thread::scope(|s| {
            let ba = Arc::clone(&barrier);
            let pa = path_a.clone();
            let sa = Arc::clone(&slot_a);
            let h_a = s.spawn(move || {
                ba.wait();
                save_filters_serialized_with(&pa, br#"{"tab":"A"}"#, gen_a1, &sa)
            });

            let bb = Arc::clone(&barrier);
            let pb = path_b.clone();
            let sb = Arc::clone(&slot_b);
            let h_b = s.spawn(move || {
                bb.wait();
                save_filters_serialized_with(&pb, br#"{"tab":"B"}"#, gen_b1, &sb)
            });

            (h_a.join().unwrap(), h_b.join().unwrap())
        });
        assert!(res_a.unwrap());
        assert!(res_b.unwrap());
        assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"A"}"#);
        assert_eq!(std::fs::read(&path_b).unwrap(), br#"{"tab":"B"}"#);

        // Lexical alias dir/./a.json resolves to the SAME slot and supersedes stale gen on dir/a.json.
        let (slot_a_stale, gen_stale) = registry.next_generation_for(&path_a);
        let (slot_a_fresh, gen_fresh) = registry.next_generation_for(&path_a_dot);
        assert!(Arc::ptr_eq(&slot_a, &slot_a_stale));
        assert!(Arc::ptr_eq(&slot_a_stale, &slot_a_fresh));
        assert_eq!(gen_stale, 2);
        assert_eq!(gen_fresh, 3);

        let stale_ok =
            save_filters_serialized_with(&path_a, br#"{"tab":"STALE"}"#, gen_stale, &slot_a_stale)
                .unwrap();
        assert!(!stale_ok, "superseded generation on same path must abort");
        assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"A"}"#);

        let fresh_ok = save_filters_serialized_with(
            &path_a_dot,
            br#"{"tab":"FRESH"}"#,
            gen_fresh,
            &slot_a_fresh,
        )
        .unwrap();
        assert!(fresh_ok);
        assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"FRESH"}"#);
    }

    #[test]
    fn test_write_file_atomically_permissions_cleanup_and_create_new_symlink_safety() {
        use super::write_file_atomically;

        let dir = tempfile::TempDir::new().expect("create temp dir");
        let target = dir.path().join("nested").join("profile.json");

        write_file_atomically(&target, br#"{"v":1}"#).expect("atomic write v1");
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":1}"#);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode, 0o600,
                "atomic target file must have 0o600 permissions"
            );
        }

        // Overwrite existing target cleanly
        write_file_atomically(&target, br#"{"v":2}"#).expect("atomic overwrite v2");
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":2}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // No leftover .tmp files in target parent directory
        let nested_entries: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(nested_entries.is_empty(), "leftover tmp files found");

        // Error during replace (target is an existing directory) removes temp artifact
        let dir_target = dir.path().join("existing_dir");
        std::fs::create_dir(&dir_target).unwrap();
        assert!(write_file_atomically(&dir_target, b"should_fail").is_err());
        let root_tmp_entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            root_tmp_entries.is_empty(),
            "temp file must be removed on atomic write failure"
        );

        // Verify O_EXCL / create_new(true) never follows a pre-planted symlink
        #[cfg(unix)]
        {
            let secret = dir.path().join("secret_outside.txt");
            std::fs::write(&secret, b"UNTOUCHED").unwrap();
            let preplanted_tmp = dir.path().join(".colliding.tmp");
            std::os::unix::fs::symlink(&secret, &preplanted_tmp).unwrap();

            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            let open_res = opts.open(&preplanted_tmp);
            assert!(
                open_res
                    .as_ref()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists),
                "create_new(true) must reject pre-planted symlink with AlreadyExists"
            );
            assert_eq!(std::fs::read(&secret).unwrap(), b"UNTOUCHED");
        }
    }
}
