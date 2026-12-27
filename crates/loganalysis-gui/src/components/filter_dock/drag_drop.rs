use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::theme::Theme;
use crate::types::{DraggedFilterRule, DropPosition, FilterDropTarget};
use crate::workspace::LogAnalysisWorkspace;

/// Normalizes painted slot or tail bounds into screen-space hit-test bounds by adding
/// `scroll_offset`, trimming `slot_px` horizontal padding on both sides, and removing any
/// asymmetric `extra_top_trim_px` (such as row 0's `5.0px` extra top padding) so slot
/// midpoints align identically with their inner `filter-row` midpoints.
#[inline]
pub fn normalize_slot_hit_bounds(
    raw_bounds: Bounds<Pixels>,
    scroll_offset: Point<Pixels>,
    slot_px: f32,
    extra_top_trim_px: f32,
) -> Bounds<Pixels> {
    let trim_x = px(slot_px.max(0.0));
    let trim_top = px(extra_top_trim_px.max(0.0));
    Bounds::new(
        Point::new(
            raw_bounds.origin.x + scroll_offset.x + trim_x,
            raw_bounds.origin.y + scroll_offset.y + trim_top,
        ),
        Size::new(
            (raw_bounds.size.width - trim_x * 2.0).max(px(0.0)),
            (raw_bounds.size.height - trim_top).max(px(0.0)),
        ),
    )
}

/// Determines `Before`/`After` drop position by comparing `mouse_y` to `row_bounds` midpoint.
#[inline]
pub fn resolve_drop_position_from_bounds(
    mouse_y: Pixels,
    row_bounds: Bounds<Pixels>,
) -> DropPosition {
    let mid_y = row_bounds.origin.y + row_bounds.size.height / 2.0;
    if mouse_y < mid_y {
        DropPosition::Before
    } else {
        DropPosition::After
    }
}

/// Inclusive `[origin, origin + size]` point-in-bounds check preserving GPUI 0.2.2's
/// closed `Bounds::contains` semantics (GPUI 0.3.0 switched `Bounds::contains` to half-open
/// `[origin, origin + size)`). Keeps row-seam and outer-edge drag hit-testing unchanged.
#[inline]
fn bounds_contains_inclusive(bounds: Bounds<Pixels>, point: Point<Pixels>) -> bool {
    point.x >= bounds.origin.x
        && point.x <= bounds.origin.x + bounds.size.width
        && point.y >= bounds.origin.y
        && point.y <= bounds.origin.y + bounds.size.height
}

/// Resolves the hovered `FilterDropTarget` inside `scroll_bounds` from painted row/tail bounds.
/// Returns `None` if `pointer_pos` is outside `scroll_bounds` or in padding/scrollbar gutters.
pub fn resolve_drop_target_at_position(
    pointer_pos: Point<Pixels>,
    scroll_bounds: Bounds<Pixels>,
    row_screen_bounds: &[Bounds<Pixels>],
    tail_screen_bounds: Option<Bounds<Pixels>>,
) -> Option<FilterDropTarget> {
    if !bounds_contains_inclusive(scroll_bounds, pointer_pos) || row_screen_bounds.is_empty() {
        return None;
    }
    for (idx, bounds) in row_screen_bounds.iter().enumerate() {
        if bounds.size.width > px(0.0)
            && bounds.size.height > px(0.0)
            && bounds_contains_inclusive(*bounds, pointer_pos)
        {
            return Some(FilterDropTarget {
                target_row_index: idx,
                position: resolve_drop_position_from_bounds(pointer_pos.y, *bounds),
            });
        }
    }
    if let Some(tail_bounds) = tail_screen_bounds {
        if tail_bounds.size.width > px(0.0)
            && tail_bounds.size.height > px(0.0)
            && bounds_contains_inclusive(tail_bounds, pointer_pos)
        {
            return Some(FilterDropTarget {
                target_row_index: row_screen_bounds.len() - 1,
                position: DropPosition::After,
            });
        }
    }
    None
}

/// Computes clamped scroll offset delta when dragging near the top/bottom edge of `scroll_bounds`.
/// Uses a dynamic edge zone `min(height * 0.25, 24px)` so minimal Bottom Dock heights never overlap.
pub fn compute_drag_auto_scroll_offset(
    pointer_y: Pixels,
    scroll_bounds: Bounds<Pixels>,
    current_offset: Point<Pixels>,
    max_offset: Size<Pixels>,
) -> Option<Point<Pixels>> {
    if scroll_bounds.size.height <= px(0.0) || max_offset.height <= px(0.0) {
        return None;
    }
    let edge_zone = (scroll_bounds.size.height * 0.25).min(px(24.0));
    let step = px(12.0);
    let next_y = if pointer_y < scroll_bounds.origin.y + edge_zone {
        (current_offset.y + step).min(px(0.0))
    } else if pointer_y > scroll_bounds.bottom() - edge_zone {
        (current_offset.y - step).max(-max_offset.height)
    } else {
        return None;
    };
    if (next_y - current_offset.y).abs() > px(0.5) {
        Some(Point::new(current_offset.x, next_y))
    } else {
        None
    }
}

/// Restricts drag auto-scrolling to pointers inside `scroll_bounds` (both horizontally and
/// vertically) so dragging over adjacent log viewports never scrolls the filter list.
#[inline]
pub fn resolve_drag_auto_scroll_in_viewport(
    pointer_pos: Point<Pixels>,
    scroll_bounds: Bounds<Pixels>,
    current_offset: Point<Pixels>,
    max_offset: Size<Pixels>,
) -> Option<Point<Pixels>> {
    if !bounds_contains_inclusive(scroll_bounds, pointer_pos) {
        return None;
    }
    compute_drag_auto_scroll_offset(pointer_pos.y, scroll_bounds, current_offset, max_offset)
}

pub(super) struct DraggedFilterRuleView {
    pub(super) payload: DraggedFilterRule,
    pub(super) theme: Theme,
}

impl Render for DraggedFilterRuleView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let bg_opt = loganalysis_core::parse_color_spec(&self.payload.bg_color, true);
        let fg_opt = loganalysis_core::parse_color_spec(&self.payload.text_color, false);
        let bg = bg_opt.map(rgb).unwrap_or_else(|| {
            if self.payload.is_exclude {
                self.theme.bg_card.blend(Rgba {
                    a: 0.14,
                    ..self.theme.error_red
                })
            } else {
                self.theme.bg_card
            }
        });
        let fg = fg_opt.map(rgb).unwrap_or(self.theme.text_primary);

        div()
            .max_w(px(260.0))
            .overflow_hidden()
            .px(px(8.0))
            .py(px(3.0))
            .rounded_sm()
            .bg(bg)
            .border_1()
            .border_color(self.theme.accent)
            .shadow_lg()
            .opacity(0.92)
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.0))
                    .text_color(if bg_opt.is_some() {
                        fg
                    } else {
                        self.theme.text_muted
                    })
                    .child("⠿"),
            )
            .when(self.payload.is_exclude, |s| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .px(px(3.0))
                        .py(px(0.5))
                        .rounded_sm()
                        .bg(self.theme.bg_badge)
                        .text_size(px(8.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(self.theme.error_red)
                        .child("NOT"),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .font_family("monospace")
                    .text_size(px(11.0))
                    .text_color(fg)
                    .child(self.payload.pattern.clone()),
            )
    }
}

#[inline]
pub(super) fn has_blocking_filter_drag_overlay_flags(
    filter_edit_modal_open: bool,
    overflow_menu_open: bool,
    command_palette_open: bool,
    bookmark_drawer_open: bool,
    bookmark_note_modal_open: bool,
    adb_device_selector_open: bool,
    update_modal_open: bool,
) -> bool {
    filter_edit_modal_open
        || overflow_menu_open
        || command_palette_open
        || bookmark_drawer_open
        || bookmark_note_modal_open
        || adb_device_selector_open
        || update_modal_open
}

#[inline]
pub(super) fn has_blocking_filter_drag_overlay(workspace: &LogAnalysisWorkspace) -> bool {
    has_blocking_filter_drag_overlay_flags(
        workspace.filters.edit_modal.is_open,
        workspace.is_overflow_menu_open,
        workspace.command_palette.is_open,
        workspace.bookmarks.is_drawer_open,
        workspace.bookmarks.is_note_modal_open,
        workspace.adb.is_device_selector_open,
        workspace.updater.is_modal_open,
    )
}

pub(super) fn can_accept_filter_drop_in_tabs(
    has_blocking_overlay: bool,
    filter_search_query: &str,
    active_tab_index: usize,
    filter_tabs: &[loganalysis_core::FilterTabData],
    dragged: &DraggedFilterRule,
    target_rule: Option<(usize, loganalysis_core::uuid::Uuid)>,
) -> Option<usize> {
    if has_blocking_overlay
        || !filter_search_query.trim().is_empty()
        || dragged.tab_index != active_tab_index
    {
        return None;
    }
    let tab = filter_tabs.get(active_tab_index)?;
    if tab.filters.is_empty()
        || tab
            .filters
            .get(dragged.source_index)
            .is_none_or(|r| r.id != dragged.rule_id)
    {
        return None;
    }
    if let Some((r_idx, rule_id)) = target_rule {
        if tab.filters.get(r_idx).is_none_or(|r| r.id != rule_id) {
            return None;
        }
    }
    Some(tab.filters.len())
}

pub(super) fn can_accept_filter_drop(
    workspace: &LogAnalysisWorkspace,
    dragged: &DraggedFilterRule,
    target_rule: Option<(usize, loganalysis_core::uuid::Uuid)>,
) -> Option<usize> {
    can_accept_filter_drop_in_tabs(
        has_blocking_filter_drag_overlay(workspace),
        &workspace.filters.search_query,
        workspace.filters.active_tab_index,
        &workspace.filters.tabs,
        dragged,
        target_rule,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        can_accept_filter_drop_in_tabs, compute_drag_auto_scroll_offset,
        has_blocking_filter_drag_overlay_flags, normalize_slot_hit_bounds,
        resolve_drag_auto_scroll_in_viewport, resolve_drop_position_from_bounds,
        resolve_drop_target_at_position,
    };
    use crate::types::{DraggedFilterRule, DropPosition, FilterDropTarget};
    use gpui::{px, Bounds, Point, Size};
    use loganalysis_core::{FilterRule, FilterTabData};

    #[test]
    fn test_resolve_drop_target_at_position_and_auto_scroll() {
        let scroll_bounds = Bounds::new(
            Point::new(px(10.0), px(100.0)),
            Size::new(px(280.0), px(200.0)),
        );
        let rows = [
            Bounds::new(
                Point::new(px(18.0), px(108.0)),
                Size::new(px(254.0), px(36.0)),
            ),
            Bounds::new(
                Point::new(px(18.0), px(144.0)),
                Size::new(px(254.0), px(36.0)),
            ),
        ];
        let tail = Bounds::new(
            Point::new(px(18.0), px(180.0)),
            Size::new(px(254.0), px(120.0)),
        );

        // Direct midpoint helper
        assert_eq!(
            resolve_drop_position_from_bounds(px(120.0), rows[0]),
            DropPosition::Before
        );
        assert_eq!(
            resolve_drop_position_from_bounds(px(130.0), rows[0]),
            DropPosition::After
        );

        // Upper/lower halves of rows
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(100.0), px(115.0)),
                scroll_bounds,
                &rows,
                Some(tail)
            ),
            Some(FilterDropTarget {
                target_row_index: 0,
                position: DropPosition::Before
            })
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(100.0), px(168.0)),
                scroll_bounds,
                &rows,
                Some(tail)
            ),
            Some(FilterDropTarget {
                target_row_index: 1,
                position: DropPosition::After
            })
        );

        // Tail drop zone -> After last row
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(100.0), px(240.0)),
                scroll_bounds,
                &rows,
                Some(tail)
            ),
            Some(FilterDropTarget {
                target_row_index: 1,
                position: DropPosition::After
            })
        );

        // Left/right gutters & scrollbar gutter & outside scroll bounds -> None
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(12.0), px(120.0)),
                scroll_bounds,
                &rows,
                Some(tail)
            ),
            None
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(282.0), px(120.0)),
                scroll_bounds,
                &rows,
                Some(tail)
            ),
            None
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(100.0), px(90.0)),
                scroll_bounds,
                &rows,
                Some(tail)
            ),
            None
        );

        // Auto-scroll with minimal Bottom Dock height (e.g. 40px -> dynamic edge_zone = 10px)
        let small_scroll_bounds = Bounds::new(
            Point::new(px(0.0), px(100.0)),
            Size::new(px(300.0), px(40.0)),
        );
        let max_off = Size::new(px(0.0), px(60.0));
        // Middle of 40px viewport (y = 120) must NOT trigger edge scroll
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(120.0),
                small_scroll_bounds,
                Point::new(px(0.0), px(-20.0)),
                max_off
            ),
            None
        );
        // Top edge (y = 105 < 110) scrolls up clamped to 0.0
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(105.0),
                small_scroll_bounds,
                Point::new(px(0.0), px(-8.0)),
                max_off
            ),
            Some(Point::new(px(0.0), px(0.0)))
        );
        // Bottom edge (y = 135 > 130) scrolls down clamped to -60.0
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(135.0),
                small_scroll_bounds,
                Point::new(px(0.0), px(-55.0)),
                max_off
            ),
            Some(Point::new(px(0.0), px(-60.0)))
        );
        // Already at limit -> None
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(105.0),
                small_scroll_bounds,
                Point::new(px(0.0), px(0.0)),
                max_off
            ),
            None
        );
    }

    #[test]
    fn test_resolve_drop_position_midpoint_and_edge_geometry() {
        let row = Bounds::new(
            Point::new(px(18.0), px(108.0)),
            Size::new(px(254.0), px(36.0)),
        );
        // Exact midpoint (108 + 18 = 126) -> After; just below -> Before
        assert_eq!(
            resolve_drop_position_from_bounds(px(126.0), row),
            DropPosition::After
        );
        assert_eq!(
            resolve_drop_position_from_bounds(px(125.99), row),
            DropPosition::Before
        );
        assert_eq!(
            resolve_drop_position_from_bounds(px(108.0), row),
            DropPosition::Before
        );
        assert_eq!(
            resolve_drop_position_from_bounds(px(144.0), row),
            DropPosition::After
        );

        let zero_height_row =
            Bounds::new(Point::new(px(0.0), px(50.0)), Size::new(px(200.0), px(0.0)));
        assert_eq!(
            resolve_drop_position_from_bounds(px(50.0), zero_height_row),
            DropPosition::After
        );

        let scroll_bounds = Bounds::new(
            Point::new(px(0.0), px(100.0)),
            Size::new(px(300.0), px(400.0)),
        );
        let tail = Bounds::new(
            Point::new(px(8.0), px(200.0)),
            Size::new(px(284.0), px(200.0)),
        );
        // Empty rows must return None even when tail bounds contain the pointer
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(50.0), px(250.0)),
                scroll_bounds,
                &[],
                Some(tail),
            ),
            None
        );

        // Zero-sized row/tail bounds must be ignored
        let zero_rows = [Bounds::new(
            Point::new(px(8.0), px(110.0)),
            Size::new(px(284.0), px(0.0)),
        )];
        let zero_tail = Bounds::new(
            Point::new(px(8.0), px(110.0)),
            Size::new(px(284.0), px(0.0)),
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(50.0), px(110.0)),
                scroll_bounds,
                &zero_rows,
                Some(zero_tail),
            ),
            None
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(50.0), px(250.0)),
                scroll_bounds,
                &[row],
                None,
            ),
            None
        );

        // Tall 400px viewport caps edge_zone at 24px (not 100px = 400 * 0.25)
        let max_off = Size::new(px(0.0), px(120.0));
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(125.0),
                scroll_bounds,
                Point::new(px(0.0), px(-40.0)),
                max_off
            ),
            None
        );
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(123.0),
                scroll_bounds,
                Point::new(px(0.0), px(-40.0)),
                max_off
            ),
            Some(Point::new(px(0.0), px(-28.0)))
        );
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(475.0),
                scroll_bounds,
                Point::new(px(0.0), px(-40.0)),
                max_off
            ),
            None
        );
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(477.0),
                scroll_bounds,
                Point::new(px(0.0), px(-40.0)),
                max_off
            ),
            Some(Point::new(px(0.0), px(-52.0)))
        );
        // Zero max_offset, zero scroll height, tiny <=0.5px delta, and bottom clamp return None
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(105.0),
                scroll_bounds,
                Point::new(px(0.0), px(-10.0)),
                Size::new(px(0.0), px(0.0)),
            ),
            None
        );
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(105.0),
                Bounds::new(
                    Point::new(px(0.0), px(100.0)),
                    Size::new(px(300.0), px(0.0))
                ),
                Point::new(px(0.0), px(-10.0)),
                max_off,
            ),
            None
        );
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(105.0),
                scroll_bounds,
                Point::new(px(0.0), px(-0.5)),
                max_off,
            ),
            None
        );
        assert_eq!(
            compute_drag_auto_scroll_offset(
                px(495.0),
                scroll_bounds,
                Point::new(px(0.0), px(-120.0)),
                max_off,
            ),
            None
        );
    }

    #[test]
    fn test_has_blocking_filter_drag_overlay_and_can_accept_filter_drop() {
        assert!(!has_blocking_filter_drag_overlay_flags(
            false, false, false, false, false, false, false
        ));
        for i in 0..7 {
            assert!(has_blocking_filter_drag_overlay_flags(
                i == 0,
                i == 1,
                i == 2,
                i == 3,
                i == 4,
                i == 5,
                i == 6,
            ));
        }

        let r0 = FilterRule {
            text: "Fatal".into(),
            ..Default::default()
        };
        let r1 = FilterRule {
            text: "Exception".into(),
            ..Default::default()
        };
        let tabs = vec![
            FilterTabData {
                name: "Tab0".into(),
                enabled: true,
                filters: vec![r0.clone(), r1.clone()],
                ..Default::default()
            },
            FilterTabData {
                name: "EmptyTab".into(),
                enabled: true,
                filters: Vec::new(),
                ..Default::default()
            },
        ];
        let dragged = DraggedFilterRule {
            tab_index: 0,
            source_index: 0,
            rule_id: r0.id,
            pattern: r0.text.clone().into(),
            is_exclude: false,
            bg_color: r0.bg_color.clone(),
            text_color: r0.text_color.clone(),
        };

        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 0, &tabs, &dragged, Some((1, r1.id))),
            Some(2)
        );
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "   \t", 0, &tabs, &dragged, None),
            Some(2)
        );

        assert_eq!(
            can_accept_filter_drop_in_tabs(true, "", 0, &tabs, &dragged, Some((1, r1.id))),
            None
        );
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "Fatal", 0, &tabs, &dragged, Some((1, r1.id))),
            None
        );

        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 1, &tabs, &dragged, None),
            None
        );
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 99, &tabs, &dragged, None),
            None
        );
        let empty_tab_drag = DraggedFilterRule {
            tab_index: 1,
            ..dragged.clone()
        };
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 1, &tabs, &empty_tab_drag, None),
            None
        );

        let stale_source_idx = DraggedFilterRule {
            source_index: 5,
            ..dragged.clone()
        };
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 0, &tabs, &stale_source_idx, None),
            None
        );
        let stale_source_id = DraggedFilterRule {
            rule_id: r1.id,
            ..dragged.clone()
        };
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 0, &tabs, &stale_source_id, None),
            None
        );

        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 0, &tabs, &dragged, Some((5, r1.id))),
            None
        );
        assert_eq!(
            can_accept_filter_drop_in_tabs(false, "", 0, &tabs, &dragged, Some((1, r0.id))),
            None
        );
    }

    #[test]
    fn test_normalize_slot_hit_bounds_row0_midpoint_alignment_and_horizontal_deadzone_trim() {
        let scroll_bounds = Bounds::new(
            Point::new(px(0.0), px(100.0)),
            Size::new(px(300.0), px(300.0)),
        );
        let scroll_offset = Point::new(px(0.0), px(-10.0));

        let raw_slot_0 = Bounds::new(
            Point::new(px(0.0), px(110.0)),
            Size::new(px(300.0), px(41.0)),
        );
        let inner_row_0 = Bounds::new(
            Point::new(px(8.0), px(108.0)),
            Size::new(px(284.0), px(30.0)),
        );

        let norm_0 = normalize_slot_hit_bounds(raw_slot_0, scroll_offset, 8.0, 5.0);
        assert_eq!(norm_0.origin, Point::new(px(8.0), px(105.0)));
        assert_eq!(norm_0.size, Size::new(px(284.0), px(36.0)));

        for sample_y in [120.5_f32, 121.5, 122.9, 123.0, 124.0] {
            assert_eq!(
                resolve_drop_position_from_bounds(px(sample_y), norm_0),
                resolve_drop_position_from_bounds(px(sample_y), inner_row_0),
                "Row 0 midpoint mismatch at y={sample_y}"
            );
        }

        let raw_slot_1 = Bounds::new(
            Point::new(px(0.0), px(151.0)),
            Size::new(px(300.0), px(36.0)),
        );
        let norm_1 = normalize_slot_hit_bounds(raw_slot_1, scroll_offset, 8.0, 0.0);
        assert_eq!(norm_0.bottom(), norm_1.origin.y);

        let raw_tail = Bounds::new(
            Point::new(px(0.0), px(187.0)),
            Size::new(px(300.0), px(123.0)),
        );
        let norm_tail = normalize_slot_hit_bounds(raw_tail, scroll_offset, 8.0, 0.0);
        assert_eq!(norm_tail.origin, Point::new(px(8.0), px(177.0)));
        assert_eq!(norm_tail.size, Size::new(px(284.0), px(123.0)));

        let rows = [norm_0, norm_1];

        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(4.0), px(115.0)),
                scroll_bounds,
                &rows,
                Some(norm_tail),
            ),
            None
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(296.0), px(190.0)),
                scroll_bounds,
                &rows,
                Some(norm_tail),
            ),
            None
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(150.0), px(102.0)),
                scroll_bounds,
                &rows,
                Some(norm_tail),
            ),
            None
        );

        let narrow_norm = normalize_slot_hit_bounds(
            Bounds::new(Point::new(px(0.0), px(100.0)), Size::new(px(4.0), px(2.0))),
            Point::new(px(0.0), px(0.0)),
            4.0,
            5.0,
        );
        assert_eq!(narrow_norm.size, Size::new(px(0.0), px(0.0)));
    }

    #[test]
    fn test_resolve_drag_auto_scroll_in_viewport_requires_horizontal_containment() {
        let scroll_bounds = Bounds::new(
            Point::new(px(0.0), px(100.0)),
            Size::new(px(300.0), px(200.0)),
        );
        let current_offset = Point::new(px(0.0), px(-30.0));
        let max_offset = Size::new(px(0.0), px(120.0));

        assert_eq!(
            resolve_drag_auto_scroll_in_viewport(
                Point::new(px(450.0), px(110.0)),
                scroll_bounds,
                current_offset,
                max_offset,
            ),
            None
        );
        assert_eq!(
            resolve_drag_auto_scroll_in_viewport(
                Point::new(px(100.0), px(90.0)),
                scroll_bounds,
                current_offset,
                max_offset,
            ),
            None
        );
        assert_eq!(
            resolve_drag_auto_scroll_in_viewport(
                Point::new(px(100.0), px(110.0)),
                scroll_bounds,
                current_offset,
                max_offset,
            ),
            Some(Point::new(px(0.0), px(-18.0)))
        );
        assert_eq!(
            resolve_drag_auto_scroll_in_viewport(
                Point::new(px(100.0), px(290.0)),
                scroll_bounds,
                current_offset,
                max_offset,
            ),
            Some(Point::new(px(0.0), px(-42.0)))
        );
    }
}
