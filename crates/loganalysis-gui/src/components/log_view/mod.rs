pub mod line_detail;
pub mod onboarding;
pub mod scroll_math;

use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::{parse_column_line_auto, LineSeverity};

use crate::components::find_bar::render_find_bar;
use crate::components::tooltip::render_tooltip;
use crate::workspace::LogAnalysisWorkspace;

pub(crate) use line_detail::safe_render_row_line_text;
pub use line_detail::{
    format_line_detail_text, is_meaningful_json_value, truncate_inline_row_text,
    LineDetailFormatted, LINE_DETAIL_JSON_PARSE_MAX_BYTES, LINE_DETAIL_RENDER_MAX_BYTES,
    LINE_DETAIL_TRUNCATION_SUFFIX, LOG_ROW_INLINE_MAX_BYTES, LOG_ROW_INLINE_TRUNCATED_SUFFIX,
    TRUNCATED_SOURCE_ROW_PLACEHOLDER,
};
use line_detail::{render_line_detail_panel, render_line_detail_splitter};
use onboarding::{render_onboarding_empty_state, render_secondary_empty_state};
pub(crate) use scroll_math::read_clamped_vertical_scroll_y;
pub use scroll_math::{
    aligned_list_and_scrollbar_height, aligned_list_and_scrollbar_height_with_hscroll,
    calculate_jump_to_live_bottom_offset, clamp_horizontal_scroll_x,
    compute_horizontal_scrollbar_metrics, compute_recent_list_height_px,
    compute_recent_scroll_offset_from_mouse_y, compute_recent_scrollbar_thumb,
    compute_shift_horizontal_scroll, compute_trimmed_scroll_y, format_compact_recent_path,
    format_jump_to_live_label, h_scroll_snapshots_differ, is_scroll_at_bottom,
    read_h_scroll_render_snapshot, resolve_recent_scroll_wheel, resolve_wheel_auto_scroll,
    resolve_widest_visible_row_idx, scroll_x_from_mouse_x, should_consume_recent_scroll_wheel,
    should_evaluate_wheel_auto_scroll, should_render_jump_to_live_pill, visible_recent_files_slice,
    HScrollRenderSnapshot, HorizontalScrollbarMetrics, AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS,
    COLUMN_HEADER_HEIGHT_PX, H_SCROLLBAR_MIN_THUMB_WIDTH_PX, H_SCROLLBAR_OVERFLOW_EPSILON_PX,
    H_SCROLLBAR_TRACK_HEIGHT_PX, LOG_ROW_HEIGHT_MULTIPLIER, RECENT_PATH_MAX_CHARS,
    RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX, RECENT_WORKSPACES_COLLAPSED_COUNT,
    RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX, RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS,
    RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX, RECENT_WORKSPACE_ROW_ESTIMATE_PX,
    RECENT_WORKSPACE_ROW_GAP_PX, RECENT_WORKSPACE_ROW_HEIGHT_PX, SCROLLBAR_TRACK_WIDTH_PX,
};

/// Computes the rendered log row height in logical pixels for a given `font_size`.
#[inline]
pub fn log_row_height_px(font_size: f32) -> f32 {
    font_size * LOG_ROW_HEIGHT_MULTIPLIER
}

pub fn render_log_viewport(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;

    let main_content = if !workspace.split_view.is_split_view {
        render_pane_content(workspace, true, false, cx).into_any_element()
    } else {
        let is_vertical = workspace.split_view.is_split_vertical;
        let mut split_container = div()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .flex()
            .overflow_hidden();

        if is_vertical {
            split_container = split_container
                .flex_row()
                .child(render_pane_container(workspace, true, cx))
                .child(render_vertical_splitter(workspace, cx))
                .child(render_pane_container(workspace, false, cx));
        } else {
            split_container = split_container
                .flex_col()
                .child(render_pane_container(workspace, true, cx))
                .child(render_horizontal_splitter(workspace, cx))
                .child(render_pane_container(workspace, false, cx));
        }

        split_container.into_any_element()
    };

    let main_content_wrapper = div()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .relative()
        .flex()
        .flex_col()
        .overflow_hidden()
        // Single primary viewport or Dual-Pane Split Container
        .child(main_content)
        // Modern Floating Find Widget (over log content without reflow)
        .children(render_find_bar(workspace, cx))
        // Contextual Floating Selection Mini-Bar
        .children(render_selection_action_bar(workspace, cx))
        // Floating Jump-to-Live Pill (when ADB stream is pinned)
        .children(render_jump_to_live_pill(workspace, cx));

    div()
        .flex_1()
        .min_h(px(0.0))
        .relative()
        .flex()
        .flex_col()
        .bg(theme.bg_dark)
        .overflow_hidden()
        // Forensic Facets Bar
        .children(crate::components::facets_bar::render_facets_bar(
            workspace, cx,
        ))
        // Main log viewport + floating bars wrapper
        .child(main_content_wrapper)
        // Collapsible Line Detail Inspector
        .when(workspace.is_line_detail_open, |s| {
            s.child(render_line_detail_splitter(workspace, cx))
                .child(render_line_detail_panel(workspace, cx))
        })
}

/// Height offset of the 25px split-pane header plus its 1px bottom border.
const SPLIT_PANE_HEADER_OFFSET_PX: f32 = 26.0;

/// Calculates the dynamic vertical position of the floating selection action bar
/// to prevent collision with the Find widget (top: 8px) and Forensic Facets bar (h: 28px).
pub fn calculate_selection_bar_top(is_search_visible: bool, is_facets_visible: bool) -> Pixels {
    if is_search_visible {
        px(52.0)
    } else if is_facets_visible {
        px(38.0)
    } else {
        px(10.0)
    }
}

/// Calculates the vertical position of the floating selection action bar accounting for
/// the split-pane header when Split View is active.
pub fn calculate_selection_bar_top_with_split(
    is_search_visible: bool,
    is_facets_visible: bool,
    is_split_view: bool,
) -> Pixels {
    let base: f32 = calculate_selection_bar_top(is_search_visible, is_facets_visible).into();
    if is_split_view {
        px(base + SPLIT_PANE_HEADER_OFFSET_PX)
    } else {
        px(base)
    }
}

/// Renders the floating `#floating-jump-to-live` pill when a live ADB stream is active,
/// unpaused, and pinned away from the latest lines (`!auto_scroll`).
pub fn render_jump_to_live_pill(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !should_render_jump_to_live_pill(
        workspace.adb.is_streaming,
        workspace.adb.is_paused,
        workspace.adb.auto_scroll,
    ) {
        return None;
    }

    let theme = workspace.theme;
    let has_h_scrollbar =
        read_h_scroll_render_snapshot(&workspace.scroll_handle, workspace.full_line_display)
            .has_h_scrollbar;

    Some(
        div()
            .id("floating-jump-to-live")
            .occlude()
            .absolute()
            .bottom(calculate_jump_to_live_bottom_offset(has_h_scrollbar))
            .right(px(SCROLLBAR_TRACK_WIDTH_PX + 12.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded_full()
            .shadow_lg()
            .cursor_pointer()
            .bg(theme.accent_hover)
            .hover(move |s| s.bg(theme.accent))
            .border_1()
            .border_color(theme.border_highlight)
            .text_color(rgb(0xffffff))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .tooltip(render_tooltip(
                "Resume following latest ADB logs",
                Some("Ctrl+End"),
                theme,
            ))
            .on_click(cx.listener(|this, _, _window, cx| {
                this.jump_to_latest_log(cx);
            }))
            .child(format_jump_to_live_label(workspace.adb.unseen_live_lines)),
    )
}

/// Formats the floating selection action bar badge label for single or multi-line selections.
pub fn format_selection_badge_label(
    is_split_view: bool,
    is_secondary_pane: bool,
    source_idx: usize,
    selected_count: usize,
) -> String {
    let prefix = if is_split_view && is_secondary_pane {
        "Pane B • "
    } else {
        ""
    };
    if selected_count <= 1 {
        format!("{prefix}Line {}", source_idx + 1)
    } else {
        format!("{prefix}{selected_count} lines")
    }
}

/// Formats the floating selection action bar Copy button label.
pub fn format_copy_button_label(selected_count: usize) -> String {
    if selected_count <= 1 {
        "📋 Copy".to_string()
    } else {
        format!("📋 Copy ({selected_count})")
    }
}

/// Formats the floating selection action bar Copy button tooltip text.
pub fn format_copy_button_tooltip(selected_count: usize) -> String {
    if selected_count <= 1 {
        "Copy selected log line to clipboard".to_string()
    } else {
        format!("Copy {selected_count} selected log lines to clipboard")
    }
}

/// Renders the contextual floating selection mini-bar when a log row is selected
pub fn render_selection_action_bar(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    let active_sel = workspace.resolve_active_selected_line()?;
    let theme = workspace.theme;

    let top_pos = calculate_selection_bar_top_with_split(
        workspace.search_ctrl.is_visible,
        false,
        workspace.split_view.is_split_view,
    );

    let selected_count = if active_sel.is_secondary_pane {
        workspace.secondary_selection.selected_count()
    } else {
        workspace.selection.selected_count()
    }
    .max(1);

    let line_label = format_selection_badge_label(
        workspace.split_view.is_split_view,
        active_sel.is_secondary_pane,
        active_sel.source_idx,
        selected_count,
    );
    let detail_tooltip = if selected_count > 1 {
        "Toggle wrapped Line Detail inspector (active line)"
    } else {
        "Toggle wrapped Line Detail inspector"
    };
    let filter_tooltip = if selected_count > 1 {
        "Create instant filter rule from active selected line"
    } else {
        "Create instant filter rule from current selection"
    };

    Some(
        div()
            .id("floating-selection-action-bar")
            .occlude()
            .absolute()
            .top(top_pos)
            .right(px(16.0))
            .bg(theme.bg_card)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .px(px(6.0))
            .py(px(3.0))
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            // Selected Line Badge
            .child(
                div()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded_xs()
                    .bg(theme.accent_muted)
                    .text_size(px(10.0))
                    .font_weight(FontWeight::BOLD)
                    .font_family("monospace")
                    .text_color(theme.accent_muted_fg)
                    .child(line_label),
            )
            // Vertical Divider
            .child(div().w(px(1.0)).h(px(14.0)).bg(theme.border_subtle))
            // Button: [📄 Detail]
            .child(
                div()
                    .id("btn-selection-detail")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px(px(7.0))
                    .py(px(2.5))
                    .rounded_sm()
                    .when(workspace.is_line_detail_open, |s| {
                        s.bg(theme.accent_muted).text_color(theme.accent_muted_fg)
                    })
                    .when(!workspace.is_line_detail_open, |s| {
                        s.text_color(theme.text_primary)
                    })
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .tooltip(render_tooltip(detail_tooltip, Some("Ctrl+Shift+D"), theme))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.toggle_line_detail(cx);
                    }))
                    .child("📄 Detail"),
            )
            // Button: [📋 Copy]
            .child(
                div()
                    .id("btn-selection-copy")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px(px(7.0))
                    .py(px(2.5))
                    .rounded_sm()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_primary)
                    .tooltip(render_tooltip(
                        format_copy_button_tooltip(selected_count),
                        Some("Ctrl+C"),
                        theme,
                    ))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.copy_selection(cx);
                    }))
                    .child(format_copy_button_label(selected_count)),
            )
            // Button: [+🔍 Filter Sel]
            .child(
                div()
                    .id("btn-selection-quick-filter")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px(px(7.0))
                    .py(px(2.5))
                    .rounded_sm()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.accent)
                    .tooltip(render_tooltip(filter_tooltip, None, theme))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.add_quick_filter_from_selection(false, cx);
                    }))
                    .child("+🔍 Filter Sel"),
            )
            // Vertical Divider
            .child(div().w(px(1.0)).h(px(14.0)).bg(theme.border_subtle))
            // Button: [✕ Clear]
            .child(
                div()
                    .id("btn-selection-clear")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px(px(6.0))
                    .py(px(2.5))
                    .rounded_sm()
                    .hover(move |s| s.bg(theme.btn_hover).text_color(theme.error_red))
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_muted)
                    .tooltip(render_tooltip("Clear selection", Some("Esc"), theme))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.clear_selection(cx);
                    }))
                    .child("✕ Clear"),
            ),
    )
}

/// Renders a pane container with top header bar and virtualized log viewport
fn render_pane_container(
    workspace: &LogAnalysisWorkspace,
    is_primary: bool,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let title = if is_primary {
        let name = workspace
            .active_file_name
            .as_ref()
            .map(|s| s.as_ref())
            .unwrap_or(if workspace.adb.is_streaming {
                "ADB Stream"
            } else {
                "Active Log"
            });
        format!("Pane A: {}", name)
    } else {
        let name = workspace
            .split_view
            .secondary_file_name
            .as_ref()
            .map(|s| s.as_ref())
            .unwrap_or("Secondary Log");
        format!("Pane B: {}", name)
    };

    let line_count = if is_primary {
        workspace
            .filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0)
    } else {
        workspace
            .split_view
            .secondary_filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0)
    };

    let is_active_pane = if !workspace.split_view.is_split_view {
        true
    } else if is_primary {
        !workspace.split_view.active_pane_is_secondary
    } else {
        workspace.split_view.active_pane_is_secondary
    };

    let (badge_bg, badge_fg) = if is_active_pane {
        (theme.accent_muted, theme.accent_muted_fg)
    } else {
        (theme.bg_badge, theme.text_muted)
    };

    let header_border_color = if workspace.split_view.is_split_view && is_active_pane {
        theme.accent
    } else {
        theme.border_subtle
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(!is_primary, |s| {
            s.on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.open_secondary_file(path, cx);
                }
            }))
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                if this.split_view.is_split_view {
                    let new_sec = !is_primary;
                    if this.split_view.active_pane_is_secondary != new_sec {
                        this.split_view.active_pane_is_secondary = new_sec;
                        this.reset_line_detail_scroll_if_line_changed();
                        cx.notify();
                    }
                }
            }),
        )
        // Sub-pane Header
        .child(
            div()
                .h(px(25.0))
                .w_full()
                .flex_shrink_0()
                .bg(theme.bg_header)
                .border_b_1()
                .border_color(header_border_color)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded_sm()
                                .bg(badge_bg)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(badge_fg)
                                .child(if is_primary { "PANE A" } else { "PANE B" }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_family("monospace")
                                .text_color(theme.text_muted)
                                .child(format!("{line_count} lines")),
                        )
                        .child(if !is_primary {
                            div()
                                .id("btn-secondary-pick-file")
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded_sm()
                                .bg(theme.bg_card)
                                .hover(move |s| s.bg(theme.btn_hover))
                                .text_size(px(10.0))
                                .text_color(theme.accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.prompt_open_secondary_file(Some(window), cx);
                                }))
                                .child("📂 Open...")
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                ),
        )
        .child(render_pane_content(workspace, is_primary, true, cx))
}

/// Renders the vertical splitter divider bar
fn render_vertical_splitter(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let is_synced = workspace.split_view.is_scroll_synced;

    div()
        .id("split-divider-v")
        .w(px(32.0))
        .h_full()
        .flex_shrink_0()
        .bg(theme.bg_panel)
        .border_l_1()
        .border_r_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .py(px(8.0))
        .child(
            div()
                .id("btn-split-orient-v")
                .p(px(4.0))
                .rounded_md()
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .hover(move |s| s.bg(theme.btn_hover).text_color(theme.text_primary))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.toggle_split_orientation(cx);
                }))
                .child("⊟"),
        )
        .child(
            div()
                .id("btn-split-sync-v")
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .p(px(4.0))
                .rounded_md()
                .cursor_pointer()
                .bg(if is_synced {
                    theme.accent_muted
                } else {
                    theme.bg_badge
                })
                .text_color(if is_synced {
                    theme.accent_muted_fg
                } else {
                    theme.text_muted
                })
                .border_1()
                .border_color(if is_synced {
                    theme.accent
                } else {
                    theme.border_subtle
                })
                .hover(move |s| s.opacity(0.85))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.toggle_synced_scroll(cx);
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .child(if is_synced { "🔗" } else { "⛓️" }),
                )
                .child(
                    div()
                        .text_size(px(8.5))
                        .font_weight(FontWeight::BOLD)
                        .child(if is_synced { "SYNC" } else { "OFF" }),
                ),
        )
        .child(
            div()
                .id("btn-split-close-v")
                .p(px(4.0))
                .rounded_md()
                .cursor_pointer()
                .text_size(px(11.0))
                .text_color(theme.text_muted)
                .hover(move |s| s.bg(theme.btn_hover).text_color(theme.error_red))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.toggle_split_view(cx);
                }))
                .child("✕"),
        )
}

/// Renders the horizontal splitter divider bar
fn render_horizontal_splitter(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let is_synced = workspace.split_view.is_scroll_synced;

    div()
        .id("split-divider-h")
        .h(px(26.0))
        .w_full()
        .flex_shrink_0()
        .bg(theme.bg_panel)
        .border_t_1()
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(8.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child("Split View (Stacked)"),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("btn-split-sync-h")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded_md()
                        .cursor_pointer()
                        .bg(if is_synced {
                            theme.accent_muted
                        } else {
                            theme.bg_badge
                        })
                        .text_color(if is_synced {
                            theme.accent_muted_fg
                        } else {
                            theme.text_muted
                        })
                        .border_1()
                        .border_color(if is_synced {
                            theme.accent
                        } else {
                            theme.border_subtle
                        })
                        .hover(move |s| s.opacity(0.85))
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.toggle_synced_scroll(cx);
                        }))
                        .child(if is_synced {
                            "🔗 Synced"
                        } else {
                            "⛓️ Unlinked"
                        }),
                )
                .child(
                    div()
                        .id("btn-split-orient-h")
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded_md()
                        .cursor_pointer()
                        .bg(theme.bg_badge)
                        .text_color(theme.text_muted)
                        .hover(move |s| s.bg(theme.btn_hover).text_color(theme.text_primary))
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.toggle_split_orientation(cx);
                        }))
                        .child("↕ Side-by-Side"),
                ),
        )
        .child(
            div()
                .id("btn-split-close-h")
                .px(px(6.0))
                .py(px(2.0))
                .rounded_md()
                .cursor_pointer()
                .text_size(px(11.0))
                .text_color(theme.text_muted)
                .hover(move |s| s.bg(theme.btn_hover).text_color(theme.error_red))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.toggle_split_view(cx);
                }))
                .child("✕ Close"),
        )
}

/// Renders either the uniform list or the appropriate empty state for a pane
fn render_pane_content(
    workspace: &LogAnalysisWorkspace,
    is_primary: bool,
    _in_split_mode: bool,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let _theme = workspace.theme;
    let has_source = if is_primary {
        workspace.log_source.is_some()
    } else {
        workspace.split_view.secondary_log_source.is_some()
    };

    if !has_source {
        if is_primary {
            render_onboarding_empty_state(workspace, cx).into_any_element()
        } else {
            render_secondary_empty_state(workspace, cx).into_any_element()
        }
    } else {
        render_log_list(workspace, is_primary, cx).into_any_element()
    }
}

/// Computes match highlight byte ranges (capped at 32 per line) for `text`.
pub fn compute_highlight_ranges(
    text: &str,
    search_matcher: &Option<std::sync::Arc<loganalysis_core::CompiledMatcher>>,
) -> Vec<std::ops::Range<usize>> {
    match search_matcher {
        Some(matcher) => matcher.find_match_ranges(text, 32),
        None => Vec::new(),
    }
}

/// Helper to render text with search match highlighting with zero unnecessary string allocations
pub fn render_highlighted_text(
    text_content: SharedString,
    search_matcher: &Option<std::sync::Arc<loganalysis_core::CompiledMatcher>>,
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
    search_matcher: &Option<std::sync::Arc<loganalysis_core::CompiledMatcher>>,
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

fn push_heatmap_tick(
    ticks: &mut Vec<Div>,
    start: usize,
    count: usize,
    run_sev: LineSeverity,
    bucket_step: f32,
) {
    let (color, opacity) = match run_sev {
        LineSeverity::Error => (rgb(0xef4444), 0.95),
        LineSeverity::Warning => (rgb(0xf59e0b), 0.90),
        LineSeverity::RuleMatch => (rgb(0x3b82f6), 0.75),
        LineSeverity::Normal => (rgb(0x000000), 0.0),
    };
    let top_pos = (start as f32) * bucket_step;
    let tick_h = ((count as f32) * bucket_step).max(2.5);
    ticks.push(
        div()
            .absolute()
            .left(px(1.5))
            .right(px(1.5))
            .top(px(top_pos))
            .h(px(tick_h))
            .rounded_xs()
            .bg(color)
            .opacity(opacity),
    );
}

fn build_heatmap_ticks(
    heatmap: Option<&loganalysis_core::HeatmapData>,
    track_height: f32,
) -> Vec<Div> {
    let Some(heatmap) = heatmap else {
        return Vec::new();
    };
    let total_buckets = heatmap.buckets.len() as f32;
    if track_height <= 0.0 || total_buckets <= 0.0 {
        return Vec::new();
    }

    let bucket_step = track_height / total_buckets;
    let mut ticks = Vec::new();
    let mut current_run: Option<(usize, usize, LineSeverity)> = None;

    for (idx, bucket) in heatmap.buckets.iter().enumerate() {
        let severity = bucket
            .dominant_severity()
            .filter(|&s| s != LineSeverity::Normal);
        match (current_run, severity) {
            (Some((start, count, run_sev)), Some(sev)) if run_sev == sev => {
                current_run = Some((start, count + 1, run_sev));
            }
            (Some((start, count, run_sev)), other) => {
                push_heatmap_tick(&mut ticks, start, count, run_sev, bucket_step);
                current_run = other.map(|sev| (idx, 1, sev));
            }
            (None, Some(sev)) => {
                current_run = Some((idx, 1, sev));
            }
            (None, None) => {}
        }
    }

    if let Some((start, count, run_sev)) = current_run {
        push_heatmap_tick(&mut ticks, start, count, run_sev, bucket_step);
    }

    ticks
}

/// Column Header Bar for Structured Column Grid View
fn render_column_header(
    theme: crate::theme::Theme,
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

/// Renders the virtualized uniform list for either pane
fn render_log_list(
    workspace: &LogAnalysisWorkspace,
    is_primary: bool,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let is_column_view = workspace.is_column_view;
    let font_size = workspace.font_size;
    let row_height = px(log_row_height_px(font_size.into()));
    let weak_self = cx.weak_entity();

    let row_count = if is_primary {
        workspace
            .filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0)
    } else {
        workspace
            .split_view
            .secondary_filter_result
            .as_ref()
            .map(|r| r.visible_indices.len())
            .unwrap_or(0)
    };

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

    let is_dark_theme = workspace.is_dark_theme;
    let full_line_display_fallback = workspace.full_line_display;
    let weak_handle = weak_self.clone();
    let list_id = if is_primary {
        "log-view"
    } else {
        "secondary-log-view"
    };

    let mut list = uniform_list(list_id, row_count, move |range, _window, cx| {
        let ws_opt = weak_handle.upgrade();
        let ws = ws_opt.as_ref().map(|entity| entity.read(cx));

        let filter_res = if is_primary {
            ws.and_then(|w| w.filter_result.as_deref())
        } else {
            ws.and_then(|w| w.split_view.secondary_filter_result.as_deref())
        };

        let source = if is_primary {
            ws.and_then(|w| w.log_source.as_deref())
        } else {
            ws.and_then(|w| w.split_view.secondary_log_source.as_deref())
        };

        let is_latched_truncated = if is_primary {
            ws.is_some_and(|w| w.primary_source_truncated)
        } else {
            ws.is_some_and(|w| w.secondary_source_truncated)
        };
        let source_is_truncated =
            is_latched_truncated || source.is_some_and(|s| s.is_truncated_on_disk());

        let sel_model = if is_primary {
            ws.map(|w| &w.selection)
        } else {
            ws.map(|w| &w.secondary_selection)
        };

        let search_matcher = ws.and_then(|w| w.search_ctrl.cached_matcher.clone());
        let row_theme = ws.map(|w| w.theme).unwrap_or(theme);
        let is_col_view = ws.map(|w| w.is_column_view).unwrap_or(false);
        let full_line_display = ws
            .map(|w| w.full_line_display)
            .unwrap_or(full_line_display_fallback);

        range
            .map(|idx| {
                let (real_idx, text): (Option<usize>, SharedString) =
                    if let (Some(res), Some(src)) = (filter_res, source) {
                        if let Some(r_idx) = crate::selection::resolve_selected_source_idx(
                            &res.visible_indices,
                            Some(idx),
                        ) {
                            let t: SharedString =
                                safe_render_row_line_text(Some(src), r_idx, source_is_truncated);
                            (Some(r_idx), t)
                        } else {
                            (None, SharedString::default())
                        }
                    } else {
                        (None, SharedString::default())
                    };

                let is_bookmarked = if is_primary {
                    real_idx
                        .and_then(|r| ws.map(|w| w.bookmarks.is_bookmarked(r)))
                        .unwrap_or(false)
                } else {
                    false
                };

                let (bg_color, style_opt) = if let Some(res) = filter_res {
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

                let is_selected = sel_model.is_some_and(|s| s.is_row_selected(idx));
                let is_lead = sel_model.is_some_and(|s| s.selected_row == Some(idx));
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
                    None => {
                        crate::theme::resolve_selected_row_fg(is_selected, false, None, row_theme)
                    }
                };
                let entity_handle = weak_handle.clone();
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
                    real_idx.and_then(|r| source.and_then(|s| s.get_line_source_info(r)))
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

                if is_col_view {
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
                                        &search_matcher,
                                        highlight_style,
                                    )),
                            );
                    } else {
                        row_el = row_el.child(render_unstructured_line_content(
                            text.clone(),
                            &search_matcher,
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
                        &search_matcher,
                        highlight_style,
                        row_theme.border_subtle,
                        22.0,
                        10.0,
                        false,
                    ));
                }

                row_el
            })
            .collect::<Vec<_>>()
    });

    if workspace.full_line_display {
        let widest_filter = if is_primary {
            workspace.filter_result.as_deref()
        } else {
            workspace.split_view.secondary_filter_result.as_deref()
        };
        let widest_row_idx = resolve_widest_visible_row_idx(widest_filter);
        list = list
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(widest_row_idx);
    }

    list = list.on_scroll_wheel(
        cx.listener(move |this, event: &ScrollWheelEvent, window, cx| {
            let (handle, last_clamped_y_cell) = if is_primary {
                (&this.scroll_handle, &this.primary_last_clamped_scroll_y)
            } else {
                (
                    &this.secondary_scroll_handle,
                    &this.secondary_last_clamped_scroll_y,
                )
            };
            if !this.full_line_display || !event.modifiers.shift {
                let clamped_y = read_clamped_vertical_scroll_y(handle);
                last_clamped_y_cell.set(clamped_y);
                if should_evaluate_wheel_auto_scroll(
                    is_primary,
                    this.adb.is_streaming,
                    event.modifiers.shift,
                ) {
                    let delta_y = f32::from(event.delta.pixel_delta(window.line_height()).y);
                    let max_y = f32::from(handle.0.borrow().base_handle.max_offset().height);
                    let row_h = log_row_height_px(f32::from(this.font_size));
                    let next_auto = resolve_wheel_auto_scroll(
                        this.adb.auto_scroll,
                        delta_y,
                        clamped_y,
                        max_y,
                        row_h,
                    );
                    if next_auto != this.adb.auto_scroll {
                        this.adb.auto_scroll = next_auto;
                        if next_auto {
                            this.adb.clear_unseen_live_lines();
                        }
                        cx.notify();
                    }
                }
                return;
            }
            let pixel_delta = event.delta.pixel_delta(window.line_height());
            if pixel_delta.x.is_zero() && !pixel_delta.y.is_zero() {
                let state = handle.0.borrow();
                let max_offset = state.base_handle.max_offset();
                let max_x: f32 = max_offset.width.into();
                let max_y: f32 = max_offset.height.into();
                let cur = state.base_handle.offset();
                let (next_x, restored_y) = compute_shift_horizontal_scroll(
                    f32::from(cur.x),
                    f32::from(pixel_delta.y),
                    max_x,
                    last_clamped_y_cell.get(),
                    max_y,
                );
                state
                    .base_handle
                    .set_offset(point(px(next_x), px(restored_y)));
                drop(state);
                last_clamped_y_cell.set(restored_y);
                cx.stop_propagation();
                cx.notify();
            }
        }),
    );

    let scroll_handle = if is_primary {
        workspace.scroll_handle.clone()
    } else {
        workspace.secondary_scroll_handle.clone()
    };

    let list_el = list.track_scroll(scroll_handle.clone()).flex_1().h_full();

    let (thumb_top, thumb_height, track_height) = {
        let scroll_state = scroll_handle.0.borrow();
        let bounds = scroll_state.base_handle.bounds();
        let track_height: f32 = bounds.size.height.into();
        let scroll_y: f32 = (-scroll_state.base_handle.offset().y).into();
        drop(scroll_state);

        let font_size_f32: f32 = font_size.into();
        let row_height_f32 = log_row_height_px(font_size_f32);
        let total_content_height = (row_count as f32) * row_height_f32;

        if track_height > 0.0 && total_content_height > track_height {
            let visible_ratio = (track_height / total_content_height).clamp(0.03, 1.0);
            let h = (track_height * visible_ratio).max(24.0);
            let max_scroll = (total_content_height - track_height).max(1.0);
            let ratio = (scroll_y / max_scroll).clamp(0.0, 1.0);
            let top = ratio * (track_height - h);
            (top, h, track_height)
        } else {
            (0.0, track_height, track_height)
        }
    };

    let heatmap_ticks = if is_primary {
        build_heatmap_ticks(workspace.heatmap_data.as_deref(), track_height)
    } else {
        Vec::new()
    };

    let is_dragging = if is_primary {
        workspace.is_dragging_scrollbar
    } else {
        workspace.is_dragging_secondary_scrollbar
    };
    let scrollbar_thumb_color = if is_dragging {
        theme.accent
    } else if workspace.is_dark_theme {
        rgba(0xffffff38)
    } else {
        rgba(0x00000038)
    };

    let track_id = if is_primary {
        "log-scrollbar-track"
    } else {
        "secondary-scrollbar-track"
    };
    let thumb_id = if is_primary {
        "log-scrollbar-thumb"
    } else {
        "secondary-scrollbar-thumb"
    };

    let mut scrollbar_track = div()
        .id(track_id)
        .relative()
        .w(px(SCROLLBAR_TRACK_WIDTH_PX))
        .h_full()
        .bg(theme.bg_gutter)
        .border_l_1()
        .border_color(theme.border_subtle)
        .cursor_pointer();

    if is_primary {
        scrollbar_track = scrollbar_track.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.is_dragging_scrollbar = true;
                this.scroll_to_ratio_from_mouse_y(event.position.y, cx);
                cx.notify();
            }),
        );
    } else {
        scrollbar_track = scrollbar_track.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.is_dragging_secondary_scrollbar = true;
                this.scroll_secondary_to_ratio_from_mouse_y(event.position.y, cx);
                cx.notify();
            }),
        );
    }

    scrollbar_track = scrollbar_track.children(heatmap_ticks).child(
        div()
            .id(thumb_id)
            .absolute()
            .left(px(2.0))
            .right(px(2.0))
            .top(px(thumb_top))
            .h(px(thumb_height))
            .rounded_full()
            .bg(scrollbar_thumb_color)
            .hover(move |s| s.bg(theme.accent)),
    );

    let rendered_snapshot =
        read_h_scroll_render_snapshot(&scroll_handle, workspace.full_line_display);
    let scroll_handle_for_prepaint = scroll_handle.clone();
    let weak_for_prepaint = weak_self.clone();
    let full_line_for_prepaint = workspace.full_line_display;
    let last_clamped_y_cell = if is_primary {
        workspace.primary_last_clamped_scroll_y.clone()
    } else {
        workspace.secondary_last_clamped_scroll_y.clone()
    };

    let list_and_scrollbar = div()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_row()
        .overflow_hidden()
        .on_children_prepainted(move |_, window, _cx| {
            last_clamped_y_cell.set(read_clamped_vertical_scroll_y(&scroll_handle_for_prepaint));
            let latest =
                read_h_scroll_render_snapshot(&scroll_handle_for_prepaint, full_line_for_prepaint);
            if h_scroll_snapshots_differ(rendered_snapshot, latest) {
                let weak = weak_for_prepaint.clone();
                window.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                });
            }
        })
        .child(list_el)
        .child(scrollbar_track);

    let h_scrollbar_row = if rendered_snapshot.has_h_scrollbar {
        compute_horizontal_scrollbar_metrics(
            rendered_snapshot.viewport_width,
            rendered_snapshot.content_width,
            rendered_snapshot.clamped_scroll_x,
        )
        .map(|metrics| {
            let h_track_id = if is_primary {
                "log-h-scrollbar-track"
            } else {
                "secondary-h-scrollbar-track"
            };
            let h_thumb_id = if is_primary {
                "log-h-scrollbar-thumb"
            } else {
                "secondary-h-scrollbar-thumb"
            };
            let is_h_dragging = if is_primary {
                workspace.is_dragging_h_scrollbar
            } else {
                workspace.is_dragging_secondary_h_scrollbar
            };
            let h_thumb_color = if is_h_dragging {
                theme.accent
            } else if workspace.is_dark_theme {
                rgba(0xffffff38)
            } else {
                rgba(0x00000038)
            };
            let track_bounds_cell = if is_primary {
                workspace.h_scrollbar_track_bounds.clone()
            } else {
                workspace.secondary_h_scrollbar_track_bounds.clone()
            };
            let track_bounds_for_prepaint = track_bounds_cell.clone();
            let track_bounds_for_click = track_bounds_cell;
            let handle_for_click = scroll_handle.clone();
            let thumb_left = metrics.thumb_left;
            let thumb_width = metrics.thumb_width;

            div()
                .w_full()
                .h(px(H_SCROLLBAR_TRACK_HEIGHT_PX))
                .flex()
                .flex_row()
                .flex_shrink_0()
                .on_children_prepainted(move |children_bounds, _window, _cx| {
                    if let Some(&first_bounds) = children_bounds.first() {
                        track_bounds_for_prepaint.set(first_bounds);
                    }
                })
                .child(
                    div()
                        .id(h_track_id)
                        .flex_1()
                        .h_full()
                        .relative()
                        .bg(theme.bg_gutter)
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                                let captured = track_bounds_for_click.get();
                                let effective = if captured.size.width > px(0.0) {
                                    captured
                                } else {
                                    handle_for_click.0.borrow().base_handle.bounds()
                                };
                                let track_left: f32 = effective.origin.x.into();
                                let rel_x = f32::from(event.position.x) - track_left;
                                let grab_offset =
                                    if rel_x >= thumb_left && rel_x <= thumb_left + thumb_width {
                                        rel_x - thumb_left
                                    } else {
                                        thumb_width * 0.5
                                    };
                                this.h_scrollbar_drag_grab_offset = Some(grab_offset);
                                if is_primary {
                                    this.is_dragging_h_scrollbar = true;
                                } else {
                                    this.is_dragging_secondary_h_scrollbar = true;
                                }
                                this.scroll_h_to_mouse_x(is_primary, event.position.x, cx);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id(h_thumb_id)
                                .absolute()
                                .top(px(2.0))
                                .bottom(px(2.0))
                                .left(px(metrics.thumb_left))
                                .w(px(metrics.thumb_width))
                                .rounded_full()
                                .bg(h_thumb_color)
                                .hover(move |s| s.bg(theme.accent)),
                        ),
                )
                .child(
                    div()
                        .w(px(SCROLLBAR_TRACK_WIDTH_PX))
                        .h_full()
                        .flex_shrink_0()
                        .bg(theme.bg_gutter)
                        .border_t_1()
                        .border_l_1()
                        .border_color(theme.border_subtle),
                )
        })
    } else {
        None
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(is_column_view, |s| {
            let is_merged = if is_primary {
                matches!(
                    workspace.log_source.as_deref(),
                    Some(loganalysis_core::ActiveLogSource::Merged(_))
                )
            } else {
                matches!(
                    workspace.split_view.secondary_log_source.as_deref(),
                    Some(loganalysis_core::ActiveLogSource::Merged(_))
                )
            };
            s.child(
                div()
                    .w_full()
                    .h(px(COLUMN_HEADER_HEIGHT_PX))
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .bg(theme.bg_header)
                            .border_b_1()
                            .border_color(theme.border_subtle)
                            .overflow_hidden()
                            .child(render_column_header(
                                theme,
                                rendered_snapshot.clamped_scroll_x,
                                is_merged,
                            )),
                    )
                    .child(
                        div()
                            .w(px(SCROLLBAR_TRACK_WIDTH_PX))
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme.bg_header)
                            .border_b_1()
                            .border_l_1()
                            .border_color(theme.border_subtle),
                    ),
            )
        })
        .child(list_and_scrollbar)
        .children(h_scrollbar_row)
}

#[cfg(test)]
mod tests {
    use super::{
        build_heatmap_ticks, calculate_selection_bar_top_with_split, compute_highlight_ranges,
        log_row_height_px, LOG_ROW_HEIGHT_MULTIPLIER, SPLIT_PANE_HEADER_OFFSET_PX,
    };
    use gpui::px;
    use loganalysis_core::{CompiledMatcher, HeatmapBucket, HeatmapData};
    use std::sync::Arc;

    #[test]
    fn test_log_row_height_and_compute_highlight_ranges() {
        assert_eq!(LOG_ROW_HEIGHT_MULTIPLIER, 1.55);
        assert!((log_row_height_px(12.0) - 18.6).abs() < 1e-5);

        let line = "2026-11-06 12:00:00 Normal log line";
        assert!(compute_highlight_ranges(line, &None).is_empty());

        let hit_matcher = Arc::new(CompiledMatcher::new("Normal", false, false).unwrap());
        assert_eq!(
            compute_highlight_ranges(line, &Some(hit_matcher)),
            vec![20..26]
        );

        let miss_matcher =
            Arc::new(CompiledMatcher::new("NonExistentPattern", false, false).unwrap());
        assert!(compute_highlight_ranges(line, &Some(miss_matcher)).is_empty());
    }

    #[test]
    fn test_build_heatmap_ticks_coalesces_runs_and_skips_normal() {
        assert!(build_heatmap_ticks(None, 200.0).is_empty());

        let heatmap = HeatmapData {
            buckets: vec![
                HeatmapBucket {
                    error_count: 1,
                    ..Default::default()
                },
                HeatmapBucket {
                    error_count: 2,
                    ..Default::default()
                },
                HeatmapBucket::default(),
                HeatmapBucket {
                    warn_count: 1,
                    ..Default::default()
                },
            ],
            total_lines: 4,
            ..Default::default()
        };

        assert!(build_heatmap_ticks(Some(&heatmap), 0.0).is_empty());
        assert_eq!(build_heatmap_ticks(Some(&heatmap), 400.0).len(), 2);
    }

    #[test]
    fn test_calculate_selection_bar_top_with_split_offset() {
        assert_eq!(
            calculate_selection_bar_top_with_split(false, false, false),
            px(10.0)
        );
        assert_eq!(
            calculate_selection_bar_top_with_split(true, false, false),
            px(52.0)
        );
        assert_eq!(
            calculate_selection_bar_top_with_split(false, false, true),
            px(10.0 + SPLIT_PANE_HEADER_OFFSET_PX)
        );
        assert_eq!(
            calculate_selection_bar_top_with_split(true, false, true),
            px(52.0 + SPLIT_PANE_HEADER_OFFSET_PX)
        );
    }

    #[test]
    fn test_selection_bar_formatters() {
        use super::{
            format_copy_button_label, format_copy_button_tooltip, format_selection_badge_label,
        };

        assert_eq!(format_selection_badge_label(false, false, 9, 1), "Line 10");
        assert_eq!(format_selection_badge_label(true, false, 9, 1), "Line 10");
        assert_eq!(
            format_selection_badge_label(true, true, 9, 1),
            "Pane B • Line 10"
        );
        assert_eq!(
            format_selection_badge_label(false, false, 9, 42),
            "42 lines"
        );
        assert_eq!(
            format_selection_badge_label(true, true, 9, 42),
            "Pane B • 42 lines"
        );

        assert_eq!(format_copy_button_label(1), "📋 Copy");
        assert_eq!(format_copy_button_label(42), "📋 Copy (42)");

        assert_eq!(
            format_copy_button_tooltip(1),
            "Copy selected log line to clipboard"
        );
        assert_eq!(
            format_copy_button_tooltip(42),
            "Copy 42 selected log lines to clipboard"
        );
    }
}
