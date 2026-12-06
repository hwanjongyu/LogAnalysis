use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::{ActiveLogSource, LogSource};

use super::render_highlighted_text;
use crate::components::tooltip::render_tooltip;
use crate::workspace::LogAnalysisWorkspace;

/// Maximum byte length rendered inside the Line Detail inspector body to avoid layout stalls on multi-MB lines.
pub const LINE_DETAIL_RENDER_MAX_BYTES: usize = 65_536;

/// Maximum raw line byte length scanned for embedded JSON payloads in Line Detail.
pub const LINE_DETAIL_JSON_PARSE_MAX_BYTES: usize = 262_144;

/// Suffix appended when a log line is truncated for display inside the Line Detail inspector.
pub const LINE_DETAIL_TRUNCATION_SUFFIX: &str =
    "…\n[Truncated for display — 📋 Copy copies full line]";

/// Maximum UTF-8 byte length rendered inline per row in `UniformList` to prevent text-shaping stalls.
pub const LOG_ROW_INLINE_MAX_BYTES: usize = 4_096;

/// Suffix appended to truncated inline `UniformList` rows directing users to Line Detail.
pub const LOG_ROW_INLINE_TRUNCATED_SUFFIX: &str = " … (double-click for full Line Detail)";

/// Placeholder text shown for viewport rows when the underlying mmap-backed source has been truncated on disk.
pub const TRUNCATED_SOURCE_ROW_PLACEHOLDER: &str =
    "⚠ Source file was truncated on disk — reopen/reload to read safely";

/// Formatted payload produced by [`format_line_detail_text`] for the Line Detail inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineDetailFormatted {
    pub display_text: SharedString,
    pub char_count: usize,
    pub has_json: bool,
    pub is_truncated_for_render: bool,
}

/// Truncates an inline `UniformList` row string to at most [`LOG_ROW_INLINE_MAX_BYTES`] bytes
/// on a valid UTF-8 character boundary, appending [`LOG_ROW_INLINE_TRUNCATED_SUFFIX`].
/// Returns `text` without allocation when `text.len() <= LOG_ROW_INLINE_MAX_BYTES`.
pub fn truncate_inline_row_text(text: SharedString) -> SharedString {
    let s = text.as_ref();
    if s.len() <= LOG_ROW_INLINE_MAX_BYTES {
        return text;
    }
    let budget = LOG_ROW_INLINE_MAX_BYTES.saturating_sub(LOG_ROW_INLINE_TRUNCATED_SUFFIX.len());
    let cut = s.floor_char_boundary(budget);
    let mut out = String::with_capacity(cut + LOG_ROW_INLINE_TRUNCATED_SUFFIX.len());
    out.push_str(&s[..cut]);
    out.push_str(LOG_ROW_INLINE_TRUNCATED_SUFFIX);
    SharedString::from(out)
}

/// Safely resolves a single viewport row's text without dereferencing an mmap-backed
/// source that has been truncated on disk. Callers MUST compute `source_is_truncated`
/// once per frame outside per-row iteration loops to avoid per-line `fstat` overhead.
pub(crate) fn safe_render_row_line_text(
    source: Option<&ActiveLogSource>,
    source_idx: usize,
    source_is_truncated: bool,
) -> SharedString {
    if source_is_truncated {
        return SharedString::from(TRUNCATED_SOURCE_ROW_PLACEHOLDER);
    }
    source
        .and_then(|src| src.get_line_arc(source_idx))
        .map(SharedString::new)
        .map(truncate_inline_row_text)
        .unwrap_or_default()
}

/// Returns `true` for non-trivial JSON payloads (`Object` with >= 1 key, or `Array` that
/// contains nested objects/arrays or >= 2 elements), avoiding false positives on `[1234]` / `[]` / `{}`.
pub fn is_meaningful_json_value(val: &serde_json::Value) -> bool {
    match val {
        serde_json::Value::Object(map) => !map.is_empty(),
        serde_json::Value::Array(arr) => {
            !arr.is_empty() && (arr.len() >= 2 || arr.iter().any(|v| v.is_object() || v.is_array()))
        }
        _ => false,
    }
}

/// Formats a raw log line for the Line Detail inspector:
/// - Strips trailing `\r`/`\n` (e.g. from `StreamLogBuffer::get_line_arc`)
/// - Skips JSON scanning when input exceeds `LINE_DETAIL_JSON_PARSE_MAX_BYTES` (`256 KiB`)
/// - Scans up to 32 `{` / `[` candidates using `serde_json::Deserializer::from_str(...).into_iter::<Value>()`
///   so trailing log suffixes (e.g. `" (12ms)"`) are preserved cleanly
/// - Safely caps `display_text.len() <= max_render_bytes` on a valid UTF-8 char boundary
pub fn format_line_detail_text(
    raw: &str,
    pretty_json: bool,
    max_render_bytes: usize,
) -> LineDetailFormatted {
    let clean_raw = raw.trim_end_matches(['\r', '\n']);
    let char_count = clean_raw.chars().count();

    let mut found_json: Option<(usize, usize, serde_json::Value)> = None;
    if clean_raw.len() <= LINE_DETAIL_JSON_PARSE_MAX_BYTES {
        for (idx, _) in clean_raw.match_indices(['{', '[']).take(32) {
            let mut stream = serde_json::Deserializer::from_str(&clean_raw[idx..])
                .into_iter::<serde_json::Value>();
            if let Some(Ok(val)) = stream.next() {
                if is_meaningful_json_value(&val) {
                    let consumed = stream.byte_offset();
                    found_json = Some((idx, consumed, val));
                    break;
                }
            }
        }
    }

    let has_json = found_json.is_some();
    let formatted = if pretty_json {
        if let Some((idx, consumed, val)) = found_json {
            if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                let prefix = clean_raw[..idx].trim_end();
                let suffix = clean_raw[idx + consumed..].trim();
                let mut out = String::with_capacity(prefix.len() + pretty.len() + suffix.len() + 4);
                if !prefix.is_empty() {
                    out.push_str(prefix);
                    out.push('\n');
                }
                out.push_str(&pretty);
                if !suffix.is_empty() {
                    out.push('\n');
                    out.push_str(suffix);
                }
                out
            } else {
                clean_raw.to_string()
            }
        } else {
            clean_raw.to_string()
        }
    } else {
        clean_raw.to_string()
    };

    let (display_text, is_truncated_for_render) = if formatted.len() > max_render_bytes {
        if max_render_bytes >= LINE_DETAIL_TRUNCATION_SUFFIX.len() {
            let budget = max_render_bytes - LINE_DETAIL_TRUNCATION_SUFFIX.len();
            let cut = formatted.floor_char_boundary(budget);
            let mut truncated = String::with_capacity(cut + LINE_DETAIL_TRUNCATION_SUFFIX.len());
            truncated.push_str(&formatted[..cut]);
            truncated.push_str(LINE_DETAIL_TRUNCATION_SUFFIX);
            (truncated, true)
        } else {
            let cut = formatted.floor_char_boundary(max_render_bytes);
            (formatted[..cut].to_string(), true)
        }
    } else {
        (formatted, false)
    };

    LineDetailFormatted {
        display_text: SharedString::from(display_text),
        char_count,
        has_json,
        is_truncated_for_render,
    }
}

/// Renders the horizontal resize splitter above the collapsible Line Detail panel.
pub(super) fn render_line_detail_splitter(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let is_resizing = workspace.is_resizing_line_detail;

    div()
        .id("line-detail-splitter")
        .w_full()
        .h(px(4.0))
        .flex_shrink_0()
        .cursor_row_resize()
        .bg(if is_resizing {
            theme.accent
        } else {
            theme.border
        })
        .hover(move |s| s.bg(theme.accent))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                if event.click_count == 2 {
                    this.reset_line_detail_height(cx);
                } else {
                    this.start_resizing_line_detail(event.position, cx);
                }
            }),
        )
}

/// Renders the collapsible bottom Line Detail inspector with word-wrapped monospace text and JSON pretty-printing.
pub(super) fn render_line_detail_panel(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let active_opt = workspace.resolve_active_selected_line();
    let selected_count = active_opt.as_ref().map_or(0, |active| {
        if active.is_secondary_pane {
            workspace.secondary_selection.selected_count()
        } else {
            workspace.selection.selected_count()
        }
    });

    let formatted_opt = active_opt.as_ref().map(|active| {
        if let Some((cached_key, cached_val)) = &workspace.cached_line_detail {
            if cached_key.is_secondary == active.is_secondary_pane
                && cached_key.abs_source_idx == active.abs_source_idx
                && cached_key.pretty_json == workspace.is_line_detail_json_pretty
                && cached_key.line_len == active.line_text.len()
            {
                return cached_val.clone();
            }
        }
        format_line_detail_text(
            active.line_text.as_ref(),
            workspace.is_line_detail_json_pretty,
            LINE_DETAIL_RENDER_MAX_BYTES,
        )
    });

    let highlight_fg = if workspace.is_dark_theme {
        rgb(0xffffff)
    } else {
        rgb(0x000000)
    };
    let highlight_style = HighlightStyle {
        background_color: Some(theme.highlight_search.into()),
        color: Some(highlight_fg.into()),
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };

    let has_json = formatted_opt.as_ref().is_some_and(|f| f.has_json);
    let is_json_pretty = workspace.is_line_detail_json_pretty;

    let header_el = div()
        .id("line-detail-header")
        .w_full()
        .h(px(28.0))
        .flex_shrink_0()
        .bg(theme.bg_header)
        .border_b_1()
        .border_color(theme.border_subtle)
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        // Left metadata badges
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child("📄 Line Detail"),
                )
                .when_some(active_opt.as_ref(), |s, active| {
                    let char_count = formatted_opt.as_ref().map_or(0, |f| f.char_count);
                    let is_truncated = formatted_opt
                        .as_ref()
                        .is_some_and(|f| f.is_truncated_for_render);
                    let line_badge = format!("Line {}", active.source_idx + 1);
                    let chars_badge = format!("{char_count} chars");

                    s.when(workspace.split_view.is_split_view, |s| {
                        s.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded_xs()
                                .bg(theme.bg_badge)
                                .text_size(px(9.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_muted)
                                .child(if active.is_secondary_pane {
                                    "PANE B"
                                } else {
                                    "PANE A"
                                }),
                        )
                    })
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded_xs()
                            .bg(theme.accent_muted)
                            .font_family("monospace")
                            .text_size(px(10.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.accent_muted_fg)
                            .child(line_badge),
                    )
                    .child(
                        div()
                            .font_family("monospace")
                            .text_size(px(10.0))
                            .text_color(theme.text_muted)
                            .child(chars_badge),
                    )
                    .when(is_truncated, |s| {
                        s.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded_xs()
                                .bg(theme.bg_badge)
                                .text_size(px(9.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.warning_text)
                                .child("truncated"),
                        )
                    })
                    .when_some(active.source_badge.as_ref(), |s, (s_id, s_name)| {
                        let badge_colors = [
                            (rgb(0x1e3a8a), rgb(0x93c5fd)),
                            (rgb(0x581c87), rgb(0xd8b4fe)),
                            (rgb(0x064e3b), rgb(0x6ee7b7)),
                            (rgb(0x7c2d12), rgb(0xfdba74)),
                        ];
                        let (badge_bg, badge_fg) =
                            badge_colors[(*s_id as usize) % badge_colors.len()];
                        s.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded_xs()
                                .bg(badge_bg)
                                .text_color(badge_fg)
                                .text_size(px(9.5))
                                .font_weight(FontWeight::BOLD)
                                .child(s_name.clone()),
                        )
                    })
                    .when(active.source_badge.is_none(), |s| {
                        s.when_some(active.parsed_time.as_ref(), |s, time_str| {
                            s.child(
                                div()
                                    .font_family("monospace")
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child(time_str.clone()),
                            )
                        })
                    })
                }),
        )
        // Right action buttons
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .when(has_json, |s| {
                    s.child(
                        div()
                            .id("btn-line-detail-json")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_sm()
                            .cursor_pointer()
                            .font_family("monospace")
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(is_json_pretty, |b| {
                                b.bg(theme.accent_muted).text_color(theme.accent_muted_fg)
                            })
                            .when(!is_json_pretty, |b| {
                                b.bg(theme.bg_card).text_color(theme.text_muted)
                            })
                            .hover(move |b| b.bg(theme.btn_hover))
                            .tooltip(render_tooltip("Toggle JSON pretty-printing", None, theme))
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_line_detail_json_pretty(cx);
                            }))
                            .child("{ } JSON"),
                    )
                })
                .when(active_opt.is_some(), |s| {
                    s.child(
                        div()
                            .id("btn-line-detail-copy")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(theme.bg_card)
                            .hover(move |b| b.bg(theme.btn_hover))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .tooltip(render_tooltip(
                                "Copy full raw line to clipboard",
                                (selected_count <= 1).then_some("Ctrl+C"),
                                theme,
                            ))
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.copy_active_single_line(cx);
                            }))
                            .child("📋 Copy"),
                    )
                })
                .child(
                    div()
                        .id("btn-line-detail-close")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(move |b| b.bg(theme.btn_hover).text_color(theme.error_red))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_muted)
                        .tooltip(render_tooltip(
                            "Close Line Detail inspector",
                            Some("Esc"),
                            theme,
                        ))
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.close_line_detail(cx);
                        }))
                        .child("✕"),
                ),
        );

    let body_el = if let Some(formatted) = formatted_opt {
        div()
            .id("line-detail-scroll-body")
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&workspace.line_detail_scroll_handle)
            .bg(theme.bg_viewport)
            .p(px(10.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .font_family("monospace")
                    .text_size(workspace.font_size)
                    .line_height(px(f32::from(workspace.font_size) * 1.45))
                    .text_color(theme.text_primary)
                    .child(render_highlighted_text(
                        formatted.display_text.clone(),
                        &workspace.search_ctrl.cached_matcher,
                        highlight_style,
                    )),
            )
            .into_any_element()
    } else {
        div()
            .id("line-detail-scroll-body")
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.bg_viewport)
            .p(px(10.0))
            .text_size(px(11.5))
            .text_color(theme.text_muted)
            .child("Select any log line to inspect its full wrapped contents")
            .into_any_element()
    };

    div()
        .id("line-detail-panel")
        .w_full()
        .h(px(workspace.line_detail_height))
        .max_h(relative(0.55))
        .flex_shrink_0()
        .bg(theme.bg_panel)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header_el)
        .child(body_el)
}

#[cfg(test)]
mod tests {
    use super::{
        format_line_detail_text, is_meaningful_json_value, safe_render_row_line_text,
        truncate_inline_row_text, LINE_DETAIL_JSON_PARSE_MAX_BYTES, LINE_DETAIL_TRUNCATION_SUFFIX,
        LOG_ROW_INLINE_MAX_BYTES, LOG_ROW_INLINE_TRUNCATED_SUFFIX,
        TRUNCATED_SOURCE_ROW_PLACEHOLDER,
    };
    use gpui::SharedString;
    use loganalysis_core::{ActiveLogSource, FileLogBuffer, LogSource};
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_truncate_inline_row_text_bounds_and_utf8_safety() {
        let short = SharedString::from("11-06 18:00:00.000 I Tag: short line");
        assert_eq!(truncate_inline_row_text(short.clone()), short);

        let exact = SharedString::from("A".repeat(LOG_ROW_INLINE_MAX_BYTES));
        let exact_out = truncate_inline_row_text(exact.clone());
        assert_eq!(exact_out.len(), LOG_ROW_INLINE_MAX_BYTES);
        assert_eq!(exact_out, exact);

        let ascii_over = SharedString::from("B".repeat(LOG_ROW_INLINE_MAX_BYTES + 500));
        let ascii_out = truncate_inline_row_text(ascii_over);
        assert!(ascii_out.len() <= LOG_ROW_INLINE_MAX_BYTES);
        assert!(ascii_out.ends_with(LOG_ROW_INLINE_TRUNCATED_SUFFIX));

        for pad in 0..4 {
            let hangul = format!("{}{}", "x".repeat(pad), "가".repeat(2_000));
            assert!(hangul.len() > LOG_ROW_INLINE_MAX_BYTES);
            let out = truncate_inline_row_text(SharedString::from(hangul));
            assert!(out.len() <= LOG_ROW_INLINE_MAX_BYTES);
            assert!(out.ends_with(LOG_ROW_INLINE_TRUNCATED_SUFFIX));
            assert!(std::str::from_utf8(out.as_bytes()).is_ok());
        }

        for pad in 0..4 {
            let emojis = format!("{}{}", "y".repeat(pad), "🚀".repeat(1_500));
            assert!(emojis.len() > LOG_ROW_INLINE_MAX_BYTES);
            let out = truncate_inline_row_text(SharedString::from(emojis));
            assert!(out.len() <= LOG_ROW_INLINE_MAX_BYTES);
            assert!(out.ends_with(LOG_ROW_INLINE_TRUNCATED_SUFFIX));
            assert!(std::str::from_utf8(out.as_bytes()).is_ok());
        }
    }

    #[test]
    fn test_format_line_detail_text_and_json_detection() {
        let plain = format_line_detail_text("11-06 18:00:00.000 I Tag: hello\r\n", true, 4096);
        assert_eq!(
            plain.display_text.as_ref(),
            "11-06 18:00:00.000 I Tag: hello"
        );
        assert_eq!(
            plain.char_count,
            "11-06 18:00:00.000 I Tag: hello".chars().count()
        );
        assert!(!plain.has_json);
        assert!(!plain.is_truncated_for_render);

        assert!(!is_meaningful_json_value(&serde_json::json!({})));
        assert!(!is_meaningful_json_value(&serde_json::json!([])));
        assert!(!is_meaningful_json_value(&serde_json::json!([1234])));
        assert!(is_meaningful_json_value(&serde_json::json!([1, 2])));
        assert!(is_meaningful_json_value(&serde_json::json!([{"k": 1}])));
        assert!(is_meaningful_json_value(&serde_json::json!({"k": 1})));

        for fp in [
            "Process killed [1234]",
            "Pending queue: []",
            "Empty payload {}",
        ] {
            let res = format_line_detail_text(fp, true, 4096);
            assert!(!res.has_json, "Must reject false positive JSON in '{fp}'");
            assert_eq!(res.display_text.as_ref(), fp);
            assert_eq!(res.char_count, fp.chars().count());
        }

        let pure_obj = format_line_detail_text("{\"b\":2,\"a\":1}\n", true, 4096);
        assert!(pure_obj.has_json);
        assert!(pure_obj.display_text.contains('\n'));
        assert!(pure_obj.display_text.contains("\"a\": 1"));

        let pure_raw = format_line_detail_text("{\"b\":2,\"a\":1}\n", false, 4096);
        assert!(pure_raw.has_json);
        assert_eq!(pure_raw.display_text.as_ref(), "{\"b\":2,\"a\":1}");

        let pure_arr = format_line_detail_text("[{\"id\":1},{\"id\":2}]\r\n", true, 4096);
        assert!(pure_arr.has_json);
        assert!(pure_arr.display_text.starts_with("[\n"));
        assert!(pure_arr.display_text.contains("\"id\": 1"));
        assert!(pure_arr.display_text.contains("\"id\": 2"));

        let pure_arr_raw = format_line_detail_text("[10,20,30]\n", false, 4096);
        assert!(pure_arr_raw.has_json);
        assert_eq!(pure_arr_raw.display_text.as_ref(), "[10,20,30]");

        let complex = "11-06 18:00:00.123 100 100 I Net: [1] [2] [3] [4] [5] [6] [7] [8] [9] payload={\"status\":200,\"ok\":true} (12ms)\n";
        let complex_pretty = format_line_detail_text(complex, true, 4096);
        assert!(complex_pretty.has_json);
        assert!(complex_pretty.display_text.starts_with(
            "11-06 18:00:00.123 100 100 I Net: [1] [2] [3] [4] [5] [6] [7] [8] [9] payload=\n{"
        ));
        assert!(complex_pretty.display_text.ends_with("\n(12ms)"));

        let prefix = "{\"k\":\"";
        let suffix = "\"}";
        let exact_limit_payload = format!(
            "{prefix}{}{suffix}",
            "x".repeat(LINE_DETAIL_JSON_PARSE_MAX_BYTES - prefix.len() - suffix.len())
        );
        assert_eq!(exact_limit_payload.len(), LINE_DETAIL_JSON_PARSE_MAX_BYTES);
        let at_limit = format_line_detail_text(&exact_limit_payload, true, 4096);
        assert!(at_limit.has_json);
        assert!(at_limit.is_truncated_for_render);

        let huge_json = format!(
            "{{\"k\":\"{}\"}}",
            "x".repeat(LINE_DETAIL_JSON_PARSE_MAX_BYTES)
        );
        assert!(huge_json.len() > LINE_DETAIL_JSON_PARSE_MAX_BYTES);
        let skipped = format_line_detail_text(&huge_json, true, 4096);
        assert!(!skipped.has_json);
        assert!(skipped.is_truncated_for_render);
        assert!(skipped.display_text.len() <= 4096);
        assert!(skipped
            .display_text
            .ends_with(LINE_DETAIL_TRUNCATION_SUFFIX));

        let token = "A".repeat(600);
        let token_res = format_line_detail_text(&token, true, 256);
        assert!(token_res.is_truncated_for_render);
        assert!(token_res.display_text.len() <= 256);
        assert!(token_res
            .display_text
            .ends_with(LINE_DETAIL_TRUNCATION_SUFFIX));

        let korean = "가나다라마바사아자차카타파하".repeat(20);
        for max_bytes in [
            0,
            1,
            2,
            5,
            LINE_DETAIL_TRUNCATION_SUFFIX.len(),
            LINE_DETAIL_TRUNCATION_SUFFIX.len() + 1,
            LINE_DETAIL_TRUNCATION_SUFFIX.len() + 2,
            LINE_DETAIL_TRUNCATION_SUFFIX.len() + 4,
            128,
        ] {
            let res = format_line_detail_text(&korean, true, max_bytes);
            assert!(res.is_truncated_for_render);
            assert!(
                res.display_text.len() <= max_bytes,
                "display_text len {} exceeded max_bytes {}",
                res.display_text.len(),
                max_bytes
            );
        }
    }

    #[test]
    fn test_safe_render_row_line_text_mmap_truncation_guard() {
        let mut tmp = NamedTempFile::new().expect("create multi-page temp log");
        let mut expected_bytes = 0usize;
        for i in 0..500 {
            let line = format!(
                "11-06 18:00:{:02}.{:03} 1000 1000 I RenderTag: multi-page payload line {i:04}\n",
                (i / 100) % 60,
                i % 1000
            );
            expected_bytes += line.len();
            tmp.write_all(line.as_bytes()).expect("write logcat line");
        }
        tmp.flush().expect("flush temp log");
        assert!(
            expected_bytes > 16 * 1024,
            "test fixture must span multiple OS pages (>16 KiB), got {expected_bytes} bytes"
        );

        let buf = FileLogBuffer::open_mmap(tmp.path()).expect("open_mmap");
        let src = ActiveLogSource::File(buf);
        assert!(!src.is_truncated_on_disk());
        assert_eq!(src.line_count(), 500);

        let row0 = safe_render_row_line_text(Some(&src), 0, false);
        assert!(row0.as_ref().contains("multi-page payload line 0000"));
        let row400 = safe_render_row_line_text(Some(&src), 400, false);
        assert!(row400.as_ref().contains("multi-page payload line 0400"));

        assert_eq!(
            safe_render_row_line_text(None, 0, false),
            SharedString::default()
        );
        assert_eq!(
            safe_render_row_line_text(None, 0, true),
            SharedString::from(TRUNCATED_SOURCE_ROW_PLACEHOLDER)
        );

        // On Unix, external truncation succeeds while mmap is active.
        // (Windows blocks shrinking a file with an open mapped view via ERROR_USER_MAPPED_FILE.)
        #[cfg(unix)]
        {
            tmp.as_file().set_len(0).expect("truncate temp log");
            tmp.as_file().sync_all().expect("sync truncated log");
            assert!(src.is_truncated_on_disk());

            assert_eq!(
                safe_render_row_line_text(Some(&src), 0, true),
                SharedString::from(TRUNCATED_SOURCE_ROW_PLACEHOLDER)
            );
            assert_eq!(
                safe_render_row_line_text(Some(&src), 400, true),
                SharedString::from(TRUNCATED_SOURCE_ROW_PLACEHOLDER)
            );
        }
    }
}
