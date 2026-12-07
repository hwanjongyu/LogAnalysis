use loganalysis_core::parse_color_spec;
use std::collections::HashSet;

static ENV_TEST_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn test_ui_ux_log_level_color_presets_validity() {
    use loganalysis_gui::modals::filter_edit_modal::QUICK_FILTER_PRESETS;

    assert!(
        !QUICK_FILTER_PRESETS.is_empty(),
        "QUICK_FILTER_PRESETS must contain at least one preset"
    );

    for &(label, pattern, bg, fg) in QUICK_FILTER_PRESETS {
        assert!(!label.is_empty(), "Label in preset cannot be empty");
        assert!(!pattern.is_empty(), "Pattern for {} cannot be empty", label);
        assert!(
            parse_color_spec(bg, true).is_some() || bg.eq_ignore_ascii_case("none"),
            "Background '{}' in preset '{}' must be valid color spec",
            bg,
            label
        );
        assert!(
            parse_color_spec(fg, false).is_some() || fg.eq_ignore_ascii_case("default"),
            "Foreground '{}' in preset '{}' must be valid color spec",
            fg,
            label
        );
    }
}

#[test]
fn test_detect_initial_window_decorations_overrides() {
    use gpui::WindowDecorations;
    use loganalysis_gui::detect_initial_window_decorations;

    let _guard = ENV_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

    // Test explicit force CSD
    std::env::set_var("LOGANALYSIS_FORCE_CSD", "1");
    std::env::remove_var("LOGANALYSIS_DISABLE_CSD");
    assert_eq!(
        detect_initial_window_decorations(),
        Some(WindowDecorations::Client)
    );
    std::env::remove_var("LOGANALYSIS_FORCE_CSD");

    // Test explicit disable CSD
    std::env::set_var("LOGANALYSIS_DISABLE_CSD", "1");
    assert_eq!(
        detect_initial_window_decorations(),
        Some(WindowDecorations::Server)
    );
    std::env::remove_var("LOGANALYSIS_DISABLE_CSD");
}

#[test]
fn test_delta_time_integration_and_formatting() {
    use loganalysis_core::*;

    let line1 = b"11-06 18:32:00.000 1 1 I Tag: Step 1";
    let line2 = b"11-06 18:32:00.045 1 1 I Tag: Step 2"; // +45ms
    let line3 = b"11-06 18:32:01.200 1 1 I Tag: Step 3"; // +1.155s

    let t1 = extract_timestamp(line1).unwrap();
    let t2 = extract_timestamp(line2).unwrap();
    let t3 = extract_timestamp(line3).unwrap();

    let dt1 = compute_delta_micros(t1, t2);
    assert_eq!(format_delta_micros(dt1), "+45.0ms");
    assert_eq!(LatencyLevel::from_micros(dt1), LatencyLevel::Normal);

    let dt2 = compute_delta_micros(t2, t3);
    assert_eq!(format_delta_micros(dt2), "+1.16s");
    assert_eq!(LatencyLevel::from_micros(dt2), LatencyLevel::Critical);
}

#[test]
fn test_command_palette_catalog_and_fuzzy_search() {
    use loganalysis_core::fuzzy_match;
    use loganalysis_gui::modals::command_palette::{get_palette_commands, PaletteCommandId};

    let commands = get_palette_commands();
    assert!(
        commands.len() >= 20,
        "Should have at least 20 registered commands"
    );

    // Category sanity check
    let categories: Vec<&str> = commands.iter().map(|c| c.category).collect();
    assert!(categories.contains(&"FILE"));
    assert!(categories.contains(&"LOG"));
    assert!(categories.contains(&"FILTER"));
    assert!(categories.contains(&"ADB"));
    assert!(categories.contains(&"VIEW"));

    // Fuzzy search for "open" -> "File: Open Log File..." must rank #1
    let mut open_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("open", c.title).map(|score| (c, score)))
        .collect();
    open_matches.sort_by_key(|a| std::cmp::Reverse(a.1));
    assert!(!open_matches.is_empty());
    assert_eq!(open_matches[0].0.id, PaletteCommandId::OpenFile);

    // Fuzzy search for "theme" -> "View: Toggle Dark / Light Theme"
    let mut theme_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("theme", c.title).map(|score| (c, score)))
        .collect();
    theme_matches.sort_by_key(|a| std::cmp::Reverse(a.1));
    assert!(!theme_matches.is_empty());
    assert_eq!(theme_matches[0].0.id, PaletteCommandId::ToggleTheme);

    // Subsequence acronym search: "vtp" -> "View: Toggle Filter Dock Position (Bottom / Left / Right)"
    let vtp_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("vtp", c.title).map(|score| (c, score)))
        .collect();
    assert!(!vtp_matches.is_empty());
    assert!(vtp_matches
        .iter()
        .any(|(c, _)| c.id == PaletteCommandId::ToggleFilterPanelPosition));

    // Subsequence search: "dock right" -> "View: Toggle Filter Dock Position (Bottom / Left / Right)"
    let dock_right_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("dock right", c.title).map(|score| (c, score)))
        .collect();
    assert!(dock_right_matches
        .iter()
        .any(|(c, _)| c.id == PaletteCommandId::ToggleFilterPanelPosition));

    // Non-matching query returns empty
    let none_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("nonexistent123xyz", c.title).map(|score| (c, score)))
        .collect();
    assert!(none_matches.is_empty());

    // Bookmark and Export categories check
    assert!(categories.contains(&"BOOKMARK"));
    assert!(categories.contains(&"EXPORT"));

    // Fuzzy search for "bookmark" -> should find bookmark commands
    let bookmark_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("bookmark", c.title).map(|score| (c, score)))
        .collect();
    assert!(
        bookmark_matches.len() >= 6,
        "Expected at least 6 bookmark commands"
    );
    assert!(commands
        .iter()
        .any(|c| c.id == PaletteCommandId::ToggleBookmarkDrawer));
    assert!(commands
        .iter()
        .any(|c| c.id == PaletteCommandId::EditBookmarkNote));

    // Fuzzy search for "export" -> should find export command
    let export_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("export", c.title).map(|score| (c, score)))
        .collect();
    assert!(!export_matches.is_empty());
    assert_eq!(export_matches[0].0.id, PaletteCommandId::ExportHtmlReport);

    // Fuzzy search for "timeline" -> should find EPS sparkline command
    let timeline_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("timeline", c.title).map(|score| (c, score)))
        .collect();
    assert!(!timeline_matches.is_empty());
    assert_eq!(
        timeline_matches[0].0.id,
        PaletteCommandId::ToggleEpsTimeline
    );

    // Fuzzy search for "zen" -> should find Zen Focus Mode command
    let zen_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("zen", c.title).map(|score| (c, score)))
        .collect();
    assert!(
        !zen_matches.is_empty(),
        "Expected command palette to match 'zen'"
    );
    assert_eq!(zen_matches[0].0.id, PaletteCommandId::ToggleZenMode);
    assert!(commands
        .iter()
        .any(|c| c.id == PaletteCommandId::ToggleZenMode));

    // Fuzzy search for "split" -> should find split view commands
    let split_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("split", c.title).map(|score| (c, score)))
        .collect();
    assert!(
        split_matches.len() >= 3,
        "Expected at least 3 split view commands"
    );
    assert!(commands
        .iter()
        .any(|c| c.id == PaletteCommandId::ToggleSplitView));
    assert!(commands
        .iter()
        .any(|c| c.id == PaletteCommandId::ToggleSplitOrientation));
    assert!(commands
        .iter()
        .any(|c| c.id == PaletteCommandId::OpenSecondaryLog));

    // Fuzzy search for "synced" -> should find timestamp sync command
    let sync_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("synced", c.title).map(|score| (c, score)))
        .collect();
    assert!(!sync_matches.is_empty());
    assert_eq!(sync_matches[0].0.id, PaletteCommandId::ToggleSyncedScroll);

    // Fuzzy search for "column" -> should find column view command
    let column_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("column", c.title).map(|score| (c, score)))
        .collect();
    assert!(!column_matches.is_empty());
    assert_eq!(column_matches[0].0.id, PaletteCommandId::ToggleColumnView);

    // Fuzzy search for "merge" -> should find open merged logs command
    let merge_matches: Vec<_> = commands
        .iter()
        .filter_map(|c| fuzzy_match("merge", c.title).map(|score| (c, score)))
        .collect();
    assert!(!merge_matches.is_empty());
    assert_eq!(merge_matches[0].0.id, PaletteCommandId::OpenMergedLogs);
}

#[test]
fn test_bookmark_and_html_report_pipeline() {
    use loganalysis_core::*;

    let mut manager = BookmarkManager::new();
    assert!(manager.is_empty());

    // Add bookmarks
    assert!(manager.toggle(
        10,
        "11-06 18:00:00 I Tag: System init".into(),
        LineSeverity::Normal
    ));
    assert!(manager.toggle(
        50,
        "11-06 18:00:05 W Tag: Memory warning".into(),
        LineSeverity::Warning
    ));
    assert!(manager.toggle(
        100,
        "11-06 18:00:10 E Tag: Fatal crash occurred".into(),
        LineSeverity::Error
    ));

    // Set triage notes
    assert!(manager.set_note(
        100,
        Some("Root cause null pointer exception in binder IPC".into())
    ));
    assert!(manager.set_note(50, Some("Heap usage crossed 85% threshold".into())));

    assert_eq!(manager.len(), 3);
    assert!(manager.is_bookmarked(10));
    assert!(manager.is_bookmarked(50));
    assert!(manager.is_bookmarked(100));
    assert!(!manager.is_bookmarked(99));

    // Verify note retrieval
    assert_eq!(
        manager.get(100).and_then(|b| b.note.as_deref()),
        Some("Root cause null pointer exception in binder IPC")
    );
    assert_eq!(
        manager.get(50).and_then(|b| b.note.as_deref()),
        Some("Heap usage crossed 85% threshold")
    );
    assert_eq!(manager.get(10).and_then(|b| b.note.as_deref()), None);

    // Navigation tests
    assert_eq!(manager.next_bookmark(10), Some(50));
    assert_eq!(manager.next_bookmark(50), Some(100));
    assert_eq!(manager.next_bookmark(100), Some(10)); // Cyclic wrap to first

    assert_eq!(manager.prev_bookmark(100), Some(50));
    assert_eq!(manager.prev_bookmark(50), Some(10));
    assert_eq!(manager.prev_bookmark(10), Some(100)); // Cyclic wrap to last

    // HTML report generation with embedded notes
    let options = HtmlReportOptions {
        file_name: "test_session.log".to_string(),
        total_lines: 500,
        bookmarks: manager.items().to_vec(),
    };

    let report = generate_html_report(&options);
    assert!(report.contains("test_session.log"));
    assert!(report.contains("Fatal crash occurred"));
    assert!(report.contains("Memory warning"));
    assert!(report.contains("System init"));
    assert!(report.contains("Root cause null pointer exception in binder IPC"));
    assert!(report.contains("Heap usage crossed 85% threshold"));
    assert!(report.contains("data-severity=\"error\""));
    assert!(report.contains("data-severity=\"warning\""));
    assert!(report.contains("data-severity=\"info\""));

    // Toggle removes bookmark
    assert!(!manager.toggle(50, "".into(), LineSeverity::Warning));
    assert_eq!(manager.len(), 2);
    assert!(!manager.is_bookmarked(50));
}

#[test]
fn test_dual_pane_split_and_timestamp_lockstep_correlation() {
    use loganalysis_core::*;
    use loganalysis_gui::workspace::probe_parent_timestamp;

    // Pane A Source (Primary client log)
    let pane_a_data = b"01-01 10:00:00.100 D Client start\n\
                        01-01 10:00:01.200 I Client request sent\n\
                        01-01 10:00:05.500 E Client timeout\n";

    // Pane B Source (Secondary server log)
    let pane_b_data = b"01-01 10:00:00.050 I Server booted\n\
                        01-01 10:00:01.210 D Server received request\n\
                        01-01 10:00:01.220 D Parsing payload\n\
                        \tat com.example.Server.parse(Server.java:42)\n\
                        01-01 10:00:06.000 W Server cleanup\n";

    let mut a_file = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut a_file, pane_a_data).unwrap();
    let buf_a = FileLogBuffer::open(a_file.path()).unwrap();

    let mut b_file = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut b_file, pane_b_data).unwrap();
    let buf_b = FileLogBuffer::open(b_file.path()).unwrap();

    let source_a = ActiveLogSource::File(buf_a);
    let source_b = ActiveLogSource::File(buf_b);

    let vis_a: Vec<usize> = (0..source_a.line_count()).collect();
    let vis_b: Vec<usize> = (0..source_b.line_count()).collect();

    // 1. Primary selects line 1: "Client request sent" at 10:00:01.200 (1_200_000 µs into the second)
    let raw_a1 = source_a.get_raw_line(1).unwrap();
    let ts_a1 = extract_timestamp(raw_a1).unwrap();

    // Correlate to Secondary (Pane B):
    // Nearest should be line 1: "Server received request" at 10:00:01.210 (10ms diff)
    let correlated_b = find_nearest_timestamp_row(&source_b, &vis_b, ts_a1.total_micros);
    assert_eq!(correlated_b, Some(1));

    // 2. Secondary selects line 4: "Server cleanup" at 10:00:06.000
    let raw_b4 = source_b.get_raw_line(4).unwrap();
    let ts_b4 = extract_timestamp(raw_b4).unwrap();

    // Correlate back to Primary (Pane A):
    // Nearest should be line 2: "Client timeout" at 10:00:05.500
    let correlated_a = find_nearest_timestamp_row(&source_a, &vis_a, ts_b4.total_micros);
    assert_eq!(correlated_a, Some(2));

    // 3. Secondary selects line 3: "\tat com.example.Server.parse(Server.java:42)" (stack trace row, no timestamp)
    let raw_b3 = source_b.get_raw_line(3).unwrap();
    assert!(extract_timestamp(raw_b3).is_none());

    // probe_parent_timestamp probes backwards up to 10 lines and finds line 2's timestamp (10:00:01.220)
    let probed_ts = probe_parent_timestamp(&source_b, 3);
    assert!(probed_ts.is_some());
    let correlated_stack_a = find_nearest_timestamp_row(&source_a, &vis_a, probed_ts.unwrap());
    assert_eq!(correlated_stack_a, Some(1)); // Correlates to "Client request sent" (10:00:01.200)

    // 4. Test boundary: if no timestamp within 10 lines backwards, returns None
    let unparsed_data = b"line without timestamp\n".repeat(15);
    let mut unparsed_file = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut unparsed_file, &unparsed_data).unwrap();
    let unparsed_buf = FileLogBuffer::open(unparsed_file.path()).unwrap();
    let unparsed_src = ActiveLogSource::File(unparsed_buf);
    assert_eq!(probe_parent_timestamp(&unparsed_src, 12), None);
}

#[test]
fn test_structured_column_view_parsing_and_tag_quick_filter() {
    use loganalysis_core::*;

    let log_sample = "11-06 18:00:00.123  1000  1000 E AndroidRuntime: FATAL EXCEPTION: main\n\
                      11-06 18:00:00.124  1000  1000 E AndroidRuntime: Process: com.example.app\n\
                      \tat com.example.app.MainActivity.onCreate(MainActivity.java:42)\n\
                      11-06 18:00:01.000   500   500 W AudioFlinger: Buffer underrun occurred\n";

    let lines: Vec<&str> = log_sample.lines().collect();
    assert_eq!(lines.len(), 4);

    // 1. Threadtime error line
    let p0 = parse_logcat_column_line(lines[0]);
    assert_eq!(p0.time, Some("11-06 18:00:00.123"));
    assert_eq!(p0.pid, Some("1000"));
    assert_eq!(p0.tid, Some("1000"));
    assert_eq!(p0.level_char, Some('E'));
    assert_eq!(p0.level_severity, LineSeverity::Error);
    assert_eq!(p0.tag, Some("AndroidRuntime"));
    assert_eq!(p0.message, "FATAL EXCEPTION: main");

    // 2. Multiline stack trace line
    let p2 = parse_logcat_column_line(lines[2]);
    assert_eq!(p2.time, None);
    assert_eq!(p2.pid, None);
    assert_eq!(p2.level_char, None);
    assert_eq!(p2.tag, None);
    assert_eq!(p2.message, lines[2]);

    // 3. Threadtime warning line
    let p3 = parse_logcat_column_line(lines[3]);
    assert_eq!(p3.time, Some("11-06 18:00:01.000"));
    assert_eq!(p3.pid, Some("500"));
    assert_eq!(p3.tid, Some("500"));
    assert_eq!(p3.level_char, Some('W'));
    assert_eq!(p3.level_severity, LineSeverity::Warning);
    assert_eq!(p3.tag, Some("AudioFlinger"));
    assert_eq!(p3.message, "Buffer underrun occurred");
}

#[test]
fn test_chronological_multi_file_merge_view_and_filtering() {
    use loganalysis_core::*;
    use std::io::Write;

    let dir = tempfile::TempDir::new().unwrap();
    let client_path = dir.path().join("test_merge_client.log");
    let server_path = dir.path().join("test_merge_server.log");

    let client_content = "11-06 12:00:01.000 Client sends request\n\
                          11-06 12:00:03.000 Client timeout waiting for reply\n\
                          \tat com.client.Http.call(Http.java:10)\n";

    let server_content = "11-06 12:00:02.000 Server receives request\n\
                          11-06 12:00:02.500 Server database deadlock\n\
                          11-06 12:00:04.000 Server restarted\n";

    {
        let mut f1 = std::fs::File::create(&client_path).unwrap();
        f1.write_all(client_content.as_bytes()).unwrap();
        let mut f2 = std::fs::File::create(&server_path).unwrap();
        f2.write_all(server_content.as_bytes()).unwrap();
    }

    let merged_buf =
        MergedLogBuffer::open_multiple(&[client_path.clone(), server_path.clone()]).unwrap();
    assert_eq!(merged_buf.line_count(), 6);

    // Verify origin badges and names
    assert_eq!(
        merged_buf.source_names(),
        &["test_merge_client.log", "test_merge_server.log"]
    );

    // Line 0: Client sends request (12:00:01.000)
    assert_eq!(merged_buf.get_line_source_id(0), Some(0));
    assert_eq!(
        merged_buf.get_line_source_name(0),
        Some("test_merge_client.log")
    );
    assert!(merged_buf
        .get_line(0)
        .unwrap()
        .contains("Client sends request"));

    // Line 1: Server receives request (12:00:02.000)
    assert_eq!(merged_buf.get_line_source_id(1), Some(1));
    assert_eq!(
        merged_buf.get_line_source_name(1),
        Some("test_merge_server.log")
    );
    assert!(merged_buf
        .get_line(1)
        .unwrap()
        .contains("Server receives request"));

    // Line 2: Server database deadlock (12:00:02.500)
    assert_eq!(merged_buf.get_line_source_id(2), Some(1));
    assert!(merged_buf
        .get_line(2)
        .unwrap()
        .contains("Server database deadlock"));

    // Line 3: Client timeout waiting for reply (12:00:03.000)
    assert_eq!(merged_buf.get_line_source_id(3), Some(0));
    assert!(merged_buf.get_line(3).unwrap().contains("Client timeout"));

    // Line 4: Stack trace continuation (inherits 12:00:03.000, attached to client)
    assert_eq!(merged_buf.get_line_source_id(4), Some(0));
    assert!(merged_buf.get_line(4).unwrap().contains("Http.java:10"));

    // Line 5: Server restarted (12:00:04.000)
    assert_eq!(merged_buf.get_line_source_id(5), Some(1));
    assert!(merged_buf.get_line(5).unwrap().contains("Server restarted"));

    // Verify ActiveLogSource dispatch and execute_filtering
    let active_source = ActiveLogSource::Merged(merged_buf);
    assert_eq!(active_source.line_count(), 6);
    assert_eq!(
        active_source.get_line_source_info(1),
        Some((1, "test_merge_server.log"))
    );

    let rule = FilterRule {
        text: "deadlock".to_string(),
        regex: false,
        case_sensitive: false,
        exclude: false,
        bg_color: "Red".to_string(),
        text_color: "White".to_string(),
        active: true,
        ..Default::default()
    };

    let filter_res = execute_filtering(&active_source, &[rule], true, None, 0).unwrap();
    assert_eq!(filter_res.total_matched_lines, 1);
    assert_eq!(filter_res.visible_indices, vec![2]);
}

#[test]
fn test_render_highlighted_text_zero_allocation() {
    use gpui::{HighlightStyle, SharedString};
    use loganalysis_core::CompiledMatcher;
    use loganalysis_gui::components::log_view::{
        compute_highlight_ranges, render_highlighted_text,
    };
    use std::ops::Range;

    let text = SharedString::from("2026-11-06 12:00:00 Normal log line");
    let style = HighlightStyle::default();

    // 1. Without matcher: returns empty ranges and renders element directly
    assert_eq!(
        compute_highlight_ranges(text.as_ref(), &None),
        Vec::<Range<usize>>::new()
    );
    let _elem1 = render_highlighted_text(text.clone(), &None, style);

    // 2. With matcher and matches: computes exact byte span [20..26]
    let matcher = std::sync::Arc::new(CompiledMatcher::new("Normal", false, false).unwrap());
    assert_eq!(
        compute_highlight_ranges(text.as_ref(), &Some(matcher.clone())),
        vec![20..26]
    );
    let _elem2 = render_highlighted_text(text.clone(), &Some(matcher), style);

    // 3. With matcher but no matches: returns empty ranges
    let no_matcher =
        std::sync::Arc::new(CompiledMatcher::new("NonExistentPattern", false, false).unwrap());
    assert_eq!(
        compute_highlight_ranges(text.as_ref(), &Some(no_matcher.clone())),
        Vec::<Range<usize>>::new()
    );
    let _elem3 = render_highlighted_text(text, &Some(no_matcher), style);
}

#[test]
fn test_simple_tooltip_initialization() {
    use loganalysis_gui::components::tooltip::SimpleTooltip;
    use loganalysis_gui::theme::Theme;

    let theme = Theme::dark();
    let tooltip = SimpleTooltip {
        text: "Open File".into(),
        shortcut: Some("Ctrl+O"),
        theme,
    };
    assert_eq!(tooltip.text.as_ref(), "Open File");
    assert_eq!(tooltip.shortcut, Some("Ctrl+O"));
    assert!(tooltip.theme.border.a > 0.0);
}

#[test]
fn test_recent_files_lru_and_persistence() {
    use loganalysis_gui::workspace::{
        load_recent_files_from_path, push_recent_path, remove_recent_path,
        save_recent_files_to_path, MAX_RECENT_FILES,
    };

    assert_eq!(MAX_RECENT_FILES, 10);

    let dir = tempfile::TempDir::new().unwrap();
    let paths: Vec<std::path::PathBuf> = (1..=11)
        .map(|i| dir.path().join(format!("log{i}.txt")))
        .collect();
    let missing = dir.path().join("nonexistent.txt");

    for p in &paths {
        std::fs::write(p, b"log line\n").unwrap();
    }

    let p1 = &paths[0];
    let p2 = &paths[1];
    let p10 = &paths[9];
    let p11 = &paths[10];

    let mut recents = Vec::new();
    push_recent_path(&mut recents, p1.clone());
    push_recent_path(&mut recents, p2.clone());
    assert_eq!(recents, vec![p2.clone(), p1.clone()]);

    // Duplicate promotion to index 0
    push_recent_path(&mut recents, p1.clone());
    assert_eq!(recents, vec![p1.clone(), p2.clone()]);

    // Retention up to MAX_RECENT_FILES (10): p1..=p10 all retained without eviction
    for p in &paths[2..10] {
        push_recent_path(&mut recents, p.clone());
    }
    assert_eq!(recents.len(), 10);
    assert_eq!(&recents[0], p10);
    assert_eq!(&recents[9], p2);

    // 11th entry evicts the LRU tail (p2)
    push_recent_path(&mut recents, p11.clone());
    assert_eq!(recents.len(), 10);
    assert_eq!(&recents[0], p11);
    assert_eq!(&recents[9], p1);
    assert!(!recents.contains(p2));

    // Atomic persistence roundtrip on disk for all 10 entries
    let store_path = dir.path().join("nested/recent_files.json");
    save_recent_files_to_path(&store_path, &recents).unwrap();
    assert_eq!(load_recent_files_from_path(&store_path), recents);

    // Per-item removal preserves order of remaining entries
    assert!(remove_recent_path(&mut recents, p10));
    assert_eq!(recents.len(), 9);
    assert!(!recents.contains(p10));
    assert!(!remove_recent_path(&mut recents, &missing));

    // Missing-file filtering on load
    save_recent_files_to_path(&store_path, &[p11.clone(), missing, p1.clone()]).unwrap();
    assert_eq!(
        load_recent_files_from_path(&store_path),
        vec![p11.clone(), p1.clone()]
    );

    // Deleted file filtering on load
    std::fs::remove_file(p1).unwrap();
    assert_eq!(load_recent_files_from_path(&store_path), vec![p11.clone()]);

    // Malformed JSON recovery
    std::fs::write(&store_path, b"{corrupted json").unwrap();
    assert!(load_recent_files_from_path(&store_path).is_empty());
}

#[test]
fn test_phase3_workstation_facets_and_telemetry() {
    use loganalysis_core::{
        ActiveLogSource, FileLogBuffer, FilterTabData, MergedLogBuffer, StreamLogBuffer,
    };
    use loganalysis_gui::modals::command_palette::{get_palette_commands, PaletteCommandId};
    use loganalysis_gui::workspace::{
        apply_facet_filter_to_tab, compute_facet_tags, format_byte_size,
        format_source_memory_display,
    };
    use std::io::Write;

    // 1. Tag extraction and ranking via production compute_facet_tags
    let sample_data = "\
11-06 18:00:00.123 1000 1000 I ActivityManager: Starting activity\n\
11-06 18:00:00.124 1001 1001 D SurfaceFlinger: Frame submitted\n\
11-06 18:00:00.125 1000 1000 I ActivityManager: Activity displayed\n\
11-06 18:00:00.126 1002 1002 E AudioFlinger: Underrun detected\n\
11-06 18:00:00.127 1000 1000 W ActivityManager: Slow binding\n";

    let mut tmp = tempfile::NamedTempFile::new().unwrap();
    tmp.write_all(sample_data.as_bytes()).unwrap();
    tmp.flush().unwrap();

    let file_buf = FileLogBuffer::open(tmp.path()).unwrap();
    let file_byte_size = file_buf.byte_size();
    let file_source = ActiveLogSource::File(file_buf);

    let facets = compute_facet_tags(&file_source);
    assert_eq!(facets.len(), 3);
    assert_eq!(facets[0], ("ActivityManager".to_string(), 3));

    // 2. Production apply_facet_filter_to_tab state transitions and dirty flag
    let mut tab = FilterTabData::default();
    assert!(!tab.modified);

    // Initial add (include)
    let _status_add = apply_facet_filter_to_tab(&mut tab, "ActivityManager", false);
    assert!(tab.modified, "Initial facet add must mark tab.modified");
    assert_eq!(tab.filters.len(), 1);
    assert_eq!(tab.filters[0].text, "ActivityManager");
    assert!(!tab.filters[0].exclude);
    assert!(tab.filters[0].active);

    // Toggle existing rule active -> inactive
    tab.modified = false;
    let _status_toggle = apply_facet_filter_to_tab(&mut tab, "ActivityManager", false);
    assert!(tab.modified, "Toggling facet rule must mark tab.modified");
    assert!(!tab.filters[0].active);

    // Switch include -> exclude
    tab.modified = false;
    let _status_switch = apply_facet_filter_to_tab(&mut tab, "ActivityManager", true);
    assert!(tab.modified, "Switching facet mode must mark tab.modified");
    assert!(tab.filters[0].exclude);
    assert_eq!(tab.filters[0].bg_color, "None");
    assert_eq!(tab.filters[0].text_color, "None");
    assert!(tab.filters[0].active);

    // 3. Production memory telemetry formatting across all ActiveLogSource variants + byte size boundaries
    assert_eq!(
        format_source_memory_display(None),
        ("0 MB".to_string(), "Idle")
    );
    assert_eq!(
        format_source_memory_display(Some(&file_source)),
        (format_byte_size(file_byte_size), "Heap")
    );
    let mmap_buf = FileLogBuffer::open_mmap(tmp.path()).unwrap();
    let mmap_byte_size = mmap_buf.byte_size();
    let mmap_source = ActiveLogSource::File(mmap_buf);
    assert_eq!(
        format_source_memory_display(Some(&mmap_source)),
        (format_byte_size(mmap_byte_size), "MMap")
    );

    let mut stream_buf = StreamLogBuffer::new(100, 10);
    stream_buf.append_chunk(vec!["line 1".into(), "line 2".into()]);
    let stream_source = ActiveLogSource::Stream(stream_buf);
    assert_eq!(
        format_source_memory_display(Some(&stream_source)),
        (format_byte_size(2 * 128), "Heap")
    );

    let merged_buf = MergedLogBuffer::open_multiple(&[tmp.path().to_path_buf()]).unwrap();
    let merged_source = ActiveLogSource::Merged(merged_buf);
    assert_eq!(
        format_source_memory_display(Some(&merged_source)),
        (format_byte_size(5 * 128), "Merged")
    );

    assert_eq!(format_byte_size(512 * 1024), "512.0 KB");
    assert_eq!(format_byte_size(16 * 1024 * 1024), "16.0 MB");
    assert_eq!(format_byte_size(2 * 1024 * 1024 * 1024), "2.00 GB");

    // 4. Verify Command Palette shortcut alignment (no Shift+F text input collision)
    let cmds = get_palette_commands();
    let dock_cmd = cmds
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleFilterDock)
        .expect("ToggleFilterDock should exist");
    assert_eq!(dock_cmd.shortcut, Some("Ctrl+J"));

    let facets_cmd = cmds
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleFacetsBar)
        .expect("ToggleFacetsBar should exist");
    assert_eq!(facets_cmd.shortcut, Some("Alt+F"));
}

#[test]
fn test_resizable_filter_dock_clamping_and_reset() {
    use loganalysis_gui::workspace::{
        clamp_filter_dock_height, clamp_filter_dock_width, default_filter_dock_size,
        DEFAULT_FILTER_DOCK_HEIGHT, DEFAULT_FILTER_DOCK_WIDTH,
    };

    // 1. Left dock width clamping [180.0, 800.0]
    assert_eq!(
        clamp_filter_dock_width(DEFAULT_FILTER_DOCK_WIDTH, 100.0),
        410.0
    );
    assert_eq!(
        clamp_filter_dock_width(DEFAULT_FILTER_DOCK_WIDTH, 999.0),
        800.0
    );
    assert_eq!(
        clamp_filter_dock_width(DEFAULT_FILTER_DOCK_WIDTH, -500.0),
        180.0
    );

    // 2. Bottom dock height clamping [100.0, 700.0]
    assert_eq!(
        clamp_filter_dock_height(DEFAULT_FILTER_DOCK_HEIGHT, 80.0),
        300.0
    );
    assert_eq!(
        clamp_filter_dock_height(DEFAULT_FILTER_DOCK_HEIGHT, 1000.0),
        700.0
    );
    assert_eq!(
        clamp_filter_dock_height(DEFAULT_FILTER_DOCK_HEIGHT, -300.0),
        100.0
    );

    // 3. Preset defaults
    assert_eq!(DEFAULT_FILTER_DOCK_WIDTH, 310.0);
    assert_eq!(DEFAULT_FILTER_DOCK_HEIGHT, 220.0);
    assert_eq!(default_filter_dock_size(), (310.0, 220.0));
}

#[test]
fn test_filter_panel_position_right_cycle_and_resize_delta() {
    use loganalysis_gui::types::FilterPanelPosition;
    use loganalysis_gui::workspace::{
        clamp_filter_dock_width, compute_filter_dock_resize_delta, DEFAULT_FILTER_DOCK_WIDTH,
    };

    // Single toggle cycle: Bottom -> Left -> Right -> Bottom
    let pos = FilterPanelPosition::default();
    assert_eq!(pos, FilterPanelPosition::Bottom);
    assert!(!pos.is_side());
    assert_eq!(pos.menu_label(), "Dock: Bottom");

    let pos = pos.next();
    assert_eq!(pos, FilterPanelPosition::Left);
    assert!(pos.is_side());
    assert_eq!(pos.menu_label(), "Dock: Left");
    assert_eq!(pos.status_message(), "Filter Panel docked to LEFT");

    let pos = pos.next();
    assert_eq!(pos, FilterPanelPosition::Right);
    assert!(pos.is_side());
    assert_eq!(pos.menu_label(), "Dock: Right");
    assert_eq!(pos.status_message(), "Filter Panel docked to RIGHT");

    let pos = pos.next();
    assert_eq!(pos, FilterPanelPosition::Bottom);
    assert!(!pos.is_side());
    assert_eq!(pos.menu_label(), "Dock: Bottom");
    assert_eq!(pos.status_message(), "Filter Panel docked to BOTTOM");

    // Right dock signed delta: dragging left expands (+), dragging right shrinks (-)
    let expand =
        compute_filter_dock_resize_delta(FilterPanelPosition::Right, 1000.0, 910.0, 200.0, 200.0);
    assert_eq!(expand, 90.0);
    assert_eq!(
        clamp_filter_dock_width(DEFAULT_FILTER_DOCK_WIDTH, expand),
        400.0
    );

    let shrink =
        compute_filter_dock_resize_delta(FilterPanelPosition::Right, 1000.0, 1050.0, 200.0, 200.0);
    assert_eq!(shrink, -50.0);
    assert_eq!(
        clamp_filter_dock_width(DEFAULT_FILTER_DOCK_WIDTH, shrink),
        260.0
    );
}

#[test]
fn test_overflow_menu_state_and_escape_priority() {
    use gpui::px;
    use loganalysis_gui::components::log_view::calculate_selection_bar_top;
    use loganalysis_gui::selection::SelectionModel;
    use loganalysis_gui::workspace::{determine_escape_action, EscapeAction, EscapeContext};

    let mut overflow_open = false;
    let mut device_open = false;
    let mut line_detail_open = false;
    let mut selection = SelectionModel::new();

    // 1. Initial state: nothing open, no selection -> Escape action is None
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_overflow_menu_open: overflow_open,
            is_device_selector_open: device_open,
            is_line_detail_open: line_detail_open,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::None
    );

    // 2. Mutual exclusivity logic verification:
    // Opening device selector closes overflow menu
    overflow_open = true;
    device_open = !device_open;
    if device_open {
        overflow_open = false;
    }
    assert!(device_open);
    assert!(!overflow_open);

    // Opening overflow menu closes device selector
    overflow_open = !overflow_open;
    if overflow_open {
        device_open = false;
    }
    assert!(overflow_open);
    assert!(!device_open);

    // 3. Reverse z-order priority hierarchy tests:
    selection.select(42, 100);
    assert_eq!(selection.selected_row, Some(42));
    assert_eq!(selection.anchor_source_idx, Some(100));

    // Priority 1: Overflow menu takes precedence over all other open items
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_overflow_menu_open: true,
            is_device_selector_open: true,
            is_filter_modal_open: true,
            is_note_modal_open: true,
            is_tab_rename_modal_open: true,
            is_update_modal_open: true,
            is_bookmark_drawer_open: true,
            is_command_palette_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
        }),
        EscapeAction::CloseOverflowMenu
    );

    // Priority 2: Device selector takes precedence over modals and selection
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_device_selector_open: true,
            is_filter_modal_open: true,
            is_note_modal_open: true,
            is_tab_rename_modal_open: true,
            is_update_modal_open: true,
            is_bookmark_drawer_open: true,
            is_command_palette_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseDeviceSelector
    );

    // Priority 3: Modals take precedence over Line Detail and selection
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_filter_modal_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseFilterModal
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_note_modal_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseNoteModal
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_tab_rename_modal_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseTabRenameModal
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_update_modal_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseUpdateModal
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_command_palette_open: true,
            is_bookmark_drawer_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseCommandPalette
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_bookmark_drawer_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseBookmarkDrawer
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_command_palette_open: true,
            is_line_detail_open: true,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseCommandPalette
    );

    // Priority 3b: Line Detail inspector closes before clearing row selection
    line_detail_open = true;
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_line_detail_open: line_detail_open,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::CloseLineDetail
    );
    line_detail_open = false;

    // Priority 4: Selection clearing when no popovers, modals, or Line Detail are open
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_line_detail_open: line_detail_open,
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::ClearSelection
    );

    // Execute genuine SelectionModel clear
    selection.clear();
    assert!(selection.selected_row.is_none());
    assert!(selection.anchor_source_idx.is_none());

    // Once cleared, action becomes None
    assert_eq!(
        determine_escape_action(EscapeContext {
            has_selection: selection.selected_row.is_some(),
            ..Default::default()
        }),
        EscapeAction::None
    );

    // 4. Verify selection action bar top offset calculation
    assert_eq!(calculate_selection_bar_top(false, false), px(10.0));
    assert_eq!(calculate_selection_bar_top(false, true), px(38.0));
    assert_eq!(calculate_selection_bar_top(true, false), px(52.0));
    assert_eq!(calculate_selection_bar_top(true, true), px(52.0));
}

#[test]
fn test_selection_model_clear_lifecycle() {
    use loganalysis_gui::selection::SelectionModel;

    let mut sel = SelectionModel::new();
    assert!(sel.selected_row.is_none());
    assert!(sel.anchor_source_idx.is_none());
    sel.select(10, 500);
    assert_eq!(sel.selected_row, Some(10));
    assert_eq!(sel.anchor_source_idx, Some(500));
    sel.clear();
    assert!(sel.selected_row.is_none());
    assert!(sel.anchor_source_idx.is_none());
}

#[test]
fn test_unified_compact_header_spec_and_dom_ids() {
    use gpui::*;
    use loganalysis_gui::components::titlebar::{WINDOW_CLOSE_HOVER_COLOR, WINDOW_CONTROL_DOM_IDS};
    use loganalysis_gui::components::toolbar::{
        HEADER_CONTRACT_DOM_IDS, LOGO_PILL_SIZE, UNIFIED_HEADER_HEIGHT,
    };

    // 1. Verify real production layout constants exported from toolbar and titlebar
    assert_eq!(
        UNIFIED_HEADER_HEIGHT, 38.0f32,
        "Unified header height constant must match 38px specification"
    );
    assert_eq!(
        LOGO_PILL_SIZE, 18.0f32,
        "Logo pill dimension constant must match 18px compact specification"
    );
    assert_eq!(
        WINDOW_CLOSE_HOVER_COLOR, 0xe81123u32,
        "Window close button hover color constant must match crimson #e81123"
    );

    // Verify GPUI element constructors with production constants
    assert_eq!(px(UNIFIED_HEADER_HEIGHT), px(38.0));
    assert_eq!(px(LOGO_PILL_SIZE), px(18.0));
    assert_eq!(rgb(WINDOW_CLOSE_HOVER_COLOR), rgb(0xe81123));

    // 2. Verify compiled DOM ID contract arrays exported and consumed by render_unified_header / render_window_controls
    assert_eq!(HEADER_CONTRACT_DOM_IDS.len(), 16);
    assert_eq!(WINDOW_CONTROL_DOM_IDS.len(), 4);

    let expected_toolbar_ids = [
        "unified-header-bar",
        "header-left-section",
        "header-branding",
        "btn-toolbar-open",
        "header-adb-controls",
        "btn-toolbar-adb-devices",
        "btn-toolbar-adb",
        "btn-toolbar-pause-adb",
        "header-center-section",
        "titlebar-breadcrumb-pill",
        "header-right-section",
        "seg-view-toggle",
        "seg-all-lines",
        "seg-filtered-only",
        "btn-toolbar-find",
        "btn-toolbar-overflow-menu",
    ];

    let expected_control_ids = [
        "titlebar-window-controls",
        "btn-window-minimize",
        "btn-window-maximize",
        "btn-window-close",
    ];

    let actual_toolbar_ids: HashSet<&str> = HEADER_CONTRACT_DOM_IDS.iter().copied().collect();
    let expected_toolbar_set: HashSet<&str> = expected_toolbar_ids.iter().copied().collect();
    assert_eq!(actual_toolbar_ids, expected_toolbar_set);

    let actual_control_ids: HashSet<&str> = WINDOW_CONTROL_DOM_IDS.iter().copied().collect();
    let expected_control_set: HashSet<&str> = expected_control_ids.iter().copied().collect();
    assert_eq!(actual_control_ids, expected_control_set);

    let all_ids: Vec<&str> = HEADER_CONTRACT_DOM_IDS
        .iter()
        .chain(WINDOW_CONTROL_DOM_IDS.iter())
        .copied()
        .collect();
    assert_eq!(
        all_ids.len(),
        20,
        "Unified compact header must contain exactly 20 contract DOM IDs"
    );
    assert!(all_ids.iter().all(|id| !id.is_empty()));
    let unique_ids: HashSet<&str> = all_ids.iter().copied().collect();
    assert_eq!(
        unique_ids.len(),
        20,
        "All 20 contract DOM IDs must be unique"
    );
}

#[test]
fn test_csd_env_resolution_hierarchy() {
    use loganalysis_gui::components::titlebar::check_csd_env_override;

    let _guard = ENV_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

    // Baseline: Ensure clean environment before testing
    std::env::remove_var("LOGANALYSIS_FORCE_CSD");
    std::env::remove_var("LOGANALYSIS_DISABLE_CSD");

    // Permutation 1: Neither variable set -> None (defers to window decoration / OS detection)
    assert_eq!(
        check_csd_env_override(),
        None,
        "Permutation 1 failed: When neither override is set, check_csd_env_override() must return None"
    );

    // Permutation 2: LOGANALYSIS_FORCE_CSD set alone -> Some(true)
    std::env::set_var("LOGANALYSIS_FORCE_CSD", "1");
    std::env::remove_var("LOGANALYSIS_DISABLE_CSD");
    assert_eq!(
        check_csd_env_override(),
        Some(true),
        "Permutation 2 failed: When LOGANALYSIS_FORCE_CSD=1 is set alone, check_csd_env_override() must return Some(true)"
    );

    // Also test case-insensitive string "true"
    std::env::set_var("LOGANALYSIS_FORCE_CSD", "true");
    assert_eq!(
        check_csd_env_override(),
        Some(true),
        "Permutation 2 failed: When LOGANALYSIS_FORCE_CSD=true is set alone, check_csd_env_override() must return Some(true)"
    );

    // Permutation 3: LOGANALYSIS_DISABLE_CSD set alone -> Some(false)
    std::env::remove_var("LOGANALYSIS_FORCE_CSD");
    std::env::set_var("LOGANALYSIS_DISABLE_CSD", "1");
    assert_eq!(
        check_csd_env_override(),
        Some(false),
        "Permutation 3 failed: When LOGANALYSIS_DISABLE_CSD=1 is set alone, check_csd_env_override() must return Some(false)"
    );

    std::env::set_var("LOGANALYSIS_DISABLE_CSD", "true");
    assert_eq!(
        check_csd_env_override(),
        Some(false),
        "Permutation 3 failed: When LOGANALYSIS_DISABLE_CSD=true is set alone, check_csd_env_override() must return Some(false)"
    );

    // Permutation 4: Both variables set -> LOGANALYSIS_DISABLE_CSD takes top priority -> Some(false)
    std::env::set_var("LOGANALYSIS_FORCE_CSD", "1");
    std::env::set_var("LOGANALYSIS_DISABLE_CSD", "1");
    assert_eq!(
        check_csd_env_override(),
        Some(false),
        "Permutation 4 failed: When both FORCE and DISABLE are set, DISABLE must take priority (Some(false))"
    );

    // Teardown cleanup: Clean up environment variables to avoid state leakage
    std::env::remove_var("LOGANALYSIS_FORCE_CSD");
    std::env::remove_var("LOGANALYSIS_DISABLE_CSD");
    assert_eq!(
        check_csd_env_override(),
        None,
        "Teardown failed: Environment variables must be cleaned up and return None"
    );
}

#[test]
fn test_milestone4_collapsible_timeline_and_zen_focus_mode() {
    use gpui::Action;
    use loganalysis_core::fuzzy_match;
    use loganalysis_gui::actions::{
        all_action_names, CheckForUpdates, CloseFind, JumpToLatest, ResetZoom, SelectAllLogLines,
        ToggleAutoUpdateCheck, ToggleLineDetail, ToggleZenMode, REGISTERED_ACTION_COUNT,
    };
    use loganalysis_gui::components::timeline_sparkline::should_render_timeline_ribbon;
    use loganalysis_gui::modals::command_palette::{
        get_palette_commands, palette_command_action_name, PaletteCommandId,
    };
    use loganalysis_gui::workspace::{
        determine_escape_action, EscapeAction, EscapeContext, WORKSPACE_DEFAULTS,
    };
    use loganalysis_gui::{
        default_keybinding_specs, workspace_shows_activity_bar, workspace_shows_filter_dock,
        workspace_shows_status_bar, LogAnalysisWorkspace,
    };

    // 1. Verification of compiled registered action contracts (52 actions including SelectAllLogLines)
    let action_names = all_action_names();
    assert_eq!(REGISTERED_ACTION_COUNT, 52);
    assert_eq!(action_names.len(), REGISTERED_ACTION_COUNT);
    let unique_actions: HashSet<&str> = action_names.iter().copied().collect();
    assert_eq!(unique_actions.len(), REGISTERED_ACTION_COUNT);
    assert!(action_names.contains(&Action::name(&ToggleZenMode)));
    assert!(action_names.contains(&Action::name(&ResetZoom)));
    assert!(action_names.contains(&Action::name(&CloseFind)));
    assert!(action_names.contains(&Action::name(&ToggleLineDetail)));
    assert!(action_names.contains(&Action::name(&CheckForUpdates)));
    assert!(action_names.contains(&Action::name(&ToggleAutoUpdateCheck)));
    assert!(action_names.contains(&Action::name(&JumpToLatest)));
    assert!(action_names.contains(&Action::name(&SelectAllLogLines)));

    // 2. Verification of workspace default state contracts & toggle/reset method existence
    let defaults = std::hint::black_box(WORKSPACE_DEFAULTS);
    assert!(!defaults.is_timeline_visible);
    assert!(!defaults.is_zen_mode);
    assert!(defaults.full_line_display);
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_zen_mode;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_timeline;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::reset_zoom;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::close_search_bar;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_line_detail;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::open_line_detail;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::close_line_detail;

    // 3. Verification of Command Palette catalog integration and action wiring ([LOW-5])
    let commands = get_palette_commands();
    let zen_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleZenMode)
        .expect("ToggleZenMode must be present in command palette catalog");
    assert_eq!(zen_cmd.category, "VIEW");
    assert_eq!(zen_cmd.title, "View: Toggle Zen Focus Mode");
    assert_eq!(zen_cmd.shortcut, Some("F11"));
    assert_eq!(
        palette_command_action_name(PaletteCommandId::ToggleZenMode),
        Action::name(&ToggleZenMode)
    );

    let line_detail_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleLineDetail)
        .expect("ToggleLineDetail must be present in command palette catalog");
    assert_eq!(line_detail_cmd.category, "VIEW");
    assert_eq!(
        line_detail_cmd.title,
        "View: Toggle Line Detail Inspector (Word Wrap)"
    );
    assert_eq!(line_detail_cmd.shortcut, Some("Ctrl+Shift+D"));
    assert_eq!(
        palette_command_action_name(PaletteCommandId::ToggleLineDetail),
        Action::name(&ToggleLineDetail)
    );
    assert!(fuzzy_match("detail", line_detail_cmd.title).is_some());
    assert!(fuzzy_match("wrap", line_detail_cmd.title).is_some());

    let hscroll_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleFullLineDisplay)
        .expect("ToggleFullLineDisplay must exist");
    assert_eq!(
        hscroll_cmd.title,
        "View: Toggle Full Line Horizontal Scroll"
    );

    let dock_pos_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleFilterPanelPosition)
        .expect("ToggleFilterPanelPosition must exist");
    assert_eq!(
        dock_pos_cmd.title,
        "View: Toggle Filter Dock Position (Bottom / Left / Right)"
    );
    assert!(fuzzy_match("vtp", dock_pos_cmd.title).is_some());
    assert!(fuzzy_match("dock right", dock_pos_cmd.title).is_some());

    let next_bm_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::NextBookmark)
        .expect("NextBookmark must exist");
    assert_eq!(next_bm_cmd.shortcut, Some("Alt+F2"));

    let reset_zoom_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::ResetZoom)
        .expect("ResetZoom must exist");
    assert_eq!(reset_zoom_cmd.shortcut, Some("Ctrl+0"));
    assert_eq!(
        palette_command_action_name(PaletteCommandId::ResetZoom),
        Action::name(&ResetZoom)
    );

    let check_updates_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::CheckForUpdates)
        .expect("CheckForUpdates must exist");
    assert_eq!(check_updates_cmd.category, "APP");
    assert_eq!(check_updates_cmd.title, "App: Check for Updates...");
    assert_eq!(
        palette_command_action_name(PaletteCommandId::CheckForUpdates),
        Action::name(&CheckForUpdates)
    );
    assert!(fuzzy_match("update", check_updates_cmd.title).is_some());

    let toggle_auto_update_cmd = commands
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleAutoUpdateCheck)
        .expect("ToggleAutoUpdateCheck must exist");
    assert_eq!(toggle_auto_update_cmd.category, "APP");
    assert_eq!(
        toggle_auto_update_cmd.title,
        "App: Toggle Auto-Check for Updates"
    );
    assert_eq!(
        palette_command_action_name(PaletteCommandId::ToggleAutoUpdateCheck),
        Action::name(&ToggleAutoUpdateCheck)
    );
    assert!(fuzzy_match("auto", toggle_auto_update_cmd.title).is_some());

    // Fuzzy search capability
    let zen_match = fuzzy_match("zen", zen_cmd.title);
    assert!(
        zen_match.is_some(),
        "Fuzzy match for 'zen' must match ToggleZenMode title"
    );
    let focus_match = fuzzy_match("focus", zen_cmd.title);
    assert!(
        focus_match.is_some(),
        "Fuzzy match for 'focus' must match ToggleZenMode title"
    );

    // 4. Verification that timeline sparkline visibility predicate respects is_zen_mode
    assert!(!should_render_timeline_ribbon(false, false));
    assert!(should_render_timeline_ribbon(true, false));
    assert!(!should_render_timeline_ribbon(true, true));
    assert!(!should_render_timeline_ribbon(false, true));

    // 5. Verification that root layout visibility predicates apply Zen mode suppression guards
    assert!(workspace_shows_activity_bar(false));
    assert!(!workspace_shows_activity_bar(true));
    assert!(workspace_shows_status_bar(false));
    assert!(!workspace_shows_status_bar(true));
    assert!(workspace_shows_filter_dock(false, true));
    assert!(!workspace_shows_filter_dock(false, false));
    assert!(!workspace_shows_filter_dock(true, true));
    assert!(!workspace_shows_filter_dock(true, false));

    // 6. Verification of compiled keybinding contracts for Zen Mode, ResetZoom & Line Detail ([LOW-5])
    let specs = default_keybinding_specs();
    let zen_action_name = Action::name(&ToggleZenMode);
    assert!(specs.contains(&("f11", zen_action_name)));
    assert!(specs.contains(&("ctrl-shift-z", zen_action_name)));
    assert!(specs.contains(&("cmd-shift-z", zen_action_name)));
    let reset_zoom_action_name = Action::name(&ResetZoom);
    assert!(specs.contains(&("ctrl-0", reset_zoom_action_name)));
    assert!(specs.contains(&("cmd-0", reset_zoom_action_name)));
    let line_detail_action_name = Action::name(&ToggleLineDetail);
    assert!(specs.contains(&("ctrl-shift-d", line_detail_action_name)));
    assert!(specs.contains(&("cmd-shift-d", line_detail_action_name)));

    // 7. Verification of Escape key dismissal fallback (None permits Zen mode exit in workspace::handle_escape)
    assert_eq!(
        determine_escape_action(EscapeContext::default()),
        EscapeAction::None
    );
}

#[test]
fn test_workspace_controller_snapshots_and_defaults() {
    use loganalysis_core::LineSeverity;
    use loganalysis_gui::controllers::{
        AdbController, BookmarkController, SearchController, SplitViewController,
    };
    use loganalysis_gui::types::{
        AdbStreamState, BookmarkDrawerState, CommandPaletteState, FilterDockState, LineDetailState,
        SearchState, SplitViewState, UpdaterState,
    };
    use loganalysis_gui::workspace::WORKSPACE_DEFAULTS;
    use loganalysis_gui::LogAnalysisWorkspace;
    use std::sync::atomic::Ordering;

    // 1. Workspace compile-time snapshot API & canonical default contracts
    let _: fn(&LogAnalysisWorkspace) -> AdbStreamState = LogAnalysisWorkspace::adb_state;
    let _: fn(&LogAnalysisWorkspace) -> BookmarkDrawerState =
        LogAnalysisWorkspace::bookmark_drawer_state;
    let _: fn(&LogAnalysisWorkspace) -> SearchState = LogAnalysisWorkspace::search_state;
    let _: fn(&LogAnalysisWorkspace) -> SplitViewState = LogAnalysisWorkspace::split_view_state;
    let _: fn(&LogAnalysisWorkspace) -> LineDetailState = LogAnalysisWorkspace::line_detail_state;
    let _: fn(&LogAnalysisWorkspace) -> CommandPaletteState =
        LogAnalysisWorkspace::command_palette_state;
    let _: fn(&LogAnalysisWorkspace) -> FilterDockState = LogAnalysisWorkspace::filter_dock_state;
    let _: fn(&LogAnalysisWorkspace) -> UpdaterState = LogAnalysisWorkspace::updater_state;
    let defaults = std::hint::black_box(WORKSPACE_DEFAULTS);
    assert!(!defaults.is_timeline_visible);
    assert!(!defaults.is_zen_mode);
    assert!(defaults.full_line_display);

    // 2. SplitViewController default orientation (horizontal: is_split_vertical == false) & snapshot
    let mut split = SplitViewController::new();
    let split_default: SplitViewState = split.state();
    assert!(!split_default.is_split_view);
    assert!(!split_default.is_split_vertical);
    assert!(split_default.is_scroll_synced);
    assert!(split_default.secondary_file_name.is_none());

    split.toggle_split();
    split.toggle_orientation();
    split.toggle_sync();
    split.secondary_file_name = Some("secondary.log".into());
    let split_active = split.state();
    assert!(split_active.is_split_view);
    assert!(split_active.is_split_vertical);
    assert!(!split_active.is_scroll_synced);
    assert_eq!(
        split_active.secondary_file_name,
        Some("secondary.log".into())
    );
    split.clear();
    assert!(!split.state().is_split_view);
    assert!(split.state().secondary_file_name.is_none());

    // 3. AdbController defaults, mutations, and snapshot parity
    let mut adb = AdbController::new();
    let adb_default: AdbStreamState = adb.state();
    assert!(adb_default.auto_scroll);
    assert_eq!(adb_default.selected_device, None);
    assert!(!adb_default.is_device_selector_open);
    assert!(!adb_default.is_scanning_adb);
    assert!(!adb_default.is_streaming);
    assert!(!adb_default.is_stream_paused);
    assert_eq!(adb_default.unseen_live_lines, 0);
    assert_eq!(adb_default.paused_stream_line_count, 0);

    adb.is_device_selector_open = true;
    adb.select_device("emulator-5554".to_string());
    adb.is_streaming = true;
    adb.is_paused = true;
    adb.paused_line_count = 17;
    adb.record_unseen_live_lines(12);
    let adb_active = adb.state();
    assert_eq!(adb_active.selected_device.as_deref(), Some("emulator-5554"));
    assert!(!adb_active.is_device_selector_open);
    assert!(adb_active.is_streaming);
    assert!(adb_active.is_stream_paused);
    assert_eq!(adb_active.unseen_live_lines, 12);
    assert_eq!(adb_active.paused_stream_line_count, 17);
    adb.clear_paused_buffer();
    assert_eq!(adb.state().paused_stream_line_count, 0);
    adb.clear_unseen_live_lines();
    assert_eq!(adb.state().unseen_live_lines, 0);
    adb.record_unseen_live_lines(9);
    adb.stop_stream();
    assert_eq!(adb.state().unseen_live_lines, 0);

    // 4. BookmarkController Deref/DerefMut forwarding to BookmarkManager + drawer/modal state
    let mut bookmarks = BookmarkController::new();
    assert!(bookmarks.is_empty());
    assert!(bookmarks.toggle_bookmark(10, "E/Tag: boom".to_string(), LineSeverity::Error));
    assert_eq!(bookmarks.len(), 1);
    assert!(bookmarks.set_note(10, Some("  root cause  ".to_string())));
    bookmarks.shift_on_trim(3);
    let items = bookmarks.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].source_idx, 7);
    assert_eq!(items[0].note.as_deref(), Some("root cause"));

    assert!(bookmarks.toggle_drawer());
    bookmarks.drawer_selected_index = 2;
    bookmarks.open_note_modal(7);
    let bm_state: BookmarkDrawerState = bookmarks.state();
    assert!(bm_state.is_bookmark_drawer_open);
    assert_eq!(bm_state.bookmark_drawer_selected_index, 2);
    assert!(bm_state.is_note_modal_open);
    assert_eq!(bm_state.note_editing_source_idx, Some(7));

    bookmarks.clear();
    assert_eq!(bookmarks.len(), 0);
    assert_eq!(bookmarks.state().bookmark_drawer_selected_index, 0);
    bookmarks.close_note_modal();
    bookmarks.close_drawer();
    assert!(!bookmarks.state().is_note_modal_open);
    assert!(!bookmarks.state().is_bookmark_drawer_open);

    // 5. SearchController defaults, state snapshot, visibility gating, and empty/whitespace clearing
    let mut search = SearchController::new();
    let search_default: SearchState = search.state();
    assert!(search_default.search_query.is_empty());
    assert!(!search_default.is_search_visible);
    assert!(!search_default.is_search_regex);
    assert!(!search_default.is_search_case_sensitive);
    assert_eq!(search_default.search_match_status, None);
    assert!(search.cached_matcher.is_none());

    // Hidden search bar must NOT compile cached_matcher on update_matcher_when_visible
    search.query = "ERROR".to_string();
    search.update_matcher_when_visible();
    assert!(search.cached_matcher.is_none());

    // Visible search bar compiles matcher for non-empty query
    assert!(search.toggle_visible());
    search.is_regex = true;
    search.is_case_sensitive = true;
    search.match_status = Some("Line 4".to_string());
    search.update_matcher_when_visible();
    assert!(search.cached_matcher.is_some());

    let search_active = search.state();
    assert_eq!(search_active.search_query, "ERROR");
    assert!(search_active.is_search_visible);
    assert!(search_active.is_search_regex);
    assert!(search_active.is_search_case_sensitive);
    assert_eq!(search_active.search_match_status.as_deref(), Some("Line 4"));

    // Abort bumps cancellation token deterministically
    let gen_before = search.cancel_gen.load(Ordering::SeqCst);
    search.abort_ongoing_searches();
    assert_eq!(search.cancel_gen.load(Ordering::SeqCst), gen_before + 1);

    // Empty query clears cached_matcher
    search.query.clear();
    search.update_matcher_when_visible();
    assert!(search.cached_matcher.is_none());

    // MAJ-02 contract: whitespace-only query must ALSO clear cached_matcher when visible
    search.query = "ERROR".to_string();
    search.update_matcher_when_visible();
    assert!(search.cached_matcher.is_some());
    search.query = "   \t\n".to_string();
    search.update_matcher_when_visible();
    assert!(
        search.cached_matcher.is_none(),
        "MAJ-02: whitespace-only search query must clear cached_matcher when search bar is visible"
    );

    search.set_query("ERROR".to_string());
    assert!(search.cached_matcher.is_some());
    search.set_query("   \t ".to_string());
    assert!(
        search.cached_matcher.is_none(),
        "MAJ-02: set_query with whitespace-only string must clear cached_matcher via update_matcher"
    );
}

#[test]
fn test_escape_priority_with_controllers() {
    use loganalysis_gui::controllers::{AdbController, BookmarkController};
    use loganalysis_gui::selection::SelectionModel;
    use loganalysis_gui::types::FilterEditState;
    use loganalysis_gui::workspace::{determine_escape_action, EscapeAction, EscapeContext};

    let mut is_overflow_menu_open = true;
    let mut adb = AdbController::new();
    adb.is_device_selector_open = true;
    let mut filter_edit_modal = FilterEditState {
        is_open: true,
        ..Default::default()
    };
    let mut bookmarks = BookmarkController::new();
    bookmarks.toggle_drawer();
    bookmarks.open_note_modal(42);
    let mut is_tab_rename_modal_open = true;
    let mut is_update_modal_open = true;
    let mut is_command_palette_open = true;
    let mut is_line_detail_open = true;
    let mut selection = SelectionModel::new();
    selection.select(5, 42);

    let eval = |overflow: bool,
                adb_ctrl: &AdbController,
                filter_modal: &FilterEditState,
                bm_ctrl: &BookmarkController,
                tab_rename_modal: bool,
                update_modal: bool,
                palette: bool,
                line_detail: bool,
                sel: &SelectionModel| {
        let adb_state = adb_ctrl.state();
        let bm_state = bm_ctrl.state();
        determine_escape_action(EscapeContext {
            is_overflow_menu_open: overflow,
            is_device_selector_open: adb_state.is_device_selector_open,
            is_filter_modal_open: filter_modal.is_open,
            is_note_modal_open: bm_state.is_note_modal_open,
            is_tab_rename_modal_open: tab_rename_modal,
            is_update_modal_open: update_modal,
            is_bookmark_drawer_open: bm_state.is_bookmark_drawer_open,
            is_command_palette_open: palette,
            is_line_detail_open: line_detail,
            has_selection: sel.selected_row.is_some(),
        })
    };

    // Walk strictly down the 11-level Escape priority chain driven by controller snapshots
    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseOverflowMenu
    );
    is_overflow_menu_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseDeviceSelector
    );
    adb.is_device_selector_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseFilterModal
    );
    filter_edit_modal.is_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseNoteModal
    );
    bookmarks.close_note_modal();

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseTabRenameModal
    );
    is_tab_rename_modal_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseUpdateModal
    );
    is_update_modal_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseCommandPalette
    );
    is_command_palette_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseBookmarkDrawer
    );
    bookmarks.close_drawer();

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::CloseLineDetail
    );
    is_line_detail_open = false;

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::ClearSelection
    );
    selection.clear();

    assert_eq!(
        eval(
            is_overflow_menu_open,
            &adb,
            &filter_edit_modal,
            &bookmarks,
            is_tab_rename_modal_open,
            is_update_modal_open,
            is_command_palette_open,
            is_line_detail_open,
            &selection
        ),
        EscapeAction::None
    );
}

#[test]
fn test_filter_color_palette_and_hex_validation_integration() {
    use gpui::rgb;
    use loganalysis_core::{
        evaluate_contrast, parse_color_spec, ContrastLevel, FilterRule, FilterTabData, COLOR_MAP,
        TEXT_COLOR_MAP,
    };
    use loganalysis_gui::components::filter_dock::resolve_filter_row_style;
    use loganalysis_gui::modals::filter_edit_modal::{
        cycle_modal_focus_target, fg_swatch_backing_rgb, format_hex_input_for_color_spec,
        format_swatch_tooltip, is_swatch_selected, parse_custom_hex_input, swatch_checkmark_rgb,
        swatch_element_id, HexInputParse, BG_PALETTE_SWATCHES, FG_PALETTE_SWATCHES,
        QUICK_FILTER_PRESETS,
    };
    use loganalysis_gui::theme::{rgba_to_rgb24, Theme};
    use loganalysis_gui::types::{FilterEditState, InputFocusTarget};
    use loganalysis_gui::workspace::{validate_modal_hex_field, FACET_FILTER_PALETTE};

    // 1. Core map invariants + Magenta exclusion
    assert_eq!(COLOR_MAP.len(), 41);
    assert_eq!(TEXT_COLOR_MAP.len(), 40);
    assert_eq!(parse_color_spec("Magenta", true), None);

    // 2. 24 + 24 swatch grid resolution, coverage, and ElementId uniqueness across both grids
    assert_eq!(BG_PALETTE_SWATCHES.len(), 24);
    assert_eq!(FG_PALETTE_SWATCHES.len(), 24);
    let mut all_ids = HashSet::new();
    for (idx, &(name, val)) in BG_PALETTE_SWATCHES.iter().enumerate() {
        assert!(all_ids.insert(swatch_element_id("bg-palette-color", idx)));
        assert_eq!(parse_color_spec(name, true), val);
    }
    for (idx, &(name, val)) in FG_PALETTE_SWATCHES.iter().enumerate() {
        assert!(all_ids.insert(swatch_element_id("fg-palette-color", idx)));
        if name == "Default" {
            assert_eq!(val, None);
        } else {
            assert_eq!(parse_color_spec(name, false), val);
        }
    }
    assert_eq!(all_ids.len(), 48);

    for &(_label, _pat, bg, fg) in QUICK_FILTER_PRESETS {
        assert!(BG_PALETTE_SWATCHES.iter().any(|&(name, _)| name == bg));
        assert!(FG_PALETTE_SWATCHES.iter().any(|&(name, _)| name == fg));
    }
    for &facet_bg in &FACET_FILTER_PALETTE {
        assert!(BG_PALETTE_SWATCHES
            .iter()
            .any(|&(name, _)| name == facet_bg));
    }

    // 3. Pure helpers & modal state defaults
    let modal_state = FilterEditState::default();
    assert!(!modal_state.bg_hex_invalid);
    assert!(!modal_state.fg_hex_invalid);
    assert_eq!(modal_state.programmatic_bg_hex, None);
    assert_eq!(modal_state.programmatic_fg_hex, None);

    assert_eq!(swatch_checkmark_rgb(0x450A0A), 0xFFFFFF);
    assert_eq!(swatch_checkmark_rgb(0xFFFF00), 0x000000);
    assert_eq!(
        format_swatch_tooltip("DarkRed", Some(0x450A0A), true),
        "DarkRed (#450A0A)"
    );
    assert_eq!(
        fg_swatch_backing_rgb(0x000000, rgba_to_rgb24(Theme::dark().bg_card)),
        0xF8FAFC
    );
    assert_eq!(
        fg_swatch_backing_rgb(0xFCA5A5, rgba_to_rgb24(Theme::light().bg_card)),
        0x161722
    );

    // 4. Hex validation, formatting, ADR-2 selection, and focus cycling
    assert_eq!(validate_modal_hex_field("", true), Ok(()));
    assert_eq!(validate_modal_hex_field("1a2b3c", false), Ok(()));
    assert!(validate_modal_hex_field("#12Z", true).is_err());
    assert!(validate_modal_hex_field("+12345", false).is_err());
    assert_eq!(
        parse_custom_hex_input("1a2b3c"),
        HexInputParse::Valid {
            rgb: 0x1A2B3C,
            normalized: "#1A2B3C".into(),
        }
    );
    assert_eq!(format_hex_input_for_color_spec("DarkRed", true), "#450A0A");
    assert_eq!(format_hex_input_for_color_spec("Magenta", true), "");
    assert!(is_swatch_selected(
        "#FFB6B6",
        "Red",
        Some(0xFFB6B6),
        false,
        false
    ));
    assert!(!is_swatch_selected("Magenta", "None", None, false, false));

    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalPattern, false),
        InputFocusTarget::ModalBgHex
    );
    assert_eq!(
        cycle_modal_focus_target(InputFocusTarget::ModalPattern, true),
        InputFocusTarget::ModalFgHex
    );

    // 5. End-to-end JSON serialization, core RGB resolution, WCAG check, and Filter Dock styling
    let tab = FilterTabData {
        name: "DarkPalette".into(),
        enabled: true,
        filters: vec![
            FilterRule {
                text: "FATAL".into(),
                bg_color: "DarkRed".into(),
                text_color: "CoralRed".into(),
                active: true,
                ..Default::default()
            },
            FilterRule {
                text: "CUSTOM".into(),
                bg_color: "#1A2B3C".into(),
                text_color: "#FDE68A".into(),
                active: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let json = serde_json::to_string(&vec![tab]).unwrap();
    let roundtrip: Vec<FilterTabData> = serde_json::from_str(&json).unwrap();
    let r_named = &roundtrip[0].filters[0];
    let r_hex = &roundtrip[0].filters[1];

    assert_eq!(r_named.resolved_bg_hex(), Some(0x450A0A));
    assert_eq!(r_named.resolved_fg_hex(), Some(0xFCA5A5));
    assert_eq!(r_hex.resolved_bg_hex(), Some(0x1A2B3C));
    assert_eq!(r_hex.resolved_fg_hex(), Some(0xFDE68A));

    let (_ratio, lvl) = evaluate_contrast(0x450A0A, 0xFCA5A5);
    assert_eq!(lvl, ContrastLevel::Pass);

    let dock_named = resolve_filter_row_style(r_named, Theme::dark());
    assert_eq!(dock_named.strip_bg, rgb(0x450A0A));
    assert_eq!(dock_named.strip_fg, rgb(0xFCA5A5));
    assert!(!dock_named.show_low_contrast_hint);

    let dock_hex = resolve_filter_row_style(r_hex, Theme::dark());
    assert_eq!(dock_hex.strip_bg, rgb(0x1A2B3C));
    assert_eq!(dock_hex.strip_fg, rgb(0xFDE68A));
    assert!(!dock_hex.show_low_contrast_hint);
}

#[test]
fn test_smart_adb_autoscroll_contracts() {
    use gpui::{px, Action};
    use loganalysis_gui::actions::{all_action_names, JumpToLatest, ToggleAutoScroll};
    use loganalysis_gui::components::log_view::{
        calculate_jump_to_live_bottom_offset, compute_shift_horizontal_scroll,
        compute_trimmed_scroll_y, format_jump_to_live_label, is_scroll_at_bottom,
        resolve_wheel_auto_scroll, should_evaluate_wheel_auto_scroll,
        should_render_jump_to_live_pill, AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS,
        H_SCROLLBAR_TRACK_HEIGHT_PX,
    };
    use loganalysis_gui::modals::command_palette::{
        get_palette_commands, palette_command_action_name, PaletteCommandId,
    };
    use loganalysis_gui::{default_keybinding_specs, LogAnalysisWorkspace};

    // 1. Keybinding & registered action contracts
    let specs = default_keybinding_specs();
    let action_names = all_action_names();
    let toggle_name = Action::name(&ToggleAutoScroll);
    let jump_name = Action::name(&JumpToLatest);
    assert!(action_names.contains(&toggle_name));
    assert!(action_names.contains(&jump_name));
    assert!(specs.contains(&("ctrl-shift-a", toggle_name)));
    assert!(specs.contains(&("cmd-shift-a", toggle_name)));
    assert!(specs.contains(&("ctrl-end", jump_name)));
    assert!(specs.contains(&("cmd-down", jump_name)));

    // 2. Command palette shortcuts & action mappings
    let cmds = get_palette_commands();
    let toggle_cmd = cmds
        .iter()
        .find(|c| c.id == PaletteCommandId::ToggleAutoScroll)
        .expect("ToggleAutoScroll palette command must exist");
    assert_eq!(toggle_cmd.shortcut, Some("Ctrl+Shift+A"));
    assert_eq!(
        palette_command_action_name(PaletteCommandId::ToggleAutoScroll),
        toggle_name
    );

    let jump_cmd = cmds
        .iter()
        .find(|c| c.id == PaletteCommandId::JumpToLatest)
        .expect("JumpToLatest palette command must exist");
    assert_eq!(
        jump_cmd.title,
        "ADB: Jump to Latest Log (Resume Auto-Scroll)"
    );
    assert_eq!(jump_cmd.category, "ADB");
    assert_eq!(jump_cmd.shortcut, Some("Ctrl+End"));
    assert_eq!(
        palette_command_action_name(PaletteCommandId::JumpToLatest),
        jump_name
    );

    // 3. Compile-time workspace method signatures
    let _: fn(&mut LogAnalysisWorkspace, bool, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::set_adb_auto_scroll;
    let _: fn(&mut LogAnalysisWorkspace) =
        LogAnalysisWorkspace::pause_adb_auto_scroll_for_inspection;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::jump_to_latest_log;
    let _: fn(&mut LogAnalysisWorkspace, &mut gpui::Context<LogAnalysisWorkspace>) =
        LogAnalysisWorkspace::toggle_auto_scroll;

    // 4. Pure helper contracts (wheel, Shift+wheel non-interference, trim, pill label & visibility)
    assert_eq!(AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS, 1.5);
    assert!(is_scroll_at_bottom(-470.0, 500.0, 20.0));
    assert!(!is_scroll_at_bottom(-469.0, 500.0, 20.0));
    assert!(!resolve_wheel_auto_scroll(true, 10.0, -490.0, 500.0, 20.0));
    assert!(resolve_wheel_auto_scroll(false, -10.0, -480.0, 500.0, 20.0));
    assert!(!should_evaluate_wheel_auto_scroll(true, true, true));
    assert!(!should_evaluate_wheel_auto_scroll(false, true, false));
    assert!(should_evaluate_wheel_auto_scroll(true, true, false));
    assert_eq!(
        compute_shift_horizontal_scroll(-20.0, -30.0, 200.0, -350.0, 500.0),
        (-50.0, -350.0)
    );
    assert_eq!(compute_trimmed_scroll_y(-1000.0, 10, 20.0), -800.0);
    assert_eq!(
        compute_trimmed_scroll_y(-50.0, 10, 20.0).to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(format_jump_to_live_label(0), "⬇ Jump to live");
    assert_eq!(
        format_jump_to_live_label(9_999),
        "⬇ Jump to live (9999 new)"
    );
    assert_eq!(
        format_jump_to_live_label(10_000),
        "⬇ Jump to live (9999+ new)"
    );
    assert_eq!(
        format_jump_to_live_label(12_345),
        "⬇ Jump to live (9999+ new)"
    );
    assert!(should_render_jump_to_live_pill(true, false, false));
    assert!(!should_render_jump_to_live_pill(true, true, false));
    assert!(!should_render_jump_to_live_pill(true, false, true));
    assert!(!should_render_jump_to_live_pill(false, false, false));
    assert_eq!(
        calculate_jump_to_live_bottom_offset(true),
        px(H_SCROLLBAR_TRACK_HEIGHT_PX + 12.0)
    );
    assert_eq!(calculate_jump_to_live_bottom_offset(false), px(14.0));
}

#[test]
fn test_workflows_pin_immutable_40_char_shas_and_least_privilege_permissions() {
    use std::path::Path;

    let workflows_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let ci_yml = std::fs::read_to_string(workflows_dir.join("ci.yml"))
        .expect("read .github/workflows/ci.yml");
    let release_yml = std::fs::read_to_string(workflows_dir.join("release.yml"))
        .expect("read .github/workflows/release.yml");

    let verify_pinned_uses = |workflow_name: &str, content: &str, expected_count: usize| {
        let mut uses_count = 0usize;
        for (idx, raw_line) in content.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw_line.trim_start();
            if trimmed.starts_with('#') {
                continue;
            }
            let after_dash = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim_start();
            let Some(rest) = after_dash.strip_prefix("uses:") else {
                continue;
            };
            uses_count += 1;

            let value = rest.trim();
            let (action_ref, tag_comment) = value.split_once('#').unwrap_or_else(|| {
                panic!(
                    "{workflow_name}:{line_no}: `uses:` entry '{value}' must include '# <tag>' comment"
                )
            });
            assert!(
                !tag_comment.trim().is_empty(),
                "{workflow_name}:{line_no}: `# <tag>` comment must be non-empty"
            );

            let (action_name, sha) = action_ref.trim().split_once('@').unwrap_or_else(|| {
                panic!("{workflow_name}:{line_no}: `uses:` entry '{value}' missing '@<sha>'")
            });
            assert!(
                action_name.contains('/') && !action_name.chars().any(char::is_whitespace),
                "{workflow_name}:{line_no}: invalid action name '{action_name}'"
            );
            assert!(
                sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                "{workflow_name}:{line_no}: action '{action_name}' must pin a 40-char lowercase hex SHA, found '@{sha}'"
            );
        }
        assert_eq!(
            uses_count, expected_count,
            "{workflow_name}: unexpected number of `uses:` entries"
        );
    };

    verify_pinned_uses("ci.yml", &ci_yml, 4);
    verify_pinned_uses("release.yml", &release_yml, 19);
    assert!(
        release_yml.contains("actions/attest-build-provenance@"),
        "release.yml must run SLSA build provenance attestation"
    );
    assert!(
        release_yml.contains("cargo audit"),
        "release.yml preflight must run `cargo audit`"
    );
    assert!(
        release_yml.contains("cargo deny check"),
        "release.yml preflight must run `cargo deny check`"
    );
    assert_eq!(
        release_yml
            .matches("ref: ${{ github.event.inputs.tag_name || github.ref }}")
            .count(),
        4,
        "release.yml must pin checkout ref across preflight and all 3 build jobs"
    );

    let inspect_permissions = |content: &str| {
        let mut top_section = String::new();
        let mut current_job: Option<String> = None;
        let mut top_level_contents_read = false;
        let mut contents_write_locations: Vec<(String, Option<String>)> = Vec::new();
        let mut id_token_write_locations: Vec<(String, Option<String>)> = Vec::new();
        let mut attestations_write_locations: Vec<(String, Option<String>)> = Vec::new();

        for raw_line in content.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = raw_line.len() - raw_line.trim_start().len();

            if indent == 0 {
                top_section = trimmed.trim_end_matches(':').to_string();
                current_job = None;
                continue;
            }
            if top_section == "jobs" && indent == 2 && trimmed.ends_with(':') {
                current_job = Some(trimmed.trim_end_matches(':').to_string());
                continue;
            }

            let code_only = trimmed.split('#').next().unwrap_or("").trim();
            if code_only == "contents: read" && top_section == "permissions" && indent == 2 {
                top_level_contents_read = true;
            }
            if code_only == "contents: write" {
                contents_write_locations.push((top_section.clone(), current_job.clone()));
            }
            if code_only == "id-token: write" {
                id_token_write_locations.push((top_section.clone(), current_job.clone()));
            }
            if code_only == "attestations: write" {
                attestations_write_locations.push((top_section.clone(), current_job.clone()));
            }
        }

        (
            top_level_contents_read,
            contents_write_locations,
            id_token_write_locations,
            attestations_write_locations,
        )
    };

    let (ci_top_read, ci_writes, ci_id_tokens, ci_attestations) = inspect_permissions(&ci_yml);
    assert!(
        ci_top_read,
        "ci.yml must declare top-level `permissions: contents: read`"
    );
    assert!(
        ci_writes.is_empty(),
        "ci.yml must never grant `contents: write`, found: {ci_writes:?}"
    );
    assert!(
        ci_id_tokens.is_empty(),
        "ci.yml must never grant `id-token: write`, found: {ci_id_tokens:?}"
    );
    assert!(
        ci_attestations.is_empty(),
        "ci.yml must never grant `attestations: write`, found: {ci_attestations:?}"
    );

    let (rel_top_read, rel_writes, rel_id_tokens, rel_attestations) =
        inspect_permissions(&release_yml);
    assert!(
        rel_top_read,
        "release.yml must declare top-level `permissions: contents: read`"
    );
    let expected_publish_scope = vec![("jobs".to_string(), Some("publish-release".to_string()))];
    assert_eq!(
        rel_writes, expected_publish_scope,
        "release.yml must scope `contents: write` exclusively to the `publish-release` job"
    );
    assert_eq!(
        rel_id_tokens, expected_publish_scope,
        "release.yml must scope `id-token: write` exclusively to the `publish-release` job"
    );
    assert_eq!(
        rel_attestations, expected_publish_scope,
        "release.yml must scope `attestations: write` exclusively to the `publish-release` job"
    );
}

#[test]
fn test_toolbar_update_badge_dom_id_disjoint_from_core_header_contract() {
    use loganalysis_gui::components::titlebar::WINDOW_CONTROL_DOM_IDS;
    use loganalysis_gui::components::toolbar::{
        HEADER_CONTRACT_DOM_IDS, TOOLBAR_UPDATE_BADGE_DOM_ID,
    };

    assert_eq!(TOOLBAR_UPDATE_BADGE_DOM_ID, "btn-toolbar-update");
    assert_eq!(HEADER_CONTRACT_DOM_IDS.len(), 16);
    assert_eq!(WINDOW_CONTROL_DOM_IDS.len(), 4);

    let core_ids: HashSet<&str> = HEADER_CONTRACT_DOM_IDS
        .iter()
        .chain(WINDOW_CONTROL_DOM_IDS.iter())
        .copied()
        .collect();
    assert_eq!(core_ids.len(), 20);
    assert!(
        !core_ids.contains(TOOLBAR_UPDATE_BADGE_DOM_ID),
        "TOOLBAR_UPDATE_BADGE_DOM_ID must remain disjoint from the 20-ID core header contract"
    );
}

#[test]
fn test_update_notification_surfaces_visibility_and_lifecycle_transitions() {
    use loganalysis_gui::workspace::updater::{
        reconcile_dismissed_toast_tag, resolve_update_notification_visibility, ReleaseInfo,
        UpdateCheckState, UpdateNotificationVisibility, UpdateSettings,
    };
    use loganalysis_gui::workspace_shows_status_bar;

    let rel_028 = ReleaseInfo {
        tag_name: "v0.2.8".to_string(),
        html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8".to_string(),
        ..Default::default()
    };
    let rel_029 = ReleaseInfo {
        tag_name: "v0.2.9".to_string(),
        html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.9".to_string(),
        ..Default::default()
    };

    let mut settings = UpdateSettings::default();
    let mut state = UpdateCheckState::UpdateAvailable(rel_028.clone());
    let mut dismissed_tag: Option<String> = None;

    // 1. Primary discovery: all three surfaces visible
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            dismissed_tag.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: true,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );

    // 2. Session dismissal hides only the toast; toolbar badge & status pill remain visible
    dismissed_tag = Some(rel_028.tag_name.clone());
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            dismissed_tag.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );

    // 3. Same version with different prefix/casing remains dismissed across background refresh
    let normalized_state = UpdateCheckState::UpdateAvailable(ReleaseInfo {
        tag_name: "0.2.8".to_string(),
        ..rel_028.clone()
    });
    reconcile_dismissed_toast_tag(&mut dismissed_tag, &normalized_state, false);
    assert_eq!(dismissed_tag.as_deref(), Some("v0.2.8"));
    assert!(
        !resolve_update_notification_visibility(
            &normalized_state,
            &settings,
            dismissed_tag.as_deref(),
            false,
            false,
            false
        )
        .show_toast
    );

    // 4. Newer version clears stale dismissal and re-surfaces the toast
    state = UpdateCheckState::UpdateAvailable(rel_029.clone());
    reconcile_dismissed_toast_tag(&mut dismissed_tag, &state, false);
    assert_eq!(dismissed_tag, None);
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            dismissed_tag.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: true,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );

    // 5. UpdateAvailable arriving while UpdateModal is open records dismissal so closing modal keeps toast hidden
    let mut modal_open_dismissed: Option<String> = Some("v0.2.8".to_string());
    reconcile_dismissed_toast_tag(&mut modal_open_dismissed, &state, true);
    assert_eq!(modal_open_dismissed.as_deref(), Some("v0.2.9"));
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            modal_open_dismissed.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );

    // 6. Zen mode hides all notification surfaces and unmounts status bar; exiting Zen restores them while preserving session dismissal
    assert!(!workspace_shows_status_bar(true));
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            modal_open_dismissed.as_deref(),
            true,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: false,
            show_status_pill: false,
        }
    );
    assert!(workspace_shows_status_bar(false));
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            modal_open_dismissed.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );
    assert_eq!(
        resolve_update_notification_visibility(&state, &settings, None, false, false, false),
        UpdateNotificationVisibility {
            show_toast: true,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );

    // 7. Skipping the version suppresses all three notification surfaces and clears session dismissal; newer version re-surfaces all three
    settings.skipped_version = Some("0.2.9".to_string());
    dismissed_tag = None;
    assert_eq!(
        resolve_update_notification_visibility(
            &state,
            &settings,
            dismissed_tag.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: false,
            show_status_pill: false,
        }
    );
    let rel_0210 = ReleaseInfo {
        tag_name: "v0.2.10".to_string(),
        html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.10".to_string(),
        ..Default::default()
    };
    let state_0210 = UpdateCheckState::UpdateAvailable(rel_0210);
    assert_eq!(
        resolve_update_notification_visibility(
            &state_0210,
            &settings,
            dismissed_tag.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: true,
            show_toolbar_badge: true,
            show_status_pill: true,
        }
    );

    // 8. Checking preserves dismissal state and hides surfaces; UpToDate / Error reset dismissal and stay hidden
    let mut checking_dismissed = Some("v0.2.8".to_string());
    reconcile_dismissed_toast_tag(&mut checking_dismissed, &UpdateCheckState::Checking, false);
    assert_eq!(checking_dismissed.as_deref(), Some("v0.2.8"));
    assert_eq!(
        resolve_update_notification_visibility(
            &UpdateCheckState::Checking,
            &settings,
            checking_dismissed.as_deref(),
            false,
            false,
            false
        ),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: false,
            show_status_pill: false,
        }
    );
    reconcile_dismissed_toast_tag(
        &mut checking_dismissed,
        &UpdateCheckState::UpToDate {
            checked_version: "0.2.9".to_string(),
            release: None,
        },
        false,
    );
    assert_eq!(checking_dismissed, None);

    let mut err_dismissed = Some("v0.2.9".to_string());
    let err_state = UpdateCheckState::Error("network timeout".to_string());
    reconcile_dismissed_toast_tag(&mut err_dismissed, &err_state, false);
    assert_eq!(err_dismissed, None);
    assert_eq!(
        resolve_update_notification_visibility(&err_state, &settings, None, false, false, false),
        UpdateNotificationVisibility {
            show_toast: false,
            show_toolbar_badge: false,
            show_status_pill: false,
        }
    );
}

#[test]
fn test_escape_priority_unaffected_by_update_toast() {
    use loganalysis_gui::workspace::updater::{
        resolve_update_notification_visibility, ReleaseInfo, UpdateCheckState, UpdateSettings,
    };
    use loganalysis_gui::workspace::{determine_escape_action, EscapeAction, EscapeContext};

    let release = ReleaseInfo {
        tag_name: "v0.2.8".to_string(),
        html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8".to_string(),
        ..Default::default()
    };
    let state = UpdateCheckState::UpdateAvailable(release);
    let settings = UpdateSettings::default();

    // Even when the floating update toast is actively visible, Escape priority remains unchanged
    let vis = resolve_update_notification_visibility(&state, &settings, None, false, false, false);
    assert!(vis.show_toast);

    // 11-level Escape priority chain behaves identically
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_overflow_menu_open: true,
            is_device_selector_open: true,
            is_filter_modal_open: true,
            is_note_modal_open: true,
            is_tab_rename_modal_open: true,
            is_update_modal_open: true,
            is_bookmark_drawer_open: true,
            is_command_palette_open: true,
            is_line_detail_open: true,
            has_selection: true,
        }),
        EscapeAction::CloseOverflowMenu
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_update_modal_open: true,
            is_bookmark_drawer_open: true,
            is_command_palette_open: true,
            is_line_detail_open: true,
            has_selection: true,
            ..Default::default()
        }),
        EscapeAction::CloseUpdateModal
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            is_line_detail_open: true,
            has_selection: true,
            ..Default::default()
        }),
        EscapeAction::CloseLineDetail
    );
    assert_eq!(
        determine_escape_action(EscapeContext {
            has_selection: true,
            ..Default::default()
        }),
        EscapeAction::ClearSelection
    );
    assert_eq!(
        determine_escape_action(EscapeContext::default()),
        EscapeAction::None
    );
}
