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
#[path = "scroll_math_tests.rs"]
mod tests;
