pub mod adb;
pub mod buffer;
pub mod constants;
pub mod error;
pub mod export;
pub mod filter;
pub mod search;

pub use adb::{
    is_valid_device_serial, parse_adb_devices_output, resolve_adb_path, resolve_adb_path_checked,
    run_command_with_timeout, scan_adb_device_details, scan_adb_devices, start_logcat_stream,
    stream_log_lines, AdbDeviceInfo, LogcatStreamHandle,
};
pub use buffer::{
    column::{
        compute_facet_tags, parse_column_line_auto, parse_column_line_with_parsers,
        parse_logcat_column_line, BriefColumnParser, LogFormatParser, ParsedColumnLine,
        ThreadtimeColumnParser, BRIEF_COLUMN_PARSER, DEFAULT_COLUMN_PARSERS,
        THREADTIME_COLUMN_PARSER,
    },
    correlation::find_nearest_timestamp_row,
    file_buffer::FileLogBuffer,
    measure_display_width,
    merged_buffer::{MergedLineRef, MergedLogBuffer},
    stream_buffer::{SharedStreamBuffer, StreamBufferInner, StreamLogBuffer, STREAM_PAGE_SIZE},
    timestamp::{
        compute_delta_micros, compute_delta_micros_typed, extract_timestamp,
        extract_timestamp_with_kind, format_delta_micros, format_epoch_utc, LatencyLevel,
        LogTimestamp, ParsedTimestamp, TimestampKind,
    },
    ActiveLogSource, LogSource,
};
pub use constants::{
    parse_color_spec, ASYNC_SEARCH_THRESHOLD, COLOR_MAP, MAX_MONITOR_LINES, MONITOR_TRIM_BATCH,
    SAFE_HEAP_FILE_THRESHOLD_BYTES, TEXT_COLOR_MAP,
};
pub use error::{AdbError, FilterError, SearchError};
pub use export::{escape_html, generate_html_report, Bookmark, BookmarkManager, HtmlReportOptions};
pub use filter::{
    append_streaming_batch, append_streaming_batch_with_matcher, contrast_ratio,
    deduplicate_filter_tab_ids, detect_line_severity, evaluate_and_style_line,
    evaluate_and_style_line_with_matcher, evaluate_and_style_line_with_matcher_full,
    evaluate_contrast, execute_filtering, find_nearest_anchor_row, parse_filters_json,
    CompiledMatcher, CompiledStreamFilters, ContrastLevel, EpsTimelineBucket, EpsTimelineData,
    FilterResult, FilterRule, FilterTabData, HeatmapBucket, HeatmapData, LineSeverity,
    MultiFilterMatcher, PreparedFilter, ResolvedStyle,
};
pub use search::{
    fuzzy_match, fuzzy_match_detailed, search_in_log, FuzzyMatchResult, SearchQuery, SearchResult,
};
pub use uuid;
