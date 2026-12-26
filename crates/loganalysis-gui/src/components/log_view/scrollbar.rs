use gpui::*;
use loganalysis_core::{HeatmapData, LineSeverity};

use super::log_row_height_px;
use super::scroll_math::{
    compute_horizontal_scrollbar_metrics, HScrollRenderSnapshot, H_SCROLLBAR_TRACK_HEIGHT_PX,
    SCROLLBAR_TRACK_WIDTH_PX,
};
use crate::workspace::LogAnalysisWorkspace;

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

pub(super) fn build_heatmap_ticks(heatmap: Option<&HeatmapData>, track_height: f32) -> Vec<Div> {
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

/// Renders the vertical scrollbar track and primary-pane severity heatmap overlay.
pub(super) fn render_vertical_scrollbar_track(
    workspace: &LogAnalysisWorkspace,
    scroll_handle: &UniformListScrollHandle,
    row_count: usize,
    is_primary: bool,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Stateful<Div> {
    let theme = workspace.theme;
    let font_size = workspace.font_size;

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

    let is_dragging = workspace.viewport_scroll.is_dragging_vertical(is_primary);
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
                this.viewport_scroll.start_vertical_drag(true);
                this.scroll_to_ratio_from_mouse_y(event.position.y, cx);
                cx.notify();
            }),
        );
    } else {
        scrollbar_track = scrollbar_track.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.viewport_scroll.start_vertical_drag(false);
                this.scroll_secondary_to_ratio_from_mouse_y(event.position.y, cx);
                cx.notify();
            }),
        );
    }

    scrollbar_track.children(heatmap_ticks).child(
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
    )
}

/// Renders the horizontal scrollbar row when content overflows horizontally.
pub(super) fn render_horizontal_scrollbar_row(
    workspace: &LogAnalysisWorkspace,
    scroll_handle: &UniformListScrollHandle,
    rendered_snapshot: HScrollRenderSnapshot,
    is_primary: bool,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<Div> {
    if !rendered_snapshot.has_h_scrollbar {
        return None;
    }

    let theme = workspace.theme;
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
        let is_h_dragging = workspace.viewport_scroll.is_dragging_horizontal(is_primary);
        let h_thumb_color = if is_h_dragging {
            theme.accent
        } else if workspace.is_dark_theme {
            rgba(0xffffff38)
        } else {
            rgba(0x00000038)
        };
        let track_bounds_cell = workspace
            .viewport_scroll
            .h_track_bounds_cell(is_primary)
            .clone();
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
                            this.viewport_scroll
                                .start_horizontal_drag(is_primary, grab_offset);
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
}
