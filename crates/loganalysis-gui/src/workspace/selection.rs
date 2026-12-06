use gpui::*;
use loganalysis_core::*;

use super::LogAnalysisWorkspace;
use crate::selection::SelectionModel;
use crate::types::InputFocusTarget;

/// Maximum UTF-8 payload written to the system clipboard in a single Copy operation (16 MiB).
pub const MAX_CLIPBOARD_COPY_BYTES: usize = 16 * 1024 * 1024;

/// Maximum number of visible log lines concatenated in a single Copy operation.
pub const MAX_CLIPBOARD_COPY_LINES: usize = 100_000;

/// Reason a multi-line clipboard copy stopped before copying every selected row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyCapReason {
    Lines { limit: usize },
    Bytes { limit: usize },
}

/// Collected clipboard payload and copy summary metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectedClipboardText {
    pub text: String,
    pub copied_line_count: usize,
    pub total_selected_count: usize,
    pub cap_reason: Option<CopyCapReason>,
}

/// Outcome of collecting selected log lines for clipboard export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyCollectionOutcome {
    EmptySelection,
    SingleBlankLine,
    Collected(CollectedClipboardText),
}

/// Snapshots up to `MAX_CLIPBOARD_COPY_LINES + 1` selected backing source indices in ascending
/// visible order so background clipboard collection never retains an `Arc<FilterResult>` clone.
pub(crate) fn snapshot_selected_source_indices(
    sel: &SelectionModel,
    visible_indices: &[usize],
) -> Vec<usize> {
    let cap = sel.selected_count().min(MAX_CLIPBOARD_COPY_LINES + 1);
    let mut out = Vec::with_capacity(cap);
    for row_idx in sel.iter_selected_rows() {
        let Some(&source_idx) = visible_indices.get(row_idx) else {
            continue;
        };
        out.push(source_idx);
        if out.len() > MAX_CLIPBOARD_COPY_LINES {
            break;
        }
    }
    out
}

/// Concatenates lines for pre-snapshotted `source_indices`, stripping `\r`/`\n` and enforcing safety caps.
pub(crate) fn collect_selected_lines_from_indices(
    source_indices: &[usize],
    total_selected_count: usize,
    log_source: Option<&ActiveLogSource>,
) -> CopyCollectionOutcome {
    if source_indices.is_empty() || total_selected_count == 0 {
        return CopyCollectionOutcome::EmptySelection;
    }
    let Some(src) = log_source else {
        return CopyCollectionOutcome::EmptySelection;
    };
    if src.is_truncated_on_disk() {
        return CopyCollectionOutcome::EmptySelection;
    }

    let mut buf = String::new();
    let mut copied_line_count = 0usize;
    let mut cap_reason: Option<CopyCapReason> = None;

    for &source_idx in source_indices {
        if copied_line_count >= MAX_CLIPBOARD_COPY_LINES {
            cap_reason = Some(CopyCapReason::Lines {
                limit: MAX_CLIPBOARD_COPY_LINES,
            });
            break;
        }
        let Some(arc_line) = src.get_line_arc(source_idx) else {
            continue;
        };
        let trimmed = arc_line.trim_end_matches(['\r', '\n']);
        if copied_line_count == 0 && trimmed.len() > MAX_CLIPBOARD_COPY_BYTES {
            let cut = trimmed.floor_char_boundary(MAX_CLIPBOARD_COPY_BYTES);
            buf.push_str(&trimmed[..cut]);
            copied_line_count = 1;
            cap_reason = Some(CopyCapReason::Bytes {
                limit: MAX_CLIPBOARD_COPY_BYTES,
            });
            break;
        } else if copied_line_count > 0
            && buf.len().saturating_add(1).saturating_add(trimmed.len()) > MAX_CLIPBOARD_COPY_BYTES
        {
            cap_reason = Some(CopyCapReason::Bytes {
                limit: MAX_CLIPBOARD_COPY_BYTES,
            });
            break;
        }
        if copied_line_count > 0 {
            buf.push('\n');
        }
        buf.push_str(trimmed);
        copied_line_count += 1;
    }

    if copied_line_count == 0 {
        return CopyCollectionOutcome::EmptySelection;
    }
    if copied_line_count == 1 && buf.is_empty() {
        return CopyCollectionOutcome::SingleBlankLine;
    }
    CopyCollectionOutcome::Collected(CollectedClipboardText {
        text: buf,
        copied_line_count,
        total_selected_count,
        cap_reason,
    })
}

/// Gathers selected log lines in ascending visible order, stripping `\r`/`\n` and enforcing safety caps.
pub(crate) fn collect_selected_lines_text(
    sel: &SelectionModel,
    filter_result: Option<&FilterResult>,
    log_source: Option<&ActiveLogSource>,
) -> CopyCollectionOutcome {
    if sel.is_empty() {
        return CopyCollectionOutcome::EmptySelection;
    }
    let Some(res) = filter_result else {
        return CopyCollectionOutcome::EmptySelection;
    };
    let Some(src) = log_source else {
        return CopyCollectionOutcome::EmptySelection;
    };
    if src.is_truncated_on_disk() {
        return CopyCollectionOutcome::EmptySelection;
    }
    let source_indices = snapshot_selected_source_indices(sel, &res.visible_indices);
    collect_selected_lines_from_indices(&source_indices, sel.selected_count(), Some(src))
}

/// Formats status bar feedback after writing collected log text to the clipboard.
pub(crate) fn format_copied_status_message(collected: &CollectedClipboardText) -> String {
    match collected.cap_reason {
        None if collected.copied_line_count == 1 => "✓ Copied line to clipboard".to_string(),
        None => format!(
            "✓ Copied {} lines to clipboard",
            collected.copied_line_count
        ),
        Some(CopyCapReason::Lines { limit }) => format!(
            "✓ Copied {} of {} lines to clipboard (capped at {} lines)",
            collected.copied_line_count, collected.total_selected_count, limit
        ),
        Some(CopyCapReason::Bytes { limit }) => {
            if collected.total_selected_count <= 1 {
                format!(
                    "✓ Copied truncated line to clipboard (capped at {} MiB)",
                    limit / (1024 * 1024),
                )
            } else {
                format!(
                    "✓ Copied {} of {} lines to clipboard (capped at {} MiB)",
                    collected.copied_line_count,
                    collected.total_selected_count,
                    limit / (1024 * 1024),
                )
            }
        }
    }
}

fn try_selection_pane<'a>(
    is_secondary: bool,
    sel: &'a SelectionModel,
    filter_result: Option<&'a FilterResult>,
    log_source: Option<&'a ActiveLogSource>,
) -> Option<(
    bool,
    &'a SelectionModel,
    &'a FilterResult,
    &'a ActiveLogSource,
)> {
    if sel.is_empty() {
        return None;
    }
    let res = filter_result?;
    let src = log_source?;
    if src.is_truncated_on_disk() {
        return None;
    }
    Some((is_secondary, sel, res, src))
}

/// Resolves the active non-empty, non-truncated selection pane across Primary and Secondary split panes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_active_selection_pane<'a>(
    is_split_view: bool,
    active_pane_is_secondary: bool,
    primary_selection: &'a SelectionModel,
    primary_filter_result: Option<&'a FilterResult>,
    primary_log_source: Option<&'a ActiveLogSource>,
    secondary_selection: &'a SelectionModel,
    secondary_filter_result: Option<&'a FilterResult>,
    secondary_log_source: Option<&'a ActiveLogSource>,
) -> Option<(
    bool,
    &'a SelectionModel,
    &'a FilterResult,
    &'a ActiveLogSource,
)> {
    if is_split_view && active_pane_is_secondary {
        try_selection_pane(
            true,
            secondary_selection,
            secondary_filter_result,
            secondary_log_source,
        )
        .or_else(|| {
            try_selection_pane(
                false,
                primary_selection,
                primary_filter_result,
                primary_log_source,
            )
        })
    } else {
        try_selection_pane(
            false,
            primary_selection,
            primary_filter_result,
            primary_log_source,
        )
        .or_else(|| {
            if is_split_view {
                try_selection_pane(
                    true,
                    secondary_selection,
                    secondary_filter_result,
                    secondary_log_source,
                )
            } else {
                None
            }
        })
    }
}

/// Snapshot of the currently selected log line across either the primary or secondary split pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSelectedLine {
    pub is_secondary_pane: bool,
    pub visible_row: usize,
    pub source_idx: usize,
    /// Stable monotonic line index (`source_idx + total_trimmed`) used for scroll/cache tracking.
    pub abs_source_idx: usize,
    /// Log line text with trailing `\r` / `\n` stripped.
    pub line_text: SharedString,
    pub source_badge: Option<(u8, String)>,
    pub parsed_time: Option<String>,
    pub level_char: Option<char>,
    pub tag: Option<String>,
}

fn build_active_selected_line(
    is_secondary_pane: bool,
    sel: &SelectionModel,
    filter_result: Option<&FilterResult>,
    log_source: Option<&ActiveLogSource>,
) -> Option<ActiveSelectedLine> {
    let visible_row = sel.selected_row?;
    let res = filter_result?;
    let src = log_source?;
    if src.is_truncated_on_disk() {
        return None;
    }
    let source_idx =
        crate::selection::resolve_selected_source_idx(&res.visible_indices, Some(visible_row))?;
    let arc_line = src.get_line_arc(source_idx)?;
    let trimmed = arc_line.trim_end_matches(['\r', '\n']);
    let line_text = if trimmed.len() == arc_line.len() {
        SharedString::new(arc_line)
    } else {
        SharedString::from(trimmed.to_string())
    };
    let abs_source_idx = source_idx.saturating_add(src.total_trimmed());
    let source_badge = src
        .get_line_source_info(source_idx)
        .map(|(id, name)| (id, name.to_string()));
    let parsed = parse_column_line_auto(line_text.as_ref());
    let parsed_time = parsed.time.map(|s| s.to_string());
    let level_char = parsed.level_char;
    let tag = parsed.tag.map(|s| s.to_string());
    Some(ActiveSelectedLine {
        is_secondary_pane,
        visible_row,
        source_idx,
        abs_source_idx,
        line_text,
        source_badge,
        parsed_time,
        level_char,
        tag,
    })
}

/// Resolves the active selected log line across Primary and (when split view is active) Secondary panes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_active_selected_line_from_panes(
    is_split_view: bool,
    active_pane_is_secondary: bool,
    primary_selection: &SelectionModel,
    primary_filter_result: Option<&FilterResult>,
    primary_log_source: Option<&ActiveLogSource>,
    secondary_selection: &SelectionModel,
    secondary_filter_result: Option<&FilterResult>,
    secondary_log_source: Option<&ActiveLogSource>,
) -> Option<ActiveSelectedLine> {
    if is_split_view && active_pane_is_secondary {
        build_active_selected_line(
            true,
            secondary_selection,
            secondary_filter_result,
            secondary_log_source,
        )
        .or_else(|| {
            build_active_selected_line(
                false,
                primary_selection,
                primary_filter_result,
                primary_log_source,
            )
        })
    } else {
        build_active_selected_line(
            false,
            primary_selection,
            primary_filter_result,
            primary_log_source,
        )
        .or_else(|| {
            if is_split_view {
                build_active_selected_line(
                    true,
                    secondary_selection,
                    secondary_filter_result,
                    secondary_log_source,
                )
            } else {
                None
            }
        })
    }
}

impl LogAnalysisWorkspace {
    /// Checks whether the currently active pane's source has been truncated on disk,
    /// surfacing the recovery banner and returning `true` when the caller should abort.
    fn abort_if_active_pane_truncated(&mut self, cx: &mut Context<Self>) -> bool {
        let is_secondary =
            self.split_view.is_split_view && self.split_view.active_pane_is_secondary;
        let active_source = if is_secondary {
            self.split_view.secondary_log_source.clone()
        } else {
            self.log_source.clone()
        };
        active_source
            .is_some_and(|src| self.handle_truncated_source_if_detected(&src, is_secondary, cx))
    }

    /// Resolves the active selected line across Primary and Secondary panes.
    pub fn resolve_active_selected_line(&self) -> Option<ActiveSelectedLine> {
        resolve_active_selected_line_from_panes(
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
    }

    /// Handles a mouse row click with modifier-aware plain/toggle/range/additive-range selection.
    pub fn handle_log_row_click(
        &mut self,
        is_primary: bool,
        visible_idx: usize,
        source_idx: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if is_primary {
            self.pause_adb_auto_scroll_for_inspection();
            self.split_view.active_pane_is_secondary = false;
        } else {
            self.split_view.active_pane_is_secondary = true;
        }
        self.copy_generation = self.copy_generation.wrapping_add(1);
        self.input_focus = InputFocusTarget::None;

        let secondary = modifiers.secondary();
        let shift = modifiers.shift;

        {
            let (sel, filter_res) = if is_primary {
                (&mut self.selection, self.filter_result.as_deref())
            } else {
                (
                    &mut self.secondary_selection,
                    self.split_view.secondary_filter_result.as_deref(),
                )
            };

            if secondary && shift {
                if let Some(anchor) = sel.range_anchor_row.or(sel.selected_row) {
                    sel.add_range(anchor, visible_idx, source_idx);
                } else {
                    sel.select(visible_idx, source_idx);
                }
            } else if secondary {
                let visible = filter_res
                    .map(|r| r.visible_indices.as_slice())
                    .unwrap_or(&[]);
                sel.toggle_row(visible_idx, visible);
            } else if shift {
                if let Some(anchor) = sel.range_anchor_row.or(sel.selected_row) {
                    sel.select_range(anchor, visible_idx, source_idx);
                } else {
                    sel.select(visible_idx, source_idx);
                }
            } else {
                sel.select(visible_idx, source_idx);
            }
        }

        if self.split_view.is_split_view && self.split_view.is_scroll_synced {
            let lead_source_idx = if is_primary {
                self.selection.anchor_source_idx
            } else {
                self.secondary_selection.anchor_source_idx
            };
            if let Some(lead_src) = lead_source_idx {
                if is_primary {
                    self.sync_scroll_to_secondary(lead_src, cx);
                } else {
                    self.sync_scroll_to_primary(lead_src, cx);
                }
            }
        }

        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
    }

    /// Extends selection to `[anchor_row..=target_row]` for `Shift+Up` / `Shift+Down` keyboard navigation.
    pub fn extend_selection_range(
        &mut self,
        is_secondary: bool,
        anchor_row: usize,
        target_row: usize,
        target_source_idx: usize,
        cx: &mut Context<Self>,
    ) {
        if !is_secondary {
            self.pause_adb_auto_scroll_for_inspection();
            self.selection
                .select_range(anchor_row, target_row, target_source_idx);
            self.split_view.active_pane_is_secondary = false;
        } else {
            self.secondary_selection
                .select_range(anchor_row, target_row, target_source_idx);
            self.split_view.active_pane_is_secondary = true;
        }
        self.copy_generation = self.copy_generation.wrapping_add(1);
        self.input_focus = InputFocusTarget::None;

        if self.split_view.is_split_view && self.split_view.is_scroll_synced {
            if !is_secondary {
                self.sync_scroll_to_secondary(target_source_idx, cx);
            } else {
                self.sync_scroll_to_primary(target_source_idx, cx);
            }
        }

        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
    }

    /// Selects all visible log lines in the active pane (`Ctrl+A` / `Cmd+A`) without scrolling.
    pub fn select_all_log_lines(&mut self, cx: &mut Context<Self>) {
        let is_sec = self.split_view.is_split_view && self.split_view.active_pane_is_secondary;
        let has_rows = if is_sec {
            let Some(res) = self.split_view.secondary_filter_result.as_deref() else {
                return;
            };
            let has_rows = !res.visible_indices.is_empty();
            self.secondary_selection.select_all(&res.visible_indices);
            has_rows
        } else {
            let Some(res) = self.filter_result.as_deref() else {
                return;
            };
            let has_rows = !res.visible_indices.is_empty();
            self.selection.select_all(&res.visible_indices);
            has_rows
        };

        self.copy_generation = self.copy_generation.wrapping_add(1);
        if !is_sec && has_rows {
            self.pause_adb_auto_scroll_for_inspection();
        }
        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
        cx.notify();
    }

    /// Selects a log row and updates status line attribution
    pub fn select_log_row(
        &mut self,
        visible_idx: usize,
        source_idx: usize,
        cx: &mut Context<Self>,
    ) {
        self.pause_adb_auto_scroll_for_inspection();
        self.copy_generation = self.copy_generation.wrapping_add(1);
        self.selection.select(visible_idx, source_idx);
        self.split_view.active_pane_is_secondary = false;
        self.input_focus = InputFocusTarget::None;
        if self.split_view.is_split_view && self.split_view.is_scroll_synced {
            self.sync_scroll_to_secondary(source_idx, cx);
        }
        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
    }

    /// Selects a log row in the secondary pane and syncs primary pane if lockstep is enabled
    pub fn select_secondary_log_row(
        &mut self,
        visible_idx: usize,
        source_idx: usize,
        cx: &mut Context<Self>,
    ) {
        self.copy_generation = self.copy_generation.wrapping_add(1);
        self.secondary_selection.select(visible_idx, source_idx);
        self.split_view.active_pane_is_secondary = true;
        self.input_focus = InputFocusTarget::None;
        if self.split_view.is_split_view && self.split_view.is_scroll_synced {
            self.sync_scroll_to_primary(source_idx, cx);
        }
        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
    }

    /// Applies a completed clipboard collection outcome and schedules a generation-guarded status refresh.
    fn finish_copy_outcome(
        &mut self,
        outcome: CopyCollectionOutcome,
        copy_gen: u64,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            CopyCollectionOutcome::EmptySelection => {
                self.status_text = "No log line selected to copy".into();
                cx.notify();
            }
            CopyCollectionOutcome::SingleBlankLine => {}
            CopyCollectionOutcome::Collected(collected) => {
                let status = format_copied_status_message(&collected);
                cx.write_to_clipboard(ClipboardItem::new_string(collected.text));
                self.status_text = status.into();
                cx.notify();

                cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                    let bg_executor = cx.background_executor().clone();
                    let mut async_cx = cx.clone();
                    async move {
                        bg_executor.timer(std::time::Duration::from_secs(2)).await;
                        let _ = this.update(&mut async_cx, |workspace, cx| {
                            if workspace.copy_generation == copy_gen {
                                workspace.refresh_status_line(cx);
                            }
                        });
                    }
                })
                .detach();
            }
        }
    }

    /// Copies only the active inspected lead line (used by the Line Detail inspector Copy button).
    pub fn copy_active_single_line(&mut self, cx: &mut Context<Self>) {
        if self.abort_if_active_pane_truncated(cx) {
            return;
        }
        let Some(active) = self.resolve_active_selected_line() else {
            self.status_text = "No log line selected to copy".into();
            cx.notify();
            return;
        };

        let copy_gen = {
            self.copy_generation = self.copy_generation.wrapping_add(1);
            self.copy_generation
        };
        let raw = active.line_text.as_ref();
        let outcome = if raw.is_empty() {
            CopyCollectionOutcome::SingleBlankLine
        } else if raw.len() > MAX_CLIPBOARD_COPY_BYTES {
            let cut = raw.floor_char_boundary(MAX_CLIPBOARD_COPY_BYTES);
            CopyCollectionOutcome::Collected(CollectedClipboardText {
                text: raw[..cut].to_string(),
                copied_line_count: 1,
                total_selected_count: 1,
                cap_reason: Some(CopyCapReason::Bytes {
                    limit: MAX_CLIPBOARD_COPY_BYTES,
                }),
            })
        } else {
            CopyCollectionOutcome::Collected(CollectedClipboardText {
                text: raw.to_string(),
                copied_line_count: 1,
                total_selected_count: 1,
                cap_reason: None,
            })
        };
        self.finish_copy_outcome(outcome, copy_gen, cx);
    }

    /// Copies selected log row(s) to clipboard (Ctrl+C / Cmd+C)
    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if self.abort_if_active_pane_truncated(cx) {
            return;
        }
        let Some((copied_is_secondary, sel, res, src)) = resolve_active_selection_pane(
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
        ) else {
            self.status_text = "No log line selected to copy".into();
            cx.notify();
            return;
        };

        let selected_total = sel.selected_count();
        if selected_total <= 1 {
            let outcome = collect_selected_lines_text(sel, Some(res), Some(src));
            let copy_gen = {
                self.copy_generation = self.copy_generation.wrapping_add(1);
                self.copy_generation
            };
            self.finish_copy_outcome(outcome, copy_gen, cx);
            return;
        }

        let source_indices = snapshot_selected_source_indices(sel, &res.visible_indices);
        let src_snapshot = if copied_is_secondary {
            self.split_view.secondary_log_source.clone()
        } else {
            self.log_source.clone()
        };

        let copy_gen = {
            self.copy_generation = self.copy_generation.wrapping_add(1);
            self.copy_generation
        };
        if selected_total > 10_000 {
            self.status_text = format!("Copying {} lines...", selected_total).into();
            cx.notify();
        }

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            async move {
                let src_for_bg = src_snapshot.clone();
                let outcome = bg_executor
                    .spawn(async move {
                        collect_selected_lines_from_indices(
                            &source_indices,
                            selected_total,
                            src_for_bg.as_deref(),
                        )
                    })
                    .await;
                let _ = this.update(&mut async_cx, |workspace, cx| {
                    if workspace.copy_generation != copy_gen {
                        return;
                    }
                    if let Some(src_ref) = src_snapshot.as_deref() {
                        if workspace.handle_truncated_source_if_detected(
                            src_ref,
                            copied_is_secondary,
                            cx,
                        ) {
                            return;
                        }
                    }
                    workspace.finish_copy_outcome(outcome, copy_gen, cx);
                });
            }
        })
        .detach();
    }

    /// Adds current selected line as an Include or Exclude filter
    pub fn add_quick_filter_from_selection(&mut self, exclude: bool, cx: &mut Context<Self>) {
        self.clear_filter_drag_state_fields();
        if self.abort_if_active_pane_truncated(cx) {
            return;
        }
        let Some(active) = self.resolve_active_selected_line() else {
            self.status_text = "Select a log line first".into();
            cx.notify();
            return;
        };

        let line_trimmed = active.line_text.as_ref().trim();
        if line_trimmed.is_empty() {
            return;
        }

        // Take up to 60 characters for quick filter pattern
        let pattern: String = line_trimmed.chars().take(60).collect();
        let rule = FilterRule {
            text: pattern.clone(),
            exclude,
            regex: false,
            case_sensitive: false,
            bg_color: if exclude {
                "None".to_string()
            } else {
                "Green".to_string()
            },
            text_color: if exclude {
                "None".to_string()
            } else {
                "Black".to_string()
            },
            active: true,
            ..Default::default()
        };

        self.add_filter_rule(rule, cx);
        self.status_text = format!(
            "Added quick {} filter: '{}'",
            if exclude { "exclude" } else { "include" },
            pattern
        )
        .into();
        cx.notify();
    }

    /// Computes the delta time (Δt) between the selected visible row and its nearest preceding timestamped line
    /// for whichever pane currently owns the active selection.
    pub fn get_selected_delta_time(&self) -> Option<(String, loganalysis_core::LatencyLevel, i64)> {
        let active = self.resolve_active_selected_line()?;
        if active.is_secondary_pane {
            compute_delta_time_for_pane(
                &self.secondary_selection,
                self.split_view.secondary_filter_result.as_deref(),
                (!self.secondary_source_truncated)
                    .then_some(self.split_view.secondary_log_source.as_deref())
                    .flatten(),
            )
        } else {
            compute_delta_time_for_pane(
                &self.selection,
                self.filter_result.as_deref(),
                (!self.primary_source_truncated)
                    .then_some(self.log_source.as_deref())
                    .flatten(),
            )
        }
    }

    /// Clears the active log row selection and refreshes status line
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.copy_generation = self.copy_generation.wrapping_add(1);
        self.selection.clear();
        self.secondary_selection.clear();
        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
        cx.notify();
    }
}

/// Computes the delta time (Δt) between the selected visible row in `sel` and its nearest
/// preceding timestamped line within `(filter_res, source)`.
pub(crate) fn compute_delta_time_for_pane(
    sel: &SelectionModel,
    filter_res: Option<&FilterResult>,
    source: Option<&ActiveLogSource>,
) -> Option<(String, loganalysis_core::LatencyLevel, i64)> {
    let selected_row = sel.selected_row?;
    let filter_res = filter_res?;
    let source = source?;
    if source.is_truncated_on_disk() {
        return None;
    }

    let curr_src_idx = *filter_res.visible_indices.get(selected_row)?;
    let is_merged = matches!(source, loganalysis_core::ActiveLogSource::Merged(_));

    let diff = if is_merged {
        let t_curr_us = source.get_timestamp_micros(curr_src_idx)?;
        let mut found_diff = None;
        for back_step in 1..=10 {
            if selected_row < back_step {
                break;
            }
            let prev_src_idx = *filter_res.visible_indices.get(selected_row - back_step)?;
            if let Some(t_prev_us) = source.get_timestamp_micros(prev_src_idx) {
                found_diff = Some(t_curr_us.saturating_sub(t_prev_us));
                break;
            }
        }
        found_diff?
    } else {
        let t_curr = source
            .get_raw_line(curr_src_idx)
            .and_then(loganalysis_core::extract_timestamp_with_kind)?;
        let mut found_diff = None;
        for back_step in 1..=10 {
            if selected_row < back_step {
                break;
            }
            let prev_src_idx = *filter_res.visible_indices.get(selected_row - back_step)?;
            if let Some(t_prev) = source
                .get_raw_line(prev_src_idx)
                .and_then(loganalysis_core::extract_timestamp_with_kind)
            {
                found_diff = Some(loganalysis_core::compute_delta_micros_typed(t_prev, t_curr));
                break;
            }
        }
        found_diff?
    };

    let formatted = loganalysis_core::format_delta_micros(diff);
    let latency = loganalysis_core::LatencyLevel::from_micros(diff);
    Some((formatted, latency, diff))
}

#[cfg(test)]
mod tests {
    use super::resolve_active_selected_line_from_panes;
    use crate::selection::SelectionModel;
    use loganalysis_core::{ActiveLogSource, FilterResult, StreamLogBuffer};

    #[test]
    fn test_resolve_active_selected_line_split_panes_and_bounds() {
        let mut primary_stream = StreamLogBuffer::new(100, 10);
        primary_stream.append_chunk(vec![
            "11-06 18:00:00.000 100 100 I TagA: primary line zero\r\n".to_string(),
            "11-06 18:00:01.000 100 100 E TagA: primary line one\n".to_string(),
        ]);
        let primary_src = ActiveLogSource::Stream(primary_stream);
        let primary_res = FilterResult {
            visible_indices: vec![0, 1],
            ..Default::default()
        };

        let mut secondary_stream = StreamLogBuffer::new(100, 10);
        secondary_stream.append_chunk(vec![
            "11-06 18:00:02.000 200 200 W TagB: secondary line zero\n".to_string(),
        ]);
        let secondary_src = ActiveLogSource::Stream(secondary_stream);
        let secondary_res = FilterResult {
            visible_indices: vec![0],
            ..Default::default()
        };

        let mut primary_sel = SelectionModel::new();
        let mut secondary_sel = SelectionModel::new();
        secondary_sel.select(0, 0);

        // 1. When split view is OFF, stale secondary_selection must be ignored
        assert!(resolve_active_selected_line_from_panes(
            false,
            true,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .is_none());

        // 2. When split view is ON and primary has no selection, falls back to secondary
        let fallback_sec = resolve_active_selected_line_from_panes(
            true,
            false,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .expect("should fall back to secondary when split view is active");
        assert!(fallback_sec.is_secondary_pane);
        assert_eq!(
            fallback_sec.line_text.as_ref(),
            "11-06 18:00:02.000 200 200 W TagB: secondary line zero"
        );
        assert_eq!(fallback_sec.tag.as_deref(), Some("TagB"));

        // 3. When both have selection, active_pane_is_secondary selects Secondary vs Primary
        primary_sel.select(1, 1);
        let active_sec = resolve_active_selected_line_from_panes(
            true,
            true,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .unwrap();
        assert!(active_sec.is_secondary_pane);
        assert_eq!(active_sec.source_idx, 0);

        let active_pri = resolve_active_selected_line_from_panes(
            true,
            false,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .unwrap();
        assert!(!active_pri.is_secondary_pane);
        assert_eq!(active_pri.source_idx, 1);

        // 4. Out-of-bounds selection returns None when single-pane, and falls back cleanly in split view
        primary_sel.select(99, 99);
        let oob = resolve_active_selected_line_from_panes(
            false,
            false,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        );
        assert!(oob.is_none());

        let oob_primary_fallback = resolve_active_selected_line_from_panes(
            true,
            false,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .expect("OOB primary should fall back to valid secondary in split view");
        assert!(oob_primary_fallback.is_secondary_pane);
        assert_eq!(oob_primary_fallback.source_idx, 0);

        primary_sel.select(0, 0);
        secondary_sel.select(99, 99);
        let oob_secondary_fallback = resolve_active_selected_line_from_panes(
            true,
            true,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .expect("OOB secondary should fall back to valid primary in split view");
        assert!(!oob_secondary_fallback.is_secondary_pane);
        assert_eq!(oob_secondary_fallback.source_idx, 0);

        // When split view is OFF, even with active_pane_is_secondary == true and valid secondary, primary wins
        secondary_sel.select(0, 0);
        let single_pane_ignores_secondary = resolve_active_selected_line_from_panes(
            false,
            true,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .unwrap();
        assert!(!single_pane_ignores_secondary.is_secondary_pane);
        assert_eq!(single_pane_ignores_secondary.source_idx, 0);

        // 5. Trailing \r\n stripped on primary line 0 & abs_source_idx tracks total_trimmed
        let trimmed_pri = resolve_active_selected_line_from_panes(
            false,
            false,
            &primary_sel,
            Some(&primary_res),
            Some(&primary_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .unwrap();
        assert!(!trimmed_pri.line_text.ends_with('\n'));
        assert!(!trimmed_pri.line_text.ends_with('\r'));
        assert_eq!(trimmed_pri.abs_source_idx, 0);

        let mut trimmed_stream = StreamLogBuffer::new(2, 2);
        trimmed_stream.append_chunk(vec![
            "11-06 18:00:00.000 100 100 I TagA: dropped_0\n".to_string(),
            "11-06 18:00:01.000 100 100 I TagA: dropped_1\n".to_string(),
            "11-06 18:00:02.000 100 100 I TagA: surviving_2\n".to_string(),
            "11-06 18:00:03.000 100 100 I TagA: surviving_3\n".to_string(),
        ]);
        assert_eq!(trimmed_stream.trim_if_needed(), Some(2));
        let trimmed_src = ActiveLogSource::Stream(trimmed_stream);
        let trimmed_res = FilterResult {
            visible_indices: vec![0, 1],
            ..Default::default()
        };
        primary_sel.select(0, 0);
        let post_trim = resolve_active_selected_line_from_panes(
            false,
            false,
            &primary_sel,
            Some(&trimmed_res),
            Some(&trimmed_src),
            &secondary_sel,
            Some(&secondary_res),
            Some(&secondary_src),
        )
        .unwrap();
        assert_eq!(post_trim.source_idx, 0);
        assert_eq!(post_trim.abs_source_idx, 2);
        assert!(post_trim.line_text.as_ref().contains("surviving_2"));
    }

    #[test]
    fn test_compute_delta_time_for_pane_secondary_vs_primary() {
        use super::compute_delta_time_for_pane;

        let mut pane_a_stream = StreamLogBuffer::new(100, 10);
        pane_a_stream.append_chunk(vec![
            "11-06 18:00:00.000 100 100 I TagA: zero\n".to_string(),
            "11-06 18:00:00.100 100 100 I TagA: hundred_ms\n".to_string(),
        ]);
        let pane_a_src = ActiveLogSource::Stream(pane_a_stream);
        let pane_a_res = FilterResult {
            visible_indices: vec![0, 1],
            ..Default::default()
        };
        let mut pane_a_sel = SelectionModel::new();
        pane_a_sel.select(1, 1);

        let mut pane_b_stream = StreamLogBuffer::new(100, 10);
        pane_b_stream.append_chunk(vec![
            "11-06 18:00:00.000 200 200 I TagB: zero\n".to_string(),
            "11-06 18:00:02.500 200 200 I TagB: two_half_s\n".to_string(),
        ]);
        let pane_b_src = ActiveLogSource::Stream(pane_b_stream);
        let pane_b_res = FilterResult {
            visible_indices: vec![0, 1],
            ..Default::default()
        };
        let mut pane_b_sel = SelectionModel::new();
        pane_b_sel.select(1, 1);

        let (_, _, diff_a) =
            compute_delta_time_for_pane(&pane_a_sel, Some(&pane_a_res), Some(&pane_a_src))
                .expect("Pane A delta time");
        assert_eq!(diff_a, 100_000);

        let (_, _, diff_b) =
            compute_delta_time_for_pane(&pane_b_sel, Some(&pane_b_res), Some(&pane_b_src))
                .expect("Pane B delta time");
        assert_eq!(diff_b, 2_500_000);

        let empty_sel = SelectionModel::new();
        assert!(
            compute_delta_time_for_pane(&empty_sel, Some(&pane_b_res), Some(&pane_b_src)).is_none()
        );
    }

    fn write_multipage_mmap_log(
        tag: &str,
        line_count: usize,
        offset_ms: usize,
    ) -> tempfile::NamedTempFile {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new().expect("create temp log");
        let mut total_bytes = 0usize;
        for i in 0..line_count {
            let total_ms = i * 100 + offset_ms;
            let mins = (total_ms / 60_000) % 60;
            let secs = (total_ms / 1_000) % 60;
            let ms = total_ms % 1_000;
            let line = format!(
                "11-06 18:{mins:02}:{secs:02}.{ms:03} 1000 1000 I {tag}: multi-page payload line {i:04}\n"
            );
            total_bytes += line.len();
            tmp.write_all(line.as_bytes()).expect("write logcat line");
        }
        tmp.flush().expect("flush temp log");
        assert!(
            total_bytes > 16 * 1024,
            "fixture for {tag} must exceed 16 KiB (>4 OS pages), got {total_bytes} bytes"
        );
        tmp
    }

    #[test]
    fn test_resolve_active_selected_line_mmap_truncation_guards() {
        use loganalysis_core::{FileLogBuffer, LogSource, MergedLogBuffer};
        use std::sync::Arc;

        let pri_file = write_multipage_mmap_log("TagPri", 500, 0);
        let sec_file = write_multipage_mmap_log("TagSec", 500, 0);

        let pri_src = ActiveLogSource::File(
            FileLogBuffer::open_mmap(pri_file.path()).expect("open_mmap pri"),
        );
        let sec_src = ActiveLogSource::File(
            FileLogBuffer::open_mmap(sec_file.path()).expect("open_mmap sec"),
        );

        let pri_res = FilterResult {
            visible_indices: (0..pri_src.line_count()).collect(),
            ..Default::default()
        };
        let sec_res = FilterResult {
            visible_indices: (0..sec_src.line_count()).collect(),
            ..Default::default()
        };

        let mut pri_sel = SelectionModel::new();
        pri_sel.select(400, 400);
        let mut sec_sel = SelectionModel::new();
        sec_sel.select(400, 400);

        // Pre-truncation baseline across later mmap pages
        let baseline_pri = resolve_active_selected_line_from_panes(
            true,
            false,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .expect("healthy primary selection");
        assert!(!baseline_pri.is_secondary_pane);
        assert_eq!(baseline_pri.source_idx, 400);
        assert_eq!(baseline_pri.tag.as_deref(), Some("TagPri"));

        let baseline_sec = resolve_active_selected_line_from_panes(
            true,
            true,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .expect("healthy secondary selection");
        assert!(baseline_sec.is_secondary_pane);
        assert_eq!(baseline_sec.source_idx, 400);
        assert_eq!(baseline_sec.tag.as_deref(), Some("TagSec"));

        // On Unix, external file truncation succeeds while mmap is active.
        // (Windows blocks shrinking a file with an open mapped view via ERROR_USER_MAPPED_FILE.)
        #[cfg(unix)]
        {
            // Truncate primary mmap file externally
            pri_file.as_file().set_len(0).expect("truncate pri");
            pri_file.as_file().sync_all().expect("sync pri");
            assert!(pri_src.is_truncated_on_disk());
            assert!(!sec_src.is_truncated_on_disk());

            // Single-pane truncated primary -> None (no SIGBUS)
            assert!(resolve_active_selected_line_from_panes(
                false,
                false,
                &pri_sel,
                Some(&pri_res),
                Some(&pri_src),
                &sec_sel,
                Some(&sec_res),
                Some(&sec_src),
            )
            .is_none());

            // Split-view with primary active & truncated, secondary healthy -> safe fallback to secondary
            let fallback_to_sec = resolve_active_selected_line_from_panes(
                true,
                false,
                &pri_sel,
                Some(&pri_res),
                Some(&pri_src),
                &sec_sel,
                Some(&sec_res),
                Some(&sec_src),
            )
            .expect("split view falls back to healthy secondary");
            assert!(fallback_to_sec.is_secondary_pane);
            assert_eq!(fallback_to_sec.tag.as_deref(), Some("TagSec"));

            // Truncate secondary mmap file externally as well -> both truncated -> None
            sec_file.as_file().set_len(0).expect("truncate sec");
            sec_file.as_file().sync_all().expect("sync sec");
            assert!(sec_src.is_truncated_on_disk());

            assert!(resolve_active_selected_line_from_panes(
                true,
                true,
                &pri_sel,
                Some(&pri_res),
                Some(&pri_src),
                &sec_sel,
                Some(&sec_res),
                Some(&sec_src),
            )
            .is_none());
            assert!(resolve_active_selected_line_from_panes(
                true,
                false,
                &pri_sel,
                Some(&pri_res),
                Some(&pri_src),
                &sec_sel,
                Some(&sec_res),
                Some(&sec_src),
            )
            .is_none());
        }

        // Truncated MergedLogBuffer backed by multi-page mmap files
        let merged_a = write_multipage_mmap_log("MergeA", 500, 0);
        let merged_b = write_multipage_mmap_log("MergeB", 500, 50);
        let buf_a =
            Arc::new(FileLogBuffer::open_mmap(merged_a.path()).expect("open_mmap merged_a"));
        let buf_b =
            Arc::new(FileLogBuffer::open_mmap(merged_b.path()).expect("open_mmap merged_b"));
        let merged_buf =
            MergedLogBuffer::from_sources(vec![buf_a, buf_b], vec!["a.log".into(), "b.log".into()])
                .expect("from_sources");
        let merged_src = ActiveLogSource::Merged(merged_buf);
        let merged_res = FilterResult {
            visible_indices: (0..merged_src.line_count()).collect(),
            ..Default::default()
        };
        let mut merged_sel = SelectionModel::new();
        merged_sel.select(800, 800);

        let merged_ok = resolve_active_selected_line_from_panes(
            false,
            false,
            &merged_sel,
            Some(&merged_res),
            Some(&merged_src),
            &SelectionModel::new(),
            None,
            None,
        )
        .expect("healthy merged selection");
        assert_eq!(merged_ok.source_idx, 800);

        #[cfg(unix)]
        {
            merged_b.as_file().set_len(0).expect("truncate merged_b");
            merged_b.as_file().sync_all().expect("sync merged_b");
            assert!(merged_src.is_truncated_on_disk());
            assert!(resolve_active_selected_line_from_panes(
                false,
                false,
                &merged_sel,
                Some(&merged_res),
                Some(&merged_src),
                &SelectionModel::new(),
                None,
                None,
            )
            .is_none());
        }
    }

    #[test]
    fn test_compute_delta_time_for_pane_mmap_truncation_guards() {
        use super::compute_delta_time_for_pane;
        use loganalysis_core::{FileLogBuffer, LogSource, MergedLogBuffer};
        use std::sync::Arc;

        // 1. Single File mmap source
        let file_tmp = write_multipage_mmap_log("DeltaFile", 500, 0);
        let file_src = ActiveLogSource::File(
            FileLogBuffer::open_mmap(file_tmp.path()).expect("open_mmap file"),
        );
        let file_res = FilterResult {
            visible_indices: (0..file_src.line_count()).collect(),
            ..Default::default()
        };
        let mut file_sel = SelectionModel::new();
        file_sel.select(400, 400);

        let (_, _, diff_file) =
            compute_delta_time_for_pane(&file_sel, Some(&file_res), Some(&file_src))
                .expect("healthy mmap file delta time");
        assert_eq!(diff_file, 100_000);

        #[cfg(unix)]
        {
            file_tmp.as_file().set_len(0).expect("truncate file_tmp");
            file_tmp.as_file().sync_all().expect("sync file_tmp");
            assert!(file_src.is_truncated_on_disk());
            assert!(
                compute_delta_time_for_pane(&file_sel, Some(&file_res), Some(&file_src)).is_none()
            );
        }

        // 2. Merged mmap source
        let merged_a = write_multipage_mmap_log("DeltaMergeA", 500, 0);
        let merged_b = write_multipage_mmap_log("DeltaMergeB", 500, 50);
        let buf_a = Arc::new(FileLogBuffer::open_mmap(merged_a.path()).expect("open_mmap a"));
        let buf_b = Arc::new(FileLogBuffer::open_mmap(merged_b.path()).expect("open_mmap b"));
        let merged_buf =
            MergedLogBuffer::from_sources(vec![buf_a, buf_b], vec!["a.log".into(), "b.log".into()])
                .expect("from_sources");
        let merged_src = ActiveLogSource::Merged(merged_buf);
        let merged_res = FilterResult {
            visible_indices: (0..merged_src.line_count()).collect(),
            ..Default::default()
        };
        let mut merged_sel = SelectionModel::new();
        merged_sel.select(800, 800);

        let (_, _, diff_merged) =
            compute_delta_time_for_pane(&merged_sel, Some(&merged_res), Some(&merged_src))
                .expect("healthy merged mmap delta time");
        assert_eq!(diff_merged, 50_000);

        #[cfg(unix)]
        {
            merged_a.as_file().set_len(0).expect("truncate merged_a");
            merged_a.as_file().sync_all().expect("sync merged_a");
            assert!(merged_src.is_truncated_on_disk());
            assert!(
                compute_delta_time_for_pane(&merged_sel, Some(&merged_res), Some(&merged_src))
                    .is_none()
            );
        }
    }

    #[test]
    fn test_collect_selected_lines_text_order_crlf_and_blank_lines() {
        use super::{
            collect_selected_lines_text, format_copied_status_message, CopyCollectionOutcome,
        };

        let mut stream = StreamLogBuffer::new(100, 10);
        stream.append_chunk(vec![
            "line0\r\n".to_string(),
            "line1\n".to_string(),
            "\r\n".to_string(),
            "line3\n".to_string(),
        ]);
        let src = ActiveLogSource::Stream(stream);
        let res = FilterResult {
            visible_indices: vec![0, 1, 2, 3],
            ..Default::default()
        };

        // Select out of order: 3, 0, 2 -> emitted in ascending order 0, 2, 3 with blank line preserved
        let mut sel = SelectionModel::new();
        sel.toggle_row(3, &res.visible_indices);
        sel.toggle_row(0, &res.visible_indices);
        sel.toggle_row(2, &res.visible_indices);

        let outcome = collect_selected_lines_text(&sel, Some(&res), Some(&src));
        match outcome {
            CopyCollectionOutcome::Collected(collected) => {
                assert_eq!(collected.text, "line0\n\nline3");
                assert_eq!(collected.copied_line_count, 3);
                assert_eq!(collected.total_selected_count, 3);
                assert_eq!(collected.cap_reason, None);
                assert_eq!(
                    format_copied_status_message(&collected),
                    "✓ Copied 3 lines to clipboard"
                );
            }
            other => panic!("Expected Collected, got {other:?}"),
        }

        // Single blank line selected -> SingleBlankLine
        let mut blank_sel = SelectionModel::new();
        blank_sel.select(2, 2);
        assert_eq!(
            collect_selected_lines_text(&blank_sel, Some(&res), Some(&src)),
            CopyCollectionOutcome::SingleBlankLine
        );

        // Single non-blank line -> Collected with singular status feedback
        let mut single_sel = SelectionModel::new();
        single_sel.select(0, 0);
        match collect_selected_lines_text(&single_sel, Some(&res), Some(&src)) {
            CopyCollectionOutcome::Collected(collected) => {
                assert_eq!(collected.text, "line0");
                assert_eq!(collected.copied_line_count, 1);
                assert_eq!(collected.total_selected_count, 1);
                assert_eq!(collected.cap_reason, None);
                assert_eq!(
                    format_copied_status_message(&collected),
                    "✓ Copied line to clipboard"
                );
            }
            other => panic!("Expected Collected, got {other:?}"),
        }

        // Empty selection -> EmptySelection
        let empty_sel = SelectionModel::new();
        assert_eq!(
            collect_selected_lines_text(&empty_sel, Some(&res), Some(&src)),
            CopyCollectionOutcome::EmptySelection
        );
    }

    #[test]
    fn test_collect_selected_lines_text_truncation_guard() {
        use super::{collect_selected_lines_text, CopyCollectionOutcome};
        use loganalysis_core::{FileLogBuffer, LogSource};

        let tmp = write_multipage_mmap_log("CopyTrunc", 500, 0);
        let src = ActiveLogSource::File(FileLogBuffer::open_mmap(tmp.path()).expect("open_mmap"));
        let res = FilterResult {
            visible_indices: (0..src.line_count()).collect(),
            ..Default::default()
        };
        let mut sel = SelectionModel::new();
        sel.select_range(10, 20, 20);

        match collect_selected_lines_text(&sel, Some(&res), Some(&src)) {
            CopyCollectionOutcome::Collected(collected) => {
                assert_eq!(collected.copied_line_count, 11);
                assert_eq!(collected.total_selected_count, 11);
                assert_eq!(collected.cap_reason, None);
            }
            other => panic!("Expected healthy Collected before truncation, got {other:?}"),
        }

        #[cfg(unix)]
        {
            tmp.as_file().set_len(0).expect("truncate tmp");
            tmp.as_file().sync_all().expect("sync tmp");
            assert!(src.is_truncated_on_disk());
            assert_eq!(
                collect_selected_lines_text(&sel, Some(&res), Some(&src)),
                CopyCollectionOutcome::EmptySelection
            );
        }
    }

    #[test]
    fn test_collect_selected_lines_text_caps() {
        use super::{
            collect_selected_lines_text, format_copied_status_message, CopyCapReason,
            CopyCollectionOutcome, MAX_CLIPBOARD_COPY_BYTES, MAX_CLIPBOARD_COPY_LINES,
        };

        // 1. Line cap: 150,000 selected lines -> capped at 100,000 lines
        let mut stream = StreamLogBuffer::new(200_000, 1000);
        stream.append_chunk(vec!["x\n".to_string()]);
        let src = ActiveLogSource::Stream(stream);
        let res = FilterResult {
            visible_indices: vec![0; 150_000],
            ..Default::default()
        };
        let mut sel = SelectionModel::new();
        sel.select_all(&res.visible_indices);
        assert_eq!(sel.selected_count(), 150_000);

        match collect_selected_lines_text(&sel, Some(&res), Some(&src)) {
            CopyCollectionOutcome::Collected(collected) => {
                assert_eq!(collected.copied_line_count, MAX_CLIPBOARD_COPY_LINES);
                assert_eq!(collected.total_selected_count, 150_000);
                assert_eq!(
                    collected.cap_reason,
                    Some(CopyCapReason::Lines {
                        limit: MAX_CLIPBOARD_COPY_LINES
                    })
                );
                assert_eq!(
                    format_copied_status_message(&collected),
                    "✓ Copied 100000 of 150000 lines to clipboard (capped at 100000 lines)"
                );
            }
            other => panic!("Expected Collected with line cap, got {other:?}"),
        }

        // 2. Byte cap with multiple lines (stops after 1 line when 2nd exceeds 16 MiB)
        let big_line = "a".repeat(10 * 1024 * 1024);
        let mut big_stream = StreamLogBuffer::new(10, 2);
        big_stream.append_chunk(vec![big_line.clone(), big_line]);
        let big_src = ActiveLogSource::Stream(big_stream);
        let big_res = FilterResult {
            visible_indices: vec![0, 1],
            ..Default::default()
        };
        let mut big_sel = SelectionModel::new();
        big_sel.select_range(0, 1, 1);

        match collect_selected_lines_text(&big_sel, Some(&big_res), Some(&big_src)) {
            CopyCollectionOutcome::Collected(collected) => {
                assert!(collected.text.len() <= MAX_CLIPBOARD_COPY_BYTES);
                assert_eq!(collected.copied_line_count, 1);
                assert_eq!(collected.total_selected_count, 2);
                assert_eq!(
                    collected.cap_reason,
                    Some(CopyCapReason::Bytes {
                        limit: MAX_CLIPBOARD_COPY_BYTES
                    })
                );
                assert_eq!(
                    format_copied_status_message(&collected),
                    "✓ Copied 1 of 2 lines to clipboard (capped at 16 MiB)"
                );
            }
            other => panic!("Expected Collected with byte cap, got {other:?}"),
        }

        // 2b. Byte cap with multiple lines (3 x 6 MiB stops after 2 lines <= 16 MiB)
        let mid_line = "b".repeat(6 * 1024 * 1024);
        let mut mid_stream = StreamLogBuffer::new(10, 3);
        mid_stream.append_chunk(vec![mid_line.clone(), mid_line.clone(), mid_line]);
        let mid_src = ActiveLogSource::Stream(mid_stream);
        let mid_res = FilterResult {
            visible_indices: vec![0, 1, 2],
            ..Default::default()
        };
        let mut mid_sel = SelectionModel::new();
        mid_sel.select_range(0, 2, 2);

        match collect_selected_lines_text(&mid_sel, Some(&mid_res), Some(&mid_src)) {
            CopyCollectionOutcome::Collected(collected) => {
                assert!(collected.text.len() <= MAX_CLIPBOARD_COPY_BYTES);
                assert_eq!(collected.copied_line_count, 2);
                assert_eq!(collected.total_selected_count, 3);
                assert_eq!(
                    collected.cap_reason,
                    Some(CopyCapReason::Bytes {
                        limit: MAX_CLIPBOARD_COPY_BYTES
                    })
                );
                assert_eq!(
                    format_copied_status_message(&collected),
                    "✓ Copied 2 of 3 lines to clipboard (capped at 16 MiB)"
                );
            }
            other => panic!("Expected Collected with multi-line byte cap, got {other:?}"),
        }

        // 3. Single line > 16 MiB with multi-byte UTF-8 boundary
        let mut utf8_stream = StreamLogBuffer::new(10, 2);
        // Repeat 3-byte char '한' such that 16 MiB falls inside a multi-byte character
        let repeat_count = MAX_CLIPBOARD_COPY_BYTES / 3 + 10;
        let single_huge = "a".to_string() + &"한".repeat(repeat_count);
        utf8_stream.append_chunk(vec![single_huge]);
        let utf8_src = ActiveLogSource::Stream(utf8_stream);
        let utf8_res = FilterResult {
            visible_indices: vec![0],
            ..Default::default()
        };
        let mut single_sel = SelectionModel::new();
        single_sel.select(0, 0);

        match collect_selected_lines_text(&single_sel, Some(&utf8_res), Some(&utf8_src)) {
            CopyCollectionOutcome::Collected(collected) => {
                assert!(collected.text.len() <= MAX_CLIPBOARD_COPY_BYTES);
                assert!(std::str::from_utf8(collected.text.as_bytes()).is_ok());
                assert_eq!(collected.copied_line_count, 1);
                assert_eq!(collected.total_selected_count, 1);
                assert_eq!(
                    collected.cap_reason,
                    Some(CopyCapReason::Bytes {
                        limit: MAX_CLIPBOARD_COPY_BYTES
                    })
                );
                assert_eq!(
                    format_copied_status_message(&collected),
                    "✓ Copied truncated line to clipboard (capped at 16 MiB)"
                );
            }
            other => panic!("Expected Collected with single-line byte cap, got {other:?}"),
        }
    }

    #[test]
    fn test_resolve_active_selection_pane_split_view() {
        use super::resolve_active_selection_pane;

        let mut pri_stream = StreamLogBuffer::new(10, 2);
        pri_stream.append_chunk(vec!["pri\n".to_string()]);
        let pri_src = ActiveLogSource::Stream(pri_stream);
        let pri_res = FilterResult {
            visible_indices: vec![0],
            ..Default::default()
        };

        let mut sec_stream = StreamLogBuffer::new(10, 2);
        sec_stream.append_chunk(vec!["sec\n".to_string()]);
        let sec_src = ActiveLogSource::Stream(sec_stream);
        let sec_res = FilterResult {
            visible_indices: vec![0],
            ..Default::default()
        };

        let mut pri_sel = SelectionModel::new();
        let mut sec_sel = SelectionModel::new();
        sec_sel.select(0, 0);

        // Split view OFF ignores secondary selection even when active_pane_is_secondary == true
        assert!(resolve_active_selection_pane(
            false,
            true,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .is_none());

        // Split view ON, primary empty -> falls back to secondary
        let (is_sec, _, _, _) = resolve_active_selection_pane(
            true,
            false,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .expect("fallback to secondary");
        assert!(is_sec);

        // Both non-empty: active_pane_is_secondary selects secondary vs primary
        pri_sel.select(0, 0);
        let (is_sec, _, _, _) = resolve_active_selection_pane(
            true,
            true,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .expect("secondary active");
        assert!(is_sec);

        let (is_sec, _, _, _) = resolve_active_selection_pane(
            true,
            false,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .expect("primary active");
        assert!(!is_sec);

        // Secondary empty with active_pane_is_secondary == true -> falls back to primary
        sec_sel.clear();
        let (is_sec, _, _, _) = resolve_active_selection_pane(
            true,
            true,
            &pri_sel,
            Some(&pri_res),
            Some(&pri_src),
            &sec_sel,
            Some(&sec_res),
            Some(&sec_src),
        )
        .expect("fallback to primary");
        assert!(!is_sec);
    }

    #[test]
    fn test_snapshot_selected_source_indices_and_collect_from_indices_parity() {
        use super::{
            collect_selected_lines_from_indices, collect_selected_lines_text,
            snapshot_selected_source_indices, CopyCapReason, CopyCollectionOutcome,
            MAX_CLIPBOARD_COPY_BYTES, MAX_CLIPBOARD_COPY_LINES,
        };

        let total = MAX_CLIPBOARD_COPY_LINES + 50;
        let visible_indices: Vec<usize> = (0..total).collect();
        let mut sel = SelectionModel::new();
        sel.select_range(0, total + 10, total - 1); // includes out-of-bounds tail rows

        let snap = snapshot_selected_source_indices(&sel, &visible_indices);
        assert_eq!(snap.len(), MAX_CLIPBOARD_COPY_LINES + 1);
        assert_eq!(snap[0], 0);
        assert_eq!(snap[MAX_CLIPBOARD_COPY_LINES], MAX_CLIPBOARD_COPY_LINES);

        // Parity across normal, blank, line-capped, byte-capped, and truncated cases
        let mut stream = StreamLogBuffer::new(10, 2);
        stream.append_chunk(vec![
            "alpha\r\n".to_string(),
            "\n".to_string(),
            "omega\n".to_string(),
        ]);
        let src = ActiveLogSource::Stream(stream);
        let res = FilterResult {
            visible_indices: vec![0, 1, 2],
            ..Default::default()
        };

        let mut blank_sel = SelectionModel::new();
        blank_sel.select(1, 1);
        let blank_snap = snapshot_selected_source_indices(&blank_sel, &res.visible_indices);
        assert_eq!(
            collect_selected_lines_from_indices(
                &blank_snap,
                blank_sel.selected_count(),
                Some(&src)
            ),
            CopyCollectionOutcome::SingleBlankLine
        );
        assert_eq!(
            collect_selected_lines_text(&blank_sel, Some(&res), Some(&src)),
            CopyCollectionOutcome::SingleBlankLine
        );

        let mut pair_sel = SelectionModel::new();
        pair_sel.select(0, 0);
        pair_sel.toggle_row(2, &res.visible_indices);
        let pair_snap = snapshot_selected_source_indices(&pair_sel, &res.visible_indices);
        assert_eq!(
            collect_selected_lines_from_indices(&pair_snap, pair_sel.selected_count(), Some(&src)),
            collect_selected_lines_text(&pair_sel, Some(&res), Some(&src))
        );

        // Line cap parity via collect_selected_lines_from_indices
        let mut big_stream = StreamLogBuffer::new(total + 10, 10);
        big_stream.append_chunk((0..total).map(|i| format!("l{i}\n")).collect());
        let big_src = ActiveLogSource::Stream(big_stream);
        match collect_selected_lines_from_indices(&snap, sel.selected_count(), Some(&big_src)) {
            CopyCollectionOutcome::Collected(c) => {
                assert_eq!(c.copied_line_count, MAX_CLIPBOARD_COPY_LINES);
                assert_eq!(
                    c.cap_reason,
                    Some(CopyCapReason::Lines {
                        limit: MAX_CLIPBOARD_COPY_LINES
                    })
                );
            }
            other => panic!("Expected line-capped Collected, got {other:?}"),
        }

        // Byte cap parity
        let huge = "x".repeat(MAX_CLIPBOARD_COPY_BYTES + 128);
        let mut huge_stream = StreamLogBuffer::new(10, 2);
        huge_stream.append_chunk(vec![huge]);
        let huge_src = ActiveLogSource::Stream(huge_stream);
        match collect_selected_lines_from_indices(&[0], 1, Some(&huge_src)) {
            CopyCollectionOutcome::Collected(c) => {
                assert_eq!(c.text.len(), MAX_CLIPBOARD_COPY_BYTES);
                assert_eq!(
                    c.cap_reason,
                    Some(CopyCapReason::Bytes {
                        limit: MAX_CLIPBOARD_COPY_BYTES
                    })
                );
            }
            other => panic!("Expected byte-capped Collected, got {other:?}"),
        }

        // Truncated mmap source returns EmptySelection
        #[cfg(unix)]
        {
            use std::io::Write;
            let mut tmp = tempfile::NamedTempFile::new().expect("temp file");
            tmp.write_all(b"line0\nline1\n").expect("write");
            tmp.flush().expect("flush");
            let mmap_buf =
                loganalysis_core::FileLogBuffer::open_mmap(tmp.path()).expect("open_mmap");
            let mmap_src = ActiveLogSource::File(mmap_buf);
            tmp.as_file().set_len(1).expect("truncate");
            tmp.as_file().sync_all().expect("sync");
            assert_eq!(
                collect_selected_lines_from_indices(&[0, 1], 2, Some(&mmap_src)),
                CopyCollectionOutcome::EmptySelection
            );
        }
    }
}
