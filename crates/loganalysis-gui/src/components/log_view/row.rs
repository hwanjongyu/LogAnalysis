use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::{parse_column_line_auto, ActiveLogSource, CompiledMatcher, FilterResult};

use super::line_detail::safe_render_row_line_text;
use crate::selection::SelectionModel;
use crate::theme::Theme;
use crate::workspace::LogAnalysisWorkspace;

/// Per-frame resolved state shared across all visible rows in a single `uniform_list` pass.
pub(super) struct LogRowRenderContext<'a> {
    pub ws: Option<&'a LogAnalysisWorkspace>,
    pub filter_res: Option<&'a FilterResult>,
    pub source: Option<&'a ActiveLogSource>,
    pub sel_model: Option<&'a SelectionModel>,
    pub search_matcher: Option<Arc<CompiledMatcher>>,
    pub theme: Theme,
    pub row_theme: Theme,
    pub highlight_style: HighlightStyle,
    pub font_size: Pixels,
    pub row_height: Pixels,
    pub is_primary: bool,
    pub is_dark_theme: bool,
    pub is_col_view: bool,
    pub full_line_display: bool,
    pub source_is_truncated: bool,
    pub weak_handle: WeakEntity<LogAnalysisWorkspace>,
}

/// Computes match highlight byte ranges (capped at 32 per line) for `text`.
pub fn compute_highlight_ranges(
    text: &str,
    search_matcher: &Option<Arc<CompiledMatcher>>,
) -> Vec<std::ops::Range<usize>> {
    match search_matcher {
        Some(matcher) => matcher.find_match_ranges(text, 32),
        None => Vec::new(),
    }
}

/// Helper to render text with search match highlighting with zero unnecessary string allocations
pub fn render_highlighted_text(
    text_content: SharedString,
    search_matcher: &Option<Arc<CompiledMatcher>>,
    highlight_style: HighlightStyle,
) -> AnyElement {
    let ranges = compute_highlight_ranges(text_content.as_ref(), search_matcher);
    if !ranges.is_empty() {
        let highlights = ranges.into_iter().map(|r| (r, highlight_style));
        StyledText::new(text_content)
            .with_highlights(highlights)
            .into_any_element()
    } else {
        text_content.into_any_element()
    }
}

fn render_unstructured_line_content(
    text: SharedString,
    search_matcher: &Option<Arc<CompiledMatcher>>,
    highlight_style: HighlightStyle,
    border_color: Rgba,
    stack_indent_px: f32,
    normal_px: f32,
    clip_overflow: bool,
) -> Div {
    let trimmed = text.as_ref().trim_start();
    let is_stack_trace = trimmed.starts_with("at ")
        || trimmed.starts_with("Caused by:")
        || trimmed.starts_with("...");
    div()
        .flex_1()
        .when(is_stack_trace, |s| {
            s.pl(px(stack_indent_px))
                .border_l_2()
                .border_color(border_color)
        })
        .when(!is_stack_trace, |s| s.px(px(normal_px)))
        .whitespace_nowrap()
        .when(clip_overflow, |s| s.overflow_hidden())
        .child(render_highlighted_text(
            text,
            search_matcher,
            highlight_style,
        ))
}

/// Column Header Bar for Structured Column Grid View
pub(super) fn render_column_header(
    theme: Theme,
    scroll_x: f32,
    is_merged: bool,
) -> impl IntoElement {
    div()
        .h_full()
        .min_w_full()
        .when(scroll_x < 0.0, |s| s.ml(px(scroll_x)))
        .flex()
        .flex_row()
        .items_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.text_muted)
        // Line Gutter Header (64px)
        .child(
            div()
                .w(px(64.0))
                .h_full()
                .flex_shrink_0()
                .px(px(4.0))
                .border_r_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .justify_end()
                .child("Line"),
        )
        // Merged Source Header (76px, only in Merged Logs mode)
        .when(is_merged, |s| {
            s.child(
                div()
                    .w(px(76.0))
                    .h_full()
                    .flex_shrink_0()
                    .px(px(4.0))
                    .border_r_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .child("Source"),
            )
        })
        // Time Header (135px)
        .child(
            div()
                .w(px(135.0))
                .h_full()
                .flex_shrink_0()
                .px(px(6.0))
                .border_r_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .child("Time"),
        )
        // Level Header (36px)
        .child(
            div()
                .w(px(36.0))
                .h_full()
                .flex_shrink_0()
                .border_r_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .child("Lvl"),
        )
        // PID/TID Header (85px)
        .child(
            div()
                .w(px(85.0))
                .h_full()
                .flex_shrink_0()
                .px(px(6.0))
                .border_r_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .child("PID / TID"),
        )
        // Tag Header (130px)
        .child(
            div()
                .w(px(130.0))
                .h_full()
                .flex_shrink_0()
                .px(px(6.0))
                .border_r_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .child("Tag"),
        )
        // Message Header (flex-1)
        .child(
            div()
                .flex_1()
                .h_full()
                .px(px(8.0))
                .flex()
                .items_center()
                .child("Message"),
        )
}

/// Renders a single virtualized log row using pre-resolved per-frame context.
pub(super) fn render_log_row(ctx: &LogRowRenderContext<'_>, idx: usize) -> Stateful<Div> {
    let theme = ctx.theme;
    let row_theme = ctx.row_theme;
    let is_primary = ctx.is_primary;
    let is_dark_theme = ctx.is_dark_theme;
    let full_line_display = ctx.full_line_display;
    let font_size = ctx.font_size;
    let row_height = ctx.row_height;
    let highlight_style = ctx.highlight_style;

    let (real_idx, text): (Option<usize>, SharedString) =
        if let (Some(res), Some(src)) = (ctx.filter_res, ctx.source) {
            if let Some(r_idx) =
                crate::selection::resolve_selected_source_idx(&res.visible_indices, Some(idx))
            {
                let t: SharedString =
                    safe_render_row_line_text(Some(src), r_idx, ctx.source_is_truncated);
                (Some(r_idx), t)
            } else {
                (None, SharedString::default())
            }
        } else {
            (None, SharedString::default())
        };

    let is_bookmarked = if is_primary {
        real_idx
            .and_then(|r| ctx.ws.map(|w| w.bookmarks.is_bookmarked(r)))
            .unwrap_or(false)
    } else {
        false
    };

    let (bg_color, style_opt) = if let Some(res) = ctx.filter_res {
        if let Some(style) = res.visible_styles.get(idx) {
            (
                style.bg_hex.map(rgb).unwrap_or(row_theme.bg_dark),
                Some(*style),
            )
        } else {
            (row_theme.bg_dark, None)
        }
    } else {
        (row_theme.bg_dark, None)
    };

    let is_selected = ctx.sel_model.is_some_and(|s| s.is_row_selected(idx));
    let is_lead = ctx.sel_model.is_some_and(|s| s.selected_row == Some(idx));
    let has_custom_bg = style_opt.is_some_and(|s| s.bg_hex.is_some());
    let final_bg = if is_selected {
        row_theme.selection_bg
    } else {
        bg_color
    };
    let final_fg = match style_opt {
        Some(style) => crate::theme::resolve_selected_row_fg(
            is_selected,
            style.is_matched,
            style.fg_hex,
            row_theme,
        ),
        None => crate::theme::resolve_selected_row_fg(is_selected, false, None, row_theme),
    };
    let entity_handle = ctx.weak_handle.clone();
    let row_id = if is_primary {
        "log-row"
    } else {
        "secondary-log-row"
    };

    let gutter_el = div()
        .w(px(64.0))
        .h_full()
        .flex_shrink_0()
        .bg(if is_selected || is_bookmarked {
            theme.accent_muted
        } else {
            theme.bg_gutter
        })
        .border_l_2()
        .border_r_1()
        .border_color(if is_lead {
            theme.accent
        } else if is_selected {
            theme.border_highlight
        } else if is_bookmarked {
            rgb(0x3b82f6)
        } else {
            theme.border_subtle
        })
        .text_color(if is_selected || is_bookmarked {
            theme.accent_muted_fg
        } else {
            theme.text_gutter
        })
        .font_weight(if is_selected || is_bookmarked {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        })
        .flex()
        .items_center()
        .justify_between()
        .px(px(6.0))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(
            div()
                .text_size(px(10.0))
                .child(if is_bookmarked { "🔖" } else { "" }),
        )
        .child(
            div()
                .font_family("monospace")
                .text_size(px(11.0))
                .child(real_idx.map(|r| format!("{}", r + 1)).unwrap_or_default()),
        );

    let mut row_el = div()
        .id(ElementId::NamedInteger(row_id.into(), idx as u64))
        .h(row_height)
        .min_h(row_height)
        .max_h(row_height)
        .when(!full_line_display, |s| s.w_full().overflow_hidden())
        .when(full_line_display, |s| s.min_w_full())
        .bg(final_bg)
        .hover(move |s| {
            if !is_selected && !has_custom_bg {
                s.bg(theme.row_hover)
            } else {
                s
            }
        })
        .text_color(final_fg)
        .font_family("monospace")
        .text_size(font_size)
        .line_height(row_height)
        .flex()
        .items_center()
        .flex_shrink_0()
        .cursor_pointer()
        .on_click(move |event: &ClickEvent, _window, cx| {
            if let Some(real_idx) = real_idx {
                let mods = event.modifiers();
                let _ = entity_handle.update(cx, |this, cx| {
                    this.handle_log_row_click(is_primary, idx, real_idx, mods, cx);
                    if event.standard_click()
                        && event.click_count() == 2
                        && !mods.shift
                        && !mods.secondary()
                    {
                        this.open_line_detail(cx);
                    }
                });
            }
        })
        .child(gutter_el);

    if let Some((s_id, s_name)) =
        real_idx.and_then(|r| ctx.source.and_then(|s| s.get_line_source_info(r)))
    {
        let badge_colors = [
            (rgb(0x1e3a8a), rgb(0x93c5fd)),
            (rgb(0x581c87), rgb(0xd8b4fe)),
            (rgb(0x064e3b), rgb(0x6ee7b7)),
            (rgb(0x7c2d12), rgb(0xfdba74)),
        ];
        let (badge_bg, badge_fg) = badge_colors[(s_id as usize) % badge_colors.len()];
        row_el = row_el.child(
            div()
                .w(px(76.0))
                .h_full()
                .flex_shrink_0()
                .px(px(4.0))
                .border_r_1()
                .border_color(row_theme.border_subtle)
                .flex()
                .items_center()
                .overflow_hidden()
                .child(
                    div()
                        .max_w_full()
                        .px(px(4.0))
                        .py(px(1.0))
                        .rounded_xs()
                        .bg(badge_bg)
                        .text_color(badge_fg)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(SharedString::new(s_name)),
                ),
        );
    }

    if ctx.is_col_view {
        let parsed = parse_column_line_auto(text.as_ref());
        if parsed.time.is_some() || parsed.level_char.is_some() {
            let time_str = parsed.time.unwrap_or("-");
            let (lvl_bg, lvl_fg) =
                crate::theme::severity_badge_colors(parsed.level_char, is_dark_theme);
            let level_char_str: SharedString = match parsed.level_char {
                Some('E') | Some('e') => "E".into(),
                Some('W') | Some('w') => "W".into(),
                Some('I') | Some('i') => "I".into(),
                Some('D') | Some('d') => "D".into(),
                Some('V') | Some('v') => "V".into(),
                Some('F') | Some('f') => "F".into(),
                Some(c) => SharedString::new(c.to_string()),
                None => "-".into(),
            };
            let pid_tid_str: SharedString = match (parsed.pid, parsed.tid) {
                (Some(p), Some(t)) => format!("{}/{}", p, t).into(),
                (Some(p), None) => format!("{}/-", p).into(),
                (None, Some(t)) => format!("-/{}", t).into(),
                (None, None) => "-/-".into(),
            };
            let tag_str = parsed.tag.unwrap_or("-");
            let tag_color = crate::theme::hash_tag_color(tag_str, is_dark_theme);
            let msg_text = parsed.message;

            row_el = row_el
                .child(
                    div()
                        .w(px(135.0))
                        .h_full()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .border_r_1()
                        .border_color(row_theme.border_subtle)
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_size(px(11.0))
                        .text_color(row_theme.text_muted)
                        .child(SharedString::new(time_str)),
                )
                .child(
                    div()
                        .w(px(36.0))
                        .h_full()
                        .flex_shrink_0()
                        .border_r_1()
                        .border_color(row_theme.border_subtle)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(22.0))
                                .h(px(17.0))
                                .rounded_xs()
                                .bg(lvl_bg)
                                .text_color(lvl_fg)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(level_char_str),
                        ),
                )
                .child(
                    div()
                        .w(px(85.0))
                        .h_full()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .border_r_1()
                        .border_color(row_theme.border_subtle)
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_size(px(11.0))
                        .font_family("monospace")
                        .text_color(row_theme.text_muted)
                        .child(pid_tid_str),
                )
                .child(
                    div()
                        .w(px(130.0))
                        .h_full()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .border_r_1()
                        .border_color(row_theme.border_subtle)
                        .flex()
                        .items_center()
                        .text_size(font_size)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tag_color)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(SharedString::new(tag_str)),
                )
                .child(
                    div()
                        .flex_1()
                        .px(px(8.0))
                        .whitespace_nowrap()
                        .when(!full_line_display, |s| s.overflow_hidden())
                        .child(render_highlighted_text(
                            SharedString::new(msg_text),
                            &ctx.search_matcher,
                            highlight_style,
                        )),
                );
        } else {
            row_el = row_el.child(render_unstructured_line_content(
                text.clone(),
                &ctx.search_matcher,
                highlight_style,
                row_theme.border_subtle,
                24.0,
                12.0,
                !full_line_display,
            ));
        }
    } else {
        row_el = row_el.child(render_unstructured_line_content(
            text.clone(),
            &ctx.search_matcher,
            highlight_style,
            row_theme.border_subtle,
            22.0,
            10.0,
            false,
        ));
    }

    row_el
}
