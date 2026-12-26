use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use loganalysis_core::{
    execute_filtering, parse_column_line_auto, search_in_log, EpsTimelineData, FileLogBuffer,
    FilterRule, HeatmapData, LogSource, ResolvedStyle, SearchQuery,
};
use tempfile::NamedTempFile;

const LINE_COUNT: usize = 500_000;
const WARMUP_RUNS: usize = 2;
const TIMED_RUNS: usize = 5;

const TAGS: [&str; 12] = [
    "ActivityManager",
    "WindowManager",
    "SurfaceFlinger",
    "AudioFlinger",
    "Binder",
    "NetworkStats",
    "PackageManager",
    "PowerManager",
    "Choreographer",
    "BluetoothGatt",
    "CameraService",
    "SystemUI",
];

const MESSAGES: [&str; 8] = [
    "Scheduled frame render elapsed=14ms state=ACTIVE",
    "Transaction completed uid=10142 code=7 status=OK",
    "Skipped 3 frames! The application may be doing too much work on its main thread.",
    "Binder call latency=23ms target=android.app.IActivityManager",
    "Battery level=84 temp=312 voltage=4120mV charging=false",
    "Network interface wlan0 rx_bytes=482192 tx_bytes=129340",
    "GC concurrent copying freed 4128KB AllocSpace objects, paused 2.1ms",
    "WakeLock acquire flags=PARTIAL_WAKE_LOCK tag=SyncService",
];

fn generate_dataset() -> (NamedTempFile, Vec<String>) {
    let mut tmp = NamedTempFile::new().expect("create temp log file");
    let mut lines = Vec::with_capacity(LINE_COUNT);
    let mut buf = String::with_capacity(LINE_COUNT * 96);

    // 2 hours = 7,200,000 ms across 500,000 lines (~14.4 ms/line)
    let span_ms: u64 = 2 * 3600 * 1000;

    for i in 0..LINE_COUNT {
        let mod100 = i % 100;
        let line = if mod100 == 17 || mod100 == 67 {
            // Stack-trace continuation line (no timestamp)
            format!(
                "\tat com.example.app.ServiceManager.handleMessage(ServiceManager.java:{})",
                120 + (i % 400)
            )
        } else {
            let total_ms = (i as u64 * span_ms) / (LINE_COUNT as u64);
            let hour = 10 + (total_ms / 3_600_000);
            let minute = (total_ms % 3_600_000) / 60_000;
            let second = (total_ms % 60_000) / 1_000;
            let millis = total_ms % 1_000;

            let pid = 1000 + (i % 40) * 17;
            let tid = pid + (i % 8);
            let tag = TAGS[i % TAGS.len()];
            let level = match i % 20 {
                0 => 'E',
                1 | 2 => 'W',
                3..=8 => 'D',
                _ => 'I',
            };

            if mod100 == 42 {
                // Occasional CJK / UTF-8 message
                format!(
                    "11-06 {hour:02}:{minute:02}:{second:02}.{millis:03} {pid:5} {tid:5} {level} {tag}: 알림 처리 완료 seq={i} 상태=정상 메시지"
                )
            } else if level == 'E' {
                format!(
                    "11-06 {hour:02}:{minute:02}:{second:02}.{millis:03} {pid:5} {tid:5} E {tag}: ERROR TimeoutException waiting for binder reply seq={i}"
                )
            } else if level == 'W' {
                format!(
                    "11-06 {hour:02}:{minute:02}:{second:02}.{millis:03} {pid:5} {tid:5} W {tag}: WARNING Slow dispatch detected duration={}ms seq={i}",
                    120 + (i % 500)
                )
            } else {
                let msg = MESSAGES[(i * 7 + (i >> 4)) % MESSAGES.len()];
                format!(
                    "11-06 {hour:02}:{minute:02}:{second:02}.{millis:03} {pid:5} {tid:5} {level} {tag}: {msg} seq={i}"
                )
            }
        };

        buf.push_str(&line);
        buf.push('\n');
        lines.push(line);
    }

    tmp.write_all(buf.as_bytes()).expect("write temp log file");
    tmp.flush().expect("flush temp log file");

    (tmp, lines)
}

fn bench<F, R>(name: &str, lines: usize, mut f: F)
where
    F: FnMut() -> R,
{
    for _ in 0..WARMUP_RUNS {
        black_box(f());
    }

    let mut samples_ms = Vec::with_capacity(TIMED_RUNS);
    for _ in 0..TIMED_RUNS {
        let start = Instant::now();
        black_box(f());
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        samples_ms.push(elapsed);
    }

    samples_ms.sort_by(|a, b| a.total_cmp(b));
    let median_ms = samples_ms[samples_ms.len() / 2];
    let min_ms = samples_ms[0];
    let throughput_mlps = (lines as f64 / 1_000_000.0) / (median_ms / 1000.0);

    println!(
        "{name:<38} | median: {median_ms:8.2} ms | min: {min_ms:8.2} ms | {throughput_mlps:6.2} M lines/s"
    );
}

fn literal_rules() -> Vec<FilterRule> {
    let patterns = [
        ("ActivityManager", false, false, "Blue"),
        ("WindowManager", false, false, "Green"),
        ("SurfaceFlinger", true, false, "None"),
        ("TimeoutException", true, false, "Red"),
        ("Slow dispatch", false, false, "Orange"),
        ("Binder", true, false, "None"),
        ("WakeLock", false, true, "None"),
        ("알림", true, false, "Pink"),
    ];
    patterns
        .into_iter()
        .map(|(text, case_sensitive, exclude, bg_color)| FilterRule {
            text: text.to_string(),
            case_sensitive,
            regex: false,
            exclude,
            bg_color: bg_color.to_string(),
            text_color: "None".to_string(),
            active: true,
            ..Default::default()
        })
        .collect()
}

fn mixed_regex_rules() -> Vec<FilterRule> {
    vec![
        FilterRule {
            text: "ActivityManager".to_string(),
            case_sensitive: true,
            regex: false,
            bg_color: "Blue".to_string(),
            active: true,
            ..Default::default()
        },
        FilterRule {
            text: "ERROR".to_string(),
            case_sensitive: true,
            regex: false,
            bg_color: "Red".to_string(),
            active: true,
            ..Default::default()
        },
        FilterRule {
            text: "WARNING".to_string(),
            case_sensitive: false,
            regex: false,
            bg_color: "Orange".to_string(),
            active: true,
            ..Default::default()
        },
        FilterRule {
            text: r"latency=\d+ms".to_string(),
            case_sensitive: false,
            regex: true,
            bg_color: "None".to_string(),
            text_color: "Cyan".to_string(),
            active: true,
            ..Default::default()
        },
        FilterRule {
            text: r"duration=(?:[2-9]\d\d|\d{4,})ms".to_string(),
            case_sensitive: true,
            regex: true,
            bg_color: "None".to_string(),
            text_color: "Amber".to_string(),
            active: true,
            ..Default::default()
        },
        FilterRule {
            text: r"ServiceManager\.java:\d+".to_string(),
            case_sensitive: true,
            regex: true,
            exclude: true,
            active: true,
            ..Default::default()
        },
    ]
}

fn main() {
    let (tmp_file, raw_lines) = generate_dataset();
    let file_path = tmp_file.path().to_path_buf();
    let file_size_mb =
        std::fs::metadata(&file_path).expect("stat temp file").len() as f64 / (1024.0 * 1024.0);

    println!(
        "loganalysis-core benchmark suite | lines={LINE_COUNT} | file={file_size_mb:.2} MiB | warmup={WARMUP_RUNS} | runs={TIMED_RUNS}"
    );
    println!("{}", "-".repeat(95));

    // 1. file_buffer_open_heap_500k
    bench("file_buffer_open_heap_500k", LINE_COUNT, || {
        let buf = FileLogBuffer::open_heap(&file_path).expect("open_heap");
        buf.line_count()
    });

    let buffer = FileLogBuffer::open_heap(&file_path).expect("open_heap fixture");
    let total_lines = buffer.line_count();
    assert_eq!(total_lines, LINE_COUNT);
    let visible_indices: Vec<usize> = (0..total_lines).collect();
    let default_styles = vec![ResolvedStyle::default(); total_lines];

    // 2. execute_filtering_no_rules_500k
    bench("execute_filtering_no_rules_500k", LINE_COUNT, || {
        execute_filtering(&buffer, &[], false, None, 0)
            .expect("no-rules filter")
            .visible_indices
            .len()
    });

    // 3. execute_filtering_8_literals_500k
    let lit_rules = literal_rules();
    bench("execute_filtering_8_literals_500k", LINE_COUNT, || {
        execute_filtering(&buffer, &lit_rules, false, None, 0)
            .expect("8-literal filter")
            .total_matched_lines
    });

    // 4. execute_filtering_mixed_regex_500k
    let regex_rules = mixed_regex_rules();
    bench("execute_filtering_mixed_regex_500k", LINE_COUNT, || {
        execute_filtering(&buffer, &regex_rules, false, None, 0)
            .expect("mixed-regex filter")
            .total_matched_lines
    });

    // 5. heatmap_compute_500k
    bench("heatmap_compute_500k", LINE_COUNT, || {
        HeatmapData::compute(&buffer, &visible_indices, &default_styles, 256).total_errors
    });

    // 6. eps_timeline_compute_500k
    bench("eps_timeline_compute_500k", LINE_COUNT, || {
        EpsTimelineData::compute(&buffer, &visible_indices, &default_styles, 64).peak_count
    });

    // 7. search_in_log_500k (miss scan across all 500k lines)
    let search_query = SearchQuery {
        pattern: "NEVER_PRESENT_BENCHMARK_SENTINEL_XYZ".to_string(),
        case_sensitive: true,
        is_regex: false,
        forward: true,
    };
    bench("search_in_log_500k", LINE_COUNT, || {
        search_in_log(
            &buffer,
            &visible_indices,
            &search_query,
            None,
            None,
            0,
            None,
        )
        .expect("search_in_log")
        .is_some()
    });

    // 8. parse_column_line_auto_500k
    bench("parse_column_line_auto_500k", LINE_COUNT, || {
        let mut parsed_tags = 0usize;
        for line in &raw_lines {
            let parsed = parse_column_line_auto(black_box(line.as_str()));
            if parsed.tag.is_some() {
                parsed_tags += 1;
            }
        }
        parsed_tags
    });
}
