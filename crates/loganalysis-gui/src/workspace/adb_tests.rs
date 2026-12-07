use super::{
    append_stream_chunks_cow, compute_resume_unseen_delta, is_full_reapply_in_flight,
    is_stream_analytics_result_current, should_schedule_stream_analytics,
    trim_filter_result_head_only, LogAnalysisWorkspace, PagedAnalyticsRows, SnapshotPayload,
    StreamAnalyticsJob, ANALYTICS_PAGE_SIZE,
};
use gpui::Context;
use loganalysis_core::{
    ActiveLogSource, CompiledStreamFilters, FileLogBuffer, FilterResult, FilterRule, LogSource,
    ResolvedStyle, StreamLogBuffer,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[test]
fn test_stream_analytics_consolidation_contracts() {
    // Compile-time verification of consolidated analytics dispatcher & call-site methods
    let _: fn(&mut LogAnalysisWorkspace) -> Option<StreamAnalyticsJob> =
        LogAnalysisWorkspace::prepare_stream_analytics_job;
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::spawn_and_apply_stream_analytics;
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::update_analytics_data_async;
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::stop_adb_stream;
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_pause_stream;

    // Verify generation & source-generation staleness checks on StreamAnalyticsJob
    // (CoW Arc clones must remain accepted when source_gen is unchanged)
    let gen_counter = Arc::new(AtomicU64::new(0));
    let src_a = Arc::new(ActiveLogSource::Stream(StreamLogBuffer::default()));

    let gen1 = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
    let res = Arc::new(FilterResult {
        visible_indices: vec![0, 2],
        visible_styles: vec![ResolvedStyle::default(); 2],
        ..Default::default()
    });
    let job = StreamAnalyticsJob {
        src: Arc::clone(&src_a),
        payload: SnapshotPayload::SharedResult(Arc::clone(&res)),
        include_timeline: true,
        analytics_gen: gen1,
        source_gen: 7,
    };
    assert!(job.include_timeline);
    match &job.payload {
        SnapshotPayload::SharedResult(r) => {
            assert_eq!(r.visible_indices, vec![0, 2]);
            assert_eq!(r.visible_styles.len(), 2);
        }
        SnapshotPayload::Paged { .. } => panic!("expected SharedResult"),
    }
    assert_eq!(job.source_gen, 7);

    // Matching analytics_gen & source_gen with active log source permits apply
    assert!(is_stream_analytics_result_current(
        gen_counter.load(Ordering::SeqCst),
        job.analytics_gen,
        7,
        job.source_gen,
        true,
    ));

    // Bumped analytics_gen, bumped source_gen, or missing log_source rejects
    let gen2 = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
    assert!(!is_stream_analytics_result_current(
        gen2,
        job.analytics_gen,
        7,
        job.source_gen,
        true,
    ));
    assert!(!is_stream_analytics_result_current(
        job.analytics_gen,
        job.analytics_gen,
        8,
        job.source_gen,
        true,
    ));
    assert!(!is_stream_analytics_result_current(
        job.analytics_gen,
        job.analytics_gen,
        7,
        job.source_gen,
        false,
    ));
}

#[test]
fn test_is_stream_analytics_result_current_rejects_stale_states() {
    assert!(is_stream_analytics_result_current(5, 5, 11, 11, true));
    assert!(!is_stream_analytics_result_current(6, 5, 11, 11, true));
    assert!(!is_stream_analytics_result_current(5, 5, 12, 11, true));
    assert!(!is_stream_analytics_result_current(5, 5, 11, 11, false));
}

#[test]
fn test_paged_analytics_rows_append_trim_and_cow_sharing() {
    let mut stream = StreamLogBuffer::new(7000, 600);
    let initial_lines: Vec<String> = (0..7000)
        .map(|i| {
            if i % 2 == 0 {
                format!("01-01 00:00:00.000 1 1 E Tag: line_{i}")
            } else {
                format!("01-01 00:00:00.000 1 1 I Tag: line_{i}")
            }
        })
        .collect();
    stream.append_chunk(initial_lines);

    let rules = vec![FilterRule {
        text: "E Tag:".to_string(),
        case_sensitive: true,
        active: true,
        ..Default::default()
    }];
    let compiled = CompiledStreamFilters::new(&rules);
    let mut filter_res = loganalysis_core::execute_filtering(&stream, &rules, true, None, 1)
        .expect("initial filter");
    let mut mirror = PagedAnalyticsRows::rebuild_from_filter_result(&filter_res, 0);
    assert_eq!(mirror.len(), filter_res.visible_indices.len());
    assert_eq!(mirror.pages.len(), 4); // 3500 entries -> 1024 + 1024 + 1024 + 428

    // CoW sharing: cloning mirror shares all page Arcs.
    let snapshot_before_append = mirror.clone();
    assert!(Arc::ptr_eq(
        &snapshot_before_append.pages[0],
        &mirror.pages[0]
    ));
    assert!(Arc::ptr_eq(
        &snapshot_before_append.pages[2],
        &mirror.pages[2]
    ));

    let extra_lines: Vec<String> = (7000..10000)
        .map(|i| {
            if i % 2 == 0 {
                format!("01-01 00:00:01.000 1 1 E Tag: line_{i}")
            } else {
                format!("01-01 00:00:01.000 1 1 I Tag: line_{i}")
            }
        })
        .collect();
    let prev_len = stream.line_count();
    stream.append_chunk(extra_lines);
    let trimmed = stream.trim_if_needed().unwrap_or(0);
    assert_eq!(trimmed, 3000);
    let new_total_trimmed = stream.total_trimmed();
    let catchup_start = prev_len.saturating_sub(trimmed);
    let src = ActiveLogSource::Stream(stream);
    compiled.append_streaming_batch(
        &mut filter_res,
        &src,
        catchup_start..src.line_count(),
        trimmed,
        true,
    );

    mirror.trim_before(new_total_trimmed);
    let prev_mirror_len = mirror.len();
    mirror.append_batch(&filter_res, prev_mirror_len, new_total_trimmed);

    // Page 0 (1024 entries) was dropped and page 1 (1024 entries) was partially trimmed,
    // so original page 2 (now at index 1) must remain CoW-shared with the pre-trim snapshot.
    assert!(Arc::ptr_eq(
        &snapshot_before_append.pages[2],
        &mirror.pages[1]
    ));

    // Snapshot parity matches FilterResult::visible_indices & visible_styles exactly.
    let (mat_indices, mat_styles) = mirror.materialize_local(new_total_trimmed);
    assert_eq!(mat_indices, filter_res.visible_indices);
    assert_eq!(mat_styles, filter_res.visible_styles);
    assert_eq!(mirror.len(), filter_res.visible_indices.len());
    assert_eq!(std::hint::black_box(ANALYTICS_PAGE_SIZE), 1024);

    // Verify filter_result_revision + last_analytics_snapshot skip predicate
    assert!(should_schedule_stream_analytics(None, (1, false)));
    assert!(!should_schedule_stream_analytics(
        Some((1, false)),
        (1, false)
    ));
    assert!(should_schedule_stream_analytics(
        Some((1, false)),
        (1, true)
    ));
    assert!(should_schedule_stream_analytics(
        Some((1, false)),
        (2, false)
    ));
}

#[test]
fn test_compute_resume_unseen_delta_and_pending_gen_lifecycle() {
    use crate::controllers::AdbController;

    // Filtered case: 1000 raw lines flushed, only 12 new visible rows above baseline 50 -> 12
    assert_eq!(compute_resume_unseen_delta(62, 50), 12);
    // Trimmed case where pre_reconcile_visible_len < baseline saturates safely to 0
    assert_eq!(compute_resume_unseen_delta(40, 50), 0);
    assert_eq!(compute_resume_unseen_delta(50, 50), 0);

    let mut adb = AdbController::new();
    adb.is_streaming = true;
    adb.pending_resume_unseen_gen = Some(7);
    adb.record_unseen_live_lines(5);

    adb.clear_unseen_live_lines();
    assert_eq!(adb.unseen_live_lines, 0);
    assert_eq!(adb.pending_resume_unseen_gen, None);

    adb.pending_resume_unseen_gen = Some(9);
    adb.record_unseen_live_lines(11);
    adb.stop_stream();
    assert_eq!(adb.unseen_live_lines, 0);
    assert_eq!(adb.pending_resume_unseen_gen, None);
}

#[test]
fn test_is_full_reapply_in_flight_lifecycle() {
    assert!(!is_full_reapply_in_flight(None, 0));
    assert!(!is_full_reapply_in_flight(None, 7));
    assert!(is_full_reapply_in_flight(Some(7), 7));
    assert!(!is_full_reapply_in_flight(Some(7), 8));
    assert!(!is_full_reapply_in_flight(Some(8), 7));
}

#[test]
fn test_trim_filter_result_head_only_shifts_indices_and_counts() {
    let mut stream = StreamLogBuffer::new(10, 4);
    let initial_lines: Vec<String> = (0..10)
        .map(|i| match i % 3 {
            0 => format!("01-01 00:00:00.000 1 1 E Tag: line_{i}"),
            1 => format!("01-01 00:00:00.000 1 1 W EXCLUDE: line_{i}"),
            _ => format!("01-01 00:00:00.000 1 1 I Tag: line_{i}"),
        })
        .collect();
    stream.append_chunk(initial_lines);

    let include_rule = FilterRule {
        text: "E Tag:".to_string(),
        case_sensitive: true,
        active: true,
        ..Default::default()
    };
    let exclude_rule = FilterRule {
        text: "EXCLUDE:".to_string(),
        case_sensitive: true,
        exclude: true,
        active: true,
        ..Default::default()
    };
    let rules = vec![include_rule.clone(), exclude_rule.clone()];
    let compiled = CompiledStreamFilters::new(&rules);

    let mut res =
        loganalysis_core::execute_filtering(&stream, &rules, true, None, 1).expect("filter");
    assert_eq!(res.visible_indices, vec![0, 3, 6, 9]);
    assert_eq!(res.count_for_rule(&include_rule.id), 4);
    assert_eq!(res.count_for_rule(&exclude_rule.id), 3);

    // trimmed == 0 must be a complete no-op
    let before_noop = res.clone();
    let src_before = ActiveLogSource::Stream(stream.clone());
    trim_filter_result_head_only(&mut res, &src_before, &compiled, 0, true);
    assert_eq!(res.visible_indices, before_noop.visible_indices);
    assert_eq!(res.filter_counts, before_noop.filter_counts);
    assert_eq!(res.total_matched_lines, before_noop.total_matched_lines);

    // Append 4 more lines so 4 head lines (indices 0..4) are trimmed from ring buffer
    let extra_lines: Vec<String> = (10..14)
        .map(|i| format!("01-01 00:00:01.000 1 1 E Tag: line_{i}"))
        .collect();
    stream.append_chunk(extra_lines);
    let trimmed = stream.trim_if_needed().expect("ring buffer trim");
    assert_eq!(trimmed, 4);

    let src_after = ActiveLogSource::Stream(stream.clone());
    trim_filter_result_head_only(&mut res, &src_after, &compiled, trimmed, true);

    // Only surviving pre-new-batch matches (original 6 -> 2, 9 -> 5) remain; new 6..10 not evaluated
    assert_eq!(res.visible_indices, vec![2, 5]);
    assert!(res.visible_indices.windows(2).all(|w| w[0] < w[1]));
    assert!(res
        .visible_indices
        .iter()
        .all(|&idx| idx < src_after.line_count()));
    // Surviving pre-new-batch lines had original indices 4..10 (4=W EXCLUDE, 5=I, 6=E, 7=W EXCLUDE, 8=I, 9=E)
    assert_eq!(res.total_matched_lines, 2);
    assert_eq!(res.count_for_rule(&include_rule.id), 2);
    assert_eq!(res.count_for_rule(&exclude_rule.id), 2);
}

#[test]
fn test_pause_resume_flush_trim_intervening_live_batch_and_reconcile_parity() {
    let mut stream = StreamLogBuffer::new(100, 10);
    let initial_lines: Vec<String> = (0..90)
        .map(|i| {
            if i % 3 == 0 {
                format!("01-01 00:00:00.000 1 1 E Tag: init_{i}")
            } else {
                format!("01-01 00:00:00.000 1 1 I Tag: init_{i}")
            }
        })
        .collect();
    stream.append_chunk(initial_lines);

    let rules = vec![FilterRule {
        text: "E Tag:".to_string(),
        case_sensitive: true,
        active: true,
        ..Default::default()
    }];
    let compiled = CompiledStreamFilters::new(&rules);

    let mut filter_res = loganalysis_core::execute_filtering(&stream, &rules, true, None, 1)
        .expect("initial filter");
    let mut mirror = PagedAnalyticsRows::rebuild_from_filter_result(&filter_res, 0);

    // Pause -> buffer 30 lines, then resume flush into ring buffer -> trims 20 head lines
    let paused_flush: Vec<String> = (90..120)
        .map(|i| {
            if i % 3 == 0 {
                format!("01-01 00:00:01.000 1 1 E Tag: paused_{i}")
            } else {
                format!("01-01 00:00:01.000 1 1 I Tag: paused_{i}")
            }
        })
        .collect();
    stream.append_chunk(paused_flush);
    let resume_trimmed = stream.trim_if_needed().expect("resume trim");
    assert_eq!(resume_trimmed, 20);
    assert_eq!(stream.total_trimmed(), 20);
    assert_eq!(stream.line_count(), 100);

    // Synchronous head-trim on UI thread while async reapply_filters starts
    let src_at_resume = ActiveLogSource::Stream(stream.clone());
    trim_filter_result_head_only(
        &mut filter_res,
        &src_at_resume,
        &compiled,
        resume_trimmed,
        true,
    );
    mirror.trim_before(stream.total_trimmed());

    assert!(filter_res.visible_indices.windows(2).all(|w| w[0] < w[1]));
    assert!(filter_res
        .visible_indices
        .iter()
        .all(|&idx| idx < src_at_resume.line_count()));
    assert_eq!(
        mirror.materialize_local(stream.total_trimmed()),
        (
            filter_res.visible_indices.clone(),
            filter_res.visible_styles.clone()
        )
    );

    // Background full reapply captures snapshot (len=100, trimmed=20)
    let snapshot_len = stream.line_count();
    let snapshot_trimmed = stream.total_trimmed();
    let cancel_gen = 7u64;
    let mut pending_full_reapply_gen = Some(cancel_gen);
    assert!(is_full_reapply_in_flight(
        pending_full_reapply_gen,
        cancel_gen
    ));

    // While background reapply is in flight, an intervening live batch arrives & trims 15 lines
    let live_batch: Vec<String> = (120..135)
        .map(|i| {
            if i % 3 == 0 {
                format!("01-01 00:00:02.000 1 1 E Tag: live_{i}")
            } else {
                format!("01-01 00:00:02.000 1 1 I Tag: live_{i}")
            }
        })
        .collect();
    stream.append_chunk(live_batch);
    let live_trimmed = stream.trim_if_needed().expect("live batch trim");
    assert_eq!(live_trimmed, 15);
    assert_eq!(stream.total_trimmed(), 35);

    let live_src = ActiveLogSource::Stream(stream);
    // Live handler sees full_reapply_in_flight == true: only head-trims, never appends new_lines_range
    if is_full_reapply_in_flight(pending_full_reapply_gen, cancel_gen) {
        trim_filter_result_head_only(&mut filter_res, &live_src, &compiled, live_trimmed, true);
        mirror.trim_before(live_src.total_trimmed());
    }
    assert!(filter_res.visible_indices.windows(2).all(|w| w[0] < w[1]));
    assert!(filter_res
        .visible_indices
        .iter()
        .all(|&idx| idx < live_src.line_count()));
    assert_eq!(
        mirror.materialize_local(live_src.total_trimmed()),
        (
            filter_res.visible_indices.clone(),
            filter_res.visible_styles.clone()
        )
    );

    // Background reapply finishes on snapshot and reconciles against live_src
    let mut snapshot_res =
        loganalysis_core::execute_filtering(&src_at_resume, &rules, true, None, 1)
            .expect("snapshot filter");
    let mut snapshot_mirror =
        PagedAnalyticsRows::rebuild_from_filter_result(&snapshot_res, snapshot_trimmed);

    pending_full_reapply_gen = None;
    assert!(!is_full_reapply_in_flight(
        pending_full_reapply_gen,
        cancel_gen
    ));

    let caught_up = super::super::reconcile_snapshot_filter_result(
        &mut snapshot_res,
        &live_src,
        snapshot_len,
        snapshot_trimmed,
        &compiled,
        true,
    );
    assert!(caught_up);

    let current_total_trimmed = live_src.total_trimmed();
    snapshot_mirror.trim_before(current_total_trimmed);
    let surviving_len = snapshot_mirror.len();
    snapshot_mirror.append_batch(&snapshot_res, surviving_len, current_total_trimmed);

    // Exact, duplicate-free, sorted parity between filter_result, mirror, and full ground truth
    assert!(snapshot_res.visible_indices.windows(2).all(|w| w[0] < w[1]));
    assert!(snapshot_res
        .visible_indices
        .iter()
        .all(|&idx| idx < live_src.line_count()));
    assert_eq!(snapshot_mirror.len(), snapshot_res.visible_indices.len());
    assert_eq!(
        snapshot_mirror.materialize_local(current_total_trimmed),
        (
            snapshot_res.visible_indices.clone(),
            snapshot_res.visible_styles.clone()
        )
    );

    let expected =
        loganalysis_core::execute_filtering(&live_src, &rules, true, None, 1).expect("truth");
    assert_eq!(snapshot_res.visible_indices, expected.visible_indices);
    assert_eq!(snapshot_res.visible_styles, expected.visible_styles);
    assert_eq!(snapshot_res.filter_counts, expected.filter_counts);
    assert_eq!(snapshot_res.rule_counts, expected.rule_counts);
    assert_eq!(
        snapshot_res.total_matched_lines,
        expected.total_matched_lines
    );
}

#[test]
fn test_paged_analytics_rows_new_initial_burst_parity() {
    let rules = vec![FilterRule {
        text: "E Tag:".to_string(),
        case_sensitive: true,
        active: true,
        ..Default::default()
    }];
    let compiled = CompiledStreamFilters::new(&rules);
    let mut filter_res = FilterResult::empty_for_rules(compiled.rules());
    let mut mirror = PagedAnalyticsRows::new();
    assert_eq!(mirror.len(), 0);

    let mut stream = StreamLogBuffer::new(100, 10);
    stream.append_chunk(vec![
        "01-01 00:00:00.000 1 1 I Tag: boot".to_string(),
        "01-01 00:00:00.100 1 1 E Tag: burst_err_1".to_string(),
        "01-01 00:00:00.200 1 1 E Tag: burst_err_2".to_string(),
    ]);
    let src = ActiveLogSource::Stream(stream);
    compiled.append_streaming_batch(&mut filter_res, &src, 0..src.line_count(), 0, true);
    mirror.append_batch(&filter_res, 0, src.total_trimmed());

    assert_eq!(filter_res.visible_indices, vec![1, 2]);
    assert_eq!(mirror.len(), 2);
    assert_eq!(
        mirror.materialize_local(0),
        (filter_res.visible_indices, filter_res.visible_styles)
    );
}

#[test]
fn test_toggle_eps_timeline_and_stream_analytics_snapshot_guards() {
    // Compile-time signature verification that toggle_eps_timeline delegates to update_analytics_data_async
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_eps_timeline;
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_timeline;
    let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::update_analytics_data_async;

    // Initial analytics pass schedules regardless of timeline visibility
    assert!(should_schedule_stream_analytics(None, (0, false)));
    assert!(should_schedule_stream_analytics(None, (0, true)));

    // Toggling timeline ON after a heatmap-only pass at the same filter_result_revision MUST schedule
    let rev = 42;
    assert!(should_schedule_stream_analytics(
        Some((rev, false)),
        (rev, true)
    ));

    // Re-running with identical (filter_result_revision, is_timeline_visible) is deduplicated
    assert!(!should_schedule_stream_analytics(
        Some((rev, true)),
        (rev, true)
    ));
    assert!(!should_schedule_stream_analytics(
        Some((rev, false)),
        (rev, false)
    ));

    // Advancing filter_result_revision during streaming always schedules a fresh pass
    assert!(should_schedule_stream_analytics(
        Some((rev, true)),
        (rev + 1, true)
    ));
    assert!(should_schedule_stream_analytics(
        Some((rev, false)),
        (rev + 1, false)
    ));

    // Generation/source guards reject stale timeline-toggle results superseded by streaming updates
    assert!(is_stream_analytics_result_current(10, 10, 3, 3, true));
    assert!(!is_stream_analytics_result_current(11, 10, 3, 3, true));
    assert!(!is_stream_analytics_result_current(10, 10, 4, 3, true));
    assert!(!is_stream_analytics_result_current(10, 10, 3, 3, false));
}

#[test]
fn test_append_stream_chunks_cow_unique_shared_and_non_stream() {
    // 1. Unique Arc mutates in-place without cloning
    let mut unique = Arc::new(ActiveLogSource::Stream(StreamLogBuffer::new(4, 2)));
    assert_eq!(Arc::strong_count(&unique), 1);
    let ptr_before = Arc::as_ptr(&unique);
    let (new_len, trimmed) = append_stream_chunks_cow(
        &mut unique,
        [
            vec!["line 0".to_string(), "line 1".to_string()],
            vec!["line 2".to_string()],
        ],
    );
    assert_eq!((new_len, trimmed), (3, 0));
    assert_eq!(Arc::as_ptr(&unique), ptr_before);
    assert_eq!(unique.get_line(2).as_deref(), Some("line 2"));

    // 2. Shared Arc performs CoW clone + trim without mutating snapshot
    let snapshot = Arc::clone(&unique);
    assert!(Arc::strong_count(&unique) > 1);
    let (cow_len, cow_trimmed) = append_stream_chunks_cow(
        &mut unique,
        [vec![
            "line 3".to_string(),
            "line 4".to_string(),
            "line 5".to_string(),
        ]],
    );
    assert_eq!(cow_trimmed, 2);
    assert_eq!(cow_len, 4);
    assert!(!Arc::ptr_eq(&snapshot, &unique));
    assert_eq!(snapshot.line_count(), 3);
    assert_eq!(snapshot.total_trimmed(), 0);
    assert_eq!(snapshot.get_line(0).as_deref(), Some("line 0"));
    assert_eq!(snapshot.get_line(1).as_deref(), Some("line 1"));
    assert_eq!(snapshot.get_line(2).as_deref(), Some("line 2"));
    assert_eq!(unique.line_count(), 4);
    assert_eq!(unique.total_trimmed(), 2);
    assert_eq!(unique.get_line(0).as_deref(), Some("line 2"));
    assert_eq!(unique.get_line(3).as_deref(), Some("line 5"));

    // 3. Non-stream source (File) returns (0, 0) without mutation
    let mut tmp = tempfile::NamedTempFile::new().expect("create temp file");
    std::io::Write::write_all(&mut tmp, b"file line 0\n").unwrap();
    std::io::Write::flush(&mut tmp).unwrap();
    let mut file_src = Arc::new(ActiveLogSource::File(
        FileLogBuffer::open_heap(tmp.path()).expect("open_heap"),
    ));
    let file_ptr = Arc::as_ptr(&file_src);
    let res = append_stream_chunks_cow(&mut file_src, [vec!["ignored".to_string()]]);
    assert_eq!(res, (0, 0));
    assert_eq!(Arc::as_ptr(&file_src), file_ptr);
    assert_eq!(file_src.line_count(), 1);
}
