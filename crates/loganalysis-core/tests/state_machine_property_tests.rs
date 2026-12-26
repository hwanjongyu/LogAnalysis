use std::borrow::Cow;
use std::fs;

use loganalysis_core::{
    append_streaming_batch_with_matcher, evaluate_and_style_line,
    evaluate_and_style_line_with_matcher_full, execute_filtering, find_nearest_timestamp_row,
    uuid::Uuid, CompiledMatcher, CompiledStreamFilters, FilterResult, FilterRule, LogSource,
    MergedLogBuffer, MultiFilterMatcher, PreparedFilter, StreamLogBuffer, STREAM_PAGE_SIZE,
};
use smallvec::SmallVec;

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() % (bound as u64)) as usize
        }
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn gen_bytes(&mut self, max_len: usize) -> Vec<u8> {
        let len = self.next_usize(max_len + 1);
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            out.push((self.next_u64() & 0xFF) as u8);
        }
        out
    }

    fn gen_utf8_text(&mut self, max_chars: usize) -> String {
        const POOL: &[char] = &[
            'a', 'b', 'c', 'e', 'r', 'w', 'A', 'B', 'C', 'E', 'R', 'W', '0', '1', '9', ' ', ':',
            '-', '_', '[', ']', '(', ')', '/', '.', '한', '글', '日', '🚀', 'é', 'É', 'ß', 'Ω',
            'ω', 'İ', 'i',
        ];
        let len = self.next_usize(max_chars + 1);
        let mut out = String::with_capacity(len * 2);
        for _ in 0..len {
            out.push(POOL[self.next_usize(POOL.len())]);
        }
        out
    }

    fn gen_stream_line(&mut self, seq: usize) -> String {
        const TOKENS: &[&str] = &[
            "ERROR", "error", "Err", "WARN", "warn", "INFO", "DEBUG", "FATAL", "NOISE", "DROP",
            "alpha", "beta", "한글", "🚀", "é", "É", "12345", "timeout", "OK",
        ];
        let mm = if self.next_bool() { 12 } else { 1 };
        let dd = if mm == 12 { 31 } else { 1 };
        let sec = seq % 60;
        let min = (seq / 60) % 60;
        let ms = seq % 1000;
        let mut msg = String::new();
        let n_tokens = 1 + self.next_usize(4);
        for i in 0..n_tokens {
            if i > 0 {
                msg.push(' ');
            }
            msg.push_str(TOKENS[self.next_usize(TOKENS.len())]);
        }
        if self.next_usize(5) == 0 {
            msg.push_str(&"X".repeat(self.next_usize(40)));
        }
        let ending = match self.next_usize(3) {
            0 => "\n",
            1 => "\r\n",
            _ => "",
        };
        format!(
            "{mm:02}-{dd:02} 23:{min:02}:{sec:02}.{ms:03} 100 200 I Tag: seq={seq} {msg}{ending}"
        )
    }

    fn gen_filter_rules(&mut self, count: usize, seed_tag: u64) -> Vec<FilterRule> {
        const PATTERNS: &[&str] = &[
            "ERROR",
            "WARN",
            "INFO",
            "DEBUG",
            "FATAL",
            "NOISE",
            "DROP",
            "alpha",
            "beta",
            "한글",
            "🚀",
            "é",
            "timeout",
            r"seq=\d+",
            r"(?i)err(or)?",
            r"E\s+Tag:|I\s+Tag:",
            r"(?=.*alpha).*beta",
            r"[unclosed", // invalid regex slot must keep flat_index aligned
            "",           // empty rule slot must keep flat_index aligned
        ];
        const BGS: &[&str] = &["None", "Red", "Yellow", "Green", "Blue", "#123456"];
        const FGS: &[&str] = &["Default", "White", "Black", "Yellow", "#ABCDEF"];

        let mut rules = Vec::with_capacity(count);
        for i in 0..count {
            let pat = PATTERNS[self.next_usize(PATTERNS.len())];
            let is_regex = pat.starts_with(r"seq=")
                || pat.starts_with("(?")
                || pat.starts_with("E\\s")
                || pat == "[unclosed";
            rules.push(FilterRule {
                id: Uuid::from_u128(((seed_tag as u128) << 64) | ((i + 1) as u128)),
                text: pat.to_string(),
                case_sensitive: self.next_bool(),
                regex: is_regex,
                exclude: self.next_usize(4) == 0,
                bg_color: BGS[self.next_usize(BGS.len())].to_string(),
                text_color: FGS[self.next_usize(FGS.len())].to_string(),
                active: self.next_usize(6) != 0,
                ..Default::default()
            });
        }
        rules
    }
}

// ============================================================================
// Target 1: StreamLogBuffer + append_streaming_batch_with_matcher + FilterResult
// ============================================================================

fn assert_filter_result_invariants(res: &FilterResult, buf: &StreamLogBuffer, ctx: &str) {
    assert_eq!(
        res.visible_indices.len(),
        res.visible_styles.len(),
        "{ctx}: visible_indices.len() != visible_styles.len()"
    );
    assert_eq!(
        res.visible_indices.len(),
        res.visible_filter_matches.len(),
        "{ctx}: visible_indices.len() != visible_filter_matches.len()"
    );
    let mut prev: Option<usize> = None;
    for &idx in &res.visible_indices {
        assert!(
            idx < buf.len(),
            "{ctx}: visible index {idx} out of bounds for len={}",
            buf.len()
        );
        if let Some(p) = prev {
            assert!(
                p < idx,
                "{ctx}: visible_indices not strictly sorted: {p} >= {idx}"
            );
        }
        prev = Some(idx);
    }
    let mut prev_excl: Option<usize> = None;
    for (idx, matches) in &res.excluded_filter_matches {
        assert!(
            *idx < buf.len(),
            "{ctx}: excluded index {idx} out of bounds for len={}",
            buf.len()
        );
        assert!(
            !matches.is_empty(),
            "{ctx}: excluded_filter_matches contains empty match list at idx={idx}"
        );
        if let Some(p) = prev_excl {
            assert!(
                p < *idx,
                "{ctx}: excluded_filter_matches not strictly sorted: {p} >= {idx}"
            );
        }
        prev_excl = Some(*idx);
    }
}

fn assert_exact_filter_parity(
    incremental: &FilterResult,
    fresh: &FilterResult,
    rules: &[FilterRule],
    check_rule_counts: bool,
    ctx: &str,
) {
    assert_eq!(
        incremental.visible_indices, fresh.visible_indices,
        "{ctx}: visible_indices mismatch"
    );
    assert_eq!(
        incremental.visible_styles, fresh.visible_styles,
        "{ctx}: visible_styles mismatch"
    );
    assert_eq!(
        incremental.total_matched_lines, fresh.total_matched_lines,
        "{ctx}: total_matched_lines mismatch"
    );
    assert_eq!(
        incremental.filter_counts, fresh.filter_counts,
        "{ctx}: filter_counts mismatch"
    );
    if check_rule_counts {
        assert_eq!(
            incremental.rule_counts, fresh.rule_counts,
            "{ctx}: rule_counts mismatch"
        );
        for rule in rules {
            assert_eq!(
                incremental.count_for_rule(&rule.id),
                fresh.count_for_rule(&rule.id),
                "{ctx}: count_for_rule mismatch for rule {:?}",
                rule.id
            );
        }
    }
    assert_eq!(
        incremental.widest_visible_length, fresh.widest_visible_length,
        "{ctx}: widest_visible_length mismatch"
    );
    assert_eq!(
        incremental.widest_visible_source_idx, fresh.widest_visible_source_idx,
        "{ctx}: widest_visible_source_idx mismatch"
    );
}

#[test]
fn prop_target1_stream_buffer_and_incremental_filter_parity() {
    const SEEDS: &[u64] = &[0x5100_0001, 0x5100_0002];
    const FLAG_MATRIX: &[(bool, bool)] =
        &[(false, false), (false, true), (true, false), (true, true)];

    for &seed in SEEDS {
        for &(show_only_filtered, use_compiled_wrapper) in FLAG_MATRIX {
            let mut rng = SplitMix64::new(
                seed ^ ((show_only_filtered as u64) << 8) ^ (use_compiled_wrapper as u64),
            );
            let max_capacity = 200 + rng.next_usize(1_100); // spans below & above STREAM_PAGE_SIZE (1024)
            let trim_batch = 10 + rng.next_usize(150);
            let rule_count = 1 + rng.next_usize(16);
            let rules = rng.gen_filter_rules(rule_count, seed);

            let mut buf = StreamLogBuffer::new(max_capacity, trim_batch);
            let compiled = CompiledStreamFilters::new(&rules);
            let mut incremental = FilterResult::empty_for_rules(&rules);
            let mut total_pushed = 0usize;
            let mut prev_total_trimmed = 0usize;
            let mut seq = 0usize;

            for step in 0..30 {
                let ctx = format!(
                    "seed={seed:#x} step={step} cap={max_capacity} batch={trim_batch} show_only={show_only_filtered} wrapper={use_compiled_wrapper}"
                );

                // Occasionally take a CoW snapshot to force tail-page cloning paths
                let _maybe_snap = if rng.next_usize(5) == 0 {
                    Some(buf.clone())
                } else {
                    None
                };

                let chunk_len = if rng.next_usize(12) == 0 {
                    0
                } else {
                    1 + rng.next_usize(220)
                };
                let chunk: Vec<String> = (0..chunk_len)
                    .map(|_| {
                        let s = rng.gen_stream_line(seq);
                        seq += 1;
                        s
                    })
                    .collect();

                let pre_len = buf.len();
                let appended = buf.append_chunk(chunk);
                assert_eq!(
                    appended,
                    chunk_len > 0,
                    "{ctx}: append_chunk return mismatch"
                );
                total_pushed += chunk_len;

                let maybe_trimmed = buf.trim_if_needed();
                let trimmed_count = maybe_trimmed.unwrap_or(0);
                let cur_total_trimmed = buf.total_trimmed();
                assert!(
                    cur_total_trimmed >= prev_total_trimmed,
                    "{ctx}: total_trimmed decreased"
                );
                assert_eq!(
                    cur_total_trimmed - prev_total_trimmed,
                    trimmed_count,
                    "{ctx}: head_trimmed_since mismatch"
                );
                assert_eq!(
                    buf.head_trimmed_since(prev_total_trimmed),
                    trimmed_count,
                    "{ctx}: buf.head_trimmed_since mismatch"
                );
                assert_eq!(
                    total_pushed,
                    cur_total_trimmed + buf.len(),
                    "{ctx}: conservation violated: total_pushed={total_pushed}, trimmed={cur_total_trimmed}, len={}",
                    buf.len()
                );

                // Page count upper bound: total live lines <= page_count * STREAM_PAGE_SIZE,
                // and empty buffer holds zero pages.
                if buf.is_empty() {
                    assert_eq!(buf.page_count(), 0, "{ctx}: empty buffer has pages");
                } else {
                    assert!(
                        buf.len() <= buf.page_count() * STREAM_PAGE_SIZE,
                        "{ctx}: len exceeds page_count * STREAM_PAGE_SIZE"
                    );
                    // Minimum reasonable page packing after trimming whole head pages
                    assert!(
                        buf.page_count() <= buf.len().div_ceil(STREAM_PAGE_SIZE) + 1,
                        "{ctx}: excessive page_count={} for len={}",
                        buf.page_count(),
                        buf.len()
                    );
                }

                // Compute post-trim range of newly appended lines.
                let surviving_old = pre_len.saturating_sub(trimmed_count);
                let new_range = surviving_old..buf.len();

                if use_compiled_wrapper {
                    compiled.append_streaming_batch(
                        &mut incremental,
                        &buf,
                        new_range,
                        trimmed_count,
                        show_only_filtered,
                    );
                } else {
                    append_streaming_batch_with_matcher(
                        &mut incremental,
                        &buf,
                        new_range,
                        trimmed_count,
                        compiled.prepared(),
                        compiled.matcher(),
                        show_only_filtered,
                    );
                    // Keep filter_counts padded to rules.len() for comparison when trailing rules are inactive/invalid
                    if incremental.filter_counts.len() < rules.len() {
                        incremental.filter_counts.resize(rules.len(), 0);
                    }
                }

                assert_filter_result_invariants(&incremental, &buf, &ctx);

                // Check exact parity against full execute_filtering frequently (and on every trim)
                if trimmed_count > 0 || step % 4 == 0 || step == 29 {
                    let fresh = execute_filtering(&buf, &rules, show_only_filtered, None, 1)
                        .expect("execute_filtering must succeed without cancellation");
                    assert_exact_filter_parity(
                        &incremental,
                        &fresh,
                        &rules,
                        use_compiled_wrapper,
                        &ctx,
                    );
                }

                prev_total_trimmed = cur_total_trimmed;
            }

            buf.clear();
            assert!(buf.is_empty());
            assert_eq!(buf.page_count(), 0);
            assert_eq!(buf.total_trimmed(), 0);
            assert_eq!(buf.max_line_len(), 0);
        }
    }
}

#[test]
fn prop_target1_stream_buffer_large_trim_exceeds_existing_lines_and_all_excluded() {
    // Regression-style stress: all matching lines are excluded, then trimmed completely,
    // verifying excluded_filter_matches counters decrement accurately to zero even when visible_indices is empty.
    let mut rng = SplitMix64::new(0x5100_00FF);
    let include = FilterRule {
        id: Uuid::from_u128(101),
        text: "ERR".to_string(),
        case_sensitive: true,
        active: true,
        ..Default::default()
    };
    let exclude = FilterRule {
        id: Uuid::from_u128(102),
        text: "NOISE".to_string(),
        case_sensitive: true,
        exclude: true,
        active: true,
        ..Default::default()
    };
    let rules = vec![include.clone(), exclude.clone()];
    let compiled = CompiledStreamFilters::new(&rules);
    let mut buf = StreamLogBuffer::new(30, 10);
    let mut res = FilterResult::empty_for_rules(&rules);
    let mut seq = 0usize;

    for step in 0..40 {
        let count = 1 + rng.next_usize(25);
        let chunk: Vec<String> = (0..count)
            .map(|_| {
                let s = if rng.next_bool() {
                    format!("01-01 00:00:00.000 1 1 E Tag: ERR NOISE {seq}")
                } else {
                    format!("01-01 00:00:00.000 1 1 I Tag: benign {seq}")
                };
                seq += 1;
                s
            })
            .collect();
        let pre_len = buf.len();
        buf.append_chunk(chunk);
        let trimmed = buf.trim_if_needed().unwrap_or(0);
        let new_range = pre_len.saturating_sub(trimmed)..buf.len();
        compiled.append_streaming_batch(&mut res, &buf, new_range, trimmed, true);

        assert!(
            res.visible_indices.is_empty(),
            "step={step}: expected no visible lines"
        );
        let fresh = execute_filtering(&buf, &rules, true, None, 1).unwrap();
        assert_exact_filter_parity(
            &res,
            &fresh,
            &rules,
            true,
            &format!("all-excluded step={step}"),
        );
    }
}

#[test]
fn prop_target1_stream_buffer_zero_capacity_and_exact_page_boundary() {
    // Zero capacity & zero trim_batch drains everything cleanly
    let mut zero_buf = StreamLogBuffer::new(0, 0);
    zero_buf.append_chunk(vec!["a".into(), "b".into(), "c".into()]);
    assert_eq!(zero_buf.trim_if_needed(), Some(3));
    assert!(zero_buf.is_empty());
    assert_eq!(zero_buf.page_count(), 0);
    assert_eq!(zero_buf.total_trimmed(), 3);
    assert_eq!(zero_buf.max_line_len(), 0);

    // Exact STREAM_PAGE_SIZE (1024) boundary trim drops page 0 cleanly
    let rules = vec![FilterRule {
        id: Uuid::from_u128(201),
        text: "ERR".to_string(),
        case_sensitive: true,
        active: true,
        ..Default::default()
    }];
    let compiled = CompiledStreamFilters::new(&rules);
    let mut buf = StreamLogBuffer::new(STREAM_PAGE_SIZE, STREAM_PAGE_SIZE);
    let mut res = FilterResult::empty_for_rules(&rules);

    let first_batch: Vec<String> = (0..(STREAM_PAGE_SIZE * 2))
        .map(|i| {
            if i % 7 == 0 {
                format!("01-01 00:00:00.000 1 1 E Tag: ERR {i}")
            } else {
                format!("01-01 00:00:00.000 1 1 I Tag: OK {i}")
            }
        })
        .collect();
    buf.append_chunk(first_batch);
    // Populate FilterResult BEFORE trimming so the exact page-boundary trim exercises
    // head-trim index shifting and counter decrement on a populated result.
    compiled.append_streaming_batch(&mut res, &buf, 0..buf.len(), 0, true);
    let pre_trim_fresh = execute_filtering(&buf, &rules, true, None, 1).unwrap();
    assert_exact_filter_parity(
        &res,
        &pre_trim_fresh,
        &rules,
        true,
        "exact page boundary pre-trim",
    );

    let trimmed = buf.trim_if_needed().unwrap_or(0);
    assert_eq!(trimmed, STREAM_PAGE_SIZE);
    assert_eq!(buf.len(), STREAM_PAGE_SIZE);
    assert_eq!(buf.page_count(), 1);
    compiled.append_streaming_batch(&mut res, &buf, 0..0, trimmed, true);
    assert_filter_result_invariants(&res, &buf, "exact page boundary post-trim");
    let fresh = execute_filtering(&buf, &rules, true, None, 1).unwrap();
    assert_exact_filter_parity(&res, &fresh, &rules, true, "exact page boundary post-trim");

    // Append a small follow-up batch across the fresh page boundary and verify parity again
    let follow_up: Vec<String> = (0..17)
        .map(|i| {
            if i % 3 == 0 {
                format!("01-01 00:00:01.000 1 1 E Tag: ERR post {i}")
            } else {
                format!("01-01 00:00:01.000 1 1 I Tag: OK post {i}")
            }
        })
        .collect();
    let pre_follow = buf.len();
    buf.append_chunk(follow_up);
    let trimmed_follow = buf.trim_if_needed().unwrap_or(0);
    assert_eq!(trimmed_follow, 0);
    compiled.append_streaming_batch(&mut res, &buf, pre_follow..buf.len(), trimmed_follow, true);
    let fresh_follow = execute_filtering(&buf, &rules, true, None, 1).unwrap();
    assert_exact_filter_parity(
        &res,
        &fresh_follow,
        &rules,
        true,
        "exact page boundary follow-up",
    );
}

// ============================================================================
// Target 2: MergedLogBuffer + year rollover + find_nearest_timestamp_row
// ============================================================================

fn write_temp_file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, bytes).expect("write temp file");
    path
}

fn next_permutation<T: Ord>(arr: &mut [T]) -> bool {
    let Some(i) = (0..arr.len().saturating_sub(1))
        .rev()
        .find(|&i| arr[i] < arr[i + 1])
    else {
        arr.reverse();
        return false;
    };
    let j = (i + 1..arr.len()).rev().find(|&j| arr[j] > arr[i]).unwrap();
    arr.swap(i, j);
    arr[i + 1..].reverse();
    true
}

#[test]
fn prop_target2_merged_buffer_permutation_invariance_and_causal_stability() {
    let dir = tempfile::TempDir::new().expect("tempdir");

    // 4 files with distinct timestamps across Dec 31 -> Jan 1 year rollover + continuation lines
    let file_contents: Vec<(&str, Vec<u8>)> = vec![
        (
            "dec31_a.log",
            b"12-31 23:59:50.100 1 1 I A: ev1\n  cont A1\n12-31 23:59:59.500 1 1 E A: ev4\r\n"
                .to_vec(),
        ),
        (
            "dec31_b.log",
            b"12-31 23:59:55.200 1 1 W B: ev2\n12-31 23:59:58.300 1 1 I B: ev3\n  cont B3\n"
                .to_vec(),
        ),
        (
            "jan01_c.log",
            b"01-01 00:00:00.100 1 1 I C: ev5\n  cont C5\n01-01 00:00:03.900 1 1 I C: ev7\n"
                .to_vec(),
        ),
        (
            "jan01_d.log",
            b"01-01 00:00:01.000 1 1 E D: ev6\n01-01 00:00:05.000 1 1 I D: ev8\n".to_vec(),
        ),
    ];

    let paths: Vec<_> = file_contents
        .iter()
        .map(|(name, bytes)| write_temp_file(&dir, name, bytes))
        .collect();

    let baseline_merged = MergedLogBuffer::open_multiple(&paths).expect("baseline merge");
    let baseline_lines: Vec<String> = (0..baseline_merged.line_count())
        .map(|i| baseline_merged.get_line(i).unwrap().into_owned())
        .collect();
    let baseline_ts: Vec<Option<i64>> = (0..baseline_merged.line_count())
        .map(|i| baseline_merged.get_timestamp_micros(i))
        .collect();

    // Check monotonic timestamps and continuation line inheritance on baseline
    for pair in baseline_ts.windows(2) {
        if let (Some(a), Some(b)) = (pair[0], pair[1]) {
            assert!(a <= b, "merged timestamps out of order: {a} > {b}");
        }
    }
    for i in 0..baseline_merged.line_count() {
        let line = baseline_merged.get_line(i).unwrap();
        if line.starts_with("  cont ") {
            assert!(i > 0, "continuation line appeared at index 0");
            assert_eq!(
                baseline_merged.get_timestamp_micros(i),
                baseline_merged.get_timestamp_micros(i - 1),
                "continuation line '{line}' did not inherit parent timestamp"
            );
            assert_eq!(
                baseline_merged.get_line_source_id(i),
                baseline_merged.get_line_source_id(i - 1),
                "continuation line '{line}' did not inherit parent source_id"
            );
        }
    }

    // Check ALL 4! = 24 permutations produce identical chronological line & timestamp sequence
    let mut perm = vec![0usize, 1, 2, 3];
    loop {
        let perm_paths: Vec<_> = perm.iter().map(|&idx| paths[idx].clone()).collect();
        let merged = MergedLogBuffer::open_multiple(&perm_paths).expect("perm merge");
        let lines: Vec<String> = (0..merged.line_count())
            .map(|i| merged.get_line(i).unwrap().into_owned())
            .collect();
        let ts: Vec<Option<i64>> = (0..merged.line_count())
            .map(|i| merged.get_timestamp_micros(i))
            .collect();
        assert_eq!(lines, baseline_lines, "order changed for perm={perm:?}");
        assert_eq!(ts, baseline_ts, "timestamps changed for perm={perm:?}");
        if !next_permutation(&mut perm) {
            break;
        }
    }

    // Tied timestamps preserve stable causal ordering (source_id, source_line_idx)
    let tie_a = write_temp_file(
        &dir,
        "tie_a.log",
        b"05-10 12:00:00.000 1 1 I A: first\n  stack A1\n05-10 12:00:00.000 1 1 I A: second\n",
    );
    let tie_b = write_temp_file(
        &dir,
        "tie_b.log",
        b"05-10 12:00:00.000 1 1 I B: first\n  stack B1\n",
    );
    let tie_merged = MergedLogBuffer::open_multiple(&[tie_a, tie_b]).expect("tie merge");
    let tie_lines: Vec<String> = (0..tie_merged.line_count())
        .map(|i| tie_merged.get_line(i).unwrap().into_owned())
        .collect();
    assert_eq!(
        tie_lines,
        vec![
            "05-10 12:00:00.000 1 1 I A: first",
            "  stack A1",
            "05-10 12:00:00.000 1 1 I A: second",
            "05-10 12:00:00.000 1 1 I B: first",
            "  stack B1",
        ]
    );
}

#[test]
fn prop_target2_merged_buffer_edge_cases_never_panic() {
    let dir = tempfile::TempDir::new().expect("tempdir");

    let empty = write_temp_file(&dir, "empty.log", b"");
    let leap_and_rollover = write_temp_file(
        &dir,
        "leap.log",
        b"2024-02-29T23:59:59.999Z leap-valid\r\n\
          2025-02-29T00:00:00.000Z non-leap-invalid\r\n\
          12-31 23:59:59.999 1 1 I Tag: year-end\n\
          01-01 00:00:00.000 1 1 I Tag: new-year\n\
          02-29 12:00:00.000 1 1 I Tag: threadtime-feb29\n",
    );
    let non_utf8_and_crlf = write_temp_file(
        &dir,
        "binary.log",
        b"leading header\r\n\
          \xff\xfe\x00\x80 invalid utf8\r\n\
          01-01 00:00:00.500 1 1 I Tag: valid after bin\r\n\
          \xfe\xff continuation invalid utf8\r\n",
    );
    let unstamped = write_temp_file(&dir, "unstamped.log", b"plain 1\nplain 2\r\n");

    let merged = MergedLogBuffer::open_multiple(&[
        empty.clone(),
        leap_and_rollover,
        non_utf8_and_crlf,
        unstamped,
    ])
    .expect("edge merge");
    assert_eq!(merged.line_count(), 11);
    for i in 0..merged.line_count() {
        let _ = merged.get_raw_line(i);
        let _ = merged.get_line(i);
        let _ = merged.get_timestamp_micros(i);
        let _ = merged.get_line_source_info(i);
    }

    // Empty-only merge must succeed cleanly
    let empty_only = MergedLogBuffer::open_multiple(&[empty]).expect("empty merge");
    assert_eq!(empty_only.line_count(), 0);
    assert_eq!(find_nearest_timestamp_row(&empty_only, &[], 0), None);
}

struct MockTimedSource {
    timestamps: Vec<Option<i64>>,
}

impl LogSource for MockTimedSource {
    fn line_count(&self) -> usize {
        self.timestamps.len()
    }

    fn get_raw_line(&self, _idx: usize) -> Option<&[u8]> {
        Some(b"")
    }

    fn get_line(&self, _idx: usize) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(""))
    }

    fn get_timestamp_micros(&self, idx: usize) -> Option<i64> {
        self.timestamps.get(idx).copied().flatten()
    }
}

fn oracle_nearest_timestamp_row(
    source: &dyn LogSource,
    visible_indices: &[usize],
    target_micros: i64,
) -> Option<u64> {
    visible_indices
        .iter()
        .filter_map(|&src_idx| source.get_timestamp_micros(src_idx))
        .map(|ts| ts.abs_diff(target_micros))
        .min()
}

#[test]
fn prop_target2_find_nearest_timestamp_row_matches_linear_oracle() {
    const SEEDS: &[u64] = &[0x5200_0001, 0x5200_0002];
    let empty = MockTimedSource { timestamps: vec![] };
    assert_eq!(find_nearest_timestamp_row(&empty, &[], 0), None);
    assert_eq!(find_nearest_timestamp_row(&empty, &[], i64::MIN), None);
    assert_eq!(find_nearest_timestamp_row(&empty, &[], i64::MAX), None);

    for &seed in SEEDS {
        let mut rng = SplitMix64::new(seed);
        for case in 0..250 {
            let len = rng.next_usize(64);
            let mut ts = Vec::with_capacity(len);
            let mut cur = -1_000_000i64 + (rng.next_u64() % 2_000_000) as i64;
            if case == 0 {
                // Edge case with i64::MIN and i64::MAX endpoints
                ts = vec![Some(i64::MIN), None, Some(0), Some(0), None, Some(i64::MAX)];
            } else {
                for _ in 0..len {
                    if rng.next_usize(4) == 0 {
                        ts.push(None);
                    } else {
                        // Allow duplicates (step == 0) and monotonic steps
                        let step = if rng.next_usize(3) == 0 {
                            0
                        } else {
                            (rng.next_u64() % 50_000) as i64
                        };
                        cur = cur.saturating_add(step);
                        ts.push(Some(cur));
                    }
                }
            }

            let src = MockTimedSource { timestamps: ts };
            let visible: Vec<usize> = (0..src.line_count())
                .filter(|_| rng.next_usize(4) != 0)
                .collect();

            let targets = [
                i64::MIN,
                i64::MAX,
                0,
                -1,
                1,
                cur.saturating_sub(100_000),
                cur.saturating_add(100_000),
                -1_000_000i64 + (rng.next_u64() % 2_000_000) as i64,
            ];

            for target in targets {
                let got = find_nearest_timestamp_row(&src, &visible, target);
                let oracle_min_diff = oracle_nearest_timestamp_row(&src, &visible, target);
                match (got, oracle_min_diff) {
                    (None, None) => {}
                    (Some(row), Some(min_diff)) => {
                        assert!(
                            row < visible.len(),
                            "seed={seed:#x} case={case} target={target}: row={row} out of bounds {}",
                            visible.len()
                        );
                        let got_ts = src
                            .get_timestamp_micros(visible[row])
                            .expect("returned row must have timestamp");
                        assert_eq!(
                            got_ts.abs_diff(target),
                            min_diff,
                            "seed={seed:#x} case={case} target={target}: non-optimal row={row} ts={got_ts} diff={} min_diff={min_diff}",
                            got_ts.abs_diff(target)
                        );
                    }
                    (got, oracle) => panic!(
                        "seed={seed:#x} case={case} target={target}: mismatch got={got:?} oracle_min_diff={oracle:?}"
                    ),
                }
            }
        }
    }
}

// ============================================================================
// Target 3: CompiledMatcher + MultiFilterMatcher + evaluate_and_style_line
// ============================================================================

#[test]
fn prop_target3_compiled_matcher_ranges_and_multi_filter_parity() {
    const SEEDS: &[u64] = &[0x5300_0001, 0x5300_0002];
    const RULE_TEXTS: &[&str] = &[
        "ERROR",
        "error",
        "warn",
        "info",
        "abc",
        "ABC",
        "한글",
        "🚀",
        "é",
        "É",
        "ß",
        "Ω",
        "İ",
        r"\d+",
        r"[a-zA-Z]+",
        r"(?i)err|warn",
        r"(?=.*a).*b",
        r"한|🚀",
        r"^",
        "",
    ];

    for &seed in SEEDS {
        let mut rng = SplitMix64::new(seed);
        // Test BOTH <= 64 bitmask fast-path AND > 64 fallback path in MultiFilterMatcher
        for &n_rules in &[0usize, 1, 8, 32, 64, 72] {
            let force_all_active = n_rules > 64;
            let mut prepared = Vec::new();
            for i in 0..n_rules {
                let text = if force_all_active {
                    // Guarantee non-empty compiled rules so prepared.len() > 64 is deterministically hit
                    RULE_TEXTS[rng.next_usize(RULE_TEXTS.len() - 1)]
                } else {
                    RULE_TEXTS[rng.next_usize(RULE_TEXTS.len())]
                };
                let is_regex = text.contains('\\')
                    || text.contains('[')
                    || text.contains('(')
                    || text == "^"
                    || text.contains('|');
                let rule = FilterRule {
                    id: Uuid::from_u128((seed as u128) * 1000 + (i as u128)),
                    text: text.to_string(),
                    case_sensitive: rng.next_bool(),
                    regex: is_regex,
                    exclude: rng.next_usize(4) == 0,
                    bg_color: if rng.next_bool() {
                        "Red".to_string()
                    } else {
                        "None".to_string()
                    },
                    text_color: if rng.next_bool() {
                        "White".to_string()
                    } else {
                        "Default".to_string()
                    },
                    active: force_all_active || rng.next_usize(5) != 0,
                    ..Default::default()
                };
                if rule.active && !rule.text.is_empty() {
                    if let Ok(pf) = PreparedFilter::new(rule, i) {
                        prepared.push(pf);
                    }
                }
            }

            if force_all_active {
                assert!(
                    prepared.len() > 64,
                    "seed={seed:#x} n_rules={n_rules}: expected >64 prepared rules, got {}",
                    prepared.len()
                );
            } else {
                assert!(
                    prepared.len() <= 64,
                    "seed={seed:#x} n_rules={n_rules}: expected <=64 prepared rules, got {}",
                    prepared.len()
                );
            }

            let multi = MultiFilterMatcher::new(&prepared);
            let mut matched_multi = SmallVec::<[usize; 8]>::new();

            for iter in 0..120 {
                let text = rng.gen_utf8_text(64);
                let raw_owned = if rng.next_usize(4) == 0 {
                    rng.gen_bytes(64)
                } else {
                    text.as_bytes().to_vec()
                };
                let raw = &raw_owned;

                multi.find_matches(raw, &prepared, &mut matched_multi);
                let expected: Vec<usize> = prepared
                    .iter()
                    .enumerate()
                    .filter(|(_, pf)| pf.matches(raw))
                    .map(|(idx, _)| idx)
                    .collect();

                assert_eq!(
                    matched_multi.as_slice(),
                    expected.as_slice(),
                    "seed={seed:#x} n_rules={n_rules} iter={iter}: MultiFilterMatcher parity failure for raw={raw:?}"
                );

                let show_only = rng.next_bool();
                let mut counts_multi = vec![0usize; n_rules];
                let mut counts_seq = vec![0usize; n_rules];
                let (vm, sm, mm, flat_m) = evaluate_and_style_line_with_matcher_full(
                    raw,
                    &prepared,
                    &multi,
                    show_only,
                    Some(&mut counts_multi),
                );
                let (vs, ss, ms) =
                    evaluate_and_style_line(raw, &prepared, show_only, Some(&mut counts_seq));
                assert_eq!(
                    (vm, sm, mm),
                    (vs, ss, ms),
                    "seed={seed:#x} n_rules={n_rules} iter={iter}: eval parity"
                );
                assert_eq!(
                    counts_multi, counts_seq,
                    "seed={seed:#x} n_rules={n_rules} iter={iter}: counts parity"
                );

                let expected_flat: Vec<usize> =
                    expected.iter().map(|&i| prepared[i].flat_index).collect();
                assert_eq!(flat_m.as_slice(), expected_flat.as_slice());

                // Verify CompiledMatcher::find_match_ranges contract on sampled prepared filters
                if let Some(pf) = prepared.get(iter % prepared.len().max(1)) {
                    if let Ok(m) =
                        CompiledMatcher::new(&pf.rule.text, pf.rule.case_sensitive, pf.rule.regex)
                    {
                        let max_matches = rng.next_usize(12);
                        let ranges = m.find_match_ranges(&text, max_matches);
                        assert!(ranges.len() <= max_matches);
                        let mut prev_end = 0usize;
                        for r in ranges {
                            assert!(r.start < r.end && r.end <= text.len());
                            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
                            assert!(r.start >= prev_end);
                            prev_end = r.end;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn prop_target3_exclude_rule_inheritance_barrier_matches_oracle() {
    let mut rng = SplitMix64::new(0x5300_BEEF);
    const COLORS_BG: &[&str] = &["None", "Red", "Yellow", "Blue"];
    const COLORS_FG: &[&str] = &["Default", "White", "Black", "Yellow"];

    for case in 0..500 {
        let len = rng.next_usize(12);
        let mut prepared = Vec::with_capacity(len);
        for i in 0..len {
            let rule = FilterRule {
                id: Uuid::from_u128(10_000 + (case * 32 + i) as u128),
                text: "MATCH".to_string(),
                case_sensitive: true,
                regex: false,
                exclude: rng.next_usize(3) == 0,
                bg_color: COLORS_BG[rng.next_usize(COLORS_BG.len())].to_string(),
                text_color: COLORS_FG[rng.next_usize(COLORS_FG.len())].to_string(),
                active: true,
                ..Default::default()
            };
            prepared.push(PreparedFilter::new(rule, i).unwrap());
        }

        let show_only = rng.next_bool();
        let line = b"line containing MATCH token";
        let (vis, style, matched) = evaluate_and_style_line(line, &prepared, show_only, None);

        // Reference oracle matching strict exclude-barrier semantics:
        // - Empty filters -> visible, default gray fg, not matched
        // - Last matching rule is exclude -> hidden, default style, matched=true
        // - Otherwise walk backward accumulating first bg and first fg until hitting an exclude barrier
        let (exp_vis, exp_bg, exp_fg, exp_matched) = if prepared.is_empty() {
            (true, None, Some(0x808080), false)
        } else if prepared.last().unwrap().rule.exclude {
            (false, None, None, true)
        } else {
            let mut bg = None;
            let mut fg = None;
            for pf in prepared.iter().rev() {
                if pf.rule.exclude {
                    break;
                }
                if bg.is_none() {
                    bg = pf.rule.resolved_bg_hex();
                }
                if fg.is_none() {
                    fg = pf.rule.resolved_fg_hex();
                }
            }
            (true, bg, fg, true)
        };

        assert_eq!(vis, exp_vis, "case={case}: visibility mismatch");
        assert_eq!(style.bg_hex, exp_bg, "case={case}: bg_hex mismatch");
        assert_eq!(style.fg_hex, exp_fg, "case={case}: fg_hex mismatch");
        assert_eq!(matched, exp_matched, "case={case}: matched mismatch");
    }
}
