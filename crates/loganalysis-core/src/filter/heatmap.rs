use std::sync::OnceLock;

use aho_corasick::{AhoCorasick, AhoCorasickKind};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::buffer::LogSource;
use crate::filter::engine::ResolvedStyle;

/// Visual severity category for heatmap overview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineSeverity {
    Error,
    Warning,
    RuleMatch,
    Normal,
}

/// Aggregated severity bucket corresponding to a physical vertical segment of the scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct HeatmapBucket {
    pub error_count: u32,
    pub warn_count: u32,
    pub match_count: u32,
    /// The first visible line index that mapped into this bucket
    pub start_line_index: usize,
    /// The last visible line index that mapped into this bucket
    pub end_line_index: usize,
}

impl HeatmapBucket {
    #[inline]
    pub fn dominant_severity(&self) -> Option<LineSeverity> {
        if self.error_count > 0 {
            Some(LineSeverity::Error)
        } else if self.warn_count > 0 {
            Some(LineSeverity::Warning)
        } else if self.match_count > 0 {
            Some(LineSeverity::RuleMatch)
        } else {
            None
        }
    }

    #[inline]
    pub fn total_count(&self) -> u32 {
        self.error_count + self.warn_count + self.match_count
    }
}

/// Complete aggregated overview data ready for constant-time GPU rendering.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeatmapData {
    pub buckets: Vec<HeatmapBucket>,
    pub total_errors: usize,
    pub total_warnings: usize,
    pub total_matches: usize,
    pub total_lines: usize,
}

impl HeatmapData {
    /// Computes spatial overview buckets using parallel SIMD classification when beneficial.
    pub fn compute(
        source: &dyn LogSource,
        visible_indices: &[usize],
        styles: &[ResolvedStyle],
        bucket_count: usize,
    ) -> Self {
        let total_lines = visible_indices.len();
        if total_lines == 0 || bucket_count == 0 {
            return Self::default();
        }

        let actual_buckets = bucket_count.min(total_lines).max(1);

        // Precompute line index ranges for each bucket
        let mut template_buckets = vec![HeatmapBucket::default(); actual_buckets];
        for (b_idx, bucket) in template_buckets.iter_mut().enumerate() {
            let start_line = (b_idx * total_lines) / actual_buckets;
            let end_line = (((b_idx + 1) * total_lines) / actual_buckets).saturating_sub(1);
            bucket.start_line_index = start_line;
            bucket.end_line_index = end_line.max(start_line);
        }

        // Parallel reduction for high-throughput multi-core aggregation
        let merged_buckets = if total_lines >= 40_000 {
            const CHUNK_SIZE: usize = 8192;
            visible_indices
                .par_chunks(CHUNK_SIZE)
                .enumerate()
                .fold(
                    || vec![HeatmapBucket::default(); actual_buckets],
                    |mut acc, (chunk_idx, chunk)| {
                        let base_idx = chunk_idx * CHUNK_SIZE;
                        for (offset, &src_idx) in chunk.iter().enumerate() {
                            let vis_idx = base_idx + offset;
                            let b_idx = (vis_idx * actual_buckets) / total_lines;
                            let b_idx = b_idx.min(actual_buckets - 1);

                            let style = styles.get(vis_idx).copied().unwrap_or_default();
                            let raw_line = source.get_raw_line(src_idx);
                            let severity = detect_line_severity(raw_line, &style);

                            match severity {
                                LineSeverity::Error => acc[b_idx].error_count += 1,
                                LineSeverity::Warning => acc[b_idx].warn_count += 1,
                                LineSeverity::RuleMatch => acc[b_idx].match_count += 1,
                                LineSeverity::Normal => {}
                            }
                        }
                        acc
                    },
                )
                .reduce(
                    || vec![HeatmapBucket::default(); actual_buckets],
                    |mut acc1, acc2| {
                        for (a1, a2) in acc1.iter_mut().zip(acc2.iter()) {
                            a1.error_count += a2.error_count;
                            a1.warn_count += a2.warn_count;
                            a1.match_count += a2.match_count;
                        }
                        acc1
                    },
                )
        } else {
            let mut acc = vec![HeatmapBucket::default(); actual_buckets];
            for (vis_idx, &src_idx) in visible_indices.iter().enumerate() {
                let b_idx = (vis_idx * actual_buckets) / total_lines;
                let b_idx = b_idx.min(actual_buckets - 1);

                let style = styles.get(vis_idx).copied().unwrap_or_default();
                let raw_line = source.get_raw_line(src_idx);
                let severity = detect_line_severity(raw_line, &style);

                match severity {
                    LineSeverity::Error => acc[b_idx].error_count += 1,
                    LineSeverity::Warning => acc[b_idx].warn_count += 1,
                    LineSeverity::RuleMatch => acc[b_idx].match_count += 1,
                    LineSeverity::Normal => {}
                }
            }
            acc
        };

        // Combine counts with precomputed ranges
        let mut total_errors = 0;
        let mut total_warnings = 0;
        let mut total_matches = 0;

        for (target, computed) in template_buckets.iter_mut().zip(merged_buckets) {
            target.error_count = computed.error_count;
            target.warn_count = computed.warn_count;
            target.match_count = computed.match_count;

            total_errors += target.error_count as usize;
            total_warnings += target.warn_count as usize;
            total_matches += target.match_count as usize;
        }

        Self {
            buckets: template_buckets,
            total_errors,
            total_warnings,
            total_matches,
            total_lines,
        }
    }
}

/// Evaluates a line's visual severity using resolved filter style priorities first,
/// falling back to raw byte keyword inspection.
#[inline]
pub fn detect_line_severity(raw_line: Option<&[u8]>, style: &ResolvedStyle) -> LineSeverity {
    // 1. Check style colors first (user-defined rules have top precedence: Error > Warning)
    if style.bg_hex.is_some_and(is_error_color) || style.fg_hex.is_some_and(is_error_color) {
        return LineSeverity::Error;
    }
    if style.bg_hex.is_some_and(is_warn_color) || style.fg_hex.is_some_and(is_warn_color) {
        return LineSeverity::Warning;
    }

    // 2. High-speed raw byte heuristics (Android logcat & standard logs)
    if let Some(bytes) = raw_line {
        if let Some(severity) = detect_keyword_severity(bytes) {
            return severity;
        }
    }

    // 3. User-defined rule match without red/orange color
    if style.is_matched
        || style.bg_hex.is_some()
        || (style.fg_hex.is_some() && style.fg_hex != Some(0x808080))
    {
        return LineSeverity::RuleMatch;
    }

    LineSeverity::Normal
}

#[inline]
fn rgb_to_hsv(hex: u32) -> (f32, f32, f32) {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;

    let s = if max == 0.0 { 0.0 } else { delta / max };
    let h = if delta == 0.0 {
        0.0
    } else {
        let raw = if max == r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        (raw * 60.0).rem_euclid(360.0)
    };

    (h, s, max)
}

#[inline]
fn is_error_color(hex: u32) -> bool {
    let (h, s, v) = rgb_to_hsv(hex);
    v > 0.0 && s >= 0.25 && (h <= 18.0 || h >= 340.0)
}

#[inline]
fn is_warn_color(hex: u32) -> bool {
    let (h, s, v) = rgb_to_hsv(hex);
    v > 0.0 && s >= 0.42 && h > 18.0 && h <= 62.0
}

const PREFIX_ERROR_PATTERN_COUNT: usize = 4;
const BODY_ERROR_PATTERN_COUNT: usize = 4;

fn prefix_severity_automaton() -> &'static AhoCorasick {
    static AUTOMATON: OnceLock<AhoCorasick> = OnceLock::new();
    AUTOMATON.get_or_init(|| {
        AhoCorasick::builder()
            .kind(Some(AhoCorasickKind::DFA))
            .build([" E ", " F ", "E/", "F/", " W ", "W/"])
            .expect("static prefix severity automaton must compile")
    })
}

fn body_severity_automaton() -> &'static AhoCorasick {
    static AUTOMATON: OnceLock<AhoCorasick> = OnceLock::new();
    AUTOMATON.get_or_init(|| {
        AhoCorasick::builder()
            .kind(Some(AhoCorasickKind::DFA))
            .build(["ERROR", "FATAL", "Exception", "CRITICAL", "WARN"])
            .expect("static body severity automaton must compile")
    })
}

#[inline]
fn detect_keyword_severity(bytes: &[u8]) -> Option<LineSeverity> {
    let prefix = &bytes[..bytes.len().min(35)];
    let mut has_warn = false;

    for mat in prefix_severity_automaton().find_overlapping_iter(prefix) {
        if mat.pattern().as_usize() < PREFIX_ERROR_PATTERN_COUNT {
            return Some(LineSeverity::Error);
        }
        has_warn = true;
    }

    for mat in body_severity_automaton().find_overlapping_iter(bytes) {
        if mat.pattern().as_usize() < BODY_ERROR_PATTERN_COUNT {
            return Some(LineSeverity::Error);
        }
        has_warn = true;
    }

    has_warn.then_some(LineSeverity::Warning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    struct MockLogSource {
        lines: Vec<&'static str>,
    }

    impl LogSource for MockLogSource {
        fn line_count(&self) -> usize {
            self.lines.len()
        }

        fn get_raw_line(&self, idx: usize) -> Option<&[u8]> {
            self.lines.get(idx).map(|s| s.as_bytes())
        }

        fn get_line(&self, idx: usize) -> Option<Cow<'_, str>> {
            self.lines.get(idx).map(|s| Cow::Borrowed(*s))
        }
    }

    #[test]
    fn test_heatmap_empty_buffer() {
        let source = MockLogSource { lines: vec![] };
        let res = HeatmapData::compute(&source, &[], &[], 100);
        assert_eq!(res.total_lines, 0);
        assert_eq!(res.total_errors, 0);
        assert!(res.buckets.is_empty());
    }

    #[test]
    fn test_heatmap_density_binning() {
        let source = MockLogSource {
            lines: vec![
                "01-01 10:00:00.000 1 1 I Tag: Normal info line 1",
                "01-01 10:00:01.000 1 1 E Tag: Critical NullPointerException",
                "01-01 10:00:02.000 1 1 W Tag: Low memory warning",
                "01-01 10:00:03.000 1 1 D Tag: Debug verbose message",
            ],
        };

        let visible_indices = vec![0, 1, 2, 3];
        let styles = vec![ResolvedStyle::default(); 4];

        let heatmap = HeatmapData::compute(&source, &visible_indices, &styles, 2);
        assert_eq!(heatmap.buckets.len(), 2);
        assert_eq!(heatmap.total_errors, 1);
        assert_eq!(heatmap.total_warnings, 1);

        // First bucket covers line 0 & 1 -> Contains 1 error
        assert_eq!(heatmap.buckets[0].error_count, 1);
        assert_eq!(
            heatmap.buckets[0].dominant_severity(),
            Some(LineSeverity::Error)
        );

        // Second bucket covers line 2 & 3 -> Contains 1 warning
        assert_eq!(heatmap.buckets[1].warn_count, 1);
        assert_eq!(
            heatmap.buckets[1].dominant_severity(),
            Some(LineSeverity::Warning)
        );
    }

    #[test]
    fn test_heatmap_severity_precedence() {
        let bucket = HeatmapBucket {
            error_count: 1,
            warn_count: 5,
            match_count: 10,
            start_line_index: 0,
            end_line_index: 10,
        };
        // Error must strictly dominate over warning and rule match
        assert_eq!(bucket.dominant_severity(), Some(LineSeverity::Error));
    }

    #[test]
    fn test_style_color_detection() {
        // Red color style overrides normal text
        let red_style = ResolvedStyle {
            bg_hex: Some(0xef4444),
            fg_hex: None,
            ..ResolvedStyle::default()
        };
        assert_eq!(
            detect_line_severity(Some(b"regular info message"), &red_style),
            LineSeverity::Error
        );

        // Yellow/orange color style overrides normal text
        let warn_style = ResolvedStyle {
            bg_hex: Some(0xffaa00),
            fg_hex: None,
            ..ResolvedStyle::default()
        };
        assert_eq!(
            detect_line_severity(Some(b"regular info message"), &warn_style),
            LineSeverity::Warning
        );
    }

    #[test]
    fn test_heatmap_single_char_tokens_restricted_to_prefix_35() {
        let normal_style = ResolvedStyle::default();

        // Single-character Android logcat tokens inside bytes 0..35 must be detected.
        // 32 prefix bytes + 3-byte token (" E ", " F ", " W ") end at index 35 (exclusive).
        let prefix_32 = "a".repeat(32);
        let prefix_33 = "a".repeat(33);
        let prefix_34 = "a".repeat(34);
        let prefix_45 = "a".repeat(45);
        let prefix_80 = "a".repeat(80);

        for token in [" E ", " F "] {
            let inside = format!("{prefix_32}{token}tag payload");
            assert_eq!(
                detect_line_severity(Some(inside.as_bytes()), &normal_style),
                LineSeverity::Error,
                "token {token:?} inside byte 0..35 should be detected as Error"
            );

            let crossing_35 = format!("{prefix_33}{token}tag payload");
            assert_eq!(
                detect_line_severity(Some(crossing_35.as_bytes()), &normal_style),
                LineSeverity::Normal,
                "token {token:?} crossing byte 35 must not trigger Error"
            );
        }

        for token in ["E/", "F/"] {
            let inside = format!("{prefix_33}{token}ActivityManager: start");
            assert_eq!(
                detect_line_severity(Some(inside.as_bytes()), &normal_style),
                LineSeverity::Error,
                "token {token:?} inside byte 0..35 should be detected as Error"
            );

            let crossing_35 = format!("{prefix_34}{token}ActivityManager: start");
            assert_eq!(
                detect_line_severity(Some(crossing_35.as_bytes()), &normal_style),
                LineSeverity::Normal,
                "token {token:?} crossing byte 35 must not trigger Error"
            );
        }

        let warn_inside = format!("{prefix_32} W ActivityManager: slow");
        assert_eq!(
            detect_line_severity(Some(warn_inside.as_bytes()), &normal_style),
            LineSeverity::Warning
        );
        let warn_outside = format!("{prefix_33} W ActivityManager: slow");
        assert_eq!(
            detect_line_severity(Some(warn_outside.as_bytes()), &normal_style),
            LineSeverity::Normal
        );

        let warn_slash_inside = format!("{prefix_33}W/System: low memory");
        assert_eq!(
            detect_line_severity(Some(warn_slash_inside.as_bytes()), &normal_style),
            LineSeverity::Warning
        );
        let warn_slash_outside = format!("{prefix_34}W/System: low memory");
        assert_eq!(
            detect_line_severity(Some(warn_slash_outside.as_bytes()), &normal_style),
            LineSeverity::Normal
        );

        // Prose containing short tokens well past byte 35 must remain Normal.
        let benign_payload = format!("{prefix_45} E F W E/ F/ W/ ordinary message");
        assert_eq!(
            detect_line_severity(Some(benign_payload.as_bytes()), &normal_style),
            LineSeverity::Normal
        );

        // Realistic logcat prefix vs payload-beyond-35-bytes cases
        assert_eq!(
            detect_line_severity(
                Some(b"01-01 12:00:00.000  100  200 E Tag: ok"),
                &normal_style
            ),
            LineSeverity::Error
        );
        assert_eq!(
            detect_line_severity(
                Some(b"01-01 12:00:00.000  100  200 W Tag: ok"),
                &normal_style
            ),
            LineSeverity::Warning
        );
        assert_eq!(
            detect_line_severity(
                Some(b"01-01 12:00:00.000  100  200 I Tag: payload beyond 35 bytes E fake"),
                &normal_style
            ),
            LineSeverity::Normal
        );
        assert_eq!(
            detect_line_severity(
                Some(b"01-01 12:00:00.000  100  200 I Tag: payload beyond 35 bytes W/ fake"),
                &normal_style
            ),
            LineSeverity::Normal
        );

        // Multi-character severity tokens remain detected anywhere in the line.
        for err_kw in ["ERROR", "FATAL", "Exception", "CRITICAL"] {
            let line = format!("{prefix_80} message {err_kw} occurred");
            assert_eq!(
                detect_line_severity(Some(line.as_bytes()), &normal_style),
                LineSeverity::Error,
                "keyword {err_kw} beyond byte 35 should still be Error"
            );
        }

        for warn_kw in ["WARN", "WARNING"] {
            let line = format!("{prefix_80} message {warn_kw} occurred");
            assert_eq!(
                detect_line_severity(Some(line.as_bytes()), &normal_style),
                LineSeverity::Warning,
                "keyword {warn_kw} beyond byte 35 should still be Warning"
            );
        }
    }

    #[test]
    fn test_gray_fg_rule_match_classifies_as_rule_match() {
        let matched_gray = ResolvedStyle {
            bg_hex: None,
            fg_hex: Some(0x808080),
            is_matched: true,
        };
        assert_eq!(
            detect_line_severity(
                Some(b"11-06 12:00:00.000 1 1 I Tag: matched"),
                &matched_gray
            ),
            LineSeverity::RuleMatch
        );

        let unmatched_gray = ResolvedStyle {
            bg_hex: None,
            fg_hex: Some(0x808080),
            is_matched: false,
        };
        assert_eq!(
            detect_line_severity(
                Some(b"11-06 12:00:00.000 1 1 I Tag: normal"),
                &unmatched_gray
            ),
            LineSeverity::Normal
        );

        // Full execute_filtering -> HeatmapData pipeline check
        use crate::buffer::StreamLogBuffer;
        use crate::filter::engine::execute_filtering;
        use crate::filter::model::FilterRule;

        let mut stream = StreamLogBuffer::new(10, 1);
        stream.append_chunk(vec![
            "11-06 12:00:00.000 1 1 I Tag: gray_target".into(),
            "11-06 12:00:01.000 1 1 I Tag: plain_line".into(),
        ]);
        let rules = vec![FilterRule {
            text: "gray_target".into(),
            bg_color: "None".into(),
            text_color: "Gray".into(),
            active: true,
            ..Default::default()
        }];
        let res = execute_filtering(&stream, &rules, false, None, 0).unwrap();
        assert_eq!(
            res.visible_styles[0],
            ResolvedStyle {
                bg_hex: None,
                fg_hex: Some(0x808080),
                is_matched: true,
            }
        );
        assert_eq!(
            res.visible_styles[1],
            ResolvedStyle {
                bg_hex: None,
                fg_hex: Some(0x808080),
                is_matched: false,
            }
        );
        assert_eq!(
            detect_line_severity(stream.get_raw_line(0), &res.visible_styles[0]),
            LineSeverity::RuleMatch
        );
        assert_eq!(
            detect_line_severity(stream.get_raw_line(1), &res.visible_styles[1]),
            LineSeverity::Normal
        );
    }

    #[test]
    fn test_hsv_palette_severity_classification_and_precedence() {
        use crate::constants::parse_color_spec;

        let error_bg_names = ["Red", "DarkRed", "DarkRose", "Salmon", "Coral"];
        for name in error_bg_names {
            let hex = parse_color_spec(name, true).expect(name);
            assert!(
                is_error_color(hex),
                "BG {name} (0x{hex:06X}) must classify as Error"
            );
            assert!(
                !is_warn_color(hex),
                "BG {name} (0x{hex:06X}) must not classify as Warning"
            );
        }

        let error_fg_names = ["Red", "DarkRed", "Crimson", "CoralRed", "Rose"];
        for name in error_fg_names {
            let hex = parse_color_spec(name, false).expect(name);
            assert!(
                is_error_color(hex),
                "FG {name} (0x{hex:06X}) must classify as Error"
            );
            assert!(
                !is_warn_color(hex),
                "FG {name} (0x{hex:06X}) must not classify as Warning"
            );
        }

        let warn_bg_names = ["Orange", "DarkOrange", "DarkAmber", "Gold", "Yellow"];
        for name in warn_bg_names {
            let hex = parse_color_spec(name, true).expect(name);
            assert!(
                is_warn_color(hex),
                "BG {name} (0x{hex:06X}) must classify as Warning"
            );
            assert!(
                !is_error_color(hex),
                "BG {name} (0x{hex:06X}) must not classify as Error"
            );
        }

        let warn_fg_names = ["DeepAmber", "Orange", "DarkOrange", "Amber", "WarmAmber"];
        for name in warn_fg_names {
            let hex = parse_color_spec(name, false).expect(name);
            assert!(
                is_warn_color(hex),
                "FG {name} (0x{hex:06X}) must classify as Warning"
            );
            assert!(
                !is_error_color(hex),
                "FG {name} (0x{hex:06X}) must not classify as Error"
            );
        }

        // Error > Warning precedence across bg_hex and fg_hex
        let warn_bg_error_fg = ResolvedStyle {
            bg_hex: parse_color_spec("Orange", true),
            fg_hex: parse_color_spec("Red", false),
            is_matched: true,
        };
        assert_eq!(
            detect_line_severity(
                Some(b"11-06 12:00:00.000 1 1 I Tag: combo"),
                &warn_bg_error_fg
            ),
            LineSeverity::Error
        );

        let error_bg_warn_fg = ResolvedStyle {
            bg_hex: parse_color_spec("DarkRose", true),
            fg_hex: parse_color_spec("WarmAmber", false),
            is_matched: true,
        };
        assert_eq!(
            detect_line_severity(
                Some(b"11-06 12:00:00.000 1 1 I Tag: combo2"),
                &error_bg_warn_fg
            ),
            LineSeverity::Error
        );

        // Non-error / non-warn palette colors must classify as RuleMatch when matched
        for (name, is_bg) in [
            ("Blue", true),
            ("Green", true),
            ("Gray", true),
            ("Pink", true),
            ("Wheat", true),
            ("Khaki", true),
            ("HotPink", true),
            ("Pink", false),
            ("DeepPink", false),
            ("Slate", false),
        ] {
            let hex = parse_color_spec(name, is_bg).expect(name);
            assert!(
                !is_error_color(hex),
                "{name} (0x{hex:06X}) must not be Error"
            );
            assert!(
                !is_warn_color(hex),
                "{name} (0x{hex:06X}) must not be Warning"
            );
            let style = ResolvedStyle {
                bg_hex: if is_bg { Some(hex) } else { None },
                fg_hex: if is_bg { None } else { Some(hex) },
                is_matched: true,
            };
            assert_eq!(
                detect_line_severity(Some(b"11-06 12:00:00.000 1 1 I Tag: plain"), &style),
                LineSeverity::RuleMatch
            );
        }
    }

    #[test]
    fn test_heatmap_chunked_parallel_matches_sequential_45k() {
        const TOTAL: usize = 45_000;
        const BUCKETS: usize = 128;

        let line_pool = [
            "01-01 10:00:00.000 100 200 I Tag: normal info payload",
            "01-01 10:00:01.000 100 200 E Tag: ERROR NullPointerException",
            "01-01 10:00:02.000 100 200 W Tag: WARNING slow path",
            "01-01 10:00:03.000 100 200 D Tag: verbose debug payload",
        ];
        let lines: Vec<&'static str> = (0..TOTAL).map(|i| line_pool[i % line_pool.len()]).collect();
        let source = MockLogSource { lines };
        let visible_indices: Vec<usize> = (0..TOTAL).collect();
        let styles: Vec<ResolvedStyle> = (0..TOTAL)
            .map(|i| {
                if i % 97 == 0 {
                    ResolvedStyle {
                        bg_hex: Some(0x3b82f6),
                        fg_hex: None,
                        is_matched: true,
                    }
                } else {
                    ResolvedStyle::default()
                }
            })
            .collect();

        let parallel_res = HeatmapData::compute(&source, &visible_indices, &styles, BUCKETS);

        let mut expected_buckets = vec![HeatmapBucket::default(); BUCKETS];
        for (b_idx, bucket) in expected_buckets.iter_mut().enumerate() {
            let start_line = (b_idx * TOTAL) / BUCKETS;
            let end_line = (((b_idx + 1) * TOTAL) / BUCKETS).saturating_sub(1);
            bucket.start_line_index = start_line;
            bucket.end_line_index = end_line.max(start_line);
        }
        let mut expected_errors = 0usize;
        let mut expected_warnings = 0usize;
        let mut expected_matches = 0usize;
        for (vis_idx, &src_idx) in visible_indices.iter().enumerate() {
            let b_idx = ((vis_idx * BUCKETS) / TOTAL).min(BUCKETS - 1);
            let style = styles[vis_idx];
            match detect_line_severity(source.get_raw_line(src_idx), &style) {
                LineSeverity::Error => {
                    expected_buckets[b_idx].error_count += 1;
                    expected_errors += 1;
                }
                LineSeverity::Warning => {
                    expected_buckets[b_idx].warn_count += 1;
                    expected_warnings += 1;
                }
                LineSeverity::RuleMatch => {
                    expected_buckets[b_idx].match_count += 1;
                    expected_matches += 1;
                }
                LineSeverity::Normal => {}
            }
        }
        let expected = HeatmapData {
            buckets: expected_buckets,
            total_errors: expected_errors,
            total_warnings: expected_warnings,
            total_matches: expected_matches,
            total_lines: TOTAL,
        };

        assert_eq!(parallel_res, expected);
    }

    fn reference_detect_line_severity(
        raw_line: Option<&[u8]>,
        style: &ResolvedStyle,
    ) -> LineSeverity {
        if style.bg_hex.is_some_and(is_error_color) || style.fg_hex.is_some_and(is_error_color) {
            return LineSeverity::Error;
        }
        if style.bg_hex.is_some_and(is_warn_color) || style.fg_hex.is_some_and(is_warn_color) {
            return LineSeverity::Warning;
        }
        if let Some(bytes) = raw_line {
            let prefix = &bytes[..bytes.len().min(35)];
            let has_err = memchr::memmem::find(prefix, b" E ").is_some()
                || memchr::memmem::find(prefix, b" F ").is_some()
                || memchr::memmem::find(prefix, b"E/").is_some()
                || memchr::memmem::find(prefix, b"F/").is_some()
                || memchr::memmem::find(bytes, b"ERROR").is_some()
                || memchr::memmem::find(bytes, b"FATAL").is_some()
                || memchr::memmem::find(bytes, b"Exception").is_some()
                || memchr::memmem::find(bytes, b"CRITICAL").is_some();
            if has_err {
                return LineSeverity::Error;
            }
            let has_warn = memchr::memmem::find(prefix, b" W ").is_some()
                || memchr::memmem::find(prefix, b"W/").is_some()
                || memchr::memmem::find(bytes, b"WARN").is_some()
                || memchr::memmem::find(bytes, b"WARNING").is_some();
            if has_warn {
                return LineSeverity::Warning;
            }
        }
        if style.is_matched
            || style.bg_hex.is_some()
            || (style.fg_hex.is_some() && style.fg_hex != Some(0x808080))
        {
            return LineSeverity::RuleMatch;
        }
        LineSeverity::Normal
    }

    #[test]
    fn test_detect_line_severity_simd_matches_reference() {
        let prefix_32 = "x".repeat(32);
        let prefix_33 = "x".repeat(33);
        let prefix_34 = "x".repeat(34);
        let prefix_40 = "x".repeat(40);
        let owned_lines = [
            format!("{prefix_32} E tag"),
            format!("{prefix_33} E tag"),
            format!("{prefix_32} F tag"),
            format!("{prefix_33} F tag"),
            format!("{prefix_33}E/Tag"),
            format!("{prefix_34}E/Tag"),
            format!("{prefix_33}F/Tag"),
            format!("{prefix_34}F/Tag"),
            format!("{prefix_32} W tag"),
            format!("{prefix_33} W tag"),
            format!("{prefix_33}W/Tag"),
            format!("{prefix_34}W/Tag"),
            format!("{prefix_40} E F W E/ F/ W/ plain message"),
            format!("{prefix_40} ERROR happened"),
            format!("{prefix_40} FATAL crash"),
            format!("{prefix_40} NullPointerException"),
            format!("{prefix_40} CRITICAL fault"),
            format!("{prefix_40} WARN slow"),
            format!("{prefix_40} WARNING slow"),
            format!("{prefix_40} WARNException"),
            format!("{prefix_40} WARN followed by FATAL"),
            format!("{prefix_40} ERROR followed by WARN"),
        ];

        let static_lines: &[Option<&[u8]>] = &[
            None,
            Some(b""),
            Some(b"01-01 10:00:00.000 100 200 I Tag: normal info line"),
            Some(b"01-01 10:00:00.000 100 200 W Tag: ERROR in body overrides prefix warn"),
            Some(b"01-01 10:00:00.000 100 200 W Tag: FATAL in body overrides prefix warn"),
            Some(b"01-01 10:00:00.000 100 200 W Tag: Exception in body overrides prefix warn"),
            Some(b"01-01 10:00:00.000 100 200 W Tag: CRITICAL in body overrides prefix warn"),
            Some(b"01-01 10:00:00.000 100 200 E Tag: WARN in body still stays error"),
            Some(b"01-01 10:00:00.000 100 200 F Tag: WARNING in body still stays error"),
            Some(b" W E "),
            Some(b" E W "),
            Some(b" F W "),
            Some(b" W F "),
            Some(b"W/E/"),
            Some(b"E/W/"),
            Some(b"WARNException"),
            Some(b"WARNERROR"),
            Some(b"WARNFATAL"),
            Some(b"WARNCRITICAL"),
            Some(b"WARNING"),
            Some(b"WARN"),
            Some(b"E/ActivityManager: start"),
            Some(b"F/DEBUG: crash"),
            Some(b"W/System: low memory"),
            Some(b"prefix W/ then E/ later"),
            Some(b"prefix W/ then F/ later"),
            Some(b"prefix W then ERROR later"),
            Some(b"plain text with lowercase error warn exception fatal critical"),
        ];

        let styles = [
            ResolvedStyle::default(),
            ResolvedStyle {
                bg_hex: Some(0xef4444),
                fg_hex: None,
                is_matched: true,
            },
            ResolvedStyle {
                bg_hex: Some(0xffaa00),
                fg_hex: None,
                is_matched: true,
            },
            ResolvedStyle {
                bg_hex: None,
                fg_hex: Some(0x3b82f6),
                is_matched: true,
            },
            ResolvedStyle {
                bg_hex: None,
                fg_hex: Some(0x808080),
                is_matched: true,
            },
            ResolvedStyle {
                bg_hex: None,
                fg_hex: Some(0x808080),
                is_matched: false,
            },
        ];

        for style in &styles {
            for &raw in static_lines {
                assert_eq!(
                    detect_line_severity(raw, style),
                    reference_detect_line_severity(raw, style),
                    "mismatch for raw={raw:?} style={style:?}"
                );
            }
            for line in &owned_lines {
                let raw = Some(line.as_bytes());
                assert_eq!(
                    detect_line_severity(raw, style),
                    reference_detect_line_severity(raw, style),
                    "mismatch for line={line:?} style={style:?}"
                );
            }
        }

        // Explicit priority spot-checks for overlapping tokens & warn+error combos
        let normal = ResolvedStyle::default();
        assert_eq!(
            detect_line_severity(Some(b" W E "), &normal),
            LineSeverity::Error
        );
        assert_eq!(
            detect_line_severity(Some(b" E W "), &normal),
            LineSeverity::Error
        );
        assert_eq!(
            detect_line_severity(Some(b" F W "), &normal),
            LineSeverity::Error
        );
        assert_eq!(
            detect_line_severity(Some(b"WARNException"), &normal),
            LineSeverity::Error
        );
        assert_eq!(
            detect_line_severity(Some(b" W/ tag: CRITICAL failure"), &normal),
            LineSeverity::Error
        );
        assert_eq!(
            detect_line_severity(Some(b"01-01 10:00:00.000 1 1 W Tag: WARNING"), &normal),
            LineSeverity::Warning
        );
    }
}
