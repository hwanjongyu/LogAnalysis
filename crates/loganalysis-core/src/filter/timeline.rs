use rayon::prelude::*;

use crate::buffer::timestamp::{
    extract_timestamp_with_kind, normalize_month_day_rollover, TimestampKind,
    EARLY_YEAR_THRESHOLD_MICROS, YEAR_ROLLOVER_THRESHOLD_MICROS,
};
use crate::buffer::LogSource;
use crate::filter::engine::ResolvedStyle;
use crate::filter::heatmap::{detect_line_severity, LineSeverity};

const TIMELINE_PARALLEL_THRESHOLD: usize = 40_000;
const TIMELINE_CHUNK_SIZE: usize = 8192;

const FLAG_MONTH_DAY: u8 = 1 << 0;
const FLAG_SEVERITY_ERROR: u8 = 1 << 1;
const FLAG_SEVERITY_WARN: u8 = 1 << 2;

#[derive(Clone, Copy)]
struct CachedTimelineRow {
    raw_micros: i64,
    chunk_offset: u32,
    flags: u8,
}

const _: () = assert!(std::mem::size_of::<CachedTimelineRow>() == 16);

struct ChunkSummary {
    rows: Vec<CachedTimelineRow>,
    first_month_day: Option<(usize, i64)>,
    non_md_min: i64,
    non_md_max: i64,
    has_non_md: bool,
    md_early_min: i64,
    md_early_max: i64,
    has_md_early: bool,
    md_other_min: i64,
    md_other_max: i64,
    has_md_other: bool,
}

impl ChunkSummary {
    fn new(capacity: usize) -> Self {
        Self {
            rows: Vec::with_capacity(capacity),
            first_month_day: None,
            non_md_min: i64::MAX,
            non_md_max: i64::MIN,
            has_non_md: false,
            md_early_min: i64::MAX,
            md_early_max: i64::MIN,
            has_md_early: false,
            md_other_min: i64::MAX,
            md_other_max: i64::MIN,
            has_md_other: false,
        }
    }
}

fn scan_timeline_chunk(
    source: &dyn LogSource,
    base_vis_idx: usize,
    chunk: &[usize],
    styles: &[ResolvedStyle],
) -> ChunkSummary {
    debug_assert!(chunk.len() <= u32::MAX as usize);
    let mut summary = ChunkSummary::new(chunk.len());
    for (offset, &src_idx) in chunk.iter().enumerate() {
        let Some(raw_micros) = source.get_timestamp_micros(src_idx) else {
            continue;
        };
        let vis_idx = base_vis_idx + offset;
        let raw = source.get_raw_line(src_idx);
        let is_md = raw
            .and_then(extract_timestamp_with_kind)
            .is_some_and(|p| p.kind == TimestampKind::MonthDayTime);

        let mut flags = 0u8;
        if is_md {
            flags |= FLAG_MONTH_DAY;
            if summary.first_month_day.is_none() {
                summary.first_month_day = Some((vis_idx, raw_micros));
            }
            if (0..=EARLY_YEAR_THRESHOLD_MICROS).contains(&raw_micros) {
                summary.has_md_early = true;
                if raw_micros < summary.md_early_min {
                    summary.md_early_min = raw_micros;
                }
                if raw_micros > summary.md_early_max {
                    summary.md_early_max = raw_micros;
                }
            } else {
                summary.has_md_other = true;
                if raw_micros < summary.md_other_min {
                    summary.md_other_min = raw_micros;
                }
                if raw_micros > summary.md_other_max {
                    summary.md_other_max = raw_micros;
                }
            }
        } else {
            summary.has_non_md = true;
            if raw_micros < summary.non_md_min {
                summary.non_md_min = raw_micros;
            }
            if raw_micros > summary.non_md_max {
                summary.non_md_max = raw_micros;
            }
        }

        let style = styles.get(vis_idx).copied().unwrap_or_default();
        match detect_line_severity(raw, &style) {
            LineSeverity::Error => flags |= FLAG_SEVERITY_ERROR,
            LineSeverity::Warning => flags |= FLAG_SEVERITY_WARN,
            _ => {}
        }

        summary.rows.push(CachedTimelineRow {
            raw_micros,
            chunk_offset: offset as u32,
            flags,
        });
    }
    summary
}

#[inline]
fn bin_cached_rows(
    rows: &[CachedTimelineRow],
    chunk_base: usize,
    first_month_day_ts: Option<i64>,
    min_micros: i64,
    actual_buckets: usize,
    total_duration_us: u128,
    buckets: &mut [EpsTimelineBucket],
) -> usize {
    let mut stamped = 0usize;
    let bucket_count_u128 = actual_buckets as u128;
    let last_bucket = (actual_buckets - 1) as u128;
    let rollover_anchor = first_month_day_ts.filter(|&a| a >= YEAR_ROLLOVER_THRESHOLD_MICROS);

    for row in rows {
        let micros = if (row.flags & FLAG_MONTH_DAY) != 0 {
            if let Some(anchor) = rollover_anchor {
                normalize_month_day_rollover(row.raw_micros, anchor)
            } else {
                row.raw_micros
            }
        } else {
            row.raw_micros
        };
        let offset = micros.abs_diff(min_micros) as u128;
        let b_idx = ((offset * bucket_count_u128) / total_duration_us).min(last_bucket) as usize;

        let bucket = &mut buckets[b_idx];
        bucket.total_count += 1;
        stamped += 1;

        if bucket.start_visible_row.is_none() {
            bucket.start_visible_row = Some(chunk_base + (row.chunk_offset as usize));
        }

        if (row.flags & FLAG_SEVERITY_ERROR) != 0 {
            bucket.error_count += 1;
        } else if (row.flags & FLAG_SEVERITY_WARN) != 0 {
            bucket.warn_count += 1;
        }
    }
    stamped
}

/// Single temporal aggregation bucket representing events within a time slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct EpsTimelineBucket {
    pub start_micros: i64,
    pub end_micros: i64,
    pub total_count: u32,
    pub error_count: u32,
    pub warn_count: u32,
    pub start_visible_row: Option<usize>,
    pub is_anomaly: bool,
}

impl EpsTimelineBucket {
    /// Computes the Events Per Second (EPS) rate for this bucket.
    #[inline]
    pub fn eps(&self) -> f64 {
        let duration_us = self.end_micros.abs_diff(self.start_micros).max(1);
        (self.total_count as f64) / (duration_us as f64 / 1_000_000.0)
    }
}

/// Comprehensive throughput profile data across the entire log timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EpsTimelineData {
    pub buckets: Vec<EpsTimelineBucket>,
    pub min_timestamp: i64,
    pub max_timestamp: i64,
    pub peak_count: u32,
    pub peak_eps: f64,
    pub avg_eps: f64,
    pub total_duration_secs: f64,
    pub has_timestamps: bool,
}

impl EpsTimelineData {
    /// Computes temporal throughput buckets and anomaly thresholds.
    pub fn compute(
        source: &dyn LogSource,
        visible_indices: &[usize],
        styles: &[ResolvedStyle],
        bucket_count: usize,
    ) -> Self {
        let total_visible = visible_indices.len();
        if total_visible == 0 || bucket_count == 0 {
            return Self::default();
        }

        // Pass 1: Scan visible rows once (caching parsed timestamp, MonthDayTime flag, and severity)
        let summaries: Vec<ChunkSummary> = if total_visible >= TIMELINE_PARALLEL_THRESHOLD {
            visible_indices
                .par_chunks(TIMELINE_CHUNK_SIZE)
                .enumerate()
                .map(|(chunk_idx, chunk)| {
                    scan_timeline_chunk(source, chunk_idx * TIMELINE_CHUNK_SIZE, chunk, styles)
                })
                .collect()
        } else {
            vec![scan_timeline_chunk(source, 0, visible_indices, styles)]
        };

        let mut first_month_day: Option<(usize, i64)> = None;
        let mut has_any_ts = false;
        for s in &summaries {
            if let Some((vis_idx, ts)) = s.first_month_day {
                match first_month_day {
                    Some((best_idx, _)) if best_idx <= vis_idx => {}
                    _ => first_month_day = Some((vis_idx, ts)),
                }
            }
            if s.has_non_md || s.has_md_early || s.has_md_other {
                has_any_ts = true;
            }
        }

        if !has_any_ts {
            return Self::default();
        }

        let first_month_day_ts = first_month_day.map(|(_, ts)| ts);
        let rollover_anchor = first_month_day_ts.filter(|&a| a >= YEAR_ROLLOVER_THRESHOLD_MICROS);

        let mut min_micros = i64::MAX;
        let mut max_micros = i64::MIN;
        for s in &summaries {
            if s.has_non_md {
                min_micros = min_micros.min(s.non_md_min);
                max_micros = max_micros.max(s.non_md_max);
            }
            if s.has_md_early {
                let (lo, hi) = if let Some(anchor) = rollover_anchor {
                    (
                        normalize_month_day_rollover(s.md_early_min, anchor),
                        normalize_month_day_rollover(s.md_early_max, anchor),
                    )
                } else {
                    (s.md_early_min, s.md_early_max)
                };
                min_micros = min_micros.min(lo);
                max_micros = max_micros.max(hi);
            }
            if s.has_md_other {
                min_micros = min_micros.min(s.md_other_min);
                max_micros = max_micros.max(s.md_other_max);
            }
        }

        let total_duration_us: u128 = max_micros.abs_diff(min_micros) as u128;
        if total_duration_us == 0 {
            return Self {
                min_timestamp: min_micros,
                max_timestamp: max_micros,
                has_timestamps: true,
                total_duration_secs: 0.0,
                ..Default::default()
            };
        }

        let actual_buckets = bucket_count.clamp(8, 128);
        let mut buckets = Vec::with_capacity(actual_buckets);
        for i in 0..actual_buckets {
            let b_start_off = ((i as u128) * total_duration_us) / (actual_buckets as u128);
            let b_end_off = (((i + 1) as u128) * total_duration_us) / (actual_buckets as u128);
            let start_micros = ((min_micros as i128) + (b_start_off as i128)) as i64;
            let end_micros = ((min_micros as i128) + (b_end_off as i128)) as i64;
            buckets.push(EpsTimelineBucket {
                start_micros,
                end_micros,
                total_count: 0,
                error_count: 0,
                warn_count: 0,
                start_visible_row: None,
                is_anomaly: false,
            });
        }

        // Pass 2: Bin cached rows using exact u128 proportioning (zero re-parsing of timestamps)
        let total_stamped_lines = if total_visible >= TIMELINE_PARALLEL_THRESHOLD {
            let (merged_buckets, stamped_total) = summaries
                .into_par_iter()
                .enumerate()
                .map(|(chunk_idx, summary)| {
                    let mut local = vec![EpsTimelineBucket::default(); actual_buckets];
                    let count = bin_cached_rows(
                        &summary.rows,
                        chunk_idx * TIMELINE_CHUNK_SIZE,
                        first_month_day_ts,
                        min_micros,
                        actual_buckets,
                        total_duration_us,
                        &mut local,
                    );
                    (local, count)
                })
                .reduce(
                    || (vec![EpsTimelineBucket::default(); actual_buckets], 0usize),
                    |(mut acc_b, acc_c), (b, c)| {
                        for (dst, src) in acc_b.iter_mut().zip(b) {
                            dst.total_count += src.total_count;
                            dst.error_count += src.error_count;
                            dst.warn_count += src.warn_count;
                            dst.start_visible_row =
                                match (dst.start_visible_row, src.start_visible_row) {
                                    (Some(a), Some(b)) => Some(a.min(b)),
                                    (Some(a), None) | (None, Some(a)) => Some(a),
                                    (None, None) => None,
                                };
                        }
                        (acc_b, acc_c + c)
                    },
                );

            for (dst, src) in buckets.iter_mut().zip(merged_buckets) {
                dst.total_count = src.total_count;
                dst.error_count = src.error_count;
                dst.warn_count = src.warn_count;
                dst.start_visible_row = src.start_visible_row;
            }
            stamped_total
        } else {
            bin_cached_rows(
                &summaries[0].rows,
                0,
                first_month_day_ts,
                min_micros,
                actual_buckets,
                total_duration_us,
                &mut buckets,
            )
        };

        // 3. Peak metrics & statistical anomaly detection
        let mut peak_count = 0u32;
        let mut peak_eps = 0.0f64;

        for b in &buckets {
            if b.total_count > peak_count {
                peak_count = b.total_count;
            }
            let eps = b.eps();
            if eps > peak_eps {
                peak_eps = eps;
            }
        }

        let total_duration_secs = (total_duration_us as f64) / 1_000_000.0;
        let avg_eps = if total_duration_secs > 0.0 {
            (total_stamped_lines as f64) / total_duration_secs
        } else {
            0.0
        };

        // 4. Anomaly detection: Flag buckets > mean + 3*sigma
        if actual_buckets > 0 && peak_count > 0 {
            let mean = (total_stamped_lines as f64) / (actual_buckets as f64);
            let variance: f64 = buckets
                .iter()
                .map(|b| {
                    let diff = (b.total_count as f64) - mean;
                    diff * diff
                })
                .sum::<f64>()
                / (actual_buckets as f64);

            let std_dev = variance.sqrt();
            let anomaly_threshold = mean + 3.0 * std_dev;

            if std_dev > 2.0 {
                for b in &mut buckets {
                    if (b.total_count as f64) > anomaly_threshold && b.total_count >= 10 {
                        b.is_anomaly = true;
                    }
                }
            }
        }

        Self {
            buckets,
            min_timestamp: min_micros,
            max_timestamp: max_micros,
            peak_count,
            peak_eps,
            avg_eps,
            total_duration_secs,
            has_timestamps: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    struct MockLogSource {
        lines: Vec<String>,
    }

    impl LogSource for MockLogSource {
        fn line_count(&self) -> usize {
            self.lines.len()
        }

        fn get_raw_line(&self, idx: usize) -> Option<&[u8]> {
            self.lines.get(idx).map(|s| s.as_bytes())
        }

        fn get_line(&self, idx: usize) -> Option<Cow<'_, str>> {
            self.lines.get(idx).map(|s| Cow::Borrowed(s.as_str()))
        }
    }

    #[test]
    fn test_timeline_empty_and_no_timestamps() {
        let empty_buf = MockLogSource { lines: vec![] };
        let data = EpsTimelineData::compute(&empty_buf, &[], &[], 60);
        assert!(!data.has_timestamps);
        assert_eq!(data.buckets.len(), 0);

        let non_timestamped = MockLogSource {
            lines: vec!["hello world".into(), "second line without time".into()],
        };
        let data2 = EpsTimelineData::compute(&non_timestamped, &[0, 1], &[], 60);
        assert!(!data2.has_timestamps);
        assert_eq!(data2.buckets.len(), 0);
    }

    #[test]
    fn test_timeline_binning_with_mock_timestamps() {
        let lines = vec![
            "11-06 18:00:00.000 1 1 I Tag: Step 1".into(),
            "11-06 18:00:10.000 1 1 W Tag: Step 2".into(),
            "11-06 18:00:20.000 1 1 E Tag: Step 3 Fatal".into(),
            "11-06 18:00:30.000 1 1 I Tag: Step 4".into(),
        ];
        let buf = MockLogSource { lines };
        let vis = vec![0, 1, 2, 3];
        let styles = vec![ResolvedStyle::default(); 4];

        let data = EpsTimelineData::compute(&buf, &vis, &styles, 10);
        assert!(data.has_timestamps);
        assert!(data.total_duration_secs >= 30.0);
        assert_eq!(data.buckets.len(), 10);
        assert!(data.peak_count >= 1);

        // Find bucket containing the Error line
        let has_err_bucket = data.buckets.iter().any(|b| b.error_count > 0);
        assert!(has_err_bucket);
    }

    #[test]
    fn test_timeline_anomaly_detection_sigma() {
        let mut lines = Vec::new();
        // 50 lines with 1 line/sec
        for s in 0..50 {
            lines.push(format!(
                "11-06 18:00:{:02}.000 1 1 I Tag: Normal log line {s}",
                s
            ));
        }
        // Burst of 100 lines at second 25
        for _ in 0..100 {
            lines.push("11-06 18:00:25.500 1 1 E Tag: Burst error!".into());
        }

        let buf = MockLogSource { lines };
        let count = buf.line_count();
        let vis: Vec<usize> = (0..count).collect();
        let styles = vec![ResolvedStyle::default(); count];

        let data = EpsTimelineData::compute(&buf, &vis, &styles, 20);
        assert!(data.has_timestamps);
        assert!(data.peak_count >= 100);

        // Verify anomaly was detected on the burst bucket
        let has_anomaly = data.buckets.iter().any(|b| b.is_anomaly);
        assert!(
            has_anomaly,
            "Anomaly threshold should trigger for 100x burst"
        );
    }

    #[test]
    fn test_timeline_year_rollover_dec31_to_jan01_nonzero_duration_and_accurate_buckets() {
        let lines = vec![
            "12-31 23:59:50.000 1 1 I Tag: Step 1 Pre-rollover".into(),
            "12-31 23:59:55.000 1 1 W Tag: Step 2 Warning before midnight".into(),
            "01-01 00:00:05.000 1 1 E Tag: Step 3 Error after midnight".into(),
            "01-01 00:00:10.000 1 1 I Tag: Step 4 Steady new year".into(),
        ];
        let buf = MockLogSource { lines };
        let count = buf.line_count();
        let vis: Vec<usize> = (0..count).collect();
        let styles = vec![ResolvedStyle::default(); count];

        let data = EpsTimelineData::compute(&buf, &vis, &styles, 10);
        assert!(data.has_timestamps);
        // Duration: 23:59:50 to 00:00:10 is exactly 20 seconds
        assert!(
            (data.total_duration_secs - 20.0).abs() < 0.1,
            "Total duration should be ~20s across year transition, got {}",
            data.total_duration_secs
        );
        assert_eq!(data.buckets.len(), 10);

        // Check error count in the latter half of the buckets
        let has_err_bucket = data.buckets[5..].iter().any(|b| b.error_count > 0);
        assert!(
            has_err_bucket,
            "Error on Jan 01 must appear in latter buckets"
        );

        // Check warn count in the first half of the buckets
        let has_warn_bucket = data.buckets[..5].iter().any(|b| b.warn_count > 0);
        assert!(
            has_warn_bucket,
            "Warn on Dec 31 must appear in early buckets"
        );

        // Total count across all buckets should equal 4
        let total_binned: u32 = data.buckets.iter().map(|b| b.total_count).sum();
        assert_eq!(total_binned, 4);

        // Average EPS should be non-zero and match 4 / 20.0 = 0.2
        assert!((data.avg_eps - 0.2).abs() < 0.05);
    }

    #[test]
    fn test_timeline_clock_skew_tiny_duration_and_empty_bucket_rows() {
        // Boundary clock skew: first line is +5s, second is +1s, third is +10s, fourth is +6s
        let skewed = MockLogSource {
            lines: vec![
                "11-06 18:00:05.000 1 1 I Tag: out of order 5".into(),
                "11-06 18:00:01.000 1 1 I Tag: earliest 1".into(),
                "11-06 18:00:10.000 1 1 I Tag: latest 10".into(),
                "11-06 18:00:06.000 1 1 I Tag: out of order 6".into(),
            ],
        };
        let vis = vec![0, 1, 2, 3];
        let styles = vec![ResolvedStyle::default(); 4];
        let data = EpsTimelineData::compute(&skewed, &vis, &styles, 10);
        let binned: u32 = data.buckets.iter().map(|b| b.total_count).sum();
        assert_eq!(binned, 4);
        assert!(data.buckets.iter().all(|b| b.start_micros <= b.end_micros));
        assert!(data
            .buckets
            .iter()
            .filter(|b| b.total_count == 0)
            .all(|b| b.start_visible_row.is_none()));

        // Tiny duration < bucket_count (5 us across 8 buckets) must never invert start/end
        let tiny = MockLogSource {
            lines: vec![
                "11-06 18:00:00.000 1 1 I Tag: a".into(),
                "11-06 18:00:00.005 1 1 I Tag: b".into(),
            ],
        };
        // 5000 us vs 16 buckets works; let's also test sub-microsecond via custom source below
        let tiny_data = EpsTimelineData::compute(&tiny, &[0, 1], &styles[..2], 16);
        assert!(tiny_data
            .buckets
            .iter()
            .all(|b| b.start_micros <= b.end_micros));

        struct NanoSpanSource;
        impl LogSource for NanoSpanSource {
            fn line_count(&self) -> usize {
                2
            }
            fn get_raw_line(&self, _idx: usize) -> Option<&[u8]> {
                Some(b"event")
            }
            fn get_timestamp_micros(&self, idx: usize) -> Option<i64> {
                Some(if idx == 0 { 100 } else { 103 })
            }
        }
        let nano_data = EpsTimelineData::compute(&NanoSpanSource, &[0, 1], &styles[..2], 32);
        assert_eq!(nano_data.buckets.len(), 32);
        assert!(nano_data
            .buckets
            .iter()
            .all(|b| b.start_micros <= b.end_micros));
    }

    #[test]
    fn test_timeline_iso8601_backward_jump_and_timeonly_not_mutated_by_rollover() {
        let lines = vec![
            "2026-11-06 12:00:00.000 1 1 I Tag: later event".into(),
            "2025-06-01 12:00:00.000 1 1 E Tag: earlier year backward jump".into(),
        ];
        let buf = MockLogSource { lines };
        let vis = vec![0, 1];
        let styles = vec![ResolvedStyle::default(); 2];
        let data = EpsTimelineData::compute(&buf, &vis, &styles, 10);

        let expected_min = extract_timestamp_with_kind(b"2025-06-01 12:00:00.000")
            .unwrap()
            .timestamp
            .total_micros;
        let expected_max = extract_timestamp_with_kind(b"2026-11-06 12:00:00.000")
            .unwrap()
            .timestamp
            .total_micros;

        assert!(data.has_timestamps);
        assert_eq!(data.min_timestamp, expected_min);
        assert_eq!(data.max_timestamp, expected_max);
        assert_eq!(data.buckets.iter().map(|b| b.total_count).sum::<u32>(), 2);

        // Also verify 2026-12-31 + 2026-01-01 and 2026-12-31 + TimeOnly 00:00:01 are never shifted
        let mixed = MockLogSource {
            lines: vec![
                "2026-12-31 23:59:59.000 1 1 I Tag: iso dec31".into(),
                "2026-01-01 00:00:01.000 1 1 I Tag: iso jan01".into(),
                "00:00:01.000 TimeOnly event".into(),
            ],
        };
        let mixed_data =
            EpsTimelineData::compute(&mixed, &[0, 1, 2], &[ResolvedStyle::default(); 3], 10);
        let time_only_ts = extract_timestamp_with_kind(b"00:00:01.000 TimeOnly event")
            .unwrap()
            .timestamp
            .total_micros;
        let iso_dec31_ts = extract_timestamp_with_kind(b"2026-12-31 23:59:59.000")
            .unwrap()
            .timestamp
            .total_micros;
        assert_eq!(mixed_data.min_timestamp, time_only_ts);
        assert_eq!(mixed_data.max_timestamp, iso_dec31_ts);
    }

    /// Reference implementation matching the original two-pass sequential algorithm.
    fn compute_reference(
        source: &dyn LogSource,
        visible_indices: &[usize],
        styles: &[ResolvedStyle],
        bucket_count: usize,
    ) -> EpsTimelineData {
        let total_visible = visible_indices.len();
        if total_visible == 0 || bucket_count == 0 {
            return EpsTimelineData::default();
        }

        let mut first_month_day_ts: Option<i64> = None;
        let mut has_any_ts = false;
        let mut min_micros = i64::MAX;
        let mut max_micros = i64::MIN;

        for &src_idx in visible_indices {
            let Some(raw_micros) = source.get_timestamp_micros(src_idx) else {
                continue;
            };
            let kind = source
                .get_raw_line(src_idx)
                .and_then(extract_timestamp_with_kind)
                .map(|p| p.kind);
            let micros = if kind == Some(TimestampKind::MonthDayTime) {
                let anchor = *first_month_day_ts.get_or_insert(raw_micros);
                normalize_month_day_rollover(raw_micros, anchor)
            } else {
                raw_micros
            };
            has_any_ts = true;
            if micros < min_micros {
                min_micros = micros;
            }
            if micros > max_micros {
                max_micros = micros;
            }
        }

        if !has_any_ts {
            return EpsTimelineData::default();
        }

        let total_duration_us: u128 = max_micros.abs_diff(min_micros) as u128;
        if total_duration_us == 0 {
            return EpsTimelineData {
                min_timestamp: min_micros,
                max_timestamp: max_micros,
                has_timestamps: true,
                total_duration_secs: 0.0,
                ..Default::default()
            };
        }

        let actual_buckets = bucket_count.clamp(8, 128);
        let mut buckets = Vec::with_capacity(actual_buckets);
        for i in 0..actual_buckets {
            let b_start_off = ((i as u128) * total_duration_us) / (actual_buckets as u128);
            let b_end_off = (((i + 1) as u128) * total_duration_us) / (actual_buckets as u128);
            let start_micros = ((min_micros as i128) + (b_start_off as i128)) as i64;
            let end_micros = ((min_micros as i128) + (b_end_off as i128)) as i64;
            buckets.push(EpsTimelineBucket {
                start_micros,
                end_micros,
                total_count: 0,
                error_count: 0,
                warn_count: 0,
                start_visible_row: None,
                is_anomaly: false,
            });
        }

        let mut first_seen = vec![false; actual_buckets];
        let mut total_stamped_lines = 0usize;

        for (vis_idx, &src_idx) in visible_indices.iter().enumerate() {
            let Some(raw_micros) = source.get_timestamp_micros(src_idx) else {
                continue;
            };
            let micros = match (
                first_month_day_ts,
                source
                    .get_raw_line(src_idx)
                    .and_then(extract_timestamp_with_kind)
                    .map(|p| p.kind),
            ) {
                (Some(anchor), Some(TimestampKind::MonthDayTime)) => {
                    normalize_month_day_rollover(raw_micros, anchor)
                }
                _ => raw_micros,
            };
            let offset = micros.abs_diff(min_micros) as u128;
            let b_idx = ((offset * (actual_buckets as u128)) / total_duration_us)
                .min((actual_buckets - 1) as u128) as usize;
            buckets[b_idx].total_count += 1;
            total_stamped_lines += 1;
            if !first_seen[b_idx] {
                first_seen[b_idx] = true;
                buckets[b_idx].start_visible_row = Some(vis_idx);
            }
            let style = styles.get(vis_idx).copied().unwrap_or_default();
            let raw = source.get_raw_line(src_idx);
            match detect_line_severity(raw, &style) {
                LineSeverity::Error => buckets[b_idx].error_count += 1,
                LineSeverity::Warning => buckets[b_idx].warn_count += 1,
                _ => {}
            }
        }

        let mut peak_count = 0u32;
        let mut peak_eps = 0.0f64;
        for b in &buckets {
            if b.total_count > peak_count {
                peak_count = b.total_count;
            }
            let eps = b.eps();
            if eps > peak_eps {
                peak_eps = eps;
            }
        }

        let total_duration_secs = (total_duration_us as f64) / 1_000_000.0;
        let avg_eps = if total_duration_secs > 0.0 {
            (total_stamped_lines as f64) / total_duration_secs
        } else {
            0.0
        };

        if actual_buckets > 0 && peak_count > 0 {
            let mean = (total_stamped_lines as f64) / (actual_buckets as f64);
            let variance: f64 = buckets
                .iter()
                .map(|b| {
                    let diff = (b.total_count as f64) - mean;
                    diff * diff
                })
                .sum::<f64>()
                / (actual_buckets as f64);
            let std_dev = variance.sqrt();
            let anomaly_threshold = mean + 3.0 * std_dev;
            if std_dev > 2.0 {
                for b in &mut buckets {
                    if (b.total_count as f64) > anomaly_threshold && b.total_count >= 10 {
                        b.is_anomaly = true;
                    }
                }
            }
        }

        EpsTimelineData {
            buckets,
            min_timestamp: min_micros,
            max_timestamp: max_micros,
            peak_count,
            peak_eps,
            avg_eps,
            total_duration_secs,
            has_timestamps: true,
        }
    }

    #[test]
    fn test_timeline_parallel_matches_reference_bit_for_bit_45k() {
        const TOTAL: usize = 45_000;
        let mut lines = Vec::with_capacity(TOTAL);
        let mut styles = Vec::with_capacity(TOTAL);

        for i in 0..TOTAL {
            let line = if i % 19 == 0 {
                // Unstamped continuation line
                format!(
                    "\tat com.example.Worker.run(Worker.java:{})",
                    10 + (i % 500)
                )
            } else if i == 15_000 {
                // Explicit ISO-8601 line mixed in (must not shift via rollover)
                "1970-12-31 23:59:55.000 10 20 E IsoTag: iso boundary error".to_string()
            } else if i == 30_000 {
                "1971-01-01 00:00:05.000 10 20 W IsoTag: iso boundary warning".to_string()
            } else if i < 22_500 {
                // Dec 31 pre-rollover MonthDayTime lines
                let sec = (i % 60) as u32;
                let ms = (i % 1000) as u32;
                let lvl = match i % 13 {
                    0 => 'E',
                    1 | 2 => 'W',
                    _ => 'I',
                };
                format!("12-31 23:59:{sec:02}.{ms:03} 100 200 {lvl} RollTag: pre {i}")
            } else {
                // Jan 01 post-rollover MonthDayTime lines
                let sec = (i % 60) as u32;
                let ms = (i % 1000) as u32;
                let lvl = match i % 11 {
                    0 => 'E',
                    1 | 2 => 'W',
                    _ => 'I',
                };
                format!("01-01 00:00:{sec:02}.{ms:03} 100 200 {lvl} RollTag: post {i}")
            };
            let style = if i % 29 == 0 {
                ResolvedStyle {
                    bg_hex: Some(0xef4444),
                    fg_hex: None,
                    is_matched: true,
                }
            } else if i % 31 == 0 {
                ResolvedStyle {
                    bg_hex: None,
                    fg_hex: Some(0xffaa00),
                    is_matched: true,
                }
            } else {
                ResolvedStyle::default()
            };
            lines.push(line);
            styles.push(style);
        }

        let buf = MockLogSource { lines };
        let vis: Vec<usize> = (0..TOTAL).collect();

        let expected = compute_reference(&buf, &vis, &styles, 64);
        let actual = EpsTimelineData::compute(&buf, &vis, &styles, 64);

        assert_eq!(actual.has_timestamps, expected.has_timestamps);
        assert_eq!(actual.min_timestamp, expected.min_timestamp);
        assert_eq!(actual.max_timestamp, expected.max_timestamp);
        assert_eq!(actual.peak_count, expected.peak_count);
        assert_eq!(actual.peak_eps.to_bits(), expected.peak_eps.to_bits());
        assert_eq!(actual.avg_eps.to_bits(), expected.avg_eps.to_bits());
        assert_eq!(
            actual.total_duration_secs.to_bits(),
            expected.total_duration_secs.to_bits()
        );
        assert_eq!(actual.buckets, expected.buckets);
    }
}
