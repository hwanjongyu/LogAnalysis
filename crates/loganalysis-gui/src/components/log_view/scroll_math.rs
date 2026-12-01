use gpui::{px, Pixels, UniformListScrollHandle};

/// Multiplier applied to font size to compute uniform log row height in logical pixels.
pub const LOG_ROW_HEIGHT_MULTIPLIER: f32 = 1.55;
/// Number of recent workspaces shown when the Welcome Screen shelf is collapsed.
pub const RECENT_WORKSPACES_COLLAPSED_COUNT: usize = 3;
/// Exact fixed height in logical pixels of each recent workspace row.
pub const RECENT_WORKSPACE_ROW_HEIGHT_PX: f32 = 30.0;
/// Vertical gap in logical pixels between consecutive recent workspace rows.
pub const RECENT_WORKSPACE_ROW_GAP_PX: f32 = 4.0;
/// Bottom padding in logical pixels inside the expanded recent workspaces scroll content.
pub const RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX: f32 = 4.0;
/// Maximum number of visible rows in the expanded recent workspaces scroll viewport.
pub const RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS: usize = 5;
/// Maximum height in logical pixels of the expanded recent workspaces scroll container
/// (5 rows * 30px + 4 gaps * 4px + 4px bottom padding = 170.0px).
pub const RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX: f32 = 170.0;
/// Maximum character budget for compact parent directory display in recent workspace rows.
pub const RECENT_PATH_MAX_CHARS: usize = 48;
/// Minimum thumb height in logical pixels for the Recent Workspaces vertical scrollbar.
pub const RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX: f32 = 24.0;
/// Estimated row height (including gap) in logical pixels per recent workspace item.
pub const RECENT_WORKSPACE_ROW_ESTIMATE_PX: f32 =
    RECENT_WORKSPACE_ROW_HEIGHT_PX + RECENT_WORKSPACE_ROW_GAP_PX;

/// Fixed height in pixels of the Column View header row and its right corner spacer.
pub const COLUMN_HEADER_HEIGHT_PX: f32 = 24.0;
/// Fixed width in pixels of the custom heatmap scrollbar track and matching column header corner spacer.
pub const SCROLLBAR_TRACK_WIDTH_PX: f32 = 15.0;
/// Fixed height in logical pixels of the bottom horizontal scrollbar track when H-scroll overflows.
pub const H_SCROLLBAR_TRACK_HEIGHT_PX: f32 = 12.0;
/// Minimum horizontal scrollbar thumb width in logical pixels for comfortable grabbing.
pub const H_SCROLLBAR_MIN_THUMB_WIDTH_PX: f32 = 28.0;
/// Sub-pixel hysteresis threshold to prevent showing horizontal scrollbar on 0.0x rounding noise.
pub const H_SCROLLBAR_OVERFLOW_EPSILON_PX: f32 = 0.5;
/// Number of visible rows within the bottom of the viewport considered "at bottom" for auto-scroll snap-back.
pub const AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS: f32 = 1.5;

/// Computed thumb geometry for a horizontal scrollbar track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HorizontalScrollbarMetrics {
    pub thumb_left: f32,
    pub thumb_width: f32,
    pub max_scroll_x: f32,
}

/// Snapshot of scroll dimensions observed during `render` vs post-`prepaint`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HScrollRenderSnapshot {
    pub has_h_scrollbar: bool,
    pub content_width: f32,
    pub viewport_width: f32,
    pub clamped_scroll_x: f32,
    pub scroll_y: f32,
    pub track_height: f32,
}

/// Formats the parent directory of `path` for compact single-line display,
/// preserving the tail segments (e.g. `…/android/dumps`) using char-safe indexing.
pub fn format_compact_recent_path(path: &std::path::Path, max_chars: usize) -> String {
    let parent = match path.parent().map(|p| p.to_string_lossy()) {
        Some(p) if !p.is_empty() => p.into_owned(),
        _ => {
            let raw = path.to_string_lossy();
            match raw.rfind('\\') {
                Some(idx) if idx > 0 => raw[..idx].to_string(),
                _ => String::new(),
            }
        }
    };
    if parent.is_empty() || max_chars == 0 {
        return String::new();
    }
    let total_chars = parent.chars().count();
    if total_chars <= max_chars {
        return parent;
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let keep_tail = max_chars - 1;
    let start_byte = parent
        .char_indices()
        .nth(total_chars - keep_tail)
        .map(|(idx, _)| idx)
        .unwrap_or(parent.len());
    let tail = &parent[start_byte..];
    let snapped_tail = match tail.find(['/', '\\']) {
        Some(sep_idx) if sep_idx + 1 < tail.len() => &tail[sep_idx..],
        _ => tail,
    };
    format!("…{snapped_tail}")
}

/// Returns `(visible_items, hidden_count)` for the Hybrid 1+2 recent workspaces shelf.
pub fn visible_recent_files_slice<T>(items: &[T], expanded: bool) -> (&[T], usize) {
    if expanded || items.len() <= RECENT_WORKSPACES_COLLAPSED_COUNT {
        (items, 0)
    } else {
        (
            &items[..RECENT_WORKSPACES_COLLAPSED_COUNT],
            items.len() - RECENT_WORKSPACES_COLLAPSED_COUNT,
        )
    }
}

#[inline]
fn recent_thumb_height(track_height: f32, max_scroll_y: f32) -> f32 {
    let total_content_height = track_height + max_scroll_y;
    let visible_ratio = (track_height / total_content_height).clamp(0.0, 1.0);
    (track_height * visible_ratio)
        .max(RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX)
        .min(track_height)
}

/// Computes `(thumb_top, thumb_height)` for the Recent Workspaces vertical scrollbar.
/// Returns `None` when the track has non-positive height or content does not overflow.
pub fn compute_recent_scrollbar_thumb(
    track_height: f32,
    max_scroll_y: f32,
    scroll_y: f32,
) -> Option<(f32, f32)> {
    if !track_height.is_finite()
        || !max_scroll_y.is_finite()
        || track_height <= 0.0
        || max_scroll_y <= 0.5
    {
        return None;
    }
    let thumb_height = recent_thumb_height(track_height, max_scroll_y);
    let clamped_scroll_y = if scroll_y.is_nan() {
        0.0
    } else {
        scroll_y.clamp(0.0, max_scroll_y)
    };
    let ratio = (clamped_scroll_y / max_scroll_y).clamp(0.0, 1.0);
    let scrollable_track = (track_height - thumb_height).max(0.0);
    let thumb_top = (ratio * scrollable_track).clamp(0.0, scrollable_track);
    Some((thumb_top, thumb_height))
}

/// Maps a pointer Y coordinate inside the Recent Workspaces scrollbar track to a GPUI
/// vertical scroll offset in `[-max_scroll_y, 0.0]`, centering the thumb on `mouse_y`.
pub fn compute_recent_scroll_offset_from_mouse_y(
    mouse_y: f32,
    track_top: f32,
    track_height: f32,
    max_scroll_y: f32,
) -> f32 {
    if !mouse_y.is_finite()
        || !track_top.is_finite()
        || !track_height.is_finite()
        || !max_scroll_y.is_finite()
        || track_height <= 0.0
        || max_scroll_y <= 0.0
    {
        return 0.0;
    }
    let thumb_height = recent_thumb_height(track_height, max_scroll_y);
    let scrollable_track = track_height - thumb_height;
    let rel_y = (mouse_y - track_top).clamp(0.0, track_height);
    let ratio = if scrollable_track > 0.0 {
        let target_thumb_top = (rel_y - thumb_height * 0.5).clamp(0.0, scrollable_track);
        (target_thumb_top / scrollable_track).clamp(0.0, 1.0)
    } else {
        (rel_y / track_height).clamp(0.0, 1.0)
    };
    let offset = -(ratio * max_scroll_y);
    if offset == 0.0 {
        0.0
    } else {
        offset.clamp(-max_scroll_y, 0.0)
    }
}

/// Computes the fixed height in logical pixels for the expanded Recent Workspaces scroll container.
/// Returns `None` when collapsed or when all items fit within `RECENT_WORKSPACES_COLLAPSED_COUNT`.
pub fn compute_recent_list_height_px(item_count: usize, is_expanded: bool) -> Option<f32> {
    if is_expanded && item_count > RECENT_WORKSPACES_COLLAPSED_COUNT {
        let visible_rows = item_count.min(RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS);
        let gaps = visible_rows.saturating_sub(1) as f32;
        let height = (visible_rows as f32) * RECENT_WORKSPACE_ROW_HEIGHT_PX
            + gaps * RECENT_WORKSPACE_ROW_GAP_PX
            + RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX;
        Some(height.min(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX))
    } else {
        None
    }
}

/// Returns `true` when the Recent Workspaces scroll container should consume a vertical
/// scroll wheel delta rather than chaining to the outer onboarding scroll container.
pub fn should_consume_recent_scroll_wheel(delta_y: f32, scroll_y: f32, max_scroll_y: f32) -> bool {
    if !delta_y.is_finite()
        || !scroll_y.is_finite()
        || !max_scroll_y.is_finite()
        || max_scroll_y <= 0.5
    {
        return false;
    }
    if delta_y < 0.0 {
        scroll_y < max_scroll_y - 0.5
    } else if delta_y > 0.0 {
        scroll_y > 0.5
    } else {
        false
    }
}

/// Computes `(next_offset_y, should_consume)` for the Recent Workspaces scroll list
/// using the tracked pre-event clamped offset `prev_offset_y` (`<= 0.0`), the incoming
/// wheel `delta_y`, and the container's `max_scroll_y` (`>= 0.0`).
pub fn resolve_recent_scroll_wheel(
    prev_offset_y: f32,
    delta_y: f32,
    max_scroll_y: f32,
) -> (f32, bool) {
    if !max_scroll_y.is_finite() || max_scroll_y <= 0.5 || !delta_y.is_finite() {
        return (0.0, false);
    }
    let clamped_prev = clamp_non_positive_scroll_offset(prev_offset_y, max_scroll_y);
    let prev_scroll_y = (-clamped_prev).clamp(0.0, max_scroll_y);
    let consume = should_consume_recent_scroll_wheel(delta_y, prev_scroll_y, max_scroll_y);
    let next_offset_y = if consume {
        clamp_non_positive_scroll_offset(clamped_prev + delta_y, max_scroll_y)
    } else {
        clamped_prev
    };
    (next_offset_y, consume)
}

/// Resolves the visible row index of the widest line in `filter_result` for `UniformList::with_width_from_item`.
/// Uses O(log N) binary search over monotonically sorted `visible_indices`, falling back to `Some(0)`
/// when `widest_visible_source_idx` is absent or temporarily unmatched, and `None` when empty.
pub fn resolve_widest_visible_row_idx(
    filter_result: Option<&loganalysis_core::FilterResult>,
) -> Option<usize> {
    let res = filter_result?;
    if res.visible_indices.is_empty() {
        return None;
    }
    res.widest_visible_source_idx
        .and_then(|src_idx| res.visible_indices.binary_search(&src_idx).ok())
        .or(Some(0))
}

#[inline]
fn clamp_non_positive_scroll_offset(offset: f32, max_offset: f32) -> f32 {
    if !offset.is_finite() || !max_offset.is_finite() || max_offset <= 0.0 {
        return 0.0;
    }
    let clamped = offset.clamp(-max_offset, 0.0);
    if clamped == 0.0 {
        0.0
    } else {
        clamped
    }
}

/// Clamps raw GPUI horizontal scroll offset (always <= 0.0) into `[-max_scroll_x, 0.0]`,
/// guarding non-finite inputs (`NaN`, `Infinity`) and normalizing `-0.0` to `0.0`.
#[inline]
pub fn clamp_horizontal_scroll_x(scroll_x: f32, max_scroll_x: f32) -> f32 {
    clamp_non_positive_scroll_offset(scroll_x, max_scroll_x)
}

/// Reads and clamps a `UniformListScrollHandle`'s current vertical scroll offset into `[-max_y, 0.0]`.
pub(crate) fn read_clamped_vertical_scroll_y(handle: &UniformListScrollHandle) -> f32 {
    let st = handle.0.borrow();
    let max_y: f32 = st.base_handle.max_offset().height.into();
    let raw_y: f32 = st.base_handle.offset().y.into();
    clamp_non_positive_scroll_offset(raw_y, max_y)
}

/// Computes `(next_x, restored_y)` for a Shift+wheel horizontal scroll event on a log pane.
/// Restores the exact pre-Shift clamped vertical offset `last_clamped_y` (`<= 0.0`) clamped
/// to `[-max_y, 0.0]` so boundary-clamped GPUI wheel deltas never cause vertical jumps.
pub fn compute_shift_horizontal_scroll(
    cur_x: f32,
    delta_y: f32,
    max_x: f32,
    last_clamped_y: f32,
    max_y: f32,
) -> (f32, f32) {
    let next_x = clamp_horizontal_scroll_x(cur_x + delta_y, max_x);
    let restored_y = clamp_non_positive_scroll_offset(last_clamped_y, max_y);
    (next_x, restored_y)
}

/// Returns `true` when `clamped_offset_y` (`<= 0.0`) is within `AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS`
/// of the bottom (`-max_y`), or when the list does not overflow (`max_y <= 0.5`).
pub fn is_scroll_at_bottom(clamped_offset_y: f32, max_y: f32, row_height_px: f32) -> bool {
    if !max_y.is_finite() || max_y <= 0.5 {
        return true;
    }
    if !clamped_offset_y.is_finite() {
        return false;
    }
    let clamped = clamp_non_positive_scroll_offset(clamped_offset_y, max_y);
    let threshold_px = if row_height_px.is_finite() && row_height_px > 0.0 {
        row_height_px * AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS
    } else {
        0.5
    };
    (clamped + max_y).max(0.0) <= threshold_px
}

/// Returns `true` when a scroll-wheel event should evaluate primary-pane ADB auto-scroll state.
/// Secondary panes, non-streaming views, and `Shift+wheel` horizontal scrolls are ignored.
pub fn should_evaluate_wheel_auto_scroll(
    is_primary: bool,
    is_streaming: bool,
    shift_held: bool,
) -> bool {
    is_primary && is_streaming && !shift_held
}

/// Resolves the next `auto_scroll` state after a primary-pane vertical mouse-wheel event
/// (where GPUI 0.2.2 `pixel_delta.y > 0.0` scrolls UP toward `0.0` and `pixel_delta.y < 0.0`
/// scrolls DOWN toward `-max_y`).
pub fn resolve_wheel_auto_scroll(
    currently_auto_scrolling: bool,
    delta_y: f32,
    clamped_post_wheel_y: f32,
    max_y: f32,
    row_height_px: f32,
) -> bool {
    if !delta_y.is_finite() || delta_y == 0.0 || !max_y.is_finite() || max_y <= 0.5 {
        return currently_auto_scrolling;
    }
    if delta_y > 0.0 {
        return false;
    }
    if currently_auto_scrolling {
        return true;
    }
    is_scroll_at_bottom(clamped_post_wheel_y, max_y, row_height_px)
}

/// Adjusts a pinned vertical GPUI scroll offset (`<= 0.0`) toward `0.0` when `dropped_visible`
/// rows are drained from the front of the streaming ring buffer, keeping surviving lines
/// stationary in the viewport.
pub fn compute_trimmed_scroll_y(
    current_offset_y: f32,
    dropped_visible: usize,
    row_height_px: f32,
) -> f32 {
    if !current_offset_y.is_finite() {
        return 0.0;
    }
    let base_y = if current_offset_y >= 0.0 {
        0.0
    } else {
        current_offset_y
    };
    if dropped_visible == 0 || !row_height_px.is_finite() || row_height_px <= 0.0 {
        return base_y;
    }
    let shifted = base_y + (dropped_visible as f32) * row_height_px;
    if !shifted.is_finite() || shifted >= 0.0 {
        0.0
    } else {
        shifted
    }
}

/// Formats the `#floating-jump-to-live` pill label for a given `unseen_live_lines` count.
pub fn format_jump_to_live_label(unseen_live_lines: usize) -> String {
    match unseen_live_lines {
        0 => "⬇ Jump to live".to_string(),
        1..=9999 => format!("⬇ Jump to live ({unseen_live_lines} new)"),
        _ => "⬇ Jump to live (9999+ new)".to_string(),
    }
}

/// Returns `true` when `#floating-jump-to-live` should be rendered.
pub fn should_render_jump_to_live_pill(
    is_streaming: bool,
    is_paused: bool,
    auto_scroll: bool,
) -> bool {
    is_streaming && !is_paused && !auto_scroll
}

/// Computes the bottom inset for `#floating-jump-to-live` so it clears the primary
/// horizontal scrollbar when `has_h_scrollbar` is true.
pub fn calculate_jump_to_live_bottom_offset(has_h_scrollbar: bool) -> Pixels {
    if has_h_scrollbar {
        px(H_SCROLLBAR_TRACK_HEIGHT_PX + 12.0)
    } else {
        px(14.0)
    }
}

/// Computes horizontal scrollbar thumb geometry. Returns `None` when content fits in viewport.
pub fn compute_horizontal_scrollbar_metrics(
    viewport_width: f32,
    content_width: f32,
    raw_scroll_x: f32,
) -> Option<HorizontalScrollbarMetrics> {
    if !viewport_width.is_finite()
        || !content_width.is_finite()
        || viewport_width <= 0.0
        || content_width <= viewport_width + H_SCROLLBAR_OVERFLOW_EPSILON_PX
    {
        return None;
    }
    let max_scroll_x = (content_width - viewport_width).max(0.0);
    let visible_ratio = (viewport_width / content_width).clamp(0.04, 1.0);
    let thumb_width = (viewport_width * visible_ratio)
        .max(H_SCROLLBAR_MIN_THUMB_WIDTH_PX)
        .min(viewport_width);
    let clamped_x = clamp_horizontal_scroll_x(raw_scroll_x, max_scroll_x);
    let ratio = if max_scroll_x > 0.0 {
        ((-clamped_x) / max_scroll_x).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let thumb_left = ratio * (viewport_width - thumb_width).max(0.0);
    Some(HorizontalScrollbarMetrics {
        thumb_left,
        thumb_width,
        max_scroll_x,
    })
}

/// Converts a pointer X coordinate into a clamped negative `scroll_offset.x`.
/// When `grab_offset_in_thumb` is `Some(offset)`, preserves the pointer's relative grab point
/// inside the thumb; when `None`, centers the thumb at the clicked track position.
pub fn scroll_x_from_mouse_x(
    mouse_x: f32,
    track_left: f32,
    track_width: f32,
    thumb_width: f32,
    grab_offset_in_thumb: Option<f32>,
    max_scroll_x: f32,
) -> f32 {
    if !mouse_x.is_finite()
        || !track_left.is_finite()
        || !track_width.is_finite()
        || !thumb_width.is_finite()
        || !max_scroll_x.is_finite()
        || track_width <= thumb_width
        || max_scroll_x <= 0.0
    {
        return 0.0;
    }
    let scrollable_track = track_width - thumb_width;
    let rel_x = (mouse_x - track_left).clamp(0.0, track_width);
    let anchor = grab_offset_in_thumb.unwrap_or(thumb_width * 0.5);
    let target_thumb_left = (rel_x - anchor).clamp(0.0, scrollable_track);
    let ratio = (target_thumb_left / scrollable_track).clamp(0.0, 1.0);
    clamp_horizontal_scroll_x(-(ratio * max_scroll_x), max_scroll_x)
}

/// Reads the current scroll state snapshot from a [`UniformListScrollHandle`].
pub fn read_h_scroll_render_snapshot(
    handle: &UniformListScrollHandle,
    full_line_display: bool,
) -> HScrollRenderSnapshot {
    let state = handle.0.borrow();
    let raw_track_height: f32 = state.base_handle.bounds().size.height.into();
    let track_height = if raw_track_height.is_finite() {
        raw_track_height.max(0.0)
    } else {
        0.0
    };
    let raw_scroll_y: f32 = (-state.base_handle.offset().y).into();
    let scroll_y = if raw_scroll_y.is_finite() && raw_scroll_y != 0.0 {
        raw_scroll_y
    } else {
        0.0
    };
    let viewport_width: f32 = state
        .last_item_size
        .map(|s| s.item.width.into())
        .unwrap_or_else(|| state.base_handle.bounds().size.width.into());
    if !full_line_display {
        return HScrollRenderSnapshot {
            has_h_scrollbar: false,
            content_width: viewport_width,
            viewport_width,
            clamped_scroll_x: 0.0,
            scroll_y,
            track_height,
        };
    }
    let content_width: f32 = state
        .last_item_size
        .map(|s| s.contents.width.into())
        .unwrap_or(viewport_width);
    let max_scroll_x = (content_width - viewport_width).max(0.0);
    let raw_scroll_x: f32 = state.base_handle.offset().x.into();
    let clamped_scroll_x = clamp_horizontal_scroll_x(raw_scroll_x, max_scroll_x);
    let has_h_scrollbar =
        viewport_width > 0.0 && content_width > viewport_width + H_SCROLLBAR_OVERFLOW_EPSILON_PX;
    HScrollRenderSnapshot {
        has_h_scrollbar,
        content_width,
        viewport_width,
        clamped_scroll_x,
        scroll_y,
        track_height,
    }
}

/// Returns `true` when two scroll snapshots differ beyond sub-pixel hysteresis (`0.5px`).
#[inline]
pub fn h_scroll_snapshots_differ(a: HScrollRenderSnapshot, b: HScrollRenderSnapshot) -> bool {
    a.has_h_scrollbar != b.has_h_scrollbar
        || (a.content_width - b.content_width).abs() > H_SCROLLBAR_OVERFLOW_EPSILON_PX
        || (a.viewport_width - b.viewport_width).abs() > H_SCROLLBAR_OVERFLOW_EPSILON_PX
        || (a.clamped_scroll_x - b.clamped_scroll_x).abs() > H_SCROLLBAR_OVERFLOW_EPSILON_PX
        || (a.scroll_y - b.scroll_y).abs() > H_SCROLLBAR_OVERFLOW_EPSILON_PX
        || (a.track_height - b.track_height).abs() > H_SCROLLBAR_OVERFLOW_EPSILON_PX
}

/// Computes the rendered `(list_height_px, scrollbar_track_height_px)` pair for a pane of `viewport_height`.
/// Because the column header sits above the `[list_el | scrollbar_track]` row, both elements always share identical height.
#[inline]
pub fn aligned_list_and_scrollbar_height(viewport_height: f32, is_column_view: bool) -> (f32, f32) {
    let header_offset = if is_column_view {
        COLUMN_HEADER_HEIGHT_PX
    } else {
        0.0
    };
    let h = (viewport_height - header_offset).max(0.0);
    (h, h)
}

/// Computes the rendered `(list_height_px, scrollbar_track_height_px)` pair for a pane of `viewport_height`,
/// accounting for both the optional Column View header and the optional bottom horizontal scrollbar track.
#[inline]
pub fn aligned_list_and_scrollbar_height_with_hscroll(
    viewport_height: f32,
    is_column_view: bool,
    has_h_scrollbar: bool,
) -> (f32, f32) {
    let header_offset = if is_column_view {
        COLUMN_HEADER_HEIGHT_PX
    } else {
        0.0
    };
    let hscroll_offset = if has_h_scrollbar {
        H_SCROLLBAR_TRACK_HEIGHT_PX
    } else {
        0.0
    };
    let h = (viewport_height - header_offset - hscroll_offset).max(0.0);
    (h, h)
}

#[cfg(test)]
mod tests {
    use super::{
        aligned_list_and_scrollbar_height, aligned_list_and_scrollbar_height_with_hscroll,
        calculate_jump_to_live_bottom_offset, clamp_horizontal_scroll_x,
        compute_horizontal_scrollbar_metrics, compute_recent_list_height_px,
        compute_recent_scroll_offset_from_mouse_y, compute_recent_scrollbar_thumb,
        compute_shift_horizontal_scroll, compute_trimmed_scroll_y, format_compact_recent_path,
        format_jump_to_live_label, h_scroll_snapshots_differ, is_scroll_at_bottom,
        read_h_scroll_render_snapshot, resolve_recent_scroll_wheel, resolve_wheel_auto_scroll,
        resolve_widest_visible_row_idx, scroll_x_from_mouse_x, should_consume_recent_scroll_wheel,
        should_evaluate_wheel_auto_scroll, should_render_jump_to_live_pill,
        visible_recent_files_slice, HScrollRenderSnapshot, HorizontalScrollbarMetrics,
        AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS, COLUMN_HEADER_HEIGHT_PX, H_SCROLLBAR_MIN_THUMB_WIDTH_PX,
        H_SCROLLBAR_TRACK_HEIGHT_PX, RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX,
        RECENT_WORKSPACES_COLLAPSED_COUNT, RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX,
        RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS, RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX,
        RECENT_WORKSPACE_ROW_ESTIMATE_PX, RECENT_WORKSPACE_ROW_GAP_PX,
        RECENT_WORKSPACE_ROW_HEIGHT_PX, SCROLLBAR_TRACK_WIDTH_PX,
    };
    use gpui::{point, px, UniformListScrollHandle};
    use loganalysis_core::{
        execute_filtering, ActiveLogSource, CompiledStreamFilters, FilterResult, FilterRule,
        LogSource, StreamLogBuffer,
    };
    use std::path::Path;

    #[test]
    fn test_column_view_scrollbar_alignment_constants_and_heights() {
        assert_eq!(COLUMN_HEADER_HEIGHT_PX, 24.0);
        assert_eq!(SCROLLBAR_TRACK_WIDTH_PX, 15.0);
        assert_eq!(
            aligned_list_and_scrollbar_height(600.0, false),
            (600.0, 600.0)
        );
        assert_eq!(
            aligned_list_and_scrollbar_height(600.0, true),
            (576.0, 576.0)
        );
    }

    #[test]
    fn test_hscroll_alignment_constants_and_heights() {
        assert_eq!(H_SCROLLBAR_TRACK_HEIGHT_PX, 12.0);
        assert_eq!(
            aligned_list_and_scrollbar_height_with_hscroll(600.0, false, false),
            (600.0, 600.0)
        );
        assert_eq!(
            aligned_list_and_scrollbar_height_with_hscroll(600.0, false, true),
            (588.0, 588.0)
        );
        assert_eq!(
            aligned_list_and_scrollbar_height_with_hscroll(600.0, true, true),
            (564.0, 564.0)
        );
        assert_eq!(
            aligned_list_and_scrollbar_height_with_hscroll(10.0, true, true),
            (0.0, 0.0)
        );
    }

    #[test]
    fn test_resolve_widest_visible_row_idx() {
        assert_eq!(resolve_widest_visible_row_idx(None), None);

        let empty = FilterResult::default();
        assert_eq!(resolve_widest_visible_row_idx(Some(&empty)), None);

        let mid = FilterResult {
            visible_indices: vec![10, 25, 42, 99],
            widest_visible_source_idx: Some(42),
            ..Default::default()
        };
        assert_eq!(resolve_widest_visible_row_idx(Some(&mid)), Some(2));

        let last = FilterResult {
            visible_indices: vec![5, 12, 30],
            widest_visible_source_idx: Some(30),
            ..Default::default()
        };
        assert_eq!(resolve_widest_visible_row_idx(Some(&last)), Some(2));

        let missing_idx = FilterResult {
            visible_indices: vec![5, 12, 30],
            widest_visible_source_idx: None,
            ..Default::default()
        };
        assert_eq!(resolve_widest_visible_row_idx(Some(&missing_idx)), Some(0));

        let unmatched_idx = FilterResult {
            visible_indices: vec![5, 12, 30],
            widest_visible_source_idx: Some(13),
            ..Default::default()
        };
        assert_eq!(
            resolve_widest_visible_row_idx(Some(&unmatched_idx)),
            Some(0)
        );

        let mut stream = StreamLogBuffer::new(4, 2);
        stream.append_chunk(vec![
            "01-01 00:00:00.000 I Tag: short_0".to_string(),
            format!("01-01 00:00:01.000 E Tag: widest_old_{}", "X".repeat(120)),
            "01-01 00:00:02.000 E Tag: mid_2_abcdef".to_string(),
            "01-01 00:00:03.000 I Tag: short_3".to_string(),
        ]);
        let rules = vec![FilterRule {
            text: "E Tag:".to_string(),
            active: true,
            ..Default::default()
        }];
        let compiled = CompiledStreamFilters::new(&rules);
        let mut res = execute_filtering(&stream, &rules, true, None, 1).unwrap();
        assert_eq!(res.visible_indices, vec![1, 2]);
        assert_eq!(resolve_widest_visible_row_idx(Some(&res)), Some(0));

        stream.append_chunk(vec![
            "01-01 00:00:04.000 I Tag: short_4".to_string(),
            format!("01-01 00:00:05.000 E Tag: new_widest_{}", "Y".repeat(40)),
        ]);
        let trimmed = stream.trim_if_needed().expect("ring buffer should trim");
        assert_eq!(trimmed, 2);
        let live_src = ActiveLogSource::Stream(stream);
        compiled.append_streaming_batch(
            &mut res,
            &live_src,
            2..live_src.line_count(),
            trimmed,
            true,
        );
        assert_eq!(res.visible_indices, vec![0, 3]);
        assert_eq!(resolve_widest_visible_row_idx(Some(&res)), Some(1));
    }

    #[test]
    fn test_horizontal_scrollbar_math_and_snapshots() {
        assert_eq!(
            clamp_horizontal_scroll_x(f32::NAN, 100.0).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            clamp_horizontal_scroll_x(f32::INFINITY, 100.0).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            clamp_horizontal_scroll_x(f32::NEG_INFINITY, 100.0).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            clamp_horizontal_scroll_x(-50.0, f32::NAN).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            clamp_horizontal_scroll_x(-50.0, f32::INFINITY).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            clamp_horizontal_scroll_x(-50.0, f32::NEG_INFINITY).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            clamp_horizontal_scroll_x(-0.0, 100.0).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(clamp_horizontal_scroll_x(-50.0, 0.0), 0.0);
        assert_eq!(clamp_horizontal_scroll_x(25.0, 100.0), 0.0);
        assert_eq!(clamp_horizontal_scroll_x(-250.0, 100.0), -100.0);

        assert_eq!(
            compute_horizontal_scrollbar_metrics(400.0, 400.0, 0.0),
            None
        );
        assert_eq!(
            compute_horizontal_scrollbar_metrics(400.0, 400.4, 0.0),
            None
        );
        assert_eq!(
            compute_horizontal_scrollbar_metrics(400.0, 400.5, 0.0),
            None
        );
        assert!(compute_horizontal_scrollbar_metrics(400.0, 400.6, 0.0).is_some());
        assert_eq!(compute_horizontal_scrollbar_metrics(0.0, 400.0, 0.0), None);
        assert_eq!(
            compute_horizontal_scrollbar_metrics(f32::NAN, 400.0, 0.0),
            None
        );
        assert_eq!(
            compute_horizontal_scrollbar_metrics(400.0, f32::INFINITY, 0.0),
            None
        );

        let narrow = compute_horizontal_scrollbar_metrics(20.0, 200.0, 0.0).unwrap();
        assert_eq!(narrow.thumb_width, 20.0);
        assert_eq!(narrow.thumb_left, 0.0);

        let huge = compute_horizontal_scrollbar_metrics(300.0, 50_000.0, -999_999.0).unwrap();
        assert_eq!(huge.thumb_width, H_SCROLLBAR_MIN_THUMB_WIDTH_PX);
        assert_eq!(huge.max_scroll_x, 49_700.0);
        assert!((huge.thumb_left - (300.0 - 28.0)).abs() < 1e-4);

        let mid = compute_horizontal_scrollbar_metrics(400.0, 800.0, -200.0).unwrap();
        assert_eq!(
            mid,
            HorizontalScrollbarMetrics {
                thumb_left: 100.0,
                thumb_width: 200.0,
                max_scroll_x: 400.0,
            }
        );

        assert_eq!(
            scroll_x_from_mouse_x(150.0, 0.0, 200.0, 200.0, None, 100.0),
            0.0
        );
        assert_eq!(
            scroll_x_from_mouse_x(150.0, 0.0, 20.0, 28.0, None, 100.0),
            0.0
        );
        assert_eq!(
            scroll_x_from_mouse_x(150.0, 0.0, 400.0, 200.0, None, 0.0),
            0.0
        );
        assert_eq!(
            scroll_x_from_mouse_x(f32::NAN, 0.0, 400.0, 200.0, None, 400.0),
            0.0
        );
        assert_eq!(
            scroll_x_from_mouse_x(f32::INFINITY, 0.0, 400.0, 200.0, None, 400.0),
            0.0
        );
        assert_eq!(
            scroll_x_from_mouse_x(150.0, 0.0, 400.0, 200.0, None, f32::NEG_INFINITY),
            0.0
        );

        assert!(
            (scroll_x_from_mouse_x(300.0, 100.0, 400.0, 200.0, None, 400.0) - (-200.0)).abs()
                < 1e-4
        );
        assert_eq!(
            scroll_x_from_mouse_x(200.0, 100.0, 400.0, 200.0, None, 400.0).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            scroll_x_from_mouse_x(0.0, 100.0, 400.0, 200.0, None, 400.0).to_bits(),
            0.0f32.to_bits()
        );
        assert_eq!(
            scroll_x_from_mouse_x(900.0, 100.0, 400.0, 200.0, None, 400.0),
            -400.0
        );
        let grab_offset = 40.0;
        let click_x = 100.0 + mid.thumb_left + grab_offset;
        assert!(
            (scroll_x_from_mouse_x(
                click_x,
                100.0,
                400.0,
                mid.thumb_width,
                Some(grab_offset),
                mid.max_scroll_x
            ) - (-200.0))
                .abs()
                < 1e-4
        );

        let base = HScrollRenderSnapshot {
            has_h_scrollbar: true,
            content_width: 800.0,
            viewport_width: 400.0,
            clamped_scroll_x: -50.0,
            scroll_y: 0.0,
            track_height: 500.0,
        };
        let within_eps = HScrollRenderSnapshot {
            content_width: 800.3,
            viewport_width: 400.4,
            clamped_scroll_x: -50.2,
            scroll_y: 0.4,
            track_height: 500.5,
            ..base
        };
        assert!(!h_scroll_snapshots_differ(base, within_eps));
        let at_exact_eps = HScrollRenderSnapshot {
            content_width: 800.5,
            ..base
        };
        assert!(!h_scroll_snapshots_differ(base, at_exact_eps));
        let beyond_eps = HScrollRenderSnapshot {
            content_width: 800.6,
            ..base
        };
        assert!(h_scroll_snapshots_differ(base, beyond_eps));
        assert!(h_scroll_snapshots_differ(
            base,
            HScrollRenderSnapshot {
                viewport_width: 400.6,
                ..base
            }
        ));
        assert!(h_scroll_snapshots_differ(
            base,
            HScrollRenderSnapshot {
                clamped_scroll_x: -50.6,
                ..base
            }
        ));
        assert!(h_scroll_snapshots_differ(
            base,
            HScrollRenderSnapshot {
                scroll_y: 0.6,
                ..base
            }
        ));
        assert!(h_scroll_snapshots_differ(
            base,
            HScrollRenderSnapshot {
                track_height: 500.6,
                ..base
            }
        ));
        let toggled = HScrollRenderSnapshot {
            has_h_scrollbar: false,
            ..base
        };
        assert!(h_scroll_snapshots_differ(base, toggled));

        let handle = UniformListScrollHandle::new();
        handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(-75.0), px(-30.0)));
        let disabled_snap = read_h_scroll_render_snapshot(&handle, false);
        assert!(!disabled_snap.has_h_scrollbar);
        assert_eq!(disabled_snap.clamped_scroll_x, 0.0);
        assert_eq!(disabled_snap.scroll_y, 30.0);
        assert_eq!(disabled_snap.track_height, 0.0);

        let enabled_snap = read_h_scroll_render_snapshot(&handle, true);
        assert!(!enabled_snap.has_h_scrollbar);
        assert_eq!(enabled_snap.clamped_scroll_x, 0.0);
        assert_eq!(enabled_snap.scroll_y, 30.0);
        assert_eq!(enabled_snap.track_height, 0.0);

        handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(-75.0), px(-31.0)));
        let disabled_moved = read_h_scroll_render_snapshot(&handle, false);
        assert_eq!(disabled_moved.scroll_y, 31.0);
        assert!(h_scroll_snapshots_differ(disabled_snap, disabled_moved));
    }

    #[test]
    fn test_format_compact_recent_path_cases() {
        assert_eq!(
            format_compact_recent_path(Path::new("/var/log/crash.log"), 48),
            "/var/log"
        );
        assert_eq!(format_compact_recent_path(Path::new("crash.log"), 48), "");
        assert_eq!(format_compact_recent_path(Path::new("/"), 48), "");
        assert_eq!(
            format_compact_recent_path(Path::new("/var/log/crash.log"), 0),
            ""
        );
        assert_eq!(
            format_compact_recent_path(Path::new("/var/log/crash.log"), 1),
            "…"
        );

        let deep_unix = Path::new("/home/engineer/projects/android/dumps/crash.log");
        let compact_unix = format_compact_recent_path(deep_unix, 16);
        assert_eq!(compact_unix, "…/android/dumps");
        assert!(compact_unix.chars().count() <= 16);

        let deep_win = Path::new(r"C:\Users\engineer\Documents\android\dumps\crash.log");
        let compact_win = format_compact_recent_path(deep_win, 16);
        assert_eq!(compact_win, r"…\android\dumps");
        assert!(compact_win.chars().count() <= 16);

        let single_long = Path::new("/a/supercalifragilisticexpialidocious/crash.log");
        let compact_single = format_compact_recent_path(single_long, 15);
        assert_eq!(compact_single, "…expialidocious");
        assert_eq!(compact_single.chars().count(), 15);

        let utf8_path = Path::new("/사용자/로그🚀/안드로이드/덤프폴더/crash.log");
        for max_chars in 0..=35 {
            let formatted = format_compact_recent_path(utf8_path, max_chars);
            assert!(
                formatted.chars().count() <= max_chars,
                "char count {} exceeded max_chars {max_chars} for {formatted:?}",
                formatted.chars().count()
            );
        }
    }

    #[test]
    fn test_visible_recent_files_slice_and_constants() {
        assert_eq!(RECENT_WORKSPACES_COLLAPSED_COUNT, 3);
        assert_eq!(RECENT_WORKSPACE_ROW_HEIGHT_PX, 30.0);
        assert_eq!(RECENT_WORKSPACE_ROW_GAP_PX, 4.0);
        assert_eq!(RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX, 4.0);
        assert_eq!(RECENT_WORKSPACES_EXPANDED_MAX_VISIBLE_ROWS, 5);
        assert_eq!(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX, 170.0);
        assert_eq!(RECENT_WORKSPACE_ROW_ESTIMATE_PX, 34.0);

        let empty: Vec<usize> = Vec::new();
        assert_eq!(visible_recent_files_slice(&empty, false), (&[][..], 0));
        assert_eq!(visible_recent_files_slice(&empty, true), (&[][..], 0));

        let three = vec![1, 2, 3];
        assert_eq!(
            visible_recent_files_slice(&three, false),
            (&[1, 2, 3][..], 0)
        );
        assert_eq!(
            visible_recent_files_slice(&three, true),
            (&[1, 2, 3][..], 0)
        );

        let five = vec![1, 2, 3, 4, 5];
        assert_eq!(
            visible_recent_files_slice(&five, false),
            (&[1, 2, 3][..], 2)
        );
        assert_eq!(
            visible_recent_files_slice(&five, true),
            (&[1, 2, 3, 4, 5][..], 0)
        );

        let ten: Vec<usize> = (1..=10).collect();
        assert_eq!(visible_recent_files_slice(&ten, false), (&[1, 2, 3][..], 7));
        assert_eq!(visible_recent_files_slice(&ten, true), (&ten[..], 0));
    }

    #[test]
    fn test_compute_recent_scrollbar_thumb() {
        assert_eq!(compute_recent_scrollbar_thumb(0.0, 100.0, 0.0), None);
        assert_eq!(compute_recent_scrollbar_thumb(-10.0, 100.0, 0.0), None);
        assert_eq!(compute_recent_scrollbar_thumb(160.0, 0.0, 0.0), None);
        assert_eq!(compute_recent_scrollbar_thumb(160.0, 0.5, 0.0), None);
        assert_eq!(compute_recent_scrollbar_thumb(f32::NAN, 100.0, 0.0), None);
        assert_eq!(
            compute_recent_scrollbar_thumb(160.0, f32::INFINITY, 0.0),
            None
        );

        let (top0, h0) = compute_recent_scrollbar_thumb(160.0, 160.0, 0.0).unwrap();
        assert!((top0 - 0.0).abs() < 1e-4);
        assert!((h0 - 80.0).abs() < 1e-4);

        let (top_mid, h_mid) = compute_recent_scrollbar_thumb(160.0, 160.0, 80.0).unwrap();
        assert!((top_mid - 40.0).abs() < 1e-4);
        assert!((h_mid - 80.0).abs() < 1e-4);

        let (top_bot, h_bot) = compute_recent_scrollbar_thumb(160.0, 160.0, 160.0).unwrap();
        assert!((top_bot - 80.0).abs() < 1e-4);
        assert!((h_bot - 80.0).abs() < 1e-4);

        let (top_huge, h_huge) = compute_recent_scrollbar_thumb(160.0, 10_000.0, 10_000.0).unwrap();
        assert!((h_huge - RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX).abs() < 1e-4);
        assert!((top_huge - (160.0 - RECENT_SCROLLBAR_MIN_THUMB_HEIGHT_PX)).abs() < 1e-4);

        let (top_tiny, h_tiny) = compute_recent_scrollbar_thumb(16.0, 200.0, 100.0).unwrap();
        assert!((h_tiny - 16.0).abs() < 1e-4);
        assert!((top_tiny - 0.0).abs() < 1e-4);

        assert_eq!(
            compute_recent_scrollbar_thumb(160.0, 160.0, f32::NAN),
            Some((0.0, 80.0))
        );
        assert_eq!(
            compute_recent_scrollbar_thumb(160.0, 160.0, -50.0),
            Some((0.0, 80.0))
        );
        assert_eq!(
            compute_recent_scrollbar_thumb(160.0, 160.0, f32::INFINITY),
            Some((80.0, 80.0))
        );
    }

    #[test]
    fn test_compute_recent_scroll_offset_from_mouse_y() {
        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(100.0, 50.0, 0.0, 100.0),
            0.0
        );
        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(100.0, 50.0, 160.0, 0.0),
            0.0
        );
        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(f32::NAN, 50.0, 160.0, 100.0),
            0.0
        );
        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(100.0, 50.0, 160.0, f32::INFINITY),
            0.0
        );

        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(20.0, 100.0, 160.0, 200.0),
            0.0
        );
        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(100.0, 100.0, 160.0, 200.0),
            0.0
        );

        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(260.0, 100.0, 160.0, 200.0),
            -200.0
        );
        assert_eq!(
            compute_recent_scroll_offset_from_mouse_y(500.0, 100.0, 160.0, 200.0),
            -200.0
        );

        let mid_offset = compute_recent_scroll_offset_from_mouse_y(180.0, 100.0, 160.0, 200.0);
        assert!((mid_offset - (-100.0)).abs() < 1e-4);

        let mouse_y = 165.0;
        let offset = compute_recent_scroll_offset_from_mouse_y(mouse_y, 100.0, 160.0, 200.0);
        assert!((-200.0..=0.0).contains(&offset));
        let (thumb_top, thumb_height) =
            compute_recent_scrollbar_thumb(160.0, 200.0, -offset).unwrap();
        let thumb_center = 100.0 + thumb_top + thumb_height * 0.5;
        assert!((thumb_center - mouse_y).abs() < 1e-3);
    }

    #[test]
    fn test_compute_recent_list_height_px() {
        assert_eq!(compute_recent_list_height_px(0, false), None);
        assert_eq!(compute_recent_list_height_px(3, false), None);
        assert_eq!(compute_recent_list_height_px(10, false), None);

        assert_eq!(compute_recent_list_height_px(0, true), None);
        assert_eq!(
            compute_recent_list_height_px(RECENT_WORKSPACES_COLLAPSED_COUNT, true),
            None
        );

        assert_eq!(compute_recent_list_height_px(4, true), Some(136.0));
        assert_eq!(
            compute_recent_list_height_px(5, true),
            Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
        );
        assert_eq!(
            compute_recent_list_height_px(7, true),
            Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
        );
        assert_eq!(
            compute_recent_list_height_px(10, true),
            Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
        );
    }

    #[test]
    fn test_should_consume_recent_scroll_wheel_boundary_chaining() {
        for max_scroll in [0.0, 0.5, -10.0, f32::NAN, f32::INFINITY] {
            assert!(!should_consume_recent_scroll_wheel(-12.0, 0.0, max_scroll));
            assert!(!should_consume_recent_scroll_wheel(12.0, 0.0, max_scroll));
        }

        assert!(!should_consume_recent_scroll_wheel(16.0, 0.0, 170.0));
        assert!(!should_consume_recent_scroll_wheel(16.0, 0.5, 170.0));
        assert!(should_consume_recent_scroll_wheel(-16.0, 0.0, 170.0));
        assert!(should_consume_recent_scroll_wheel(-16.0, 0.5, 170.0));

        assert!(should_consume_recent_scroll_wheel(16.0, 85.0, 170.0));
        assert!(should_consume_recent_scroll_wheel(-16.0, 85.0, 170.0));

        assert!(!should_consume_recent_scroll_wheel(-16.0, 170.0, 170.0));
        assert!(!should_consume_recent_scroll_wheel(-16.0, 169.5, 170.0));
        assert!(should_consume_recent_scroll_wheel(16.0, 170.0, 170.0));
        assert!(should_consume_recent_scroll_wheel(16.0, 169.5, 170.0));

        assert!(!should_consume_recent_scroll_wheel(0.0, 85.0, 170.0));
        assert!(!should_consume_recent_scroll_wheel(-0.0, 85.0, 170.0));
        assert!(!should_consume_recent_scroll_wheel(f32::NAN, 85.0, 170.0));
        assert!(!should_consume_recent_scroll_wheel(-16.0, f32::NAN, 170.0));
    }

    #[test]
    fn test_resolve_recent_scroll_wheel() {
        for max_scroll in [0.0, 0.5, -5.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                resolve_recent_scroll_wheel(-10.0, -16.0, max_scroll),
                (0.0, false)
            );
        }
        assert_eq!(
            resolve_recent_scroll_wheel(-10.0, f32::NAN, 170.0),
            (0.0, false)
        );

        let (next_top_up, consume_top_up) = resolve_recent_scroll_wheel(0.0, 16.0, 170.0);
        assert_eq!(next_top_up.to_bits(), 0.0f32.to_bits());
        assert!(!consume_top_up);

        assert_eq!(
            resolve_recent_scroll_wheel(-0.0, 16.0, 170.0).0.to_bits(),
            0.0f32.to_bits()
        );

        assert_eq!(
            resolve_recent_scroll_wheel(0.0, -24.0, 170.0),
            (-24.0, true)
        );
        assert_eq!(
            resolve_recent_scroll_wheel(0.0, -500.0, 170.0),
            (-170.0, true)
        );

        assert_eq!(
            resolve_recent_scroll_wheel(-85.0, -20.0, 170.0),
            (-105.0, true)
        );
        assert_eq!(
            resolve_recent_scroll_wheel(-85.0, 20.0, 170.0),
            (-65.0, true)
        );
        let (clamped_up, consume_mid_up) = resolve_recent_scroll_wheel(-10.0, 50.0, 170.0);
        assert_eq!(clamped_up.to_bits(), 0.0f32.to_bits());
        assert!(consume_mid_up);

        assert_eq!(
            resolve_recent_scroll_wheel(-170.0, -16.0, 170.0),
            (-170.0, false)
        );
        assert_eq!(
            resolve_recent_scroll_wheel(-170.0, 24.0, 170.0),
            (-146.0, true)
        );

        assert_eq!(
            resolve_recent_scroll_wheel(-999.0, -16.0, 170.0),
            (-170.0, false)
        );
        assert_eq!(resolve_recent_scroll_wheel(50.0, 16.0, 170.0), (0.0, false));
        assert_eq!(
            resolve_recent_scroll_wheel(f32::NAN, -16.0, 170.0),
            (-16.0, true)
        );
    }

    #[test]
    fn test_compute_shift_horizontal_scroll() {
        let (nx, ny) = compute_shift_horizontal_scroll(-20.0, -30.0, 200.0, 0.0, 500.0);
        assert_eq!(nx, -50.0);
        assert_eq!(ny.to_bits(), 0.0f32.to_bits());

        let (nx, ny) = compute_shift_horizontal_scroll(-20.0, 40.0, 200.0, -0.0, 500.0);
        assert_eq!(nx.to_bits(), 0.0f32.to_bits());
        assert_eq!(ny.to_bits(), 0.0f32.to_bits());

        let (nx, ny) = compute_shift_horizontal_scroll(-100.0, -150.0, 200.0, -240.0, 500.0);
        assert_eq!(nx, -200.0);
        assert_eq!(ny, -240.0);

        let (nx, ny) = compute_shift_horizontal_scroll(0.0, -40.0, 200.0, -500.0, 500.0);
        assert_eq!(nx, -40.0);
        assert_eq!(ny, -500.0);

        assert_eq!(
            compute_shift_horizontal_scroll(f32::NAN, -10.0, 200.0, -600.0, 500.0),
            (0.0, -500.0)
        );
        assert_eq!(
            compute_shift_horizontal_scroll(-50.0, -10.0, 0.0, f32::NAN, 500.0),
            (0.0, 0.0)
        );
        assert_eq!(
            compute_shift_horizontal_scroll(-50.0, -10.0, 200.0, -100.0, 0.0),
            (-60.0, 0.0)
        );
    }

    #[test]
    fn test_is_scroll_at_bottom_threshold_and_bounds() {
        assert_eq!(AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS, 1.5);
        let row_h = 20.0;

        for max_y in [0.0, 0.5, -10.0, f32::NAN, f32::INFINITY] {
            assert!(is_scroll_at_bottom(0.0, max_y, row_h));
        }

        assert!(is_scroll_at_bottom(-500.0, 500.0, row_h));
        assert!(is_scroll_at_bottom(-470.0, 500.0, row_h));
        assert!(is_scroll_at_bottom(-485.0, 500.0, row_h));
        assert!(!is_scroll_at_bottom(-469.9, 500.0, row_h));
        assert!(!is_scroll_at_bottom(0.0, 500.0, row_h));

        assert!(!is_scroll_at_bottom(f32::NAN, 500.0, row_h));
        assert!(!is_scroll_at_bottom(f32::NEG_INFINITY, 500.0, row_h));

        assert!(is_scroll_at_bottom(-499.6, 500.0, 0.0));
        assert!(!is_scroll_at_bottom(-499.0, 500.0, -1.0));
    }

    #[test]
    fn test_resolve_wheel_auto_scroll_gpui_sign_and_snap_back() {
        let row_h = 20.0;
        let max_y = 500.0;

        assert!(!resolve_wheel_auto_scroll(true, 1.0, -499.0, max_y, row_h));
        assert!(!resolve_wheel_auto_scroll(
            false, 12.0, -200.0, max_y, row_h
        ));

        assert!(resolve_wheel_auto_scroll(true, -12.0, -400.0, max_y, row_h));
        assert!(!resolve_wheel_auto_scroll(
            false, -12.0, -400.0, max_y, row_h
        ));
        assert!(resolve_wheel_auto_scroll(
            false, -12.0, -475.0, max_y, row_h
        ));

        assert!(resolve_wheel_auto_scroll(true, 0.0, -100.0, max_y, row_h));
        assert!(!resolve_wheel_auto_scroll(false, 0.0, -490.0, max_y, row_h));
        assert!(resolve_wheel_auto_scroll(
            true,
            f32::NAN,
            -100.0,
            max_y,
            row_h
        ));
        assert!(resolve_wheel_auto_scroll(true, 24.0, 0.0, 0.5, row_h));
        assert!(!resolve_wheel_auto_scroll(false, 24.0, 0.0, 0.0, row_h));
    }

    #[test]
    fn test_compute_trimmed_scroll_y_preserves_anchor_and_clamps_top() {
        assert_eq!(compute_trimmed_scroll_y(-4000.0, 50, 20.0), -3000.0);

        let over = compute_trimmed_scroll_y(-100.0, 50, 20.0);
        assert_eq!(over.to_bits(), 0.0f32.to_bits());

        let exact_zero = compute_trimmed_scroll_y(-0.0, 0, 20.0);
        assert_eq!(exact_zero.to_bits(), 0.0f32.to_bits());

        assert_eq!(compute_trimmed_scroll_y(-500.0, 0, 20.0), -500.0);
        assert_eq!(compute_trimmed_scroll_y(-500.0, 10, 0.0), -500.0);
        assert_eq!(compute_trimmed_scroll_y(-500.0, 10, f32::NAN), -500.0);

        assert_eq!(
            compute_trimmed_scroll_y(f32::NAN, 10, 20.0).to_bits(),
            0.0f32.to_bits()
        );
    }

    #[test]
    fn test_jump_to_live_label_and_pill_visibility() {
        assert_eq!(format_jump_to_live_label(0), "⬇ Jump to live");
        assert_eq!(format_jump_to_live_label(1), "⬇ Jump to live (1 new)");
        assert_eq!(format_jump_to_live_label(42), "⬇ Jump to live (42 new)");
        assert_eq!(format_jump_to_live_label(9999), "⬇ Jump to live (9999 new)");
        assert_eq!(
            format_jump_to_live_label(10_000),
            "⬇ Jump to live (9999+ new)"
        );

        for is_streaming in [false, true] {
            for is_paused in [false, true] {
                for auto_scroll in [false, true] {
                    assert_eq!(
                        should_render_jump_to_live_pill(is_streaming, is_paused, auto_scroll),
                        is_streaming && !is_paused && !auto_scroll
                    );
                }
            }
        }

        assert_eq!(
            calculate_jump_to_live_bottom_offset(true),
            px(H_SCROLLBAR_TRACK_HEIGHT_PX + 12.0)
        );
        assert_eq!(calculate_jump_to_live_bottom_offset(false), px(14.0));
    }

    #[test]
    fn test_shift_wheel_non_interference_with_auto_scroll() {
        assert!(!should_evaluate_wheel_auto_scroll(true, true, true));
        assert!(!should_evaluate_wheel_auto_scroll(false, true, true));
        assert!(!should_evaluate_wheel_auto_scroll(true, false, true));

        assert!(!should_evaluate_wheel_auto_scroll(false, true, false));
        assert!(!should_evaluate_wheel_auto_scroll(true, false, false));

        assert!(should_evaluate_wheel_auto_scroll(true, true, false));

        let (next_x, restored_y) =
            compute_shift_horizontal_scroll(-20.0, 24.0, 300.0, -360.0, 800.0);
        assert_eq!(next_x.to_bits(), 0.0f32.to_bits());
        assert_eq!(restored_y, -360.0);
    }
}
