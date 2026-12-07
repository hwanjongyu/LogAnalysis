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
    let status_fallback = resolve_status_line_for_selection(0, None, &src, None, &compiled_tab1);
    assert_eq!(
        status_fallback,
        "Line 1 | Matched Rule: 'failure' (Orange) | 0 matches in tab"
    );

    // Unmatched line (never matched by empty rule)
    let status_none =
        resolve_status_line_for_selection(1, Some(1), &src, Some(&filter_res_tab1), &compiled_tab1);
    assert_eq!(status_none, "Line 2 | No filter rule match");
}

#[test]
fn test_derived_state_reset_source_gen_and_facet_auto_sampling() {
    use super::{
        is_source_generation_current, next_source_generation, reset_derived_controllers_and_tokens,
        should_auto_sample_facets,
    };
    use crate::controllers::{
        AdbController, BookmarkController, FilterController, FilterDockController, SearchController,
    };
    use crate::selection::SelectionModel;
    use loganalysis_core::LineSeverity;
    use std::sync::atomic::{AtomicU64, Ordering};

    let filters = FilterController::new();
    filters.cancel_gen.store(4, Ordering::SeqCst);
    let analytics_gen = AtomicU64::new(2);
    let mut search_ctrl = SearchController::new();
    search_ctrl.match_status = Some("Line 9".to_string());
    let search_token = search_ctrl.cancel_gen.clone();
    let initial_search_gen = search_token.load(Ordering::SeqCst);

    // [INV-02-A] / [HIGH-1]: aborting searches increments search_ctrl.cancel_gen without touching filters.cancel_gen
    search_ctrl.abort_ongoing_searches();
    assert_eq!(search_token.load(Ordering::SeqCst), initial_search_gen + 1);
    assert_eq!(filters.current_cancel_gen(), 4);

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
        &filters,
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
    assert_eq!(filters.current_cancel_gen(), 5);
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
        clamp_line_detail_height, preserve_selection_after_filter, reset_horizontal_scroll_offset,
        DEFAULT_LINE_DETAIL_HEIGHT, MAX_LINE_DETAIL_HEIGHT, MIN_LINE_DETAIL_HEIGHT,
        WORKSPACE_DEFAULTS,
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
                                ModalKeyLayer::FilterEditModal => EscapeAction::CloseFilterModal,
                                ModalKeyLayer::NoteEditModal => EscapeAction::CloseNoteModal,
                                ModalKeyLayer::TabRenameModal => EscapeAction::CloseTabRenameModal,
                                ModalKeyLayer::UpdateModal => EscapeAction::CloseUpdateModal,
                                ModalKeyLayer::CommandPalette => EscapeAction::CloseCommandPalette,
                                ModalKeyLayer::BookmarkDrawer => EscapeAction::CloseBookmarkDrawer,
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
