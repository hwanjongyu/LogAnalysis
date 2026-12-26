mod color_picker;
mod pattern_field;

use gpui::*;
use loganalysis_core::{evaluate_contrast, parse_color_spec, ContrastLevel};

use crate::types::InputFocusTarget;
use crate::workspace::LogAnalysisWorkspace;

pub use color_picker::{
    bg_color_section_label, fg_color_section_label, fg_swatch_backing_rgb,
    format_hex_input_for_color_spec, format_swatch_tooltip, is_swatch_selected,
    parse_custom_hex_input, swatch_checkmark_rgb, swatch_element_id, HexInputParse,
    BG_PALETTE_SWATCHES, FG_PALETTE_SWATCHES,
};
pub use pattern_field::truncate_suggestion_label;

use color_picker::{render_bg_color_section, render_fg_color_section};
use pattern_field::{render_pattern_field, render_pattern_suggestions};

/// Built-in quick filter rule presets `(label, pattern, bg_color, fg_color)`.
pub const QUICK_FILTER_PRESETS: &[(&str, &str, &str, &str)] = &[
    ("🔴 ERROR", "error", "Red", "DarkRed"),
    ("🟡 WARN", "warn", "Orange", "Black"),
    ("🔵 INFO", "info", "Blue", "DarkBlue"),
    ("🟣 DEBUG", "debug", "Purple", "Purple"),
    ("⚪ TRACE", "trace", "Gray", "Black"),
    ("⚡ FATAL", "fatal", "Salmon", "DarkRed"),
    ("✓ SUCCESS", "success", "Green", "DarkGreen"),
    (
        "⚙ ActivityTaskManager",
        "ActivityTaskManager",
        "Cyan",
        "Black",
    ),
    ("⚙ System", "System", "Blue", "DarkBlue"),
];

/// Cycles keyboard focus across the Filter Rule Editor modal's text fields (`Pattern`, `BG Hex`, `FG Hex`).
pub fn cycle_modal_focus_target(current: InputFocusTarget, shift: bool) -> InputFocusTarget {
    if shift {
        match current {
            InputFocusTarget::ModalPattern => InputFocusTarget::ModalFgHex,
            InputFocusTarget::ModalFgHex => InputFocusTarget::ModalBgHex,
            InputFocusTarget::ModalBgHex => InputFocusTarget::ModalPattern,
            _ => InputFocusTarget::ModalFgHex,
        }
    } else {
        match current {
            InputFocusTarget::ModalPattern => InputFocusTarget::ModalBgHex,
            InputFocusTarget::ModalBgHex => InputFocusTarget::ModalFgHex,
            InputFocusTarget::ModalFgHex => InputFocusTarget::ModalPattern,
            _ => InputFocusTarget::ModalBgHex,
        }
    }
}

pub fn render_filter_edit_modal(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.filters.edit_modal.is_open {
        return None;
    }

    let theme = workspace.theme;
    let is_edit = workspace.filters.edit_modal.editing_index.is_some();
    let modal_pattern = workspace.modal_pattern_input.read(cx).text();
    let is_reg = workspace.filters.edit_modal.is_regex;
    let is_cs = workspace.filters.edit_modal.is_case_sensitive;
    let is_ex = workspace.filters.edit_modal.is_exclude;
    let bg_name = workspace.filters.edit_modal.bg_color_name.clone();
    let fg_name = workspace.filters.edit_modal.fg_color_name.clone();
    let is_modal_focused = workspace.input_focus == InputFocusTarget::ModalPattern;
    let suggestion_index = workspace.filters.edit_modal.suggestion_index;
    let suggestion_dropdown = render_pattern_suggestions(workspace, suggestion_index, cx);

    // WCAG 2.1 Contrast Calculation with Theme Fallbacks for None / Default
    let effective_bg = crate::theme::rgba_to_rgb24(theme.bg_dark);
    let effective_fg = crate::theme::rgba_to_rgb24(theme.text_primary);

    let bg_hex = parse_color_spec(&bg_name, true).unwrap_or(effective_bg);
    let fg_hex = parse_color_spec(&fg_name, false).unwrap_or(effective_fg);
    let (ratio, contrast_level) = evaluate_contrast(bg_hex, fg_hex);

    let preview_bg = parse_color_spec(&bg_name, true)
        .map(rgb)
        .unwrap_or(theme.bg_dark);
    let preview_fg = parse_color_spec(&fg_name, false)
        .map(rgb)
        .unwrap_or(theme.text_primary);

    Some(
        div()
            .id("modal-overlay-filter-edit")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x000000aa))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("modal-card-filter-edit")
                    .occlude()
                    .w(px(520.0))
                    .bg(theme.bg_panel)
                    .border_1()
                    .border_color(theme.border)
                    .rounded_xl()
                    .shadow_xl()
                    .overflow_hidden()
                    .child(div().h(px(1.0)).w_full().bg(theme.border_highlight))
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    // Modal Header
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(15.0))
                                    .child(if is_edit {
                                        "Edit Filter Rule"
                                    } else {
                                        "New Filter Rule"
                                    }),
                            )
                            .child(
                                div()
                                    .id("btn-modal-close-x")
                                    .cursor_pointer()
                                    .text_size(px(14.0))
                                    .text_color(theme.text_muted)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.close_filter_modal(cx);
                                        cx.stop_propagation();
                                    }))
                                    .child("✕"),
                            ),
                    )
                    // Interactive Pattern Input Field
                    .child(render_pattern_field(
                        workspace,
                        is_modal_focused,
                        &modal_pattern,
                        suggestion_dropdown,
                        cx,
                    ))
                    // Rule Flags: Exclude, Regex, Case Sensitive
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .py(px(4.0))
                            .child(
                                div()
                                    .id("chk-modal-exclude")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.filters.edit_modal.is_exclude =
                                            !this.filters.edit_modal.is_exclude;
                                        this.input_focus = InputFocusTarget::ModalPattern;
                                        window.focus(
                                            &this.modal_pattern_input.read(cx).focus_handle,
                                        );
                                        cx.stop_propagation();
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(if is_ex {
                                                theme.error_red
                                            } else {
                                                theme.bg_dark
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(10.0))
                                            .text_color(theme.on_error)
                                            .child(if is_ex { "✓" } else { "" }),
                                    )
                                    .child(div().text_size(px(11.5)).child("Exclude (NOT)")),
                            )
                            .child(
                                div()
                                    .id("chk-modal-regex")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.filters.edit_modal.is_regex =
                                            !this.filters.edit_modal.is_regex;
                                        this.filters.edit_modal.pattern_error = None;
                                        this.input_focus = InputFocusTarget::ModalPattern;
                                        window.focus(
                                            &this.modal_pattern_input.read(cx).focus_handle,
                                        );
                                        cx.stop_propagation();
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(if is_reg {
                                                theme.accent
                                            } else {
                                                theme.bg_dark
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(10.0))
                                            .text_color(rgb(0xffffff))
                                            .child(if is_reg { "✓" } else { "" }),
                                    )
                                    .child(div().text_size(px(11.5)).child("Regex")),
                            )
                            .child(
                                div()
                                    .id("chk-modal-case")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.filters.edit_modal.is_case_sensitive =
                                            !this.filters.edit_modal.is_case_sensitive;
                                        this.filters.edit_modal.pattern_error = None;
                                        this.input_focus = InputFocusTarget::ModalPattern;
                                        window.focus(
                                            &this.modal_pattern_input.read(cx).focus_handle,
                                        );
                                        cx.stop_propagation();
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(if is_cs {
                                                theme.accent
                                            } else {
                                                theme.bg_dark
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(10.0))
                                            .text_color(rgb(0xffffff))
                                            .child(if is_cs { "✓" } else { "" }),
                                    )
                                    .child(div().text_size(px(11.5)).child("Case Sensitive")),
                            ),
                    )
                    // Highlight Color Swatches with WCAG 2.1 Contrast Indicator
                    // Live Preview Box + WCAG Contrast Badge
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_muted)
                                            .child("Live Style Preview:"),
                                    )
                                    .child(
                                        // Real-time WCAG 2.1 Contrast Badge
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded_md()
                                            .bg(match contrast_level {
                                                ContrastLevel::Pass => theme.success_green,
                                                ContrastLevel::Warning => theme.warning_amber,
                                                ContrastLevel::Critical => theme.error_red,
                                            })
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(match contrast_level {
                                                ContrastLevel::Pass => theme.on_success,
                                                ContrastLevel::Warning => rgb(0x000000),
                                                ContrastLevel::Critical => theme.on_error,
                                            })
                                            .child(format!(
                                                "WCAG {:.1}:1 ({})",
                                                ratio,
                                                match contrast_level {
                                                    ContrastLevel::Pass => "PASS",
                                                    ContrastLevel::Warning => "WARN",
                                                    ContrastLevel::Critical => "FAIL",
                                                }
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id("modal-preview-box")
                                    .w_full()
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded_md()
                                    .bg(preview_bg)
                                    .text_color(preview_fg)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .font_family("monospace")
                                    .text_size(px(11.5))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(if modal_pattern.trim().is_empty() {
                                        "2026-11-03 15:40:00.123 [Sample Log] Process started successfully".to_string()
                                    } else {
                                        format!("2026-11-03 15:40:00.123 [Sample Log] Found: {}", modal_pattern)
                                    }),
                            ),
                    )
                    // Background Color Swatches (2 rows x 12 columns) + Custom #RRGGBB Hex Input
                    .child(render_bg_color_section(workspace, cx))
                    // Text / Foreground Color Swatches (2 rows x 12 columns) + Custom #RRGGBB Hex Input
                    .child(render_fg_color_section(workspace, cx))
                    // Quick Pattern Presets
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child("Quick Presets:"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .children(
                                        QUICK_FILTER_PRESETS
                                            .iter()
                                            .copied()
                                            .enumerate()
                                            .map(|(p_idx, (label, pat, bg, fg))| {
                                                div()
                                                    .id(ElementId::NamedInteger(
                                                        "quick-preset".into(),
                                                        p_idx as u64,
                                                    ))
                                                    .px(px(8.0))
                                                    .py(px(3.0))
                                                    .rounded_md()
                                                    .bg(theme.bg_card)
                                                    .border_1()
                                                    .border_color(theme.border_subtle)
                                                    .hover(move |s| s.bg(theme.btn_hover))
                                                    .font_family("monospace")
                                                    .text_size(px(10.5))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.filters.edit_modal.programmatic_text =
                                                                Some(pat.to_string());
                                                            this.filters.edit_modal.suggestions_open =
                                                                false;
                                                            this.filters.edit_modal.suggestion_index =
                                                                None;
                                                            this.filters.edit_modal.pattern_error =
                                                                None;
                                                            this.modal_pattern_input.update(
                                                                cx,
                                                                |input, cx| {
                                                                    input.set_text(pat, cx);
                                                                },
                                                            );
                                                            this.filters.edit_modal.bg_color_name =
                                                                bg.to_string();
                                                            this.filters.edit_modal.fg_color_name =
                                                                fg.to_string();
                                                            this.sync_modal_bg_hex_input(cx);
                                                            this.sync_modal_fg_hex_input(cx);
                                                            this.input_focus =
                                                                InputFocusTarget::ModalPattern;
                                                            window.focus(
                                                                &this
                                                                    .modal_pattern_input
                                                                    .read(cx)
                                                                    .focus_handle,
                                                            );
                                                            cx.stop_propagation();
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(label)
                                            })
                                            .collect::<Vec<_>>(),
                                    ),
                            ),
                    )
                    // Action Buttons (Cancel / Save)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .pt(px(8.0))
                            .child(
                                div()
                                    .id("btn-modal-cancel")
                                    .px(px(14.0))
                                    .py(px(6.0))
                                    .rounded_md()
                                    .bg(theme.bg_card)
                                    .hover(move |s| s.bg(theme.btn_hover))
                                    .text_size(px(11.5))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.close_filter_modal(cx);
                                        cx.stop_propagation();
                                    }))
                                    .child("Cancel")
                                    .child(crate::components::toolbar::render_kbd_badge("Esc", theme)),
                            )
                            .child(
                                div()
                                    .id("btn-modal-save")
                                    .px(px(18.0))
                                    .py(px(6.0))
                                    .rounded_md()
                                    .bg(theme.accent)
                                    .text_color(rgb(0xffffff))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.save_modal_filter(cx);
                                        cx.stop_propagation();
                                    }))
                                    .child(if is_edit { "Update Rule" } else { "Save Rule" })
                                    .child(crate::components::toolbar::render_kbd_badge_on_accent("Enter")),
                            ),
                    ),
            ),
    )
}

#[cfg(test)]
#[path = "../filter_edit_modal_tests.rs"]
mod tests;
