use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::drag_drop::{
    can_accept_filter_drop, resolve_drop_position_from_bounds, DraggedFilterRuleView,
};
use crate::components::tooltip::render_tooltip;
pub use crate::theme::rgba_to_rgb24;
use crate::theme::Theme;
use crate::types::{DraggedFilterRule, DropPosition, FilterPanelPosition, InputFocusTarget};
use crate::workspace::{compute_drop_target_index, LogAnalysisWorkspace};

/// Filters `rules` by `raw_query` using `.trim().to_lowercase()`, matching the DnD filter gate.
pub fn filter_matching_rules<'a>(
    rules: &'a [loganalysis_core::FilterRule],
    raw_query: &str,
) -> Vec<(usize, &'a loganalysis_core::FilterRule)> {
    let search_q = raw_query.trim().to_lowercase();
    rules
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            if search_q.is_empty() {
                true
            } else {
                r.text.to_lowercase().contains(&search_q)
            }
        })
        .collect()
}

/// Resolved visual styling and contrast telemetry for a single Filter Dock row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterRowStyle {
    pub outer_bg: Rgba,
    pub strip_bg: Rgba,
    pub strip_fg: Rgba,
    pub left_accent_bar: Option<Rgba>,
    pub has_custom_bg: bool,
    pub contrast_level: loganalysis_core::ContrastLevel,
    pub contrast_ratio: f64,
    pub show_low_contrast_hint: bool,
}

/// Resolves WYSIWYG row colors, inactive contrast protection, exclude accenting,
/// and low-contrast telemetry for a filter rule in the Filter Dock.
pub fn resolve_filter_row_style(
    rule: &loganalysis_core::FilterRule,
    theme: Theme,
) -> FilterRowStyle {
    let bg_opt = loganalysis_core::parse_color_spec(&rule.bg_color, true);
    let fg_opt = loganalysis_core::parse_color_spec(&rule.text_color, false);
    let has_custom_bg = bg_opt.is_some();

    let outer_bg = if rule.active {
        theme.bg_card
    } else {
        theme.bg_panel
    };

    let strip_bg = if rule.active {
        if let Some(hex) = bg_opt {
            rgb(hex)
        } else if rule.exclude {
            theme.bg_dark.blend(Rgba {
                a: 0.14,
                ..theme.error_red
            })
        } else {
            theme.bg_dark
        }
    } else if let Some(hex) = bg_opt {
        theme.bg_panel.blend(Rgba {
            a: 0.28,
            ..rgb(hex)
        })
    } else if rule.exclude {
        theme.bg_dark.blend(Rgba {
            a: 0.06,
            ..theme.error_red
        })
    } else {
        theme.bg_panel
    };

    let strip_fg = if rule.active {
        fg_opt.map(rgb).unwrap_or(theme.text_primary)
    } else {
        let candidate_fg = if let Some(fg_hex) = fg_opt {
            theme.text_muted.blend(Rgba {
                a: 0.65,
                ..rgb(fg_hex)
            })
        } else {
            theme.text_muted
        };
        let bg_rgb24 = rgba_to_rgb24(strip_bg);
        if loganalysis_core::contrast_ratio(bg_rgb24, rgba_to_rgb24(candidate_fg)) >= 3.0 {
            candidate_fg
        } else {
            [theme.text_primary, rgb(0xffffff), rgb(0x000000)]
                .into_iter()
                .max_by(|a, b| {
                    let ca = loganalysis_core::contrast_ratio(bg_rgb24, rgba_to_rgb24(*a));
                    let cb = loganalysis_core::contrast_ratio(bg_rgb24, rgba_to_rgb24(*b));
                    ca.total_cmp(&cb)
                })
                .unwrap_or(theme.text_primary)
        }
    };

    let left_accent_bar = if rule.exclude {
        Some(theme.error_red)
    } else {
        None
    };

    let (contrast_ratio, contrast_level) =
        loganalysis_core::evaluate_contrast(rgba_to_rgb24(strip_bg), rgba_to_rgb24(strip_fg));

    let show_low_contrast_hint = rule.active
        && !rule.exclude
        && (bg_opt.is_some() || fg_opt.is_some())
        && contrast_level == loganalysis_core::ContrastLevel::Critical;

    FilterRowStyle {
        outer_bg,
        strip_bg,
        strip_fg,
        left_accent_bar,
        has_custom_bg,
        contrast_level,
        contrast_ratio,
        show_low_contrast_hint,
    }
}

/// Height in logical pixels of the Filter Dock tab bar (Bar 1).
pub const FILTER_DOCK_TAB_BAR_HEIGHT_PX: f32 = 28.0;
/// Height in logical pixels of the Filter Dock unified search + add toolbar (Bar 2).
pub const FILTER_DOCK_TOOLBAR_HEIGHT_PX: f32 = 28.0;
/// Fixed height in logical pixels of each flat dense filter rule row.
pub const FILTER_ROW_HEIGHT_PX: f32 = 24.0;
/// Vertical padding in logical pixels around each filter rule slot.
pub const FILTER_ROW_SLOT_PY_PX: f32 = 0.0;
/// Extra top padding in logical pixels above the first filter rule slot.
pub const FILTER_ROW_FIRST_EXTRA_TOP_PX: f32 = 0.0;
/// Horizontal padding in logical pixels around each filter rule slot.
pub const FILTER_ROW_SLOT_PX: f32 = 0.0;

/// Folds a 128-bit rule UUID into a stable 64-bit `ElementId` key across reorders.
#[inline]
pub fn filter_rule_element_key(rule_id: loganalysis_core::uuid::Uuid) -> u64 {
    let raw = rule_id.as_u128();
    (raw as u64) ^ ((raw >> 64) as u64)
}

/// Returns whether inline hover actions (`✎` / `✕`) should be revealed for a filter row.
#[inline]
pub fn should_show_filter_row_hover_actions(
    hovered_rule_id: Option<loganalysis_core::uuid::Uuid>,
    rule_id: loganalysis_core::uuid::Uuid,
    is_internal_rule_drag: bool,
) -> bool {
    !is_internal_rule_drag && hovered_rule_id == Some(rule_id)
}

/// Returns whether the inline Edit (`✎`) button should be rendered for the current dock geometry.
#[inline]
pub fn should_show_inline_edit_button(is_bottom_dock: bool, dock_width: f32) -> bool {
    is_bottom_dock || dock_width >= 230.0
}

/// Returns whether compact row spacing should be used in narrow Left Dock widths (< 230px).
#[inline]
pub fn is_compact_filter_row(is_bottom_dock: bool, dock_width: f32) -> bool {
    !is_bottom_dock && dock_width < 230.0
}

/// Returns horizontal slot padding in logical pixels for the current dock geometry.
#[inline]
pub(super) fn filter_row_slot_px(_is_bottom_dock: bool, _dock_width: f32) -> f32 {
    FILTER_ROW_SLOT_PX
}

pub(super) fn render_filter_rule_search_box(
    workspace: &LogAnalysisWorkspace,
    input_id: &'static str,
    clear_id: &'static str,
    height_px: f32,
    width_px: Option<f32>,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Stateful<Div> {
    let theme = workspace.theme;
    div()
        .id(input_id)
        .h(px(height_px))
        .when_some(width_px, |s, w| s.w(px(w)))
        .when(width_px.is_none(), |s| s.w_full())
        .px(px(6.0))
        .rounded_sm()
        .bg(theme.bg_dark)
        .border_1()
        .border_color(theme.border_subtle)
        .text_size(px(11.0))
        .text_color(theme.text_primary)
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.input_focus = InputFocusTarget::FilterRuleSearch;
                        let fh = this.filter_rule_input.read(cx).focus_handle.clone();
                        window.focus(&fh, cx);
                    }),
                )
                .child(workspace.filter_rule_input.clone()),
        )
        .children(if !workspace.filters.search_query.is_empty() {
            Some(
                div()
                    .id(clear_id)
                    .px(px(3.0))
                    .py(px(0.0))
                    .cursor_pointer()
                    .text_size(px(10.0))
                    .text_color(theme.text_muted)
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.filter_rule_input
                            .update(cx, |inp, cx| inp.set_text("", cx));
                        this.filters.clear_search_query();
                        cx.notify();
                    }))
                    .child("✕"),
            )
        } else {
            None
        })
}

pub(super) struct FilterRuleSlotProps<'a> {
    pub vis_idx: usize,
    pub r_idx: usize,
    pub rule: &'a loganalysis_core::FilterRule,
    pub total_rules: usize,
    pub is_filtering_rules: bool,
    pub is_internal_rule_drag: bool,
    pub is_compact: bool,
    pub show_edit_btn: bool,
}

pub(super) fn render_filter_rule_slot(
    workspace: &LogAnalysisWorkspace,
    props: FilterRuleSlotProps<'_>,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> AnyElement {
    let FilterRuleSlotProps {
        vis_idx,
        r_idx,
        rule,
        total_rules,
        is_filtering_rules,
        is_internal_rule_drag,
        is_compact,
        show_edit_btn,
    } = props;
    let theme = workspace.theme;
    let active_tab_index = workspace.filters.active_tab_index;
    let rule_id = rule.id;
    let key = filter_rule_element_key(rule_id);
    let slot_id = ElementId::NamedInteger("filter-row-slot".into(), key);
    let row_id = ElementId::NamedInteger("filter-row".into(), key);
    let grip_id = ElementId::NamedInteger("drag-rule-grip".into(), key);
    let chk_id = ElementId::NamedInteger("chk-rule".into(), key);
    let strip_id = ElementId::NamedInteger("pattern-strip".into(), key);
    let contrast_warn_id = ElementId::NamedInteger("contrast-warn".into(), key);
    let edit_id = ElementId::NamedInteger("edit-rule".into(), key);
    let del_id = ElementId::NamedInteger("del-rule".into(), key);
    let row_group: SharedString = format!("filter-row-group-{key}").into();

    let count = workspace
        .filter_result
        .as_ref()
        .map(|r| r.count_for_rule(&rule.id))
        .unwrap_or(0);
    let is_active = rule.active;
    let is_exclude = rule.exclude;
    let is_regex = rule.regex;
    let style = resolve_filter_row_style(rule, theme);
    let slot_px = filter_row_slot_px(
        workspace.filter_dock.position == FilterPanelPosition::Bottom,
        workspace.filter_dock.width,
    );
    let show_hover_actions = should_show_filter_row_hover_actions(
        workspace.filters.hovered_rule_id,
        rule_id,
        is_internal_rule_drag,
    );

    let drop_pos_for_slot = if is_internal_rule_drag && !is_filtering_rules {
        workspace.filters.drag_drop_target.and_then(|target| {
            if target.target_row_index != r_idx {
                return None;
            }
            let src = workspace.filters.dragging_rule_index?;
            compute_drop_target_index(src, r_idx, target.position, total_rules)?;
            Some(target.position)
        })
    } else {
        None
    };

    let is_drag_source =
        is_internal_rule_drag && workspace.filters.dragging_rule_index == Some(r_idx);

    let row_bounds_cell = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let cell_for_prepaint = row_bounds_cell.clone();
    let cell_for_drop = row_bounds_cell;

    let workspace_weak = cx.entity().downgrade();
    let drag_payload = DraggedFilterRule {
        tab_index: active_tab_index,
        source_index: r_idx,
        rule_id,
        pattern: rule.text.clone().into(),
        is_exclude,
        bg_color: rule.bg_color.clone(),
        text_color: rule.text_color.clone(),
    };

    let grip_el = div()
        .id(grip_id)
        .w(px(if is_compact { 10.0 } else { 12.0 }))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .text_size(px(10.0))
        .text_color(theme.text_muted)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .when(is_filtering_rules, |s| {
            s.opacity(0.25)
                .tooltip(render_tooltip("Clear search to reorder rules", None, theme))
        })
        .when(!is_filtering_rules, |s| {
            s.opacity(0.35)
                .group_hover(row_group.clone(), |h| h.opacity(0.95))
                .cursor(CursorStyle::OpenHand)
                .hover(move |h| h.text_color(theme.text_primary))
                .tooltip(render_tooltip("Drag to reorder rule", None, theme))
                .on_drag(drag_payload, move |payload, _offset, window, cx| {
                    let _ = workspace_weak.update(cx, |ws, cx| {
                        window.focus(&ws.focus_handle, cx);
                        ws.filters.dragging_rule_index = Some(payload.source_index);
                        ws.filters.hovered_rule_id = None;
                        cx.notify();
                    });
                    cx.new(|_| DraggedFilterRuleView {
                        payload: payload.clone(),
                        theme,
                    })
                })
        })
        .child("⠿");

    let checkbox_el = div()
        .id(chk_id)
        .w(px(18.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(render_tooltip(
            if is_active {
                "Disable filter rule"
            } else {
                "Enable filter rule"
            },
            None,
            theme,
        ))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, _window, cx| {
            cx.stop_propagation();
            this.toggle_rule_active(r_idx, cx);
        }))
        .child(
            div()
                .w(px(13.0))
                .h(px(13.0))
                .rounded_sm()
                .border_1()
                .border_color(if is_active {
                    theme.accent
                } else {
                    theme.border
                })
                .bg(if is_active {
                    theme.accent
                } else {
                    theme.bg_dark
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.0))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(0xffffff))
                .child(if is_active { "✓" } else { "" }),
        );

    let left_gutter_el = div()
        .h_full()
        .flex()
        .items_center()
        .flex_shrink_0()
        .pl(px(if is_compact { 2.0 } else { 4.0 }))
        .pr(px(3.0))
        .gap(px(if is_compact { 1.0 } else { 2.0 }))
        .bg(theme.bg_panel)
        .when(!style.has_custom_bg, |s| {
            s.group_hover(row_group.clone(), move |h| h.bg(theme.btn_hover))
        })
        .child(grip_el)
        .child(checkbox_el);

    let (warn_bg, warn_fg) =
        crate::theme::severity_badge_colors(Some('W'), workspace.is_dark_theme);

    let pattern_strip_el = div()
        .id(strip_id)
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_between()
        .gap_1()
        .pl(px(if is_compact { 4.0 } else { 6.0 }))
        .pr(px(if is_compact { 4.0 } else { 6.0 }))
        .bg(style.strip_bg)
        .border_l_1()
        .border_color(theme.border_subtle)
        .when(is_compact && style.show_low_contrast_hint, |s| {
            s.tooltip(render_tooltip(
                format!(
                    "Low text contrast ({:.1}:1) — double-click to edit",
                    style.contrast_ratio
                ),
                None,
                theme,
            ))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .font_family("monospace")
                .text_size(px(11.0))
                .text_color(style.strip_fg)
                .child(rule.text.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(if is_compact { 2.0 } else { 3.0 }))
                .when(!is_compact && style.show_low_contrast_hint, |s| {
                    s.child(
                        div()
                            .id(contrast_warn_id)
                            .flex_shrink_0()
                            .px(px(3.0))
                            .py(px(0.0))
                            .rounded_sm()
                            .bg(warn_bg)
                            .border_1()
                            .border_color(theme.warning_amber)
                            .text_size(px(9.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(warn_fg)
                            .tooltip(render_tooltip(
                                format!(
                                    "Low text contrast ({:.1}:1) — double-click to edit",
                                    style.contrast_ratio
                                ),
                                None,
                                theme,
                            ))
                            .child("⚠"),
                    )
                })
                .when(is_regex, |s| {
                    s.child(
                        div()
                            .px(px(if is_compact { 2.5 } else { 3.5 }))
                            .py(px(0.0))
                            .rounded_sm()
                            .bg(theme.bg_badge)
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(8.5))
                            .text_color(theme.accent)
                            .child(".*"),
                    )
                })
                .when(is_exclude, |s| {
                    s.child(
                        div()
                            .px(px(if is_compact { 2.5 } else { 3.5 }))
                            .py(px(0.0))
                            .rounded_sm()
                            .bg(theme.bg_badge)
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(8.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.error_red)
                            .child(if is_compact { "!" } else { "NOT" }),
                    )
                })
                .child(
                    div()
                        .px(px(if is_compact { 4.0 } else { 5.0 }))
                        .py(px(0.0))
                        .rounded_full()
                        .bg(theme.bg_badge)
                        .border_1()
                        .border_color(theme.border)
                        .font_family("monospace")
                        .text_size(px(9.5))
                        .text_color(if count > 0 {
                            theme.text_primary
                        } else {
                            theme.text_muted
                        })
                        .child(format!("{}", count)),
                ),
        );

    let right_controls_el = div()
        .h_full()
        .flex()
        .items_center()
        .flex_shrink_0()
        .px(px(3.0))
        .gap(px(2.0))
        .border_l_1()
        .border_color(theme.border_subtle)
        .bg(theme.bg_panel)
        .when(!style.has_custom_bg, |s| {
            s.group_hover(row_group.clone(), move |h| h.bg(theme.btn_hover))
        })
        .when(show_edit_btn, |s| {
            s.child(
                div()
                    .id(edit_id)
                    .px(px(3.0))
                    .py(px(1.0))
                    .rounded_sm()
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .text_color(theme.text_muted)
                    .opacity(0.75)
                    .hover(move |h| h.text_color(theme.accent).opacity(1.0))
                    .tooltip(render_tooltip("Edit filter rule", None, theme))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_edit_filter_modal(r_idx, cx);
                        let fh = this.modal_pattern_input.read(cx).focus_handle.clone();
                        window.focus(&fh, cx);
                    }))
                    .child("✎"),
            )
        })
        .child(
            div()
                .id(del_id)
                .px(px(3.0))
                .py(px(1.0))
                .rounded_sm()
                .cursor_pointer()
                .text_size(px(10.5))
                .text_color(theme.text_muted)
                .opacity(0.75)
                .hover(move |h| h.text_color(theme.error_red).opacity(1.0))
                .tooltip(render_tooltip("Delete filter rule", None, theme))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _window, cx| {
                    cx.stop_propagation();
                    this.delete_rule(r_idx, cx);
                }))
                .child("✕"),
        );

    let row_el = div()
        .id(row_id)
        .group(row_group)
        .w_full()
        .h(px(FILTER_ROW_HEIGHT_PX))
        .flex()
        .overflow_hidden()
        .bg(style.outer_bg)
        .border_b_1()
        .border_color(theme.border_subtle)
        .when(is_drag_source, |s| s.opacity(0.4))
        .hover(move |s| {
            if !style.has_custom_bg {
                s.bg(theme.btn_hover)
            } else {
                s.border_color(theme.accent)
            }
        })
        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
            let changed = if *hovered {
                if this.filters.hovered_rule_id != Some(rule_id) {
                    this.filters.hovered_rule_id = Some(rule_id);
                    true
                } else {
                    false
                }
            } else if this.filters.hovered_rule_id == Some(rule_id) {
                this.filters.hovered_rule_id = None;
                true
            } else {
                false
            };
            if changed {
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if event.standard_click() && event.click_count() == 2 {
                this.open_edit_filter_modal(r_idx, cx);
                let fh = this.modal_pattern_input.read(cx).focus_handle.clone();
                window.focus(&fh, cx);
                cx.stop_propagation();
            }
        }))
        .when_some(style.left_accent_bar, |s, bar_color| {
            s.child(div().w(px(3.0)).h_full().flex_shrink_0().bg(bar_color))
        })
        .child(left_gutter_el)
        .child(pattern_strip_el)
        .when(show_hover_actions, |s| s.child(right_controls_el));

    div()
        .relative()
        .w_full()
        .px(px(slot_px))
        .py(px(FILTER_ROW_SLOT_PY_PX))
        .when(vis_idx == 0 && FILTER_ROW_FIRST_EXTRA_TOP_PX > 0.0, |s| {
            s.pt(px(FILTER_ROW_SLOT_PY_PX + FILTER_ROW_FIRST_EXTRA_TOP_PX))
        })
        .on_children_prepainted(move |children_bounds, _window, _cx| {
            if let Some(&row_bounds) = children_bounds.first() {
                cell_for_prepaint.set(row_bounds);
            }
        })
        .id(slot_id)
        .on_drop::<DraggedFilterRule>(cx.listener(
            move |this, dragged: &DraggedFilterRule, window, cx| {
                let Some(len) = can_accept_filter_drop(this, dragged, Some((r_idx, rule_id)))
                else {
                    this.clear_filter_drag_state(cx);
                    return;
                };
                let row_bounds = cell_for_drop.get();
                let pos = if row_bounds.size.height > px(0.0) {
                    resolve_drop_position_from_bounds(window.mouse_position().y, row_bounds)
                } else {
                    DropPosition::After
                };
                if let Some(dest) = compute_drop_target_index(dragged.source_index, r_idx, pos, len)
                {
                    this.reorder_filter_rule(dragged.source_index, dest, cx);
                } else {
                    this.clear_filter_drag_state(cx);
                }
            },
        ))
        .child(row_el)
        .when_some(drop_pos_for_slot, |s, pos| {
            s.child(
                div()
                    .absolute()
                    .left(px(slot_px))
                    .right(px(slot_px))
                    .h(px(2.0))
                    .rounded_full()
                    .bg(theme.accent)
                    .when(pos == DropPosition::Before, |b| {
                        b.top(px(if vis_idx == 0 {
                            FILTER_ROW_FIRST_EXTRA_TOP_PX
                        } else {
                            0.0
                        }))
                    })
                    .when(pos == DropPosition::After, |b| b.bottom(px(0.0))),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        filter_matching_rules, filter_rule_element_key, is_compact_filter_row,
        resolve_filter_row_style, rgba_to_rgb24, should_show_filter_row_hover_actions,
        should_show_inline_edit_button,
    };
    use crate::theme::Theme;
    use gpui::rgb;
    use loganalysis_core::{ContrastLevel, FilterRule};

    #[test]
    fn test_resolve_filter_row_style_none_and_default_colors() {
        for theme in [Theme::dark(), Theme::light()] {
            for (bg_color, text_color) in [("None", "Default"), ("", ""), ("none", "None")] {
                let rule = FilterRule {
                    text: "ActivityManager".into(),
                    bg_color: bg_color.into(),
                    text_color: text_color.into(),
                    active: true,
                    exclude: false,
                    ..Default::default()
                };
                let style = resolve_filter_row_style(&rule, theme);
                assert_eq!(style.strip_bg, theme.bg_dark);
                assert_eq!(style.strip_fg, theme.text_primary);
                assert!(!style.has_custom_bg);
                assert!(style.left_accent_bar.is_none());
                assert!(!style.show_low_contrast_hint);
            }
        }
    }

    #[test]
    fn test_resolve_filter_row_style_wysiwyg_matches_log_view() {
        for theme in [Theme::dark(), Theme::light()] {
            let rule = FilterRule {
                text: "Fatal".into(),
                bg_color: "Red".into(),
                text_color: "Default".into(),
                active: true,
                exclude: false,
                ..Default::default()
            };
            let style = resolve_filter_row_style(&rule, theme);
            let expected_bg = rgb(loganalysis_core::parse_color_spec("Red", true).unwrap());
            assert_eq!(style.strip_bg, expected_bg);
            assert_eq!(style.strip_fg, theme.text_primary);
            assert!(style.has_custom_bg);
        }
    }

    #[test]
    fn test_resolve_filter_row_style_inactive_yellow_black_contrast_regression() {
        let rule = FilterRule {
            text: "Exception".into(),
            bg_color: "Yellow".into(),
            text_color: "Black".into(),
            active: false,
            exclude: false,
            ..Default::default()
        };
        for theme in [Theme::dark(), Theme::light()] {
            let style = resolve_filter_row_style(&rule, theme);
            assert!(
                style.contrast_ratio >= 3.0,
                "Inactive Yellow/Black rule contrast {:.2}:1 must stay >= 3.0:1",
                style.contrast_ratio
            );
            assert!(!style.show_low_contrast_hint);
        }
    }

    #[test]
    fn test_resolve_filter_row_style_exclude_tint_and_accent() {
        for theme in [Theme::dark(), Theme::light()] {
            let active_rule = FilterRule {
                text: "Noise".into(),
                bg_color: "None".into(),
                text_color: "Default".into(),
                active: true,
                exclude: true,
                ..Default::default()
            };
            let active_style = resolve_filter_row_style(&active_rule, theme);
            assert_eq!(active_style.left_accent_bar, Some(theme.error_red));
            assert!(!active_style.has_custom_bg);
            assert_ne!(active_style.strip_bg, theme.bg_dark);
            assert_eq!(
                active_style.strip_bg,
                theme.bg_dark.blend(gpui::Rgba {
                    a: 0.14,
                    ..theme.error_red
                })
            );
            assert!(!active_style.show_low_contrast_hint);

            let inactive_rule = FilterRule {
                active: false,
                ..active_rule
            };
            let inactive_style = resolve_filter_row_style(&inactive_rule, theme);
            assert_eq!(inactive_style.left_accent_bar, Some(theme.error_red));
            assert_eq!(
                inactive_style.strip_bg,
                theme.bg_dark.blend(gpui::Rgba {
                    a: 0.06,
                    ..theme.error_red
                })
            );
        }
    }

    #[test]
    fn test_resolve_filter_row_style_low_contrast_hint() {
        let dark = Theme::dark();
        let low_contrast_rule = FilterRule {
            text: "DarkOnDark".into(),
            bg_color: "None".into(),
            text_color: "Black".into(),
            active: true,
            exclude: false,
            ..Default::default()
        };
        let style = resolve_filter_row_style(&low_contrast_rule, dark);
        assert_eq!(style.contrast_level, ContrastLevel::Critical);
        assert!(style.contrast_ratio < 3.0);
        assert!(style.show_low_contrast_hint);
        assert_eq!(rgba_to_rgb24(style.strip_fg), 0x000000);
    }

    #[test]
    fn test_filter_rule_element_key_and_compact_thresholds() {
        let r1 = FilterRule::default();
        let r2 = FilterRule::default();
        assert_ne!(
            filter_rule_element_key(r1.id),
            filter_rule_element_key(r2.id)
        );
        assert_eq!(
            filter_rule_element_key(r1.id),
            filter_rule_element_key(r1.id)
        );

        assert!(is_compact_filter_row(false, 180.0));
        assert!(is_compact_filter_row(false, 229.9));
        assert!(!is_compact_filter_row(false, 230.0));
        assert!(!is_compact_filter_row(false, 310.0));

        assert!(!should_show_inline_edit_button(false, 180.0));
        assert!(!should_show_inline_edit_button(false, 229.9));
        assert!(should_show_inline_edit_button(false, 230.0));
        assert!(should_show_inline_edit_button(false, 310.0));

        assert!(!is_compact_filter_row(true, 180.0));
        assert!(should_show_inline_edit_button(true, 180.0));
    }

    #[test]
    fn test_resolve_filter_row_style_light_vs_dark_neutral_strip_and_inactive() {
        for theme in [Theme::dark(), Theme::light()] {
            let active_neutral = FilterRule {
                text: "Neutral".into(),
                bg_color: "None".into(),
                text_color: "Default".into(),
                active: true,
                exclude: false,
                ..Default::default()
            };
            let active_style = resolve_filter_row_style(&active_neutral, theme);
            assert_eq!(active_style.outer_bg, theme.bg_card);
            assert_eq!(active_style.strip_bg, theme.bg_dark);
            assert_eq!(active_style.strip_fg, theme.text_primary);
            assert!(!active_style.has_custom_bg);
            assert!(!active_style.show_low_contrast_hint);

            let inactive_neutral = FilterRule {
                active: false,
                ..active_neutral
            };
            let inactive_style = resolve_filter_row_style(&inactive_neutral, theme);
            assert_eq!(inactive_style.outer_bg, theme.bg_panel);
            assert_eq!(inactive_style.strip_bg, theme.bg_panel);
            assert_eq!(inactive_style.strip_fg, theme.text_muted);
            assert!(!inactive_style.has_custom_bg);
            assert!(!inactive_style.show_low_contrast_hint);
        }

        let light = Theme::light();
        assert_ne!(light.bg_dark, light.bg_panel);
        assert_eq!(light.bg_card, light.bg_dark);
    }

    #[test]
    fn test_resolve_filter_row_style_low_contrast_and_exclude_variants() {
        let light = Theme::light();
        let light_low_contrast = FilterRule {
            text: "LightOnLight".into(),
            bg_color: "None".into(),
            text_color: "White".into(),
            active: true,
            exclude: false,
            ..Default::default()
        };
        let light_style = resolve_filter_row_style(&light_low_contrast, light);
        assert_eq!(light_style.contrast_level, ContrastLevel::Critical);
        assert!(light_style.contrast_ratio < 3.0);
        assert!(light_style.show_low_contrast_hint);
        assert_eq!(rgba_to_rgb24(light_style.strip_fg), 0xffffff);

        let dark = Theme::dark();
        let exclude_low_contrast = FilterRule {
            text: "ExcludedDark".into(),
            bg_color: "None".into(),
            text_color: "Black".into(),
            active: true,
            exclude: true,
            ..Default::default()
        };
        let excl_style = resolve_filter_row_style(&exclude_low_contrast, dark);
        assert_eq!(excl_style.left_accent_bar, Some(dark.error_red));
        assert!(!excl_style.show_low_contrast_hint);

        let exclude_custom_bg = FilterRule {
            text: "ExcludedRed".into(),
            bg_color: "Red".into(),
            text_color: "White".into(),
            active: true,
            exclude: true,
            ..Default::default()
        };
        let excl_custom_style = resolve_filter_row_style(&exclude_custom_bg, dark);
        assert!(excl_custom_style.has_custom_bg);
        assert_eq!(
            excl_custom_style.strip_bg,
            rgb(loganalysis_core::parse_color_spec("Red", true).unwrap())
        );
        assert_eq!(excl_custom_style.left_accent_bar, Some(dark.error_red));

        let inactive_white_on_white = FilterRule {
            text: "DimWhite".into(),
            bg_color: "White".into(),
            text_color: "White".into(),
            active: false,
            exclude: false,
            ..Default::default()
        };
        for theme in [dark, light] {
            let style = resolve_filter_row_style(&inactive_white_on_white, theme);
            assert!(
                style.contrast_ratio >= 3.0,
                "Inactive White/White contrast {:.2}:1 must stay >= 3.0:1",
                style.contrast_ratio
            );
            assert!(!style.show_low_contrast_hint);
        }
    }

    #[test]
    fn test_filter_matching_rules_trims_whitespace_consistently_with_dnd_gate() {
        let rules = vec![
            FilterRule {
                text: "FATAL error".into(),
                ..Default::default()
            },
            FilterRule {
                text: "ActivityManager".into(),
                ..Default::default()
            },
            FilterRule {
                text: "FatalException".into(),
                ..Default::default()
            },
        ];

        for empty_or_ws in ["", "   ", " \t\n "] {
            let matched = filter_matching_rules(&rules, empty_or_ws);
            let indices: Vec<usize> = matched.iter().map(|(i, _)| *i).collect();
            assert_eq!(
                indices,
                vec![0, 1, 2],
                "query {empty_or_ws:?} must keep all rules"
            );
        }

        let matched_fatal = filter_matching_rules(&rules, "  fatal  ");
        let fatal_indices: Vec<usize> = matched_fatal.iter().map(|(i, _)| *i).collect();
        assert_eq!(fatal_indices, vec![0, 2]);

        let matched_am = filter_matching_rules(&rules, "\tactivitymanager\n");
        assert_eq!(matched_am.len(), 1);
        assert_eq!(matched_am[0].0, 1);

        assert!(filter_matching_rules(&rules, "  nonexistent  ").is_empty());
    }

    #[test]
    fn test_should_show_filter_row_hover_actions() {
        let rule_a = FilterRule::default().id;
        let rule_b = FilterRule::default().id;

        assert!(!should_show_filter_row_hover_actions(None, rule_a, false));
        assert!(!should_show_filter_row_hover_actions(
            Some(rule_b),
            rule_a,
            false
        ));
        assert!(should_show_filter_row_hover_actions(
            Some(rule_a),
            rule_a,
            false
        ));
        assert!(!should_show_filter_row_hover_actions(
            Some(rule_a),
            rule_a,
            true
        ));
    }
}
