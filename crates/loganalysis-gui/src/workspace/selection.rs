use gpui::*;
use loganalysis_core::*;

use super::LogAnalysisWorkspace;
use crate::selection::SelectionModel;
use crate::types::InputFocusTarget;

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

    /// Selects a log row and updates status line attribution
    pub fn select_log_row(
        &mut self,
        visible_idx: usize,
        source_idx: usize,
        cx: &mut Context<Self>,
    ) {
        self.pause_adb_auto_scroll_for_inspection();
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
        self.secondary_selection.select(visible_idx, source_idx);
        self.split_view.active_pane_is_secondary = true;
        self.input_focus = InputFocusTarget::None;
        if self.split_view.is_split_view && self.split_view.is_scroll_synced {
            self.sync_scroll_to_primary(source_idx, cx);
        }
        self.reset_line_detail_scroll_if_line_changed();
        self.refresh_status_line(cx);
    }

    /// Copies selected log row to clipboard (Ctrl+C)
    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if self.abort_if_active_pane_truncated(cx) {
            return;
        }
        let Some(active) = self.resolve_active_selected_line() else {
            self.status_text = "No log line selected to copy".into();
            cx.notify();
            return;
        };

        let text_to_copy = active.line_text.to_string();

        if !text_to_copy.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text_to_copy));
            self.status_text = "✓ Copied line to clipboard".into();
            cx.notify();

            cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let bg_executor = cx.background_executor().clone();
                let mut async_cx = cx.clone();
                async move {
                    bg_executor.timer(std::time::Duration::from_secs(2)).await;
                    let _ = this.update(&mut async_cx, |workspace, cx| {
                        workspace.refresh_status_line(cx);
                    });
                }
            })
            .detach();
        }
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
}
