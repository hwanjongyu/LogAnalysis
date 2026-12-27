pub mod drag_drop;
pub mod rule_row;

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::components::tooltip::render_tooltip;
pub use crate::theme::rgba_to_rgb24;
use crate::types::{DraggedFilterRule, DropPosition, FilterPanelPosition};
use crate::workspace::{compute_drop_target_index, LogAnalysisWorkspace};

use drag_drop::{can_accept_filter_drop, has_blocking_filter_drag_overlay};
pub use drag_drop::{
    compute_drag_auto_scroll_offset, normalize_slot_hit_bounds,
    resolve_drag_auto_scroll_in_viewport, resolve_drop_position_from_bounds,
    resolve_drop_target_at_position,
};
pub use rule_row::{
    filter_matching_rules, filter_rule_element_key, is_compact_filter_row,
    resolve_filter_row_style, should_show_filter_row_hover_actions, should_show_inline_edit_button,
    FilterRowStyle, FILTER_DOCK_TAB_BAR_HEIGHT_PX, FILTER_DOCK_TOOLBAR_HEIGHT_PX,
    FILTER_ROW_FIRST_EXTRA_TOP_PX, FILTER_ROW_HEIGHT_PX, FILTER_ROW_SLOT_PX, FILTER_ROW_SLOT_PY_PX,
};
use rule_row::{
    filter_row_slot_px, render_filter_rule_search_box, render_filter_rule_slot, FilterRuleSlotProps,
};

/// Renders an interactive splitter/divider between Filter Dock and Log Viewport.
pub fn render_filter_dock_splitter(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let is_bottom_dock = workspace.filter_dock.position == FilterPanelPosition::Bottom;
    let is_resizing = workspace.filter_dock.is_resizing;

    div()
        .id("filter-dock-splitter")
        .when(!is_bottom_dock, |s| {
            s.w(px(4.0))
                .h_full()
                .flex_shrink_0()
                .cursor_col_resize()
                .bg(if is_resizing {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(|s| s.bg(theme.accent))
        })
        .when(is_bottom_dock, |s| {
            s.w_full()
                .h(px(4.0))
                .flex_shrink_0()
                .cursor_row_resize()
                .bg(if is_resizing {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(|s| s.bg(theme.accent))
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                if event.click_count == 2 {
                    this.reset_filter_dock_size(cx);
                } else {
                    this.start_resizing_filter_dock(event.position, cx);
                }
            }),
        )
}

/// Renders the Filter Rules Dock panel (tabs, search, and reorderable color-coded rules list).
pub fn render_filter_dock(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let is_bottom_dock = workspace.filter_dock.position == FilterPanelPosition::Bottom;
    let is_right_dock = workspace.filter_dock.position == FilterPanelPosition::Right;
    let is_compact = is_compact_filter_row(is_bottom_dock, workspace.filter_dock.width);
    let show_edit_btn = should_show_inline_edit_button(is_bottom_dock, workspace.filter_dock.width);
    let slot_px = filter_row_slot_px(is_bottom_dock, workspace.filter_dock.width);
    let is_internal_rule_drag =
        cx.has_active_drag() && workspace.filters.dragging_rule_index.is_some();

    div()
        .id("filter-panel-container")
        .bg(theme.bg_panel)
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(!is_bottom_dock, |s| {
            s.w(px(workspace.filter_dock.width))
                .h_full()
                .flex_shrink_0()
        })
        .when(is_bottom_dock, |s| {
            s.w_full().h(px(workspace.filter_dock.height)).flex_shrink_0()
        })
        // Bar 1 — Tab Bar (28px)
        .child(
            div()
                .h(px(FILTER_DOCK_TAB_BAR_HEIGHT_PX))
                .w_full()
                .bg(theme.bg_header)
                .border_b_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.0))
                .when(is_right_dock, |s| s.pr(px(8.0)))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .children(workspace.filters.tabs.iter().enumerate().map(
                            |(t_idx, tab)| {
                                let is_active_tab = t_idx == workspace.filters.active_tab_index;
                                div()
                                    .id(ElementId::NamedInteger(
                                        "tab-header-btn".into(),
                                        t_idx as u64,
                                    ))
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded_sm()
                                    .bg(if is_active_tab {
                                        theme.accent
                                    } else {
                                        theme.bg_card
                                    })
                                    .text_color(if is_active_tab {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_muted
                                    })
                                    .text_size(px(10.5))
                                    .font_weight(if is_active_tab {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(
                                        move |this, event: &ClickEvent, window, cx| {
                                            if event.standard_click() && event.click_count() == 2 {
                                                this.open_tab_rename_modal_for_index(t_idx, cx);
                                                if this.filters.is_tab_rename_modal_open {
                                                    let fh = this
                                                        .tab_rename_input
                                                        .read(cx)
                                                        .focus_handle
                                                        .clone();
                                                    window.focus(&fh, cx);
                                                }
                                            } else {
                                                this.select_tab(t_idx, cx);
                                            }
                                        },
                                    ))
                                    .child(tab.name.clone())
                            },
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            div()
                                .id("btn-add-tab")
                                .px(px(5.0))
                                .py(px(1.5))
                                .rounded_sm()
                                .bg(theme.bg_card)
                                .hover(move |s| s.bg(theme.btn_hover))
                                .tooltip(render_tooltip("Add a new filter rule tab", None, theme))
                                .text_size(px(10.0))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.add_filter_tab(cx);
                                }))
                                .child("+ Tab"),
                        )
                        .child(
                            div()
                                .id("btn-rename-tab")
                                .px(px(4.0))
                                .py(px(1.5))
                                .rounded_sm()
                                .bg(theme.bg_card)
                                .hover(move |s| s.bg(theme.btn_hover))
                                .tooltip(render_tooltip(
                                    "Rename active filter tab (Ctrl+R)",
                                    None,
                                    theme,
                                ))
                                .text_size(px(10.0))
                                .text_color(theme.text_muted)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.rename_current_tab(cx);
                                    if this.filters.is_tab_rename_modal_open {
                                        let fh = this.tab_rename_input.read(cx).focus_handle.clone();
                                        window.focus(&fh, cx);
                                    }
                                }))
                                .child("✎"),
                        )
                        .child(
                            div()
                                .id("btn-del-tab")
                                .px(px(4.0))
                                .py(px(1.5))
                                .rounded_sm()
                                .bg(theme.bg_card)
                                .hover(move |s| s.bg(theme.btn_hover))
                                .tooltip(render_tooltip(
                                    "Delete currently active tab",
                                    None,
                                    theme,
                                ))
                                .text_size(px(10.0))
                                .text_color(theme.error_red)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.delete_current_tab(cx);
                                }))
                                .child("✕"),
                        ),
                ),
        )
        // Bar 2 — Unified Search + Add Toolbar (28px)
        .child(
            div()
                .h(px(FILTER_DOCK_TOOLBAR_HEIGHT_PX))
                .w_full()
                .px(px(6.0))
                .when(is_right_dock, |s| s.pr(px(8.0)))
                .gap_1p5()
                .flex_shrink_0()
                .border_b_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .justify_between()
                .when(!is_bottom_dock, |s| {
                    s.child(div().flex_1().min_w_0().child(render_filter_rule_search_box(
                        workspace,
                        "input-filter-rule-search",
                        "btn-clear-filter-search",
                        22.0,
                        None,
                        cx,
                    )))
                })
                .when(is_bottom_dock, |s| {
                    s.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("filter-rules-heading")
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_muted)
                                    .tooltip(render_tooltip(
                                        "Last-match-wins: bottom-most matching rule takes precedence",
                                        None,
                                        theme,
                                    ))
                                    .child("FILTER RULES"),
                            )
                            .child(
                                div()
                                    .id("filter-rules-precedence-hint")
                                    .flex_shrink_0()
                                    .text_size(px(9.5))
                                    .text_color(theme.text_muted)
                                    .tooltip(render_tooltip(
                                        "Last-match-wins: bottom-most matching rule takes precedence",
                                        None,
                                        theme,
                                    ))
                                    .child("Bottom wins"),
                            )
                            .child(render_filter_rule_search_box(
                                workspace,
                                "input-filter-rule-search-inline",
                                "btn-clear-filter-search-inline",
                                22.0,
                                Some(220.0),
                                cx,
                            )),
                    )
                })
                .child(
                    div()
                        .id("btn-add-filter-rule")
                        .flex_shrink_0()
                        .h(px(22.0))
                        .px(px(7.0))
                        .rounded_sm()
                        .bg(theme.accent)
                        .hover(move |s| s.bg(theme.accent_hover))
                        .text_color(rgb(0xffffff))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .tooltip(render_tooltip(
                            "Create new filter rule",
                            Some("Ctrl+Shift+F"),
                            theme,
                        ))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_add_filter_modal(cx);
                            let fh = this.modal_pattern_input.read(cx).focus_handle.clone();
                            window.focus(&fh, cx);
                        }))
                        .child(if is_bottom_dock { "+ New Rule" } else { "+" })
                        .when(is_bottom_dock, |s| {
                            s.child(crate::components::toolbar::render_kbd_badge_on_accent(
                                "Ctrl+Shift+F",
                            ))
                        }),
                ),
        )
        // Scrollable Color-Coded Filter Rule Cards (Vertical List format)
        .child(
            div()
                .id("filter-rules-scroll")
                .flex_1()
                .overflow_y_scroll()
                .track_scroll(&workspace.filter_rules_scroll_handle)
                .flex()
                .flex_col()
                .gap_0()
                .on_drag_move::<DraggedFilterRule>(cx.listener(
                    |this, event: &DragMoveEvent<DraggedFilterRule>, _window, cx| {
                        let dragged = event.drag(cx);
                        let is_invalid_state = has_blocking_filter_drag_overlay(this)
                            || !this.filters.search_query.trim().is_empty()
                            || this.filters.dragging_rule_index.is_none()
                            || dragged.tab_index != this.filters.active_tab_index;
                        if is_invalid_state {
                            if this.filters.drag_drop_target.take().is_some() {
                                cx.notify();
                            }
                            return;
                        }

                        let Some(tab) = this.filters.active_tab() else {
                            if this.filters.drag_drop_target.take().is_some() {
                                cx.notify();
                            }
                            return;
                        };
                        let rule_count = tab.filters.len();
                        if rule_count == 0
                            || tab
                                .filters
                                .get(dragged.source_index)
                                .is_none_or(|r| r.id != dragged.rule_id)
                        {
                            if this.filters.drag_drop_target.take().is_some() {
                                cx.notify();
                            }
                            return;
                        }

                        let scroll_bounds = event.bounds;
                        let scroll_offset = this.filter_rules_scroll_handle.offset();
                        let slot_px = filter_row_slot_px(
                            this.filter_dock.position == FilterPanelPosition::Bottom,
                            this.filter_dock.width,
                        );
                        let children_count = this.filter_rules_scroll_handle.children_count();
                        let row_limit = rule_count.min(children_count);
                        let mut row_screen_bounds = Vec::with_capacity(row_limit);
                        for ix in 0..row_limit {
                            let Some(raw_bounds) =
                                this.filter_rules_scroll_handle.bounds_for_item(ix)
                            else {
                                if this.filters.drag_drop_target.take().is_some() {
                                    cx.notify();
                                }
                                return;
                            };
                            let extra_top_trim = if ix == 0 {
                                FILTER_ROW_FIRST_EXTRA_TOP_PX
                            } else {
                                0.0
                            };
                            row_screen_bounds.push(normalize_slot_hit_bounds(
                                raw_bounds,
                                scroll_offset,
                                slot_px,
                                extra_top_trim,
                            ));
                        }
                        let tail_screen_bounds = if children_count > rule_count {
                            this.filter_rules_scroll_handle
                                .bounds_for_item(rule_count)
                                .map(|raw_bounds| {
                                    normalize_slot_hit_bounds(raw_bounds, scroll_offset, slot_px, 0.0)
                                })
                        } else {
                            None
                        };

                        let next_target = resolve_drop_target_at_position(
                            event.event.position,
                            scroll_bounds,
                            &row_screen_bounds,
                            tail_screen_bounds,
                        );

                        let mut changed = false;
                        if this.filters.drag_drop_target != next_target {
                            this.filters.drag_drop_target = next_target;
                            changed = true;
                        }

                        let max_off = this.filter_rules_scroll_handle.max_offset();
                        if let Some(next_offset) = resolve_drag_auto_scroll_in_viewport(
                            event.event.position,
                            scroll_bounds,
                            scroll_offset,
                            size(max_off.x, max_off.y),
                        ) {
                            this.filter_rules_scroll_handle.set_offset(next_offset);
                            changed = true;
                        }

                        if changed {
                            cx.notify();
                        }
                    },
                ))
                .children(
                    workspace
                        .filters
                        .active_tab()
                        .map(|tab| {
                            if tab.filters.is_empty() {
                                return vec![div()
                                    .id("filter-dock-empty-state")
                                    .w_full()
                                    .py(px(24.0))
                                    .px(px(12.0))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .child(div().text_size(px(24.0)).child("🎯"))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .child("No Filter Rules"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child(
                                                "Click '+ New Rule' or select log text to filter.",
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-empty-add-rule")
                                            .mt(px(4.0))
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .rounded_md()
                                            .bg(theme.accent)
                                            .hover(move |s| s.bg(theme.accent_hover))
                                            .text_color(rgb(0xffffff))
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_add_filter_modal(cx);
                                                let fh = this
                                                    .modal_pattern_input
                                                    .read(cx)
                                                    .focus_handle
                                                    .clone();
                                                window.focus(&fh, cx);
                                            }))
                                            .child("+ Add Rule")
                                            .child(
                                                crate::components::toolbar::render_kbd_badge_on_accent(
                                                    "Ctrl+Shift+F",
                                                ),
                                            ),
                                    )
                                    .into_any_element()];
                            }

                            let is_filtering_rules =
                                !workspace.filters.search_query.trim().is_empty();
                            let total_rules = tab.filters.len();
                            let matching_rules = filter_matching_rules(
                                &tab.filters,
                                &workspace.filters.search_query,
                            );

                            if matching_rules.is_empty() {
                                return vec![div()
                                    .id("filter-dock-no-match-state")
                                    .w_full()
                                    .py(px(20.0))
                                    .px(px(8.0))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_muted)
                                            .child(format!(
                                                "No rules match \"{}\"",
                                                workspace.filters.search_query
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("btn-empty-clear-rules-search")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded_sm()
                                            .bg(theme.bg_card)
                                            .hover(move |s| s.bg(theme.btn_hover))
                                            .text_size(px(10.5))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _window, cx| {
                                                this.filter_rule_input
                                                    .update(cx, |inp, cx| inp.set_text("", cx));
                                                this.filters.clear_search_query();
                                                cx.notify();
                                            }))
                                            .child("Clear Search (✕)"),
                                    )
                                    .into_any_element()];
                            }

                            let mut elements: Vec<AnyElement> = matching_rules
                                .into_iter()
                                .enumerate()
                                .map(|(vis_idx, (r_idx, rule))| {
                                    render_filter_rule_slot(
                                        workspace,
                                        FilterRuleSlotProps {
                                            vis_idx,
                                            r_idx,
                                            rule,
                                            total_rules,
                                            is_filtering_rules,
                                            is_internal_rule_drag,
                                            is_compact,
                                            show_edit_btn,
                                        },
                                        cx,
                                    )
                                })
                                .collect();

                            elements.push(
                                div()
                                    .id("filter-rules-tail-drop")
                                    .w_full()
                                    .flex_1()
                                    .px(px(slot_px))
                                    .on_drop::<DraggedFilterRule>(cx.listener(
                                        move |this, dragged: &DraggedFilterRule, _window, cx| {
                                            let Some(len) =
                                                can_accept_filter_drop(this, dragged, None)
                                            else {
                                                this.clear_filter_drag_state(cx);
                                                return;
                                            };
                                            if let Some(dest) = compute_drop_target_index(
                                                dragged.source_index,
                                                len - 1,
                                                DropPosition::After,
                                                len,
                                            ) {
                                                this.reorder_filter_rule(
                                                    dragged.source_index,
                                                    dest,
                                                    cx,
                                                );
                                            } else {
                                                this.clear_filter_drag_state(cx);
                                            }
                                        },
                                    ))
                                    .into_any_element(),
                            );

                            elements
                        })
                        .unwrap_or_default(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{
        filter_row_slot_px, normalize_slot_hit_bounds, resolve_drop_target_at_position,
        FILTER_DOCK_TAB_BAR_HEIGHT_PX, FILTER_DOCK_TOOLBAR_HEIGHT_PX,
        FILTER_ROW_FIRST_EXTRA_TOP_PX, FILTER_ROW_HEIGHT_PX, FILTER_ROW_SLOT_PX,
        FILTER_ROW_SLOT_PY_PX,
    };
    use crate::types::{DropPosition, FilterDropTarget};
    use gpui::{px, Bounds, Point, Size};

    #[test]
    fn test_filter_dock_flat_dense_constants_and_geometry() {
        assert_eq!(FILTER_DOCK_TAB_BAR_HEIGHT_PX, 28.0);
        assert_eq!(FILTER_DOCK_TOOLBAR_HEIGHT_PX, 28.0);
        assert_eq!(FILTER_ROW_HEIGHT_PX, 24.0);
        assert_eq!(FILTER_ROW_SLOT_PY_PX, 0.0);
        assert_eq!(FILTER_ROW_FIRST_EXTRA_TOP_PX, 0.0);
        assert_eq!(FILTER_ROW_SLOT_PX, 0.0);

        for is_bottom in [false, true] {
            for width in [180.0_f32, 229.0, 230.0, 310.0] {
                assert_eq!(filter_row_slot_px(is_bottom, width), 0.0);
            }
        }

        let scroll_bounds = Bounds::new(
            Point::new(px(0.0), px(100.0)),
            Size::new(px(300.0), px(200.0)),
        );
        let scroll_offset = Point::new(px(0.0), px(-12.0));
        let slot_px = filter_row_slot_px(false, 310.0);
        let row_h = FILTER_ROW_HEIGHT_PX + FILTER_ROW_SLOT_PY_PX * 2.0;

        let raw_slot_0 = Bounds::new(
            Point::new(px(0.0), px(112.0)),
            Size::new(px(300.0), px(row_h + FILTER_ROW_FIRST_EXTRA_TOP_PX)),
        );
        let raw_slot_1 = Bounds::new(
            Point::new(px(0.0), px(112.0 + row_h + FILTER_ROW_FIRST_EXTRA_TOP_PX)),
            Size::new(px(300.0), px(row_h)),
        );

        let norm_0 = normalize_slot_hit_bounds(
            raw_slot_0,
            scroll_offset,
            slot_px,
            FILTER_ROW_FIRST_EXTRA_TOP_PX,
        );
        let norm_1 = normalize_slot_hit_bounds(raw_slot_1, scroll_offset, slot_px, 0.0);

        assert_eq!(norm_0.origin, Point::new(px(0.0), px(100.0)));
        assert_eq!(norm_0.size, Size::new(px(300.0), px(24.0)));
        assert_eq!(norm_0.bottom(), norm_1.origin.y);
        assert_eq!(norm_1.size, Size::new(px(300.0), px(24.0)));

        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(150.0), px(111.9)),
                scroll_bounds,
                &[norm_0, norm_1],
                None
            ),
            Some(FilterDropTarget {
                target_row_index: 0,
                position: DropPosition::Before
            })
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(150.0), px(112.0)),
                scroll_bounds,
                &[norm_0, norm_1],
                None
            ),
            Some(FilterDropTarget {
                target_row_index: 0,
                position: DropPosition::After
            })
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(150.0), px(124.0)),
                scroll_bounds,
                &[norm_0, norm_1],
                None
            ),
            Some(FilterDropTarget {
                target_row_index: 0,
                position: DropPosition::After
            })
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(150.0), px(125.0)),
                scroll_bounds,
                &[norm_0, norm_1],
                None
            ),
            Some(FilterDropTarget {
                target_row_index: 1,
                position: DropPosition::Before
            })
        );
        assert_eq!(
            resolve_drop_target_at_position(
                Point::new(px(150.0), px(136.0)),
                scroll_bounds,
                &[norm_0, norm_1],
                None
            ),
            Some(FilterDropTarget {
                target_row_index: 1,
                position: DropPosition::After
            })
        );
    }
}
