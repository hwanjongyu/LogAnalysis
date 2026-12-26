use super::{resolve_active_selected_line_from_panes, SelectionPaneRef};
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
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    )
    .is_none());

    // 2. When split view is ON and primary has no selection, falls back to secondary
    let fallback_sec = resolve_active_selected_line_from_panes(
        true,
        false,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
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
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    )
    .unwrap();
    assert!(active_sec.is_secondary_pane);
    assert_eq!(active_sec.source_idx, 0);

    let active_pri = resolve_active_selected_line_from_panes(
        true,
        false,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    )
    .unwrap();
    assert!(!active_pri.is_secondary_pane);
    assert_eq!(active_pri.source_idx, 1);

    // 4. Out-of-bounds selection returns None when single-pane, and falls back cleanly in split view
    primary_sel.select(99, 99);
    let oob = resolve_active_selected_line_from_panes(
        false,
        false,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    );
    assert!(oob.is_none());

    let oob_primary_fallback = resolve_active_selected_line_from_panes(
        true,
        false,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    )
    .expect("OOB primary should fall back to valid secondary in split view");
    assert!(oob_primary_fallback.is_secondary_pane);
    assert_eq!(oob_primary_fallback.source_idx, 0);

    primary_sel.select(0, 0);
    secondary_sel.select(99, 99);
    let oob_secondary_fallback = resolve_active_selected_line_from_panes(
        true,
        true,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    )
    .expect("OOB secondary should fall back to valid primary in split view");
    assert!(!oob_secondary_fallback.is_secondary_pane);
    assert_eq!(oob_secondary_fallback.source_idx, 0);

    // When split view is OFF, even with active_pane_is_secondary == true and valid secondary, primary wins
    secondary_sel.select(0, 0);
    let single_pane_ignores_secondary = resolve_active_selected_line_from_panes(
        false,
        true,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
    )
    .unwrap();
    assert!(!single_pane_ignores_secondary.is_secondary_pane);
    assert_eq!(single_pane_ignores_secondary.source_idx, 0);

    // 5. Trailing \r\n stripped on primary line 0 & abs_source_idx tracks total_trimmed
    let trimmed_pri = resolve_active_selected_line_from_panes(
        false,
        false,
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&primary_res),
            log_source: Some(&primary_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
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
        SelectionPaneRef {
            selection: &primary_sel,
            filter_result: Some(&trimmed_res),
            log_source: Some(&trimmed_src),
        },
        SelectionPaneRef {
            selection: &secondary_sel,
            filter_result: Some(&secondary_res),
            log_source: Some(&secondary_src),
        },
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

    let pri_src =
        ActiveLogSource::File(FileLogBuffer::open_mmap(pri_file.path()).expect("open_mmap pri"));
    let sec_src =
        ActiveLogSource::File(FileLogBuffer::open_mmap(sec_file.path()).expect("open_mmap sec"));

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
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
    )
    .expect("healthy primary selection");
    assert!(!baseline_pri.is_secondary_pane);
    assert_eq!(baseline_pri.source_idx, 400);
    assert_eq!(baseline_pri.tag.as_deref(), Some("TagPri"));

    let baseline_sec = resolve_active_selected_line_from_panes(
        true,
        true,
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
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
            SelectionPaneRef {
                selection: &pri_sel,
                filter_result: Some(&pri_res),
                log_source: Some(&pri_src),
            },
            SelectionPaneRef {
                selection: &sec_sel,
                filter_result: Some(&sec_res),
                log_source: Some(&sec_src),
            },
        )
        .is_none());

        // Split-view with primary active & truncated, secondary healthy -> safe fallback to secondary
        let fallback_to_sec = resolve_active_selected_line_from_panes(
            true,
            false,
            SelectionPaneRef {
                selection: &pri_sel,
                filter_result: Some(&pri_res),
                log_source: Some(&pri_src),
            },
            SelectionPaneRef {
                selection: &sec_sel,
                filter_result: Some(&sec_res),
                log_source: Some(&sec_src),
            },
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
            SelectionPaneRef {
                selection: &pri_sel,
                filter_result: Some(&pri_res),
                log_source: Some(&pri_src),
            },
            SelectionPaneRef {
                selection: &sec_sel,
                filter_result: Some(&sec_res),
                log_source: Some(&sec_src),
            },
        )
        .is_none());
        assert!(resolve_active_selected_line_from_panes(
            true,
            false,
            SelectionPaneRef {
                selection: &pri_sel,
                filter_result: Some(&pri_res),
                log_source: Some(&pri_src),
            },
            SelectionPaneRef {
                selection: &sec_sel,
                filter_result: Some(&sec_res),
                log_source: Some(&sec_src),
            },
        )
        .is_none());
    }

    // Truncated MergedLogBuffer backed by multi-page mmap files
    let merged_a = write_multipage_mmap_log("MergeA", 500, 0);
    let merged_b = write_multipage_mmap_log("MergeB", 500, 50);
    let buf_a = Arc::new(FileLogBuffer::open_mmap(merged_a.path()).expect("open_mmap merged_a"));
    let buf_b = Arc::new(FileLogBuffer::open_mmap(merged_b.path()).expect("open_mmap merged_b"));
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
        SelectionPaneRef {
            selection: &merged_sel,
            filter_result: Some(&merged_res),
            log_source: Some(&merged_src),
        },
        SelectionPaneRef {
            selection: &SelectionModel::new(),
            filter_result: None,
            log_source: None,
        },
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
            SelectionPaneRef {
                selection: &merged_sel,
                filter_result: Some(&merged_res),
                log_source: Some(&merged_src),
            },
            SelectionPaneRef {
                selection: &SelectionModel::new(),
                filter_result: None,
                log_source: None,
            },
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
    let file_src =
        ActiveLogSource::File(FileLogBuffer::open_mmap(file_tmp.path()).expect("open_mmap file"));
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
        assert!(compute_delta_time_for_pane(&file_sel, Some(&file_res), Some(&file_src)).is_none());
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
    use super::{collect_selected_lines_text, format_copied_status_message, CopyCollectionOutcome};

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
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
    )
    .is_none());

    // Split view ON, primary empty -> falls back to secondary
    let (is_sec, _, _, _) = resolve_active_selection_pane(
        true,
        false,
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
    )
    .expect("fallback to secondary");
    assert!(is_sec);

    // Both non-empty: active_pane_is_secondary selects secondary vs primary
    pri_sel.select(0, 0);
    let (is_sec, _, _, _) = resolve_active_selection_pane(
        true,
        true,
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
    )
    .expect("secondary active");
    assert!(is_sec);

    let (is_sec, _, _, _) = resolve_active_selection_pane(
        true,
        false,
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
    )
    .expect("primary active");
    assert!(!is_sec);

    // Secondary empty with active_pane_is_secondary == true -> falls back to primary
    sec_sel.clear();
    let (is_sec, _, _, _) = resolve_active_selection_pane(
        true,
        true,
        SelectionPaneRef {
            selection: &pri_sel,
            filter_result: Some(&pri_res),
            log_source: Some(&pri_src),
        },
        SelectionPaneRef {
            selection: &sec_sel,
            filter_result: Some(&sec_res),
            log_source: Some(&sec_src),
        },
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
        collect_selected_lines_from_indices(&blank_snap, blank_sel.selected_count(), Some(&src)),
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
        let mmap_buf = loganalysis_core::FileLogBuffer::open_mmap(tmp.path()).expect("open_mmap");
        let mmap_src = ActiveLogSource::File(mmap_buf);
        tmp.as_file().set_len(1).expect("truncate");
        tmp.as_file().sync_all().expect("sync");
        assert_eq!(
            collect_selected_lines_from_indices(&[0, 1], 2, Some(&mmap_src)),
            CopyCollectionOutcome::EmptySelection
        );
    }
}
