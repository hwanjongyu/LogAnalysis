use std::collections::HashSet;

use loganalysis_core::{
    compute_delta_micros_typed, escape_html, extract_timestamp, extract_timestamp_with_kind,
    format_delta_micros, generate_html_report, parse_filters_json, Bookmark, CompiledMatcher,
    HtmlReportOptions, LineSeverity, LogTimestamp, ParsedTimestamp, TimestampKind,
};
use uuid::Uuid;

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

    fn gen_ascii_or_utf8_string(&mut self, max_chars: usize) -> String {
        const POOL: &[char] = &[
            'a', 'b', 'c', 'Z', '0', '1', '9', ' ', '\t', '\n', '\r', '\0', '<', '>', '&', '"',
            '\'', '/', '\\', ':', ';', '.', '-', '_', '[', ']', '{', '}', '(', ')', '*', '+', '?',
            '|', '^', '$', '=', '%', '#', '@', '!', '~', '한', '글', '日', '🚀', 'é',
        ];
        let len = self.next_usize(max_chars + 1);
        let mut out = String::with_capacity(len * 2);
        for _ in 0..len {
            if self.next_usize(8) == 0 {
                let cp = (self.next_u64() % 0x11_0000) as u32;
                if let Some(ch) = char::from_u32(cp) {
                    out.push(ch);
                    continue;
                }
            }
            let idx = self.next_usize(POOL.len());
            out.push(POOL[idx]);
        }
        out
    }

    fn gen_log_like_line(&mut self) -> Vec<u8> {
        match self.next_usize(5) {
            0 => {
                // Threadtime-like (valid, boundary, or out-of-range fields)
                let mm = self.next_usize(15);
                let dd = self.next_usize(35);
                let hh = self.next_usize(28);
                let mi = self.next_usize(65);
                let ss = self.next_usize(65);
                let ms = self.next_usize(1200);
                let msg = self.gen_ascii_or_utf8_string(32);
                format!("{mm:02}-{dd:02} {hh:02}:{mi:02}:{ss:02}.{ms:03} 100 200 I Tag: {msg}")
                    .into_bytes()
            }
            1 => {
                // ISO-8601-like (with leap-year boundaries & fractional digits)
                let year = 1999 + self.next_usize(40);
                let mm = self.next_usize(14);
                let dd = self.next_usize(33);
                let hh = self.next_usize(26);
                let mi = self.next_usize(62);
                let ss = self.next_usize(62);
                let frac = self.next_usize(1_000_000);
                format!("{year:04}-{mm:02}-{dd:02}T{hh:02}:{mi:02}:{ss:02}.{frac:06}Z payload")
                    .into_bytes()
            }
            2 => {
                // Truncated timestamp prefix
                let base = b"2026-02-29T23:59:59.999999Z 12-31 23:59:59.999";
                let cut = self.next_usize(base.len() + 1);
                base[..cut].to_vec()
            }
            3 => self.gen_bytes(96),
            _ => self.gen_ascii_or_utf8_string(64).into_bytes(),
        }
    }

    fn gen_json_like_string(&mut self) -> String {
        let id_a = "11111111-1111-4111-8111-111111111111";
        let id_b = "22222222-2222-4222-8222-222222222222";
        match self.next_usize(6) {
            0 => format!(
                r#"[{{"name":"Tab1","enabled":true,"filters":[{{"id":"{id_a}","text":"ERROR","regex":false}},{{"id":"{id_a}","text":"WARN","regex":true}}]}},{{"name":"Tab2","filters":[{{"id":"{id_a}","text":"[unclosed","regex":true}}]}}]"#
            ),
            1 => format!(
                r#"{{"name":"{}","enabled":{},"filters":[{{"text":"{}","case_sensitive":{},"regex":{},"exclude":{},"bg_color":"{}","text_color":"{}"}}]}}"#,
                self.gen_ascii_or_utf8_string(12).replace('"', "\\\""),
                self.next_bool(),
                self.gen_ascii_or_utf8_string(16)
                    .replace('\\', "\\\\")
                    .replace('"', "\\\""),
                self.next_bool(),
                self.next_bool(),
                self.next_bool(),
                if self.next_bool() { "Red" } else { "#123456" },
                if self.next_bool() { "None" } else { "White" },
            ),
            2 => format!(
                r#"[{{"id":"{id_b}","text":"abc","active":true}},{{"id":"{id_b}","text":"xyz"}}]"#
            ),
            3 => {
                // Truncated JSON template
                let template = format!(
                    r#"[{{"name":"T","filters":[{{"id":"{id_a}","text":"err","regex":true,"unknown":999999999999999999999}}]}}]"#
                );
                let cut = self.next_usize(template.len() + 1);
                template[..cut].to_string()
            }
            4 => {
                // Random garbage with control chars / NUL / JSON delimiters
                self.gen_ascii_or_utf8_string(96)
            }
            _ => r#"[{"filters":[]},{"name":"MissingFilters"},{"text":"RuleWithoutTab"}]"#
                .to_string(),
        }
    }
}

#[test]
fn prop_parse_filters_json_never_panics_and_ids_unique() {
    const SEED: u64 = 0xA1B2_C3D4_E5F6_0001;
    const ITERATIONS: usize = 800;
    let mut rng = SplitMix64::new(SEED);

    for iter in 0..ITERATIONS {
        let input = rng.gen_json_like_string();
        if let Ok(tabs) = parse_filters_json(&input) {
            let mut seen: HashSet<Uuid> = HashSet::new();
            for tab in &tabs {
                for rule in &tab.filters {
                    assert!(
                        !rule.id.to_string().is_empty(),
                        "seed={SEED:#x} iter={iter}: empty rule UUID for input={input:?}"
                    );
                    assert!(
                        seen.insert(rule.id),
                        "seed={SEED:#x} iter={iter}: duplicate rule UUID {} for input={input:?}",
                        rule.id
                    );
                }
            }
        }
    }
}

#[test]
fn prop_timestamp_extraction_and_delta_arithmetic_never_panics() {
    const SEED: u64 = 0xA1B2_C3D4_E5F6_0002;
    const ITERATIONS: usize = 1_000;
    let mut rng = SplitMix64::new(SEED);

    // Explicit extreme delta formatting boundary checks (including i64::MIN / i64::MAX)
    for extreme in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX] {
        let formatted = format_delta_micros(extreme);
        assert!(
            !formatted.is_empty(),
            "seed={SEED:#x}: empty formatted delta for {extreme}"
        );
    }

    let boundary_timestamps = [
        ParsedTimestamp {
            timestamp: LogTimestamp {
                total_micros: i64::MIN,
            },
            kind: TimestampKind::MonthDayTime,
        },
        ParsedTimestamp {
            timestamp: LogTimestamp {
                total_micros: i64::MAX,
            },
            kind: TimestampKind::MonthDayTime,
        },
        ParsedTimestamp {
            timestamp: LogTimestamp { total_micros: 0 },
            kind: TimestampKind::Iso8601,
        },
        ParsedTimestamp {
            timestamp: LogTimestamp { total_micros: -1 },
            kind: TimestampKind::TimeOnly,
        },
    ];
    for &a in &boundary_timestamps {
        for &b in &boundary_timestamps {
            let delta = compute_delta_micros_typed(a, b);
            let formatted = format_delta_micros(delta);
            assert!(!formatted.is_empty());
        }
    }

    for iter in 0..ITERATIONS {
        let line_a = rng.gen_log_like_line();
        let line_b = rng.gen_log_like_line();

        let _ = extract_timestamp(&line_a);
        let parsed_a = extract_timestamp_with_kind(&line_a);
        let parsed_b = extract_timestamp_with_kind(&line_b);

        if let (Some(ta), Some(tb)) = (parsed_a, parsed_b) {
            let delta = compute_delta_micros_typed(ta, tb);
            let formatted = format_delta_micros(delta);
            assert!(
                !formatted.is_empty(),
                "seed={SEED:#x} iter={iter}: empty delta format for line_a={line_a:?}, line_b={line_b:?}"
            );
        }
    }
}

#[test]
fn prop_compiled_matcher_bounds_and_utf8_char_boundaries() {
    const SEED: u64 = 0xA1B2_C3D4_E5F6_0003;
    const ITERATIONS: usize = 600;
    const PATTERN_CORPUS: &[&str] = &[
        "",
        "ERROR",
        r"\d+",
        r"[a-z]+",
        r"(?=foo)foobar",
        r"(a+)+b",
        r"(?i)(a|b|ab)*c",
        r"[unclosed",
        r"한글|🚀",
        r"^$",
        r"\b\w+\b",
    ];
    let mut rng = SplitMix64::new(SEED);

    for iter in 0..ITERATIONS {
        let pat = if rng.next_bool() {
            PATTERN_CORPUS[rng.next_usize(PATTERN_CORPUS.len())].to_string()
        } else {
            rng.gen_ascii_or_utf8_string(24)
        };
        let case_sensitive = rng.next_bool();
        let is_regex = rng.next_bool();

        if let Ok(matcher) = CompiledMatcher::new(&pat, case_sensitive, is_regex) {
            let raw_bytes = rng.gen_bytes(128);
            let _ = matcher.matches(&raw_bytes);

            let text = rng.gen_ascii_or_utf8_string(96);
            let max_matches = rng.next_usize(20);
            let ranges = matcher.find_match_ranges(&text, max_matches);

            assert!(
                ranges.len() <= max_matches,
                "seed={SEED:#x} iter={iter}: ranges.len() {} > max_matches {max_matches}, pat={pat:?}",
                ranges.len()
            );

            let mut prev_end = 0usize;
            for r in &ranges {
                assert!(
                    r.start < r.end,
                    "seed={SEED:#x} iter={iter}: empty/inverted range {r:?}, pat={pat:?}, text={text:?}"
                );
                assert!(
                    r.end <= text.len(),
                    "seed={SEED:#x} iter={iter}: out-of-bounds range {r:?} for len {}, pat={pat:?}",
                    text.len()
                );
                assert!(
                    text.is_char_boundary(r.start) && text.is_char_boundary(r.end),
                    "seed={SEED:#x} iter={iter}: non-UTF8 boundary {r:?} in {text:?}, pat={pat:?}"
                );
                assert!(
                    r.start >= prev_end,
                    "seed={SEED:#x} iter={iter}: overlapping/non-monotonic range {r:?} after prev_end={prev_end}, pat={pat:?}"
                );
                prev_end = r.end;
            }
        }
    }
}

#[test]
fn prop_escape_html_and_report_csp_invariants() {
    const SEED: u64 = 0xA1B2_C3D4_E5F6_0004;
    const ITERATIONS: usize = 500;
    const FRAGMENTS: &[&str] = &[
        "<script>alert(1)</script>",
        "onerror=\"x\"",
        "' onclick='evil()'",
        "&amp;<>&\"'\0",
        "한글 🚀 & test",
    ];
    let mut rng = SplitMix64::new(SEED);

    let assert_valid_escaped = |raw: &str, escaped: &str, iter: usize| {
        assert!(
            !escaped.contains(['<', '>', '"', '\'']),
            "seed={SEED:#x} iter={iter}: raw HTML char survived in {escaped:?} from {raw:?}"
        );
        for (idx, _) in escaped.match_indices('&') {
            let tail = &escaped[idx..];
            let valid_entity = tail.starts_with("&amp;")
                || tail.starts_with("&lt;")
                || tail.starts_with("&gt;")
                || tail.starts_with("&quot;")
                || tail.starts_with("&#39;");
            assert!(
                valid_entity,
                "seed={SEED:#x} iter={iter}: unescaped '&' at {idx} in {escaped:?} from {raw:?}"
            );
        }
    };

    for iter in 0..ITERATIONS {
        let mut raw = rng.gen_ascii_or_utf8_string(48);
        if rng.next_bool() {
            raw.push_str(FRAGMENTS[rng.next_usize(FRAGMENTS.len())]);
        }
        let escaped_raw = escape_html(&raw);
        assert_valid_escaped(&raw, &escaped_raw, iter);

        let file_name = format!(
            "{}{}.log",
            rng.gen_ascii_or_utf8_string(16),
            FRAGMENTS[rng.next_usize(FRAGMENTS.len())]
        );
        let text = format!(
            "{}{}",
            rng.gen_ascii_or_utf8_string(32),
            FRAGMENTS[rng.next_usize(FRAGMENTS.len())]
        );
        let note = if rng.next_bool() {
            Some(format!(
                "{}{}",
                rng.gen_ascii_or_utf8_string(24),
                FRAGMENTS[rng.next_usize(FRAGMENTS.len())]
            ))
        } else {
            None
        };
        let severity = match rng.next_usize(4) {
            0 => LineSeverity::Error,
            1 => LineSeverity::Warning,
            2 => LineSeverity::RuleMatch,
            _ => LineSeverity::Normal,
        };

        let opts = HtmlReportOptions {
            file_name: file_name.clone(),
            total_lines: rng.next_usize(100_000),
            bookmarks: vec![Bookmark {
                source_idx: 0,
                line_number: 1,
                text: text.clone(),
                note: note.clone(),
                severity,
                created_at_epoch: 1_700_000_000,
            }],
        };

        let html = generate_html_report(&opts);
        assert!(
            html.contains(r#"<meta http-equiv="Content-Security-Policy""#),
            "seed={SEED:#x} iter={iter}: missing CSP meta tag"
        );
        let esc_file = escape_html(&file_name);
        let esc_text = escape_html(&text);
        assert!(
            html.contains(&esc_file),
            "seed={SEED:#x} iter={iter}: missing escaped file_name {esc_file:?}"
        );
        assert!(
            html.contains(&esc_text),
            "seed={SEED:#x} iter={iter}: missing escaped bookmark text {esc_text:?}"
        );
        if let Some(ref n) = note {
            let esc_note = escape_html(n);
            assert!(
                html.contains(&esc_note),
                "seed={SEED:#x} iter={iter}: missing escaped bookmark note {esc_note:?}"
            );
        }
    }
}
