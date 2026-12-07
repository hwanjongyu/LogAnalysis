use super::{
    aligned_list_and_scrollbar_height, aligned_list_and_scrollbar_height_with_hscroll,
    calculate_jump_to_live_bottom_offset, clamp_horizontal_scroll_x,
    compute_horizontal_scrollbar_metrics, compute_recent_list_height_px,
    compute_recent_scroll_offset_from_mouse_y, compute_recent_scrollbar_thumb,
    compute_shift_horizontal_scroll, compute_trimmed_scroll_y, format_compact_recent_path,
    format_jump_to_live_label, h_scroll_snapshots_differ, is_scroll_at_bottom,
    read_h_scroll_render_snapshot, resolve_recent_scroll_wheel, resolve_wheel_auto_scroll,
    resolve_widest_visible_row_idx, scroll_x_from_mouse_x, should_consume_recent_scroll_wheel,
    should_evaluate_wheel_auto_scroll, should_render_jump_to_live_pill, visible_recent_files_slice,
    HScrollRenderSnapshot, HorizontalScrollbarMetrics, AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS,
    COLUMN_HEADER_HEIGHT_PX, H_SCROLLBAR_MIN_THUMB_WIDTH_PX, H_SCROLLBAR_TRACK_HEIGHT_PX,
    RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX, RECENT_WORKSPACES_COLLAPSED_COUNT,
    RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX, RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS,
    RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX, RECENT_WORKSPACE_ROW_ESTIMATE_PX,
    RECENT_WORKSPACE_ROW_GAP_PX, RECENT_WORKSPACE_ROW_HEIGHT_PX, SCROLLBAR_TRACK_WIDTH_PX,
};
use gpui::{point, px, UniformListScrollHandle};
use loganalysis_core::{
    execute_filtering, ActiveLogSource, CompiledStreamFilters, FilterResult, FilterRule, LogSource,
    StreamLogBuffer,
};
use std::path::Path;

#[test]
fn test_column_view_scrollbar_alignment_constants_and_heights() {
    assert_eq!(COLUMN_HEADER_HEIGHT_PX, 24.0);
    assert_eq!(SCROLLBAR_TRACK_WIDTH_PX, 15.0);
    assert_eq!(
        aligned_list_and_scrollbar_height(600.0, false),
        (600.0, 600.0)
    );
    assert_eq!(
        aligned_list_and_scrollbar_height(600.0, true),
        (576.0, 576.0)
    );
}

#[test]
fn test_hscroll_alignment_constants_and_heights() {
    assert_eq!(H_SCROLLBAR_TRACK_HEIGHT_PX, 12.0);
    assert_eq!(
        aligned_list_and_scrollbar_height_with_hscroll(600.0, false, false),
        (600.0, 600.0)
    );
    assert_eq!(
        aligned_list_and_scrollbar_height_with_hscroll(600.0, false, true),
        (588.0, 588.0)
    );
    assert_eq!(
        aligned_list_and_scrollbar_height_with_hscroll(600.0, true, true),
        (564.0, 564.0)
    );
    assert_eq!(
        aligned_list_and_scrollbar_height_with_hscroll(10.0, true, true),
        (0.0, 0.0)
    );
}

#[test]
fn test_resolve_widest_visible_row_idx() {
    assert_eq!(resolve_widest_visible_row_idx(None), None);

    let empty = FilterResult::default();
    assert_eq!(resolve_widest_visible_row_idx(Some(&empty)), None);

    let mid = FilterResult {
        visible_indices: vec![10, 25, 42, 99],
        widest_visible_source_idx: Some(42),
        ..Default::default()
    };
    assert_eq!(resolve_widest_visible_row_idx(Some(&mid)), Some(2));

    let last = FilterResult {
        visible_indices: vec![5, 12, 30],
        widest_visible_source_idx: Some(30),
        ..Default::default()
    };
    assert_eq!(resolve_widest_visible_row_idx(Some(&last)), Some(2));

    let missing_idx = FilterResult {
        visible_indices: vec![5, 12, 30],
        widest_visible_source_idx: None,
        ..Default::default()
    };
    assert_eq!(resolve_widest_visible_row_idx(Some(&missing_idx)), Some(0));

    let unmatched_idx = FilterResult {
        visible_indices: vec![5, 12, 30],
        widest_visible_source_idx: Some(13),
        ..Default::default()
    };
    assert_eq!(
        resolve_widest_visible_row_idx(Some(&unmatched_idx)),
        Some(0)
    );

    let mut stream = StreamLogBuffer::new(4, 2);
    stream.append_chunk(vec![
        "01-01 00:00:00.000 I Tag: short_0".to_string(),
        format!("01-01 00:00:01.000 E Tag: widest_old_{}", "X".repeat(120)),
        "01-01 00:00:02.000 E Tag: mid_2_abcdef".to_string(),
        "01-01 00:00:03.000 I Tag: short_3".to_string(),
    ]);
    let rules = vec![FilterRule {
        text: "E Tag:".to_string(),
        active: true,
        ..Default::default()
    }];
    let compiled = CompiledStreamFilters::new(&rules);
    let mut res = execute_filtering(&stream, &rules, true, None, 1).unwrap();
    assert_eq!(res.visible_indices, vec![1, 2]);
    assert_eq!(resolve_widest_visible_row_idx(Some(&res)), Some(0));

    stream.append_chunk(vec![
        "01-01 00:00:04.000 I Tag: short_4".to_string(),
        format!("01-01 00:00:05.000 E Tag: new_widest_{}", "Y".repeat(40)),
    ]);
    let trimmed = stream.trim_if_needed().expect("ring buffer should trim");
    assert_eq!(trimmed, 2);
    let live_src = ActiveLogSource::Stream(stream);
    compiled.append_streaming_batch(&mut res, &live_src, 2..live_src.line_count(), trimmed, true);
    assert_eq!(res.visible_indices, vec![0, 3]);
    assert_eq!(resolve_widest_visible_row_idx(Some(&res)), Some(1));
}

#[test]
fn test_horizontal_scrollbar_math_and_snapshots() {
    assert_eq!(
        clamp_horizontal_scroll_x(f32::NAN, 100.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        clamp_horizontal_scroll_x(f32::INFINITY, 100.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        clamp_horizontal_scroll_x(f32::NEG_INFINITY, 100.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        clamp_horizontal_scroll_x(-50.0, f32::NAN).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        clamp_horizontal_scroll_x(-50.0, f32::INFINITY).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        clamp_horizontal_scroll_x(-50.0, f32::NEG_INFINITY).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        clamp_horizontal_scroll_x(-0.0, 100.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(clamp_horizontal_scroll_x(-50.0, 0.0), 0.0);
    assert_eq!(clamp_horizontal_scroll_x(25.0, 100.0), 0.0);
    assert_eq!(clamp_horizontal_scroll_x(-250.0, 100.0), -100.0);

    assert_eq!(
        compute_horizontal_scrollbar_metrics(400.0, 400.0, 0.0),
        None
    );
    assert_eq!(
        compute_horizontal_scrollbar_metrics(400.0, 400.4, 0.0),
        None
    );
    assert_eq!(
        compute_horizontal_scrollbar_metrics(400.0, 400.5, 0.0),
        None
    );
    assert!(compute_horizontal_scrollbar_metrics(400.0, 400.6, 0.0).is_some());
    assert_eq!(compute_horizontal_scrollbar_metrics(0.0, 400.0, 0.0), None);
    assert_eq!(
        compute_horizontal_scrollbar_metrics(f32::NAN, 400.0, 0.0),
        None
    );
    assert_eq!(
        compute_horizontal_scrollbar_metrics(400.0, f32::INFINITY, 0.0),
        None
    );

    let narrow = compute_horizontal_scrollbar_metrics(20.0, 200.0, 0.0).unwrap();
    assert_eq!(narrow.thumb_width, 20.0);
    assert_eq!(narrow.thumb_left, 0.0);

    let huge = compute_horizontal_scrollbar_metrics(300.0, 50_000.0, -999_999.0).unwrap();
    assert_eq!(huge.thumb_width, H_SCROLLBAR_MIN_THUMB_WIDTH_PX);
    assert_eq!(huge.max_scroll_x, 49_700.0);
    assert!((huge.thumb_left - (300.0 - 28.0)).abs() < 1e-4);

    let mid = compute_horizontal_scrollbar_metrics(400.0, 800.0, -200.0).unwrap();
    assert_eq!(
        mid,
        HorizontalScrollbarMetrics {
            thumb_left: 100.0,
            thumb_width: 200.0,
            max_scroll_x: 400.0,
        }
    );

    assert_eq!(
        scroll_x_from_mouse_x(150.0, 0.0, 200.0, 200.0, None, 100.0),
        0.0
    );
    assert_eq!(
        scroll_x_from_mouse_x(150.0, 0.0, 20.0, 28.0, None, 100.0),
        0.0
    );
    assert_eq!(
        scroll_x_from_mouse_x(150.0, 0.0, 400.0, 200.0, None, 0.0),
        0.0
    );
    assert_eq!(
        scroll_x_from_mouse_x(f32::NAN, 0.0, 400.0, 200.0, None, 400.0),
        0.0
    );
    assert_eq!(
        scroll_x_from_mouse_x(f32::INFINITY, 0.0, 400.0, 200.0, None, 400.0),
        0.0
    );
    assert_eq!(
        scroll_x_from_mouse_x(150.0, 0.0, 400.0, 200.0, None, f32::NEG_INFINITY),
        0.0
    );

    assert!(
        (scroll_x_from_mouse_x(300.0, 100.0, 400.0, 200.0, None, 400.0) - (-200.0)).abs() < 1e-4
    );
    assert_eq!(
        scroll_x_from_mouse_x(200.0, 100.0, 400.0, 200.0, None, 400.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        scroll_x_from_mouse_x(0.0, 100.0, 400.0, 200.0, None, 400.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        scroll_x_from_mouse_x(900.0, 100.0, 400.0, 200.0, None, 400.0),
        -400.0
    );
    let grab_offset = 40.0;
    let click_x = 100.0 + mid.thumb_left + grab_offset;
    assert!(
        (scroll_x_from_mouse_x(
            click_x,
            100.0,
            400.0,
            mid.thumb_width,
            Some(grab_offset),
            mid.max_scroll_x
        ) - (-200.0))
            .abs()
            < 1e-4
    );

    let base = HScrollRenderSnapshot {
        has_h_scrollbar: true,
        content_width: 800.0,
        viewport_width: 400.0,
        clamped_scroll_x: -50.0,
        scroll_y: 0.0,
        track_height: 500.0,
    };
    let within_eps = HScrollRenderSnapshot {
        content_width: 800.3,
        viewport_width: 400.4,
        clamped_scroll_x: -50.2,
        scroll_y: 0.4,
        track_height: 500.5,
        ..base
    };
    assert!(!h_scroll_snapshots_differ(base, within_eps));
    let at_exact_eps = HScrollRenderSnapshot {
        content_width: 800.5,
        ..base
    };
    assert!(!h_scroll_snapshots_differ(base, at_exact_eps));
    let beyond_eps = HScrollRenderSnapshot {
        content_width: 800.6,
        ..base
    };
    assert!(h_scroll_snapshots_differ(base, beyond_eps));
    assert!(h_scroll_snapshots_differ(
        base,
        HScrollRenderSnapshot {
            viewport_width: 400.6,
            ..base
        }
    ));
    assert!(h_scroll_snapshots_differ(
        base,
        HScrollRenderSnapshot {
            clamped_scroll_x: -50.6,
            ..base
        }
    ));
    assert!(h_scroll_snapshots_differ(
        base,
        HScrollRenderSnapshot {
            scroll_y: 0.6,
            ..base
        }
    ));
    assert!(h_scroll_snapshots_differ(
        base,
        HScrollRenderSnapshot {
            track_height: 500.6,
            ..base
        }
    ));
    let toggled = HScrollRenderSnapshot {
        has_h_scrollbar: false,
        ..base
    };
    assert!(h_scroll_snapshots_differ(base, toggled));

    let handle = UniformListScrollHandle::new();
    handle
        .0
        .borrow()
        .base_handle
        .set_offset(point(px(-75.0), px(-30.0)));
    let disabled_snap = read_h_scroll_render_snapshot(&handle, false);
    assert!(!disabled_snap.has_h_scrollbar);
    assert_eq!(disabled_snap.clamped_scroll_x, 0.0);
    assert_eq!(disabled_snap.scroll_y, 30.0);
    assert_eq!(disabled_snap.track_height, 0.0);

    let enabled_snap = read_h_scroll_render_snapshot(&handle, true);
    assert!(!enabled_snap.has_h_scrollbar);
    assert_eq!(enabled_snap.clamped_scroll_x, 0.0);
    assert_eq!(enabled_snap.scroll_y, 30.0);
    assert_eq!(enabled_snap.track_height, 0.0);

    handle
        .0
        .borrow()
        .base_handle
        .set_offset(point(px(-75.0), px(-31.0)));
    let disabled_moved = read_h_scroll_render_snapshot(&handle, false);
    assert_eq!(disabled_moved.scroll_y, 31.0);
    assert!(h_scroll_snapshots_differ(disabled_snap, disabled_moved));
}

#[test]
fn test_format_compact_recent_path_cases() {
    assert_eq!(
        format_compact_recent_path(Path::new("/var/log/crash.log"), 48),
        "/var/log"
    );
    assert_eq!(format_compact_recent_path(Path::new("crash.log"), 48), "");
    assert_eq!(format_compact_recent_path(Path::new("/"), 48), "");
    assert_eq!(
        format_compact_recent_path(Path::new("/var/log/crash.log"), 0),
        ""
    );
    assert_eq!(
        format_compact_recent_path(Path::new("/var/log/crash.log"), 1),
        "…"
    );

    let deep_unix = Path::new("/home/engineer/projects/android/dumps/crash.log");
    let compact_unix = format_compact_recent_path(deep_unix, 16);
    assert_eq!(compact_unix, "…/android/dumps");
    assert!(compact_unix.chars().count() <= 16);

    let deep_win = Path::new(r"C:\Users\engineer\Documents\android\dumps\crash.log");
    let compact_win = format_compact_recent_path(deep_win, 16);
    assert_eq!(compact_win, r"…\android\dumps");
    assert!(compact_win.chars().count() <= 16);

    let single_long = Path::new("/a/supercalifragilisticexpialidocious/crash.log");
    let compact_single = format_compact_recent_path(single_long, 15);
    assert_eq!(compact_single, "…expialidocious");
    assert_eq!(compact_single.chars().count(), 15);

    let utf8_path = Path::new("/사용자/로그🚀/안드로이드/덤프폴더/crash.log");
    for max_chars in 0..=35 {
        let formatted = format_compact_recent_path(utf8_path, max_chars);
        assert!(
            formatted.chars().count() <= max_chars,
            "char count {} exceeded max_chars {max_chars} for {formatted:?}",
            formatted.chars().count()
        );
    }
}

#[test]
fn test_visible_recent_files_slice_and_constants() {
    assert_eq!(RECENT_WORKSPACES_COLLAPSED_COUNT, 3);
    assert_eq!(RECENT_WORKSPACE_ROW_HEIGHT_PX, 30.0);
    assert_eq!(RECENT_WORKSPACE_ROW_GAP_PX, 4.0);
    assert_eq!(RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX, 4.0);
    assert_eq!(RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS, 5);
    assert_eq!(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX, 170.0);
    assert_eq!(RECENT_WORKSPACE_ROW_ESTIMATE_PX, 34.0);

    let empty: Vec<usize> = Vec::new();
    assert_eq!(visible_recent_files_slice(&empty, false), (&[][..], 0));
    assert_eq!(visible_recent_files_slice(&empty, true), (&[][..], 0));

    let three = vec![1, 2, 3];
    assert_eq!(
        visible_recent_files_slice(&three, false),
        (&[1, 2, 3][..], 0)
    );
    assert_eq!(
        visible_recent_files_slice(&three, true),
        (&[1, 2, 3][..], 0)
    );

    let five = vec![1, 2, 3, 4, 5];
    assert_eq!(
        visible_recent_files_slice(&five, false),
        (&[1, 2, 3][..], 2)
    );
    assert_eq!(
        visible_recent_files_slice(&five, true),
        (&[1, 2, 3, 4, 5][..], 0)
    );

    let ten: Vec<usize> = (1..=10).collect();
    assert_eq!(visible_recent_files_slice(&ten, false), (&[1, 2, 3][..], 7));
    assert_eq!(visible_recent_files_slice(&ten, true), (&ten[..], 0));
}

#[test]
fn test_compute_recent_scrollbar_thumb() {
    assert_eq!(compute_recent_scrollbar_thumb(0.0, 100.0, 0.0), None);
    assert_eq!(compute_recent_scrollbar_thumb(-10.0, 100.0, 0.0), None);
    assert_eq!(compute_recent_scrollbar_thumb(160.0, 0.0, 0.0), None);
    assert_eq!(compute_recent_scrollbar_thumb(160.0, 0.5, 0.0), None);
    assert_eq!(compute_recent_scrollbar_thumb(f32::NAN, 100.0, 0.0), None);
    assert_eq!(
        compute_recent_scrollbar_thumb(160.0, f32::INFINITY, 0.0),
        None
    );

    let (top0, h0) = compute_recent_scrollbar_thumb(160.0, 160.0, 0.0).unwrap();
    assert!((top0 - 0.0).abs() < 1e-4);
    assert!((h0 - 80.0).abs() < 1e-4);

    let (top_mid, h_mid) = compute_recent_scrollbar_thumb(160.0, 160.0, 80.0).unwrap();
    assert!((top_mid - 40.0).abs() < 1e-4);
    assert!((h_mid - 80.0).abs() < 1e-4);

    let (top_bot, h_bot) = compute_recent_scrollbar_thumb(160.0, 160.0, 160.0).unwrap();
    assert!((top_bot - 80.0).abs() < 1e-4);
    assert!((h_bot - 80.0).abs() < 1e-4);

    let (top_huge, h_huge) = compute_recent_scrollbar_thumb(160.0, 10_000.0, 10_000.0).unwrap();
    assert!((h_huge - RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX).abs() < 1e-4);
    assert!((top_huge - (160.0 - RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX)).abs() < 1e-4);

    let (top_tiny, h_tiny) = compute_recent_scrollbar_thumb(16.0, 200.0, 100.0).unwrap();
    assert!((h_tiny - 16.0).abs() < 1e-4);
    assert!((top_tiny - 0.0).abs() < 1e-4);

    assert_eq!(
        compute_recent_scrollbar_thumb(160.0, 160.0, f32::NAN),
        Some((0.0, 80.0))
    );
    assert_eq!(
        compute_recent_scrollbar_thumb(160.0, 160.0, -50.0),
        Some((0.0, 80.0))
    );
    assert_eq!(
        compute_recent_scrollbar_thumb(160.0, 160.0, f32::INFINITY),
        Some((80.0, 80.0))
    );
}

#[test]
fn test_compute_recent_scroll_offset_from_mouse_y() {
    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(100.0, 50.0, 0.0, 100.0),
        0.0
    );
    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(100.0, 50.0, 160.0, 0.0),
        0.0
    );
    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(f32::NAN, 50.0, 160.0, 100.0),
        0.0
    );
    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(100.0, 50.0, 160.0, f32::INFINITY),
        0.0
    );

    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(20.0, 100.0, 160.0, 200.0),
        0.0
    );
    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(100.0, 100.0, 160.0, 200.0),
        0.0
    );

    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(260.0, 100.0, 160.0, 200.0),
        -200.0
    );
    assert_eq!(
        compute_recent_scroll_offset_from_mouse_y(500.0, 100.0, 160.0, 200.0),
        -200.0
    );

    let mid_offset = compute_recent_scroll_offset_from_mouse_y(180.0, 100.0, 160.0, 200.0);
    assert!((mid_offset - (-100.0)).abs() < 1e-4);

    let mouse_y = 165.0;
    let offset = compute_recent_scroll_offset_from_mouse_y(mouse_y, 100.0, 160.0, 200.0);
    assert!((-200.0..=0.0).contains(&offset));
    let (thumb_top, thumb_height) = compute_recent_scrollbar_thumb(160.0, 200.0, -offset).unwrap();
    let thumb_center = 100.0 + thumb_top + thumb_height * 0.5;
    assert!((thumb_center - mouse_y).abs() < 1e-3);
}

#[test]
fn test_compute_recent_list_height_px() {
    assert_eq!(compute_recent_list_height_px(0, false), None);
    assert_eq!(compute_recent_list_height_px(3, false), None);
    assert_eq!(compute_recent_list_height_px(10, false), None);

    assert_eq!(compute_recent_list_height_px(0, true), None);
    assert_eq!(
        compute_recent_list_height_px(RECENT_WORKSPACES_COLLAPSED_COUNT, true),
        None
    );

    assert_eq!(compute_recent_list_height_px(4, true), Some(136.0));
    assert_eq!(
        compute_recent_list_height_px(5, true),
        Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
    );
    assert_eq!(
        compute_recent_list_height_px(7, true),
        Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
    );
    assert_eq!(
        compute_recent_list_height_px(10, true),
        Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
    );
}

#[test]
fn test_should_consume_recent_scroll_wheel_boundary_chaining() {
    for max_scroll in [0.0, 0.5, -10.0, f32::NAN, f32::INFINITY] {
        assert!(!should_consume_recent_scroll_wheel(-12.0, 0.0, max_scroll));
        assert!(!should_consume_recent_scroll_wheel(12.0, 0.0, max_scroll));
    }

    assert!(!should_consume_recent_scroll_wheel(16.0, 0.0, 170.0));
    assert!(!should_consume_recent_scroll_wheel(16.0, 0.5, 170.0));
    assert!(should_consume_recent_scroll_wheel(-16.0, 0.0, 170.0));
    assert!(should_consume_recent_scroll_wheel(-16.0, 0.5, 170.0));

    assert!(should_consume_recent_scroll_wheel(16.0, 85.0, 170.0));
    assert!(should_consume_recent_scroll_wheel(-16.0, 85.0, 170.0));

    assert!(!should_consume_recent_scroll_wheel(-16.0, 170.0, 170.0));
    assert!(!should_consume_recent_scroll_wheel(-16.0, 169.5, 170.0));
    assert!(should_consume_recent_scroll_wheel(16.0, 170.0, 170.0));
    assert!(should_consume_recent_scroll_wheel(16.0, 169.5, 170.0));

    assert!(!should_consume_recent_scroll_wheel(0.0, 85.0, 170.0));
    assert!(!should_consume_recent_scroll_wheel(-0.0, 85.0, 170.0));
    assert!(!should_consume_recent_scroll_wheel(f32::NAN, 85.0, 170.0));
    assert!(!should_consume_recent_scroll_wheel(-16.0, f32::NAN, 170.0));
}

#[test]
fn test_resolve_recent_scroll_wheel() {
    for max_scroll in [0.0, 0.5, -5.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            resolve_recent_scroll_wheel(-10.0, -16.0, max_scroll),
            (0.0, false)
        );
    }
    assert_eq!(
        resolve_recent_scroll_wheel(-10.0, f32::NAN, 170.0),
        (0.0, false)
    );

    let (next_top_up, consume_top_up) = resolve_recent_scroll_wheel(0.0, 16.0, 170.0);
    assert_eq!(next_top_up.to_bits(), 0.0f32.to_bits());
    assert!(!consume_top_up);

    assert_eq!(
        resolve_recent_scroll_wheel(-0.0, 16.0, 170.0).0.to_bits(),
        0.0f32.to_bits()
    );

    assert_eq!(
        resolve_recent_scroll_wheel(0.0, -24.0, 170.0),
        (-24.0, true)
    );
    assert_eq!(
        resolve_recent_scroll_wheel(0.0, -500.0, 170.0),
        (-170.0, true)
    );

    assert_eq!(
        resolve_recent_scroll_wheel(-85.0, -20.0, 170.0),
        (-105.0, true)
    );
    assert_eq!(
        resolve_recent_scroll_wheel(-85.0, 20.0, 170.0),
        (-65.0, true)
    );
    let (clamped_up, consume_mid_up) = resolve_recent_scroll_wheel(-10.0, 50.0, 170.0);
    assert_eq!(clamped_up.to_bits(), 0.0f32.to_bits());
    assert!(consume_mid_up);

    assert_eq!(
        resolve_recent_scroll_wheel(-170.0, -16.0, 170.0),
        (-170.0, false)
    );
    assert_eq!(
        resolve_recent_scroll_wheel(-170.0, 24.0, 170.0),
        (-146.0, true)
    );

    assert_eq!(
        resolve_recent_scroll_wheel(-999.0, -16.0, 170.0),
        (-170.0, false)
    );
    assert_eq!(resolve_recent_scroll_wheel(50.0, 16.0, 170.0), (0.0, false));
    assert_eq!(
        resolve_recent_scroll_wheel(f32::NAN, -16.0, 170.0),
        (-16.0, true)
    );
}

#[test]
fn test_compute_shift_horizontal_scroll() {
    let (nx, ny) = compute_shift_horizontal_scroll(-20.0, -30.0, 200.0, 0.0, 500.0);
    assert_eq!(nx, -50.0);
    assert_eq!(ny.to_bits(), 0.0f32.to_bits());

    let (nx, ny) = compute_shift_horizontal_scroll(-20.0, 40.0, 200.0, -0.0, 500.0);
    assert_eq!(nx.to_bits(), 0.0f32.to_bits());
    assert_eq!(ny.to_bits(), 0.0f32.to_bits());

    let (nx, ny) = compute_shift_horizontal_scroll(-100.0, -150.0, 200.0, -240.0, 500.0);
    assert_eq!(nx, -200.0);
    assert_eq!(ny, -240.0);

    let (nx, ny) = compute_shift_horizontal_scroll(0.0, -40.0, 200.0, -500.0, 500.0);
    assert_eq!(nx, -40.0);
    assert_eq!(ny, -500.0);

    assert_eq!(
        compute_shift_horizontal_scroll(f32::NAN, -10.0, 200.0, -600.0, 500.0),
        (0.0, -500.0)
    );
    assert_eq!(
        compute_shift_horizontal_scroll(-50.0, -10.0, 0.0, f32::NAN, 500.0),
        (0.0, 0.0)
    );
    assert_eq!(
        compute_shift_horizontal_scroll(-50.0, -10.0, 200.0, -100.0, 0.0),
        (-60.0, 0.0)
    );
}

#[test]
fn test_is_scroll_at_bottom_threshold_and_bounds() {
    assert_eq!(AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS, 1.5);
    let row_h = 20.0;

    for max_y in [0.0, 0.5, -10.0, f32::NAN, f32::INFINITY] {
        assert!(is_scroll_at_bottom(0.0, max_y, row_h));
    }

    assert!(is_scroll_at_bottom(-500.0, 500.0, row_h));
    assert!(is_scroll_at_bottom(-470.0, 500.0, row_h));
    assert!(is_scroll_at_bottom(-485.0, 500.0, row_h));
    assert!(!is_scroll_at_bottom(-469.9, 500.0, row_h));
    assert!(!is_scroll_at_bottom(0.0, 500.0, row_h));

    assert!(!is_scroll_at_bottom(f32::NAN, 500.0, row_h));
    assert!(!is_scroll_at_bottom(f32::NEG_INFINITY, 500.0, row_h));

    assert!(is_scroll_at_bottom(-499.6, 500.0, 0.0));
    assert!(!is_scroll_at_bottom(-499.0, 500.0, -1.0));
}

#[test]
fn test_resolve_wheel_auto_scroll_gpui_sign_and_snap_back() {
    let row_h = 20.0;
    let max_y = 500.0;

    assert!(!resolve_wheel_auto_scroll(true, 1.0, -499.0, max_y, row_h));
    assert!(!resolve_wheel_auto_scroll(
        false, 12.0, -200.0, max_y, row_h
    ));

    assert!(resolve_wheel_auto_scroll(true, -12.0, -400.0, max_y, row_h));
    assert!(!resolve_wheel_auto_scroll(
        false, -12.0, -400.0, max_y, row_h
    ));
    assert!(resolve_wheel_auto_scroll(
        false, -12.0, -475.0, max_y, row_h
    ));

    assert!(resolve_wheel_auto_scroll(true, 0.0, -100.0, max_y, row_h));
    assert!(!resolve_wheel_auto_scroll(false, 0.0, -490.0, max_y, row_h));
    assert!(resolve_wheel_auto_scroll(
        true,
        f32::NAN,
        -100.0,
        max_y,
        row_h
    ));
    assert!(resolve_wheel_auto_scroll(true, 24.0, 0.0, 0.5, row_h));
    assert!(!resolve_wheel_auto_scroll(false, 24.0, 0.0, 0.0, row_h));
}

#[test]
fn test_compute_trimmed_scroll_y_preserves_anchor_and_clamps_top() {
    assert_eq!(compute_trimmed_scroll_y(-4000.0, 50, 20.0), -3000.0);

    let over = compute_trimmed_scroll_y(-100.0, 50, 20.0);
    assert_eq!(over.to_bits(), 0.0f32.to_bits());

    let exact_zero = compute_trimmed_scroll_y(-0.0, 0, 20.0);
    assert_eq!(exact_zero.to_bits(), 0.0f32.to_bits());

    assert_eq!(compute_trimmed_scroll_y(-500.0, 0, 20.0), -500.0);
    assert_eq!(compute_trimmed_scroll_y(-500.0, 10, 0.0), -500.0);
    assert_eq!(compute_trimmed_scroll_y(-500.0, 10, f32::NAN), -500.0);

    assert_eq!(
        compute_trimmed_scroll_y(f32::NAN, 10, 20.0).to_bits(),
        0.0f32.to_bits()
    );
}

#[test]
fn test_jump_to_live_label_and_pill_visibility() {
    assert_eq!(format_jump_to_live_label(0), "⬇ Jump to live");
    assert_eq!(format_jump_to_live_label(1), "⬇ Jump to live (1 new)");
    assert_eq!(format_jump_to_live_label(42), "⬇ Jump to live (42 new)");
    assert_eq!(format_jump_to_live_label(9999), "⬇ Jump to live (9999 new)");
    assert_eq!(
        format_jump_to_live_label(10_000),
        "⬇ Jump to live (9999+ new)"
    );

    for is_streaming in [false, true] {
        for is_paused in [false, true] {
            for auto_scroll in [false, true] {
                assert_eq!(
                    should_render_jump_to_live_pill(is_streaming, is_paused, auto_scroll),
                    is_streaming && !is_paused && !auto_scroll
                );
            }
        }
    }

    assert_eq!(
        calculate_jump_to_live_bottom_offset(true),
        px(H_SCROLLBAR_TRACK_HEIGHT_PX + 12.0)
    );
    assert_eq!(calculate_jump_to_live_bottom_offset(false), px(14.0));
}

#[test]
fn test_shift_wheel_non_interference_with_auto_scroll() {
    assert!(!should_evaluate_wheel_auto_scroll(true, true, true));
    assert!(!should_evaluate_wheel_auto_scroll(false, true, true));
    assert!(!should_evaluate_wheel_auto_scroll(true, false, true));

    assert!(!should_evaluate_wheel_auto_scroll(false, true, false));
    assert!(!should_evaluate_wheel_auto_scroll(true, false, false));

    assert!(should_evaluate_wheel_auto_scroll(true, true, false));

    let (next_x, restored_y) = compute_shift_horizontal_scroll(-20.0, 24.0, 300.0, -360.0, 800.0);
    assert_eq!(next_x.to_bits(), 0.0f32.to_bits());
    assert_eq!(restored_y, -360.0);
}
