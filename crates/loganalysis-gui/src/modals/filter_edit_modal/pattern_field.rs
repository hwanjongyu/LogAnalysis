use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::types::InputFocusTarget;
use crate::workspace::LogAnalysisWorkspace;

/// Formats a history pattern for dropdown display, truncating very long patterns with an ellipsis.
pub fn truncate_suggestion_label(pattern: &str, max_chars: usize) -> String {
    if pattern.chars().count() <= max_chars {
        pattern.to_string()
    } else {
        let head: String = pattern.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

/// Renders the pattern history suggestion dropdown anchored below the pattern input.
pub(super) fn render_pattern_suggestions(
    workspace: &LogAnalysisWorkspace,
    selected: Option<usize>,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<AnyElement> {
    if !workspace.filters.edit_modal.suggestions_open {
        return None;
    }
    let suggestions = workspace.current_pattern_suggestions(cx);
    if suggestions.is_empty() {
        return None;
    }
    let theme = workspace.theme;
    let rows: Vec<AnyElement> = suggestions
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_sel = selected == Some(idx);
            div()
                .id(("pattern-suggestion", idx))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px(px(10.0))
                .py(px(5.0))
                .cursor_pointer()
                .font_family("monospace")
                .text_size(px(12.0))
                .text_color(theme.text_primary)
                .when(is_sel, |d| d.bg(theme.btn_hover))
                .hover(move |s| s.bg(theme.btn_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_pattern_suggestion(idx, cx);
                    this.input_focus = InputFocusTarget::ModalPattern;
                    let fh = this.modal_pattern_input.read(cx).focus_handle.clone();
                    window.focus(&fh, cx);
                    cx.stop_propagation();
                }))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(truncate_suggestion_label(&entry.pattern, 80)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .when(entry.regex, |d| d.child(".*"))
                        .when(entry.case_sensitive, |d| d.child("Aa"))
                        .child(
                            div()
                                .id(("pattern-suggestion-delete", idx))
                                .px(px(4.0))
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(move |s| s.text_color(theme.text_primary))
                                .on_click(cx.listener(move |this, _, _window, cx| {
                                    this.delete_pattern_suggestion(idx, cx);
                                    cx.stop_propagation();
                                }))
                                .child("✕"),
                        ),
                )
                .into_any_element()
        })
        .collect();

    Some(
        deferred(
            div()
                .id("pattern-suggestions-dropdown")
                .occlude()
                .absolute()
                .top(px(56.0))
                .left_0()
                .right_0()
                .bg(theme.bg_panel)
                .border_1()
                .border_color(theme.border)
                .rounded_md()
                .shadow_lg()
                .overflow_hidden()
                .flex()
                .flex_col()
                .children(rows),
        )
        .with_priority(10)
        .into_any_element(),
    )
}

/// Renders the Pattern label, input field and suggestion dropdown (boxed to bound element type depth).
pub(super) fn render_pattern_field(
    workspace: &LogAnalysisWorkspace,
    is_modal_focused: bool,
    modal_pattern: &str,
    suggestion_dropdown: Option<AnyElement>,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> AnyElement {
    let theme = workspace.theme;
    let pattern_error = workspace.filters.edit_modal.pattern_error.as_deref();
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child("Pattern (type directly or pick a preset below):"),
        )
        .child(
            div()
                .id("input-modal-pattern")
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .bg(theme.bg_dark)
                .border_1()
                .border_color(if pattern_error.is_some() {
                    theme.error_red
                } else if is_modal_focused {
                    theme.accent
                } else {
                    theme.border
                })
                .rounded_md()
                .font_family("monospace")
                .text_size(px(12.5))
                .flex()
                .items_center()
                .justify_between()
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.input_focus = InputFocusTarget::ModalPattern;
                        let fh = this.modal_pattern_input.read(cx).focus_handle.clone();
                        window.focus(&fh, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .child(workspace.modal_pattern_input.clone()),
                )
                .children(if !modal_pattern.is_empty() {
                    Some(
                        div()
                            .id("btn-clear-modal-pattern")
                            .flex_shrink_0()
                            .ml(px(8.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .hover(move |s| s.text_color(theme.text_primary).bg(theme.btn_hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.filters.edit_modal.pattern_error = None;
                                this.modal_pattern_input.update(cx, |input, cx| {
                                    input.clear(cx);
                                });
                                this.input_focus = InputFocusTarget::ModalPattern;
                                let fh = this.modal_pattern_input.read(cx).focus_handle.clone();
                                window.focus(&fh, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                } else {
                    None
                }),
        )
        .when_some(pattern_error, |parent, err| {
            parent.child(
                div()
                    .id("modal-pattern-error")
                    .text_size(px(11.0))
                    .text_color(theme.error_red)
                    .child(err.to_string()),
            )
        })
        .children(suggestion_dropdown)
        .into_any_element()
}
