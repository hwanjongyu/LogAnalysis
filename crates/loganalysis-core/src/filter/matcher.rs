use super::model::FilterRule;
use crate::error::FilterError;
use aho_corasick::{AhoCorasick, MatchKind};
use smallvec::SmallVec;

/// Maximum number of backtracking steps permitted during fancy_regex evaluation
/// before aborting to prevent catastrophic ReDoS CPU starvation.
pub const FANCY_REGEX_BACKTRACK_LIMIT: usize = 4_096;

/// Maximum compilation size limit for standard regex DFA tables (2MB) to prevent memory exhaustion.
pub const REGEX_DFA_SIZE_LIMIT: usize = 2 * 1024 * 1024;

/// Maximum lower or finite upper bound permitted for any single repetition in `fancy_regex`.
pub const MAX_FANCY_REPEAT_COUNT: usize = 256;

/// Maximum raw byte length accepted for a regex pattern before compilation.
pub const MAX_REGEX_PATTERN_BYTES: usize = 4_096;

/// Maximum byte prefix scanned by `FancyRegex::find_match_ranges` on a single line.
pub const MAX_FANCY_FIND_BYTES: usize = 65_536;

/// Maximum number of match ranges returned by `FancyRegex::find_match_ranges`.
pub const MAX_FANCY_FIND_MATCHES: usize = 128;

/// Returns `true` if `expr` contains a repetition whose lower bound or finite upper bound
/// exceeds [`MAX_FANCY_REPEAT_COUNT`].
pub fn has_excessive_bounded_repeat(expr: &fancy_regex::Expr) -> bool {
    match expr {
        fancy_regex::Expr::Repeat { child, lo, hi, .. } => {
            if *lo > MAX_FANCY_REPEAT_COUNT || (*hi != usize::MAX && *hi > MAX_FANCY_REPEAT_COUNT) {
                return true;
            }
            has_excessive_bounded_repeat(child)
        }
        fancy_regex::Expr::Group(child)
        | fancy_regex::Expr::LookAround(child, _)
        | fancy_regex::Expr::AtomicGroup(child) => has_excessive_bounded_repeat(child),
        fancy_regex::Expr::Concat(children) | fancy_regex::Expr::Alt(children) => {
            children.iter().any(has_excessive_bounded_repeat)
        }
        fancy_regex::Expr::Conditional {
            condition,
            true_branch,
            false_branch,
        } => {
            has_excessive_bounded_repeat(condition)
                || has_excessive_bounded_repeat(true_branch)
                || has_excessive_bounded_repeat(false_branch)
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum RepeatState {
    None,
    /// Inside a small fixed-count outer repetition (`lo == hi && hi <= 16`) with cumulative
    /// bounded multiplier `mult <= 64`.
    FixedOuter {
        mult: usize,
    },
    /// Inside a variable, unbounded, large, or variable-inner repetition; any further repeat (`hi > 1`) is rejected.
    Strict,
}

fn expr_can_match_empty(expr: &fancy_regex::Expr) -> bool {
    match expr {
        fancy_regex::Expr::Empty
        | fancy_regex::Expr::Assertion(_)
        | fancy_regex::Expr::LookAround(_, _)
        | fancy_regex::Expr::KeepOut
        | fancy_regex::Expr::ContinueFromPreviousMatchEnd => true,
        fancy_regex::Expr::Literal { val, .. } => val.is_empty(),
        fancy_regex::Expr::Group(c) | fancy_regex::Expr::AtomicGroup(c) => expr_can_match_empty(c),
        fancy_regex::Expr::Repeat { child, lo, .. } => *lo == 0 || expr_can_match_empty(child),
        fancy_regex::Expr::Concat(children) => children.iter().all(expr_can_match_empty),
        fancy_regex::Expr::Alt(children) => children.iter().any(expr_can_match_empty),
        fancy_regex::Expr::Conditional {
            true_branch,
            false_branch,
            ..
        } => expr_can_match_empty(true_branch) || expr_can_match_empty(false_branch),
        fancy_regex::Expr::Delegate { size, .. } => *size == 0,
        _ => false,
    }
}

fn collect_leading_tokens(expr: &fancy_regex::Expr, tokens: &mut Vec<char>, opaque: &mut bool) {
    match expr {
        fancy_regex::Expr::Empty
        | fancy_regex::Expr::Assertion(_)
        | fancy_regex::Expr::LookAround(_, _)
        | fancy_regex::Expr::KeepOut
        | fancy_regex::Expr::ContinueFromPreviousMatchEnd => {}
        fancy_regex::Expr::Literal { val, casei } => {
            if let Some(ch) = val.chars().next() {
                if *casei {
                    tokens.push(ch);
                    for lc in ch.to_lowercase() {
                        tokens.push(lc);
                    }
                    for uc in ch.to_uppercase() {
                        tokens.push(uc);
                    }
                } else {
                    tokens.push(ch);
                }
            }
        }
        fancy_regex::Expr::Group(child) | fancy_regex::Expr::AtomicGroup(child) => {
            collect_leading_tokens(child, tokens, opaque);
        }
        fancy_regex::Expr::Alt(children) => {
            for child in children {
                collect_leading_tokens(child, tokens, opaque);
            }
        }
        fancy_regex::Expr::Repeat { child, .. } => {
            collect_leading_tokens(child, tokens, opaque);
        }
        fancy_regex::Expr::Concat(children) => {
            for child in children {
                collect_leading_tokens(child, tokens, opaque);
                if !expr_can_match_empty(child) {
                    break;
                }
            }
        }
        _ => {
            *opaque = true;
        }
    }
}

fn has_ambiguous_alt_branches(children: &[fancy_regex::Expr]) -> bool {
    if children.len() < 2 {
        return false;
    }
    let mut seen_tokens: Vec<char> = Vec::new();
    for branch in children {
        if expr_can_match_empty(branch) {
            return true;
        }
        let mut branch_tokens = Vec::new();
        let mut opaque = false;
        collect_leading_tokens(branch, &mut branch_tokens, &mut opaque);
        if opaque {
            return true;
        }
        branch_tokens.sort_unstable();
        branch_tokens.dedup();
        for ch in branch_tokens {
            if seen_tokens.contains(&ch) {
                return true;
            }
            seen_tokens.push(ch);
        }
    }
    false
}

fn has_nested_repetition_with_state(expr: &fancy_regex::Expr, state: RepeatState) -> bool {
    match expr {
        fancy_regex::Expr::Repeat { child, lo, hi, .. } => {
            if *lo == *hi && *hi <= 1 {
                return has_nested_repetition_with_state(child, state);
            }
            if *lo == 0 && *hi == 1 {
                return match state {
                    RepeatState::None => has_nested_repetition_with_state(child, RepeatState::None),
                    RepeatState::Strict => true,
                    RepeatState::FixedOuter { mult } => {
                        if 2usize.saturating_pow(mult as u32) > 64 {
                            true
                        } else {
                            has_nested_repetition_with_state(child, RepeatState::Strict)
                        }
                    }
                };
            }
            match state {
                RepeatState::Strict => true,
                RepeatState::None => {
                    let next_state = if *lo == *hi && *hi <= 16 {
                        RepeatState::FixedOuter { mult: *hi }
                    } else {
                        RepeatState::Strict
                    };
                    has_nested_repetition_with_state(child, next_state)
                }
                RepeatState::FixedOuter { mult } => {
                    if *hi == usize::MAX || *hi > 16 {
                        return true;
                    }
                    let Some(next_mult) = mult.checked_mul(*hi) else {
                        return true;
                    };
                    if next_mult > 64 {
                        return true;
                    }
                    if *lo != *hi {
                        let choices = hi.saturating_sub(*lo).saturating_add(1);
                        if choices.saturating_pow(mult as u32) > 64 {
                            return true;
                        }
                    }
                    let next_state = if *lo == *hi {
                        RepeatState::FixedOuter { mult: next_mult }
                    } else {
                        RepeatState::Strict
                    };
                    has_nested_repetition_with_state(child, next_state)
                }
            }
        }
        fancy_regex::Expr::Group(child)
        | fancy_regex::Expr::LookAround(child, _)
        | fancy_regex::Expr::AtomicGroup(child) => has_nested_repetition_with_state(child, state),
        fancy_regex::Expr::Concat(children) => children
            .iter()
            .any(|c| has_nested_repetition_with_state(c, state)),
        fancy_regex::Expr::Alt(children) => {
            let check_alt = match state {
                RepeatState::Strict => true,
                RepeatState::FixedOuter { mult } => children.len().saturating_pow(mult as u32) > 64,
                RepeatState::None => false,
            };
            if check_alt && has_ambiguous_alt_branches(children) {
                return true;
            }
            children
                .iter()
                .any(|c| has_nested_repetition_with_state(c, state))
        }
        fancy_regex::Expr::Conditional {
            condition,
            true_branch,
            false_branch,
        } => {
            has_nested_repetition_with_state(condition, state)
                || has_nested_repetition_with_state(true_branch, state)
                || has_nested_repetition_with_state(false_branch, state)
        }
        _ => false,
    }
}

/// Inspects a `fancy_regex::Expr` AST to statically identify nested repetitions
/// (e.g., `(a+)+`, `((a+)*)+`, `([0-9]+)+`, `(?=(a+)+)`) that cause $O(2^n)$ catastrophic
/// backtracking on non-matching inputs, while allowing small fixed-count bounded structures
/// such as `(?=(?:\d{1,3}\.){3}\d{1,3})`.
pub fn has_nested_repetition(expr: &fancy_regex::Expr, in_repeat: bool) -> bool {
    let initial = if in_repeat {
        RepeatState::Strict
    } else {
        RepeatState::None
    };
    has_nested_repetition_with_state(expr, initial)
}

/// Pre-filter literal that must appear in every line matched by a `FancyRegex`.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub enum RequiredLiteral {
    Sensitive(memchr::memmem::Finder<'static>),
    AsciiInsensitive(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RawRequiredLiteral {
    Sensitive(Vec<u8>),
    AsciiInsensitive(Vec<u8>),
}

#[inline]
fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.len() < needle_lower.len() {
        return false;
    }
    haystack.windows(needle_lower.len()).any(|window| {
        window
            .iter()
            .zip(needle_lower.iter())
            .all(|(&a, &b)| a.to_ascii_lowercase() == b)
    })
}

impl RequiredLiteral {
    #[inline]
    fn matches(&self, haystack: &[u8]) -> bool {
        match self {
            Self::Sensitive(finder) => finder.find(haystack).is_some(),
            Self::AsciiInsensitive(needle_lower) => contains_ascii_ci(haystack, needle_lower),
        }
    }
}

/// Extracts non-empty case-sensitive or ASCII case-insensitive literals that MUST appear in any
/// matching line according to the `fancy_regex::Expr` AST. Used as a pre-filter before running
/// backtracking evaluation so guaranteed non-matches short-circuit in $O(n)$ time.
fn extract_required_literals(expr: &fancy_regex::Expr, out: &mut Vec<RawRequiredLiteral>) {
    fn flush_pending(pending: &mut Option<(bool, Vec<u8>)>, out: &mut Vec<RawRequiredLiteral>) {
        if let Some((casei, bytes)) = pending.take() {
            if !bytes.is_empty() {
                if casei {
                    out.push(RawRequiredLiteral::AsciiInsensitive(bytes));
                } else {
                    out.push(RawRequiredLiteral::Sensitive(bytes));
                }
            }
        }
    }

    match expr {
        fancy_regex::Expr::Literal { val, casei } => {
            if !val.is_empty() {
                if !*casei {
                    out.push(RawRequiredLiteral::Sensitive(val.as_bytes().to_vec()));
                } else if val.is_ascii() {
                    out.push(RawRequiredLiteral::AsciiInsensitive(
                        val.bytes().map(|b| b.to_ascii_lowercase()).collect(),
                    ));
                }
            }
        }
        fancy_regex::Expr::Group(child) | fancy_regex::Expr::AtomicGroup(child) => {
            extract_required_literals(child, out);
        }
        fancy_regex::Expr::LookAround(
            child,
            fancy_regex::LookAround::LookAhead | fancy_regex::LookAround::LookBehind,
        ) => {
            extract_required_literals(child, out);
        }
        fancy_regex::Expr::Concat(children) => {
            let mut pending: Option<(bool, Vec<u8>)> = None;
            for c in children {
                if let fancy_regex::Expr::Literal { val, casei } = c {
                    if !val.is_empty() && (!*casei || val.is_ascii()) {
                        match &mut pending {
                            Some((pending_casei, buf)) if *pending_casei == *casei => {
                                if *casei {
                                    buf.extend(val.bytes().map(|b| b.to_ascii_lowercase()));
                                } else {
                                    buf.extend_from_slice(val.as_bytes());
                                }
                            }
                            _ => {
                                flush_pending(&mut pending, out);
                                let buf = if *casei {
                                    val.bytes().map(|b| b.to_ascii_lowercase()).collect()
                                } else {
                                    val.as_bytes().to_vec()
                                };
                                pending = Some((*casei, buf));
                            }
                        }
                        continue;
                    }
                }
                flush_pending(&mut pending, out);
                extract_required_literals(c, out);
            }
            flush_pending(&mut pending, out);
        }
        fancy_regex::Expr::Repeat { child, lo, .. } if *lo >= 1 => {
            extract_required_literals(child, out);
        }
        _ => {}
    }
}

#[derive(Clone)]
pub enum CompiledMatcher {
    /// Case-sensitive literal search using SIMD memmem
    LiteralCaseSensitive {
        finder: memchr::memmem::Finder<'static>,
        needle_len: usize,
    },
    /// Case-insensitive ASCII substring search fallback
    LiteralAsciiInsensitive(Vec<u8>),
    /// Case-insensitive Unicode substring search fallback
    LiteralUnicodeInsensitive {
        needle_lower: String,
        finder: memchr::memmem::Finder<'static>,
    },
    /// Standard regex matching raw bytes directly (SIMD Teddy / Aho-Corasick)
    StandardRegex(regex::bytes::Regex),
    /// Fancy regex fallback for lookaround / backreferences
    FancyRegex {
        re: fancy_regex::Regex,
        required_literals: Vec<RequiredLiteral>,
    },
}

fn find_unicode_ci_match_end(haystack: &str, needle_lower: &str) -> Option<usize> {
    let mut needle_chars = needle_lower.chars().peekable();
    needle_chars.peek()?;
    let mut byte_pos = 0usize;
    for ch in haystack.chars() {
        for lc in ch.to_lowercase() {
            match needle_chars.next() {
                Some(nc) if nc == lc => {}
                _ => return None,
            }
        }
        byte_pos += ch.len_utf8();
        if needle_chars.peek().is_none() {
            return Some(byte_pos);
        }
    }
    None
}

#[inline]
fn floor_char_boundary(s: &str, max_bytes: usize) -> usize {
    if max_bytes >= s.len() {
        return s.len();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

impl CompiledMatcher {
    pub fn new(text: &str, case_sensitive: bool, is_regex: bool) -> Result<Self, FilterError> {
        if is_regex && text.len() > MAX_REGEX_PATTERN_BYTES {
            return Err(FilterError::InvalidRegex(format!(
                "Regex pattern exceeds maximum length ({} > {} bytes)",
                text.len(),
                MAX_REGEX_PATTERN_BYTES
            )));
        }
        if is_regex {
            // First try standard regex::bytes::Regex (linear-time DFA immune to ReDoS)
            let mut builder = regex::bytes::RegexBuilder::new(text);
            builder.case_insensitive(!case_sensitive);
            builder.size_limit(REGEX_DFA_SIZE_LIMIT);
            builder.dfa_size_limit(REGEX_DFA_SIZE_LIMIT);
            match builder.build() {
                Ok(re) => Ok(Self::StandardRegex(re)),
                Err(std_err) => {
                    if matches!(std_err, regex::Error::CompiledTooBig(_)) {
                        return Err(FilterError::InvalidRegex(std_err.to_string()));
                    }
                    let pattern = if case_sensitive {
                        text.to_string()
                    } else {
                        format!("(?i){}", text)
                    };

                    // Static AST analysis: reject excessive bounded repeats & nested repetitions (ReDoS prevention)
                    let mut raw_literals = Vec::new();
                    if let Ok(tree) = fancy_regex::Expr::parse_tree(&pattern) {
                        if has_excessive_bounded_repeat(&tree.expr) {
                            return Err(FilterError::InvalidRegex(
                                "Excessive bounded repetition rejected (ReDoS protection)"
                                    .to_string(),
                            ));
                        }
                        if has_nested_repetition(&tree.expr, false) {
                            return Err(FilterError::InvalidRegex(
                                "Catastrophic backtracking expression rejected (ReDoS protection)"
                                    .to_string(),
                            ));
                        }
                        extract_required_literals(&tree.expr, &mut raw_literals);
                    }
                    raw_literals.sort();
                    raw_literals.dedup();
                    let required_literals = raw_literals
                        .into_iter()
                        .take(4)
                        .map(|lit| match lit {
                            RawRequiredLiteral::Sensitive(bytes) => RequiredLiteral::Sensitive(
                                memchr::memmem::Finder::new(&bytes).into_owned(),
                            ),
                            RawRequiredLiteral::AsciiInsensitive(bytes) => {
                                RequiredLiteral::AsciiInsensitive(bytes)
                            }
                        })
                        .collect();

                    let mut fancy_builder = fancy_regex::RegexBuilder::new(&pattern);
                    fancy_builder.backtrack_limit(FANCY_REGEX_BACKTRACK_LIMIT);
                    fancy_builder.delegate_size_limit(REGEX_DFA_SIZE_LIMIT);
                    fancy_builder.delegate_dfa_size_limit(REGEX_DFA_SIZE_LIMIT);
                    match fancy_builder.build() {
                        Ok(fancy_re) => Ok(Self::FancyRegex {
                            re: fancy_re,
                            required_literals,
                        }),
                        Err(_) => Err(FilterError::InvalidRegex(std_err.to_string())),
                    }
                }
            }
        } else if case_sensitive {
            let finder = memchr::memmem::Finder::new(text.as_bytes()).into_owned();
            Ok(Self::LiteralCaseSensitive {
                finder,
                needle_len: text.len(),
            })
        } else {
            // Compile case-insensitive literal using SIMD-accelerated regex bytes builder
            let escaped = regex::escape(text);
            let mut builder = regex::bytes::RegexBuilder::new(&escaped);
            builder.case_insensitive(true);
            builder.unicode(!text.is_ascii());
            builder.size_limit(REGEX_DFA_SIZE_LIMIT);
            builder.dfa_size_limit(REGEX_DFA_SIZE_LIMIT);
            match builder.build() {
                Ok(re) => Ok(Self::StandardRegex(re)),
                Err(_) => {
                    if text.is_ascii() {
                        let lower_bytes: Vec<u8> =
                            text.bytes().map(|b| b.to_ascii_lowercase()).collect();
                        Ok(Self::LiteralAsciiInsensitive(lower_bytes))
                    } else {
                        let needle_lower = text.to_lowercase();
                        let finder =
                            memchr::memmem::Finder::new(needle_lower.as_bytes()).into_owned();
                        Ok(Self::LiteralUnicodeInsensitive {
                            needle_lower,
                            finder,
                        })
                    }
                }
            }
        }
    }

    #[inline]
    pub fn matches(&self, raw_line: &[u8]) -> bool {
        match self {
            Self::LiteralCaseSensitive { finder, .. } => finder.find(raw_line).is_some(),
            Self::LiteralAsciiInsensitive(needle) => contains_ascii_ci(raw_line, needle),
            Self::LiteralUnicodeInsensitive {
                needle_lower,
                finder,
            } => {
                if needle_lower.is_empty() {
                    return true;
                }
                let line_str = String::from_utf8_lossy(raw_line);
                let line_lower = line_str.to_lowercase();
                if finder.find(line_lower.as_bytes()).is_none() {
                    return false;
                }
                if line_str.chars().any(|c| c.to_lowercase().nth(1).is_some()) {
                    return line_str.char_indices().any(|(start, _)| {
                        find_unicode_ci_match_end(&line_str[start..], needle_lower).is_some()
                    });
                }
                true
            }
            Self::StandardRegex(re) => re.is_match(raw_line),
            Self::FancyRegex {
                re,
                required_literals,
            } => {
                if !required_literals.iter().all(|lit| lit.matches(raw_line)) {
                    return false;
                }
                let match_result = if let Ok(s) = std::str::from_utf8(raw_line) {
                    re.is_match(s)
                } else {
                    let s = String::from_utf8_lossy(raw_line);
                    re.is_match(&s)
                };
                match match_result {
                    Ok(matched) => matched,
                    Err(fancy_regex::Error::RuntimeError(
                        fancy_regex::RuntimeError::BacktrackLimitExceeded,
                    )) => {
                        // Safely treat catastrophic backtracking as non-matching
                        false
                    }
                    Err(_) => false,
                }
            }
        }
    }

    /// Finds non-overlapping match ranges in `text`.
    /// Strictly filters out empty ranges (start == end) to prevent infinite loops on zero-width matches.
    pub fn find_match_ranges(&self, text: &str, max_matches: usize) -> Vec<std::ops::Range<usize>> {
        let mut ranges = Vec::new();
        if text.is_empty() || max_matches == 0 {
            return ranges;
        }

        let mut last_end = 0;

        match self {
            Self::LiteralCaseSensitive { finder, needle_len } => {
                if *needle_len == 0 {
                    return ranges;
                }
                for start in finder.find_iter(text.as_bytes()) {
                    let end = start + needle_len;
                    if start >= last_end
                        && start < end
                        && text.is_char_boundary(start)
                        && text.is_char_boundary(end)
                    {
                        ranges.push(start..end);
                        last_end = end;
                        if ranges.len() >= max_matches {
                            break;
                        }
                    }
                }
            }
            Self::LiteralAsciiInsensitive(needle) => {
                if needle.is_empty() {
                    return ranges;
                }
                let bytes = text.as_bytes();
                let mut i = 0;
                while i + needle.len() <= bytes.len() && ranges.len() < max_matches {
                    if bytes[i..i + needle.len()]
                        .iter()
                        .zip(needle.iter())
                        .all(|(&a, &b)| a.to_ascii_lowercase() == b)
                    {
                        let start = i;
                        let end = i + needle.len();
                        if start >= last_end
                            && start < end
                            && text.is_char_boundary(start)
                            && text.is_char_boundary(end)
                        {
                            ranges.push(start..end);
                            last_end = end;
                            i = end;
                            continue;
                        }
                    }
                    i += 1;
                }
            }
            Self::LiteralUnicodeInsensitive {
                needle_lower,
                finder,
            } => {
                if needle_lower.is_empty() {
                    return ranges;
                }
                let text_lower = text.to_lowercase();
                if finder.find(text_lower.as_bytes()).is_none() {
                    return ranges;
                }
                for (start, _) in text.char_indices() {
                    if ranges.len() >= max_matches {
                        break;
                    }
                    if start < last_end {
                        continue;
                    }
                    if let Some(rel_end) = find_unicode_ci_match_end(&text[start..], needle_lower) {
                        let end = start + rel_end;
                        if start < end && text.is_char_boundary(end) {
                            ranges.push(start..end);
                            last_end = end;
                        }
                    }
                }
            }
            Self::StandardRegex(re) => {
                for m in re.find_iter(text.as_bytes()) {
                    let start = m.start();
                    let end = m.end();
                    if start >= last_end
                        && start < end
                        && text.is_char_boundary(start)
                        && text.is_char_boundary(end)
                    {
                        ranges.push(start..end);
                        last_end = end;
                        if ranges.len() >= max_matches {
                            break;
                        }
                    }
                }
            }
            Self::FancyRegex {
                re,
                required_literals,
            } => {
                let bounded_text = &text[..floor_char_boundary(text, MAX_FANCY_FIND_BYTES)];
                let effective_max = max_matches.min(MAX_FANCY_FIND_MATCHES);
                if effective_max == 0
                    || !required_literals
                        .iter()
                        .all(|lit| lit.matches(bounded_text.as_bytes()))
                {
                    return ranges;
                }
                for m in re.find_iter(bounded_text) {
                    match m {
                        Ok(matched) => {
                            let start = matched.start();
                            let end = matched.end();
                            if start >= last_end
                                && start < end
                                && bounded_text.is_char_boundary(start)
                                && bounded_text.is_char_boundary(end)
                            {
                                ranges.push(start..end);
                                last_end = end;
                                if ranges.len() >= effective_max {
                                    break;
                                }
                            }
                        }
                        Err(fancy_regex::Error::RuntimeError(
                            fancy_regex::RuntimeError::BacktrackLimitExceeded,
                        )) => {
                            // Safely terminate iteration on backtrack limit exhaustion
                            break;
                        }
                        Err(_) => break,
                    }
                }
            }
        }

        ranges
    }
}

#[derive(Clone)]
pub struct PreparedFilter {
    pub rule: FilterRule,
    pub flat_index: usize,
    pub matcher: Option<CompiledMatcher>,
    pub resolved_bg_hex: Option<u32>,
    pub resolved_fg_hex: Option<u32>,
}

impl PreparedFilter {
    pub fn new(rule: FilterRule, flat_index: usize) -> Result<Self, FilterError> {
        let matcher = if !rule.active || rule.text.is_empty() {
            None
        } else {
            Some(CompiledMatcher::new(
                &rule.text,
                rule.case_sensitive,
                rule.regex,
            )?)
        };

        let resolved_bg_hex = rule.resolved_bg_hex();
        let resolved_fg_hex = rule.resolved_fg_hex();

        Ok(Self {
            rule,
            flat_index,
            matcher,
            resolved_bg_hex,
            resolved_fg_hex,
        })
    }

    #[inline]
    pub fn matches(&self, raw_line: &[u8]) -> bool {
        match &self.matcher {
            Some(m) => m.matches(raw_line),
            None => false,
        }
    }
}

/// Single-pass multi-pattern filter matcher powered by Aho-Corasick SIMD.
///
/// Combines multiple literal filter rules into case-sensitive and case-insensitive
/// automatons, scanning each line in a single pass ($O(N)$) instead of sequentially testing
/// each rule ($O(N \cdot K)$).
#[derive(Clone)]
pub struct MultiFilterMatcher {
    cs_automaton: Option<(AhoCorasick, Vec<usize>)>,
    ci_automaton: Option<(AhoCorasick, Vec<usize>)>,
    individual_filters: Vec<usize>,
}

impl MultiFilterMatcher {
    pub fn new(filters: &[PreparedFilter]) -> Self {
        let mut cs_patterns = Vec::new();
        let mut cs_indices = Vec::new();

        let mut ci_patterns = Vec::new();
        let mut ci_indices = Vec::new();

        let mut individual_filters = Vec::new();

        for (idx, pf) in filters.iter().enumerate() {
            if pf.matcher.is_none() {
                continue;
            }
            if pf.rule.regex {
                individual_filters.push(idx);
            } else if pf.rule.case_sensitive {
                cs_patterns.push(pf.rule.text.as_bytes());
                cs_indices.push(idx);
            } else if pf.rule.text.is_ascii() {
                ci_patterns.push(pf.rule.text.as_bytes());
                ci_indices.push(idx);
            } else {
                // Non-ASCII case-insensitive literals require Unicode case-folding via PreparedFilter
                individual_filters.push(idx);
            }
        }

        let cs_automaton = if !cs_patterns.is_empty() {
            match AhoCorasick::builder()
                .match_kind(MatchKind::Standard)
                .build(&cs_patterns)
            {
                Ok(ac) => Some((ac, cs_indices)),
                Err(_) => {
                    individual_filters.extend(cs_indices);
                    None
                }
            }
        } else {
            None
        };

        let ci_automaton = if !ci_patterns.is_empty() {
            match AhoCorasick::builder()
                .ascii_case_insensitive(true)
                .match_kind(MatchKind::Standard)
                .build(&ci_patterns)
            {
                Ok(ac) => Some((ac, ci_indices)),
                Err(_) => {
                    individual_filters.extend(ci_indices);
                    None
                }
            }
        } else {
            None
        };

        Self {
            cs_automaton,
            ci_automaton,
            individual_filters,
        }
    }

    #[inline]
    pub fn find_matches(
        &self,
        raw_line: &[u8],
        filters: &[PreparedFilter],
        out: &mut SmallVec<[usize; 8]>,
    ) {
        out.clear();

        if filters.len() <= 64 {
            let mut mask: u64 = 0;

            if let Some((ac, map)) = &self.ci_automaton {
                for m in ac.find_overlapping_iter(raw_line) {
                    mask |= 1u64 << map[m.pattern().as_usize()];
                }
            }

            if let Some((ac, map)) = &self.cs_automaton {
                for m in ac.find_overlapping_iter(raw_line) {
                    mask |= 1u64 << map[m.pattern().as_usize()];
                }
            }

            for &idx in &self.individual_filters {
                let bit = 1u64 << idx;
                if (mask & bit) == 0 && filters[idx].matches(raw_line) {
                    mask |= bit;
                }
            }

            while mask != 0 {
                let idx = mask.trailing_zeros() as usize;
                out.push(idx);
                mask &= mask - 1;
            }
            return;
        }

        if let Some((ac, map)) = &self.ci_automaton {
            for m in ac.find_overlapping_iter(raw_line) {
                out.push(map[m.pattern().as_usize()]);
            }
        }

        if let Some((ac, map)) = &self.cs_automaton {
            for m in ac.find_overlapping_iter(raw_line) {
                out.push(map[m.pattern().as_usize()]);
            }
        }

        for &idx in &self.individual_filters {
            if filters[idx].matches(raw_line) {
                out.push(idx);
            }
        }

        if out.len() > 1 {
            out.sort_unstable();
            out.dedup();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redos_nested_quantifiers_compile_time_rejection() {
        // Lookaround patterns requiring fancy_regex fallback that contain nested unbounded repetitions
        // must be rejected at compile time.
        let redos_patterns = vec![
            r"(?=(a+)+)test",
            r"(?=((a+)*)+)test",
            r"(?=([0-9]+)+)test",
            r"(?!((a+)+))test",
            r"(?<=(a+)+)test",
        ];

        for pat in redos_patterns {
            for case_sensitive in [true, false] {
                let res = CompiledMatcher::new(pat, case_sensitive, true);
                assert!(
                    res.is_err(),
                    "Pattern '{}' (case_sensitive={}) must be rejected at compile time as ReDoS risk",
                    pat,
                    case_sensitive
                );
                match res {
                    Err(FilterError::InvalidRegex(msg)) => {
                        assert!(
                            msg.contains("ReDoS") || msg.contains("Catastrophic backtracking"),
                            "Error message should explain ReDoS protection, got: {}",
                            msg
                        );
                    }
                    Err(e) => panic!("Expected FilterError::InvalidRegex, got {:?}", e),
                    Ok(_) => panic!(
                        "Expected FilterError::InvalidRegex, got Ok for pattern '{}'",
                        pat
                    ),
                }
            }
        }

        // Standard regexes without lookarounds are linear-time DFAs immune to ReDoS,
        // so they compile into StandardRegex successfully.
        for pat in [r"(a+)+$", r"((a+)*)+", r"([0-9]+)+", r"(a|aa)+$"] {
            for case_sensitive in [true, false] {
                let res = CompiledMatcher::new(pat, case_sensitive, true);
                assert!(
                    matches!(res, Ok(CompiledMatcher::StandardRegex(_))),
                    "Pattern '{}' (case_sensitive={}) should compile as StandardRegex DFA",
                    pat,
                    case_sensitive
                );
            }
        }
    }

    #[test]
    fn test_has_nested_repetition_ast_direct() {
        let redos_cases = vec![
            r"(a+)+$",
            r"((a+)*)+",
            r"([0-9]+)+",
            r"(?=(a+)+)test",
            r"(a+b+)+",
            r"(a*|b*)*",
            r"(?>a+)+",
            r"((a+))+",
        ];

        for pat in redos_cases {
            let tree = fancy_regex::Expr::parse_tree(pat)
                .unwrap_or_else(|e| panic!("Pattern '{}' failed to parse: {:?}", pat, e));
            assert!(
                has_nested_repetition(&tree.expr, false),
                "Pattern '{}' must be detected as containing nested repetitions",
                pat
            );
        }

        let legitimate_cases = vec![
            r".*",
            r"a+",
            r"[0-9]+",
            r"(a|b)*",
            r"a+b+",
            r"(a+b)",
            r"(?=.*error)fatal",
            r"(?i)(?=.*exception)",
            r"(?<=TAG_)\w+",
            r"^(?!DEBUG).*",
            r"\d{4}-\d{2}-\d{2}",
        ];

        for pat in legitimate_cases {
            let tree = fancy_regex::Expr::parse_tree(pat)
                .unwrap_or_else(|e| panic!("Pattern '{}' failed to parse: {:?}", pat, e));
            assert!(
                !has_nested_repetition(&tree.expr, false),
                "Pattern '{}' should NOT be flagged as nested repetition",
                pat
            );
        }
    }

    #[test]
    fn test_redos_runtime_backtrack_limit_bounded_execution() {
        // Ambiguous alternations inside unbounded repeats are now rejected statically at compile time.
        for pat in [r"(?i)(a|b|ab)*(?=c)", r"(?=(a|aa)+$)b"] {
            let res = CompiledMatcher::new(pat, true, true);
            assert!(
                matches!(res, Err(FilterError::InvalidRegex(_))),
                "Pattern '{}' must be rejected statically at compile time",
                pat
            );
        }

        // Valid non-nested, non-ambiguous FancyRegex patterns that still trigger runtime
        // backtracking must stay strictly bounded by FANCY_REGEX_BACKTRACK_LIMIT.
        let patterns = vec![
            (r"(?=.*a.*a.*a.*a.*a.*a.*a.*a.*a.*a.*b)a", "a".repeat(100)),
            (r"^(a+)\1+$", "a".repeat(1009)),
        ];

        for (pat, long_non_matching) in patterns {
            let matcher = CompiledMatcher::new(pat, true, true)
                .unwrap_or_else(|e| panic!("Pattern '{}' failed to compile: {:?}", pat, e));

            // Verify matches completes well under 25ms and returns false
            let start = std::time::Instant::now();
            let matched = matcher.matches(long_non_matching.as_bytes());
            let elapsed = start.elapsed();

            assert!(
                !matched,
                "Pattern '{}' must return false on non-matching input",
                pat
            );
            assert!(
                elapsed < std::time::Duration::from_millis(25),
                "Pattern '{}' matching took too long ({:?} >= 25ms), ReDoS protection failed",
                pat,
                elapsed
            );

            // Verify find_match_ranges completes under 25ms and returns empty ranges without crashing
            let start = std::time::Instant::now();
            let ranges = matcher.find_match_ranges(&long_non_matching, 10);
            let elapsed = start.elapsed();

            assert!(
                ranges.is_empty(),
                "Pattern '{}' find_match_ranges should be empty, got: {:?}",
                pat,
                ranges
            );
            assert!(
                elapsed < std::time::Duration::from_millis(25),
                "Pattern '{}' find_match_ranges took too long ({:?} >= 25ms)",
                pat,
                elapsed
            );
        }
    }

    #[test]
    fn test_legitimate_lookaround_patterns() {
        // 1. Positive lookahead
        let matcher =
            CompiledMatcher::new(r"(?=.*error)fatal", true, true).expect("should compile");
        assert!(matcher.matches(b"fatal: unexpected error occurred"));
        assert!(!matcher.matches(b"info: clean system startup"));

        let ranges = matcher.find_match_ranges("fatal: unexpected error occurred", 10);
        assert_eq!(ranges.len(), 1);
        assert_eq!(
            &"fatal: unexpected error occurred"[ranges[0].clone()],
            "fatal"
        );

        // 2. Case-insensitive lookahead
        let matcher_ci =
            CompiledMatcher::new(r"(?i)(?=.*exception)", false, true).expect("should compile");
        assert!(matcher_ci.matches(b"CRITICAL EXCEPTION in worker thread"));
        assert!(matcher_ci.matches(b"minor exception occurred"));
        assert!(!matcher_ci.matches(b"routine diagnostic trace"));

        // 3. Positive lookbehind
        let matcher_lb = CompiledMatcher::new(r"(?<=TAG_)\w+", true, true).expect("should compile");
        assert!(matcher_lb.matches(b"Received event from TAG_BLUETOOTH_MGR active"));
        assert!(!matcher_lb.matches(b"Received event from NO_PREFIX_MGR active"));

        let ranges_lb =
            matcher_lb.find_match_ranges("Received event from TAG_BLUETOOTH_MGR active", 10);
        assert_eq!(ranges_lb.len(), 1);
        assert_eq!(
            &"Received event from TAG_BLUETOOTH_MGR active"[ranges_lb[0].clone()],
            "BLUETOOTH_MGR"
        );

        // 4. Negative lookahead
        let matcher_neg =
            CompiledMatcher::new(r"^(?!DEBUG).*status ok", true, true).expect("should compile");
        assert!(matcher_neg.matches(b"INFO: system status ok"));
        assert!(!matcher_neg.matches(b"DEBUG: system status ok"));
    }

    #[test]
    fn test_literal_and_standard_regex_unaffected() {
        // Case-sensitive literal
        let cs_lit =
            CompiledMatcher::new("FatalError", true, false).expect("literal should compile");
        assert!(cs_lit.matches(b"Server threw FatalError now"));
        assert!(!cs_lit.matches(b"Server threw fatalerror now"));

        // Case-insensitive literal
        let ci_lit =
            CompiledMatcher::new("FatalError", false, false).expect("literal should compile");
        assert!(ci_lit.matches(b"Server threw FatalError now"));
        assert!(ci_lit.matches(b"Server threw fatalerror now"));

        // Standard regex
        let std_re = CompiledMatcher::new(r"Error\[\d+\]", true, true)
            .expect("standard regex should compile");
        assert!(std_re.matches(b"Failed with Error[404]"));
        assert!(!std_re.matches(b"Failed with Warning[404]"));
    }

    #[test]
    fn test_redos_bounded_quantifiers_compile_time_rejection() {
        // Bounded nested repetitions inside lookarounds that can cause catastrophic backtracking
        let bounded_redos = vec![
            r"(?=(a{1,5000}){1,5000})test",
            r"(?=(a{2,100}){2,100})test",
            r"(?=(a{2,})+)test",
            r"(?=(a+){2,})test",
            r"(?!((a{1,10})*)+)test",
            r"(?<=(a{2,5}){2,5})test",
        ];

        for pat in bounded_redos {
            let res = CompiledMatcher::new(pat, true, true);
            match res {
                Err(FilterError::InvalidRegex(msg)) => {
                    assert!(msg.contains("ReDoS") || msg.contains("Catastrophic backtracking"));
                }
                _ => panic!("Expected InvalidRegex for pattern '{}'", pat),
            }
        }
    }

    #[test]
    fn test_has_nested_repetition_ast_bounded_cases() {
        let tree1 = fancy_regex::Expr::parse_tree(r"(a{1,5000}){1,5000}").unwrap();
        assert!(has_nested_repetition(&tree1.expr, false));

        let tree2 = fancy_regex::Expr::parse_tree(r"(a{2,100}){2,100}").unwrap();
        assert!(has_nested_repetition(&tree2.expr, false));

        let tree3 = fancy_regex::Expr::parse_tree(r"(a{2,})+").unwrap();
        assert!(has_nested_repetition(&tree3.expr, false));

        let tree4 = fancy_regex::Expr::parse_tree(r"(a+){2,}").unwrap();
        assert!(has_nested_repetition(&tree4.expr, false));

        // Single repeat with bounded quantifier should NOT be rejected
        let tree_safe = fancy_regex::Expr::parse_tree(r"a{1,5000}").unwrap();
        assert!(!has_nested_repetition(&tree_safe.expr, false));
    }

    #[test]
    fn test_regex_builder_dfa_size_limit_configured() {
        assert_eq!(REGEX_DFA_SIZE_LIMIT, 2 * 1024 * 1024);
    }

    #[test]
    fn test_small_fixed_bounded_lookaround_ipv4_allowed_while_nested_rejected() {
        let ipv4_lookahead = r"(?=(?:\d{1,3}\.){3}\d{1,3})192";
        let tree = fancy_regex::Expr::parse_tree(ipv4_lookahead).unwrap();
        assert!(!has_nested_repetition(&tree.expr, false));

        let matcher = CompiledMatcher::new(ipv4_lookahead, true, true)
            .expect("small fixed-count lookahead IPv4 should compile");
        assert!(matcher.matches(b"src=192.168.1.1"));
        assert!(!matcher.matches(b"src=192.168"));

        for bad in [r"(a{2,3}){2,3}", r"((?:\d{1,3}){3})+", r"(?:a+){3}"] {
            let t = fancy_regex::Expr::parse_tree(bad).unwrap();
            assert!(
                has_nested_repetition(&t.expr, false),
                "Pattern '{bad}' must still be flagged"
            );
        }
    }

    #[test]
    fn test_non_ascii_case_insensitive_literal_parity() {
        use crate::filter::engine::{
            evaluate_and_style_line, evaluate_and_style_line_with_matcher,
        };

        for (needle, line) in [
            ("café", b"ERROR: CAF\xc3\x89 timeout".as_slice()),
            ("über", b"INFO: \xc3\x9cBER connected".as_slice()),
            ("пример", "WARN: ПРИМЕР test".as_bytes()),
        ] {
            let rule = FilterRule {
                text: needle.to_string(),
                case_sensitive: false,
                regex: false,
                active: true,
                ..Default::default()
            };
            let pf = PreparedFilter::new(rule, 0).unwrap();
            let compiled = CompiledMatcher::new(needle, false, false).unwrap();
            assert!(compiled.matches(line), "CompiledMatcher missed {needle}");
            assert!(pf.matches(line), "PreparedFilter missed {needle}");

            let prepared = vec![pf];
            let multi = MultiFilterMatcher::new(&prepared);
            let single = evaluate_and_style_line(line, &prepared, false, None);
            let multi_res =
                evaluate_and_style_line_with_matcher(line, &prepared, &multi, false, None);
            assert!(single.2, "evaluate_and_style_line missed {needle}");
            assert_eq!(single, multi_res, "parity mismatch for {needle}");
        }

        // LiteralUnicodeInsensitive fallback parity
        let unicode_fallback = CompiledMatcher::LiteralUnicodeInsensitive {
            needle_lower: "café".to_string(),
            finder: memchr::memmem::Finder::new(b"caf\xc3\xa9").into_owned(),
        };
        assert!(unicode_fallback.matches(b"at CAF\xc3\x89 bar"));
        let ranges = unicode_fallback.find_match_ranges("at CAFÉ bar", 10);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&"at CAFÉ bar"[ranges[0].clone()], "CAFÉ");
    }

    #[test]
    fn test_compiled_too_big_does_not_fallback_to_fancy_regex() {
        // Oversized standard regex triggering regex::Error::CompiledTooBig must fail immediately
        // instead of falling back to fancy_regex.
        let res = CompiledMatcher::new(r"(a{100000})", true, true);
        assert!(
            matches!(res, Err(FilterError::InvalidRegex(_))),
            "Expected Err(FilterError::InvalidRegex) for oversized standard regex"
        );

        let res_two = CompiledMatcher::new(r"a{50000}b{50000}", true, true);
        assert!(
            matches!(res_two, Err(FilterError::InvalidRegex(_))),
            "Expected Err(FilterError::InvalidRegex) for oversized concatenated repetition"
        );

        // Oversized delegate inside lookaround must also be rejected via delegate_size_limit
        let res_lookaround = CompiledMatcher::new(r"(?=\w{100000})b", true, true);
        assert!(
            matches!(res_lookaround, Err(FilterError::InvalidRegex(_))),
            "Expected Err(FilterError::InvalidRegex) for oversized lookaround delegate"
        );
    }

    #[test]
    fn test_fancy_regex_matches_long_line_beyond_250_bytes() {
        // With FANCY_REGEX_BACKTRACK_LIMIT = 4_096, a legitimate lookahead scanning across
        // > 250 bytes (which would exceed 250 backtrack steps) must match cleanly.
        let matcher = CompiledMatcher::new(r"(?=.*?NEEDLE)START", true, true)
            .expect("lookahead should compile");
        let padding = "x".repeat(600);
        let line = format!("START {padding} NEEDLE end");
        assert!(matcher.matches(line.as_bytes()));
        let ranges = matcher.find_match_ranges(&line, 10);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&line[ranges[0].clone()], "START");
    }

    #[test]
    fn test_multi_filter_matcher_bitmask_and_fallback_parity() {
        let build_prepared = |rules: Vec<FilterRule>| -> Vec<PreparedFilter> {
            rules
                .into_iter()
                .enumerate()
                .map(|(i, r)| PreparedFilter::new(r, i).expect("valid rule"))
                .collect()
        };

        // <= 64 filters: CI literal, CS literal, regex, and Unicode CI literal
        let small_rules = vec![
            FilterRule {
                text: "error".into(),
                case_sensitive: false,
                active: true,
                ..Default::default()
            },
            FilterRule {
                text: "Tag".into(),
                case_sensitive: true,
                active: true,
                ..Default::default()
            },
            FilterRule {
                text: r"code=\d+".into(),
                case_sensitive: true,
                regex: true,
                active: true,
                ..Default::default()
            },
            FilterRule {
                text: "café".into(),
                case_sensitive: false,
                active: true,
                ..Default::default()
            },
            FilterRule {
                text: "missing".into(),
                case_sensitive: false,
                active: true,
                ..Default::default()
            },
        ];
        let small_prepared = build_prepared(small_rules);
        let small_multi = MultiFilterMatcher::new(&small_prepared);

        let line = "ERROR Tag ERROR code=42 at CAFÉ Tag".as_bytes();
        let mut got_small = SmallVec::<[usize; 8]>::new();
        small_multi.find_matches(line, &small_prepared, &mut got_small);
        let expected_small: Vec<usize> = small_prepared
            .iter()
            .enumerate()
            .filter_map(|(idx, pf)| pf.matches(line).then_some(idx))
            .collect();
        assert_eq!(got_small.as_slice(), expected_small.as_slice());
        assert_eq!(got_small.as_slice(), &[0, 1, 2, 3]);

        // > 64 filters: fallback sort/dedup path
        let mut large_rules = Vec::new();
        for i in 0..70 {
            let text = match i {
                0 | 65 => "ERROR".to_string(),
                3 | 68 => r"code=\d+".to_string(),
                _ => format!("pat_{i}"),
            };
            large_rules.push(FilterRule {
                text,
                case_sensitive: i % 2 == 0,
                regex: i == 3 || i == 68,
                active: true,
                ..Default::default()
            });
        }
        let large_prepared = build_prepared(large_rules);
        let large_multi = MultiFilterMatcher::new(&large_prepared);
        let mut got_large = SmallVec::<[usize; 8]>::new();
        large_multi.find_matches(line, &large_prepared, &mut got_large);
        let expected_large: Vec<usize> = large_prepared
            .iter()
            .enumerate()
            .filter_map(|(idx, pf)| pf.matches(line).then_some(idx))
            .collect();
        assert_eq!(got_large.as_slice(), expected_large.as_slice());
        assert_eq!(got_large.as_slice(), &[0, 3, 65, 68]);
    }

    #[test]
    fn test_has_excessive_bounded_repeat_ast_and_compile_rejection() {
        for pat in [
            r"(?=a{257})b",
            r"(?=a{1,257})b",
            r"(?=a{257,})b",
            r"(?=a{1,500})b",
            r"(?=a{300,})b",
            r"(?:a{257})(?=b)",
        ] {
            let tree = fancy_regex::Expr::parse_tree(pat).expect("pattern should parse");
            assert!(
                has_excessive_bounded_repeat(&tree.expr),
                "Expected has_excessive_bounded_repeat == true for '{pat}'"
            );
            let res = CompiledMatcher::new(pat, true, true);
            match res {
                Err(FilterError::InvalidRegex(msg)) => {
                    assert!(
                        msg.contains("Excessive bounded repetition"),
                        "Unexpected error message for '{pat}': {msg}"
                    );
                }
                _ => panic!("Expected InvalidRegex for '{pat}'"),
            }
        }

        for pat in [r"(?=a{256})b", r"(?=a{1,256})b", r"(?=a{2,})b"] {
            let tree = fancy_regex::Expr::parse_tree(pat).expect("pattern should parse");
            assert!(
                !has_excessive_bounded_repeat(&tree.expr),
                "Expected has_excessive_bounded_repeat == false for '{pat}'"
            );
            assert!(
                CompiledMatcher::new(pat, true, true).is_ok(),
                "Expected '{pat}' to compile cleanly"
            );
        }
    }

    #[test]
    fn test_fixed_outer_variable_inner_combinatorial_guard() {
        for pat in [r"(?=(?:a{0,3}){5}b)", r"(?=(?:a{1,2}){7}b)"] {
            let tree = fancy_regex::Expr::parse_tree(pat).expect("pattern should parse");
            assert!(
                has_nested_repetition(&tree.expr, false),
                "Expected has_nested_repetition == true for '{pat}'"
            );
            assert!(
                matches!(
                    CompiledMatcher::new(pat, true, true),
                    Err(FilterError::InvalidRegex(_))
                ),
                "Expected compile rejection for '{pat}'"
            );
        }

        let ipv4_lookahead = CompiledMatcher::new(r"(?=(?:\d{1,3}\.){3}\d{1,3})", true, true)
            .expect("IPv4 lookahead should compile");
        assert!(ipv4_lookahead.matches(b"10.0.0.1"));
        assert!(!ipv4_lookahead.matches(b"10.0.1"));

        let small_var_inner = CompiledMatcher::new(r"(?=(?:a{1,2}){3}b)", true, true)
            .expect("small variable inner should compile");
        assert!(small_var_inner.matches(b"aaab"));
        assert!(!small_var_inner.matches(b"ab"));
    }

    #[test]
    fn test_fancy_regex_required_literals_case_insensitive_ascii_and_cap() {
        let matcher = CompiledMatcher::new(r"(?=.*ERROR)fatal", false, true)
            .expect("case-insensitive lookahead should compile");
        match &matcher {
            CompiledMatcher::FancyRegex {
                required_literals, ..
            } => {
                assert!(
                    required_literals.iter().any(|lit| matches!(
                        lit,
                        RequiredLiteral::AsciiInsensitive(bytes) if bytes == b"error"
                    )),
                    "Expected AsciiInsensitive(b\"error\") pre-filter"
                );
                assert!(
                    required_literals.iter().any(|lit| matches!(
                        lit,
                        RequiredLiteral::AsciiInsensitive(bytes) if bytes == b"fatal"
                    )),
                    "Expected AsciiInsensitive(b\"fatal\") pre-filter"
                );
            }
            _ => panic!("Expected FancyRegex variant"),
        }

        assert!(matcher.matches(b"Fatal: unexpected Error"));
        assert!(!matcher.matches(b"Fatal: unexpected warning"));
        let ranges = matcher.find_match_ranges("Fatal: unexpected Error", 10);
        assert_eq!(ranges, vec![0..5]);
        assert!(matcher
            .find_match_ranges("Fatal: unexpected warning", 10)
            .is_empty());

        // > 4 distinct literals + duplicate -> deduplicated and capped at 4
        let capped = CompiledMatcher::new(
            r"(?=.*alpha)(?=.*beta)(?=.*gamma)(?=.*delta)(?=.*alpha)epsilon",
            false,
            true,
        )
        .expect("should compile");
        match &capped {
            CompiledMatcher::FancyRegex {
                required_literals, ..
            } => {
                assert!(
                    required_literals.len() <= 4,
                    "Expected at most 4 required_literals, got {}",
                    required_literals.len()
                );
            }
            _ => panic!("Expected FancyRegex variant"),
        }
        assert!(capped.matches(b"EPSILON ALPHA BETA GAMMA DELTA"));
        assert!(!capped.matches(b"ALPHA BETA GAMMA DELTA"));

        // Non-ASCII case-insensitive literal must not cause false negative
        let non_ascii = CompiledMatcher::new(r"(?=.*café)bar", false, true)
            .expect("non-ASCII case-insensitive lookahead should compile");
        assert!(non_ascii.matches("BAR CAFÉ".as_bytes()));
    }

    #[test]
    fn test_p1_4_regex_length_cap_optional_redos_and_ambiguous_alternation() {
        // 1. Pattern length cap (> MAX_REGEX_PATTERN_BYTES rejected, == MAX_REGEX_PATTERN_BYTES allowed)
        let over_cap = "a".repeat(MAX_REGEX_PATTERN_BYTES + 1);
        assert!(matches!(
            CompiledMatcher::new(&over_cap, true, true),
            Err(FilterError::InvalidRegex(_))
        ));
        let at_cap = "a".repeat(MAX_REGEX_PATTERN_BYTES);
        let at_cap_matcher =
            CompiledMatcher::new(&at_cap, true, true).expect("at-cap regex should compile");
        assert!(at_cap_matcher.matches(at_cap.as_bytes()));

        // 2. Optional `?` ({0,1}) inside repeats and ambiguous alternations inside repeats rejected
        for bad_pat in [
            r"(?=(?:a?){256}b)",
            r"(?=(?:a?)+b)",
            r"(?=(?:a?)*b)",
            r"(?=(?:a|aa){30})b",
            r"(?=(a|aa){30})b",
            r"(?=(a|aa)+$)b",
            r"(?i)(a|b|ab)*(?=c)",
        ] {
            assert!(
                matches!(
                    CompiledMatcher::new(bad_pat, true, true),
                    Err(FilterError::InvalidRegex(_))
                ),
                "Pattern '{bad_pat}' must be rejected at compile time"
            );
        }

        // 3. Disjoint literals, IPv4, Date, and Domain patterns remain accepted
        for ok_pat in [
            r"(a|b)*",
            r"(foo|bar)+",
            r"(?=(a|b)*)c",
            r"(?=(foo|bar)+)baz",
            r"(?=(?:\d{1,3}\.){3}\d{1,3})",
            r"\d{4}-\d{2}-\d{2}",
            r"(?:[a-zA-Z0-9-]+\.)+[a-zA-Z]{2,}",
        ] {
            assert!(
                CompiledMatcher::new(ok_pat, true, true).is_ok(),
                "Safe pattern '{ok_pat}' must compile cleanly"
            );
        }
    }

    #[test]
    fn test_p1_4_fancy_regex_find_match_ranges_bounded_bytes_and_matches() {
        let matcher = CompiledMatcher::new(r"X(?=Y)", true, true).expect("compile lookahead");
        assert!(matches!(matcher, CompiledMatcher::FancyRegex { .. }));

        // Match count bounded by MAX_FANCY_FIND_MATCHES (128) even when max_matches is larger
        let many_hits = "XY".repeat(MAX_FANCY_FIND_MATCHES + 50);
        let capped_ranges = matcher.find_match_ranges(&many_hits, 500);
        assert_eq!(capped_ranges.len(), MAX_FANCY_FIND_MATCHES);
        assert_eq!(capped_ranges.first(), Some(&(0..1)));
        assert_eq!(
            capped_ranges.last(),
            Some(&((2 * (MAX_FANCY_FIND_MATCHES - 1))..(2 * (MAX_FANCY_FIND_MATCHES - 1) + 1)))
        );

        // Byte prefix bounded by MAX_FANCY_FIND_BYTES (65_536) with multi-byte UTF-8 boundary safety.
        // Keep gaps < FANCY_REGEX_BACKTRACK_LIMIT chars so unanchored scanning reaches the 64 KiB cap.
        let chunk = format!("{}XY", "é".repeat(1023)); // 2048 bytes per chunk
        assert_eq!(chunk.len(), 2048);

        let within_cap = chunk.repeat(32); // 32 * 2048 == 65_536 == MAX_FANCY_FIND_BYTES
        assert_eq!(within_cap.len(), MAX_FANCY_FIND_BYTES);
        let hits_within = matcher.find_match_ranges(&within_cap, 100);
        assert_eq!(hits_within.len(), 32);
        assert_eq!(
            hits_within.last(),
            Some(&((MAX_FANCY_FIND_BYTES - 2)..(MAX_FANCY_FIND_BYTES - 1)))
        );

        // 31 chunks (63_488 bytes) + 'a' (1 byte) + 1024 * 'é' (2048 bytes) = 65_537 bytes,
        // so MAX_FANCY_FIND_BYTES (65_536) lands mid-UTF-8 char and the 32nd "XY" is past the cap.
        let past_cap = format!("{}a{}XY", chunk.repeat(31), "é".repeat(1024));
        assert!(past_cap.len() > MAX_FANCY_FIND_BYTES);
        assert!(!past_cap.is_char_boundary(MAX_FANCY_FIND_BYTES));
        let hits_past = matcher.find_match_ranges(&past_cap, 100);
        assert_eq!(hits_past.len(), 31);
    }

    #[test]
    fn test_p1_4_literal_unicode_insensitive_simd_and_utf8_boundaries() {
        let unicode_matcher = CompiledMatcher::LiteralUnicodeInsensitive {
            needle_lower: "café".to_string(),
            finder: memchr::memmem::Finder::new("café".as_bytes()).into_owned(),
        };

        // Non-matching fast path on long multi-byte line
        let non_matching = "αβγδ ".repeat(500);
        assert!(!unicode_matcher.matches(non_matching.as_bytes()));
        assert!(unicode_matcher
            .find_match_ranges(&non_matching, 10)
            .is_empty());

        // Matching multi-byte Unicode case-insensitively with exact UTF-8 char-boundary byte offsets
        let line = "🔥 CAFÉ and café and Café end";
        assert!(unicode_matcher.matches(line.as_bytes()));
        let ranges = unicode_matcher.find_match_ranges(line, 10);
        assert_eq!(ranges.len(), 3);
        let slices: Vec<&str> = ranges
            .iter()
            .map(|r| {
                assert!(line.is_char_boundary(r.start));
                assert!(line.is_char_boundary(r.end));
                &line[r.clone()]
            })
            .collect();
        assert_eq!(slices, vec!["CAFÉ", "café", "Café"]);

        // max_matches cap honored
        assert_eq!(unicode_matcher.find_match_ranges(line, 2).len(), 2);

        // Empty needle guard
        let empty_unicode = CompiledMatcher::LiteralUnicodeInsensitive {
            needle_lower: String::new(),
            finder: memchr::memmem::Finder::new(b"").into_owned(),
        };
        assert!(empty_unicode.matches(b"anything"));
        assert!(empty_unicode.find_match_ranges("anything", 10).is_empty());
    }
}
