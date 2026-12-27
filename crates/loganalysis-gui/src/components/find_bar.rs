use gpui::*;

use crate::types::InputFocusTarget;
use crate::workspace::LogAnalysisWorkspace;

pub fn render_find_bar(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.search_ctrl.is_visible {
        return None;
    }

    let theme = workspace.theme;

    Some(
        div()
            .id("floating-find-widget")
            .occlude()
            .absolute()
            .top(px(if workspace.split_view.is_split_view {
                8.0 + 26.0
            } else {
                8.0
            }))
            .right(px(20.0))
            .bg(theme.bg_card)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .p(px(6.0))
            .flex()
            .items_center()
            .gap_1p5()
            // Search Input Container with inline clear
            .child(
                div()
                    .id("input-find-bar")
                    .w(px(220.0))
                    .h(px(26.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.input_focus = InputFocusTarget::SearchBar;
                            let fh = this.find_input.read(cx).focus_handle.clone();
                            window.focus(&fh, cx);
                        }),
                    )
                    .child(workspace.find_input.clone()),
            )
            .children(if !workspace.search_ctrl.query.is_empty() {
                Some(
                    div()
                        .id("btn-clear-find-query")
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded_xs()
                        .cursor_pointer()
                        .hover(move |s| s.bg(theme.btn_hover))
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.find_input.update(cx, |inp, cx| inp.set_text("", cx));
                            this.search_ctrl.query.clear();
                            this.search_ctrl.match_status = None;
                            this.update_cached_search_matcher();
                            cx.notify();
                        }))
                        .child("✕"),
                )
            } else {
                None
            })
            // Live Search Match Status Pill
            .children(if let Some(status) = &workspace.search_ctrl.match_status {
                let is_zero = is_find_status_error(status);
                Some(
                    div()
                        .id("pill-find-status")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_xs()
                        .bg(if is_zero {
                            theme.bg_panel
                        } else {
                            theme.accent_muted
                        })
                        .border_1()
                        .border_color(if is_zero {
                            theme.error_red
                        } else {
                            theme.accent
                        })
                        .text_color(if is_zero {
                            theme.error_red
                        } else {
                            theme.accent_muted_fg
                        })
                        .text_size(px(10.0))
                        .font_family("monospace")
                        .font_weight(FontWeight::MEDIUM)
                        .child(status.clone()),
                )
            } else {
                None
            })
            // Compact Regex & Case Toggles
            .child(
                div()
                    .id("btn-find-regex")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_xs()
                    .bg(if workspace.search_ctrl.is_regex {
                        theme.accent
                    } else {
                        theme.bg_panel
                    })
                    .hover(move |s| {
                        if !workspace.search_ctrl.is_regex {
                            s.bg(theme.btn_hover)
                        } else {
                            s
                        }
                    })
                    .text_color(if workspace.search_ctrl.is_regex {
                        rgb(0xffffff)
                    } else {
                        theme.text_muted
                    })
                    .text_size(px(10.0))
                    .font_family("monospace")
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.toggle_search_regex(cx);
                    }))
                    .child(".*"),
            )
            .child(
                div()
                    .id("btn-find-case")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_xs()
                    .bg(if workspace.search_ctrl.is_case_sensitive {
                        theme.accent
                    } else {
                        theme.bg_panel
                    })
                    .hover(move |s| {
                        if !workspace.search_ctrl.is_case_sensitive {
                            s.bg(theme.btn_hover)
                        } else {
                            s
                        }
                    })
                    .text_color(if workspace.search_ctrl.is_case_sensitive {
                        rgb(0xffffff)
                    } else {
                        theme.text_muted
                    })
                    .text_size(px(10.0))
                    .font_family("monospace")
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.toggle_search_case_sensitive(cx);
                    }))
                    .child("Aa"),
            )
            // Compact Prev / Next / Close Controls
            .child(
                div()
                    .id("btn-find-prev")
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded_xs()
                    .bg(theme.bg_panel)
                    .hover(move |s| s.bg(theme.btn_hover))
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.search(false, cx);
                    }))
                    .child("▲"),
            )
            .child(
                div()
                    .id("btn-find-next")
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded_xs()
                    .bg(theme.accent)
                    .hover(move |s| s.bg(theme.accent_hover))
                    .text_color(rgb(0xffffff))
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.search(true, cx);
                    }))
                    .child("▼"),
            )
            .child(
                div()
                    .id("btn-find-close")
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_xs()
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.close_search_bar(cx);
                    }))
                    .child("✕"),
            ),
    )
}

/// Returns `true` when the find status text indicates zero matches or a pattern error,
/// avoiding false positives on match line numbers such as `"Line 10"`, `"Line 20"`, or `"Line 100"`.
pub fn is_find_status_error(status: &str) -> bool {
    let lower = status.to_ascii_lowercase();
    lower.starts_with("0 ")
        || lower == "0"
        || lower.contains("not found")
        || lower.contains("invalid")
        || lower.contains("error")
}

#[cfg(test)]
mod tests {
    use super::is_find_status_error;

    #[test]
    fn test_is_find_status_error() {
        assert!(!is_find_status_error("Line 10"));
        assert!(!is_find_status_error("Line 20"));
        assert!(!is_find_status_error("Line 100"));
        assert!(!is_find_status_error("10 matches"));
        assert!(!is_find_status_error("100 matches"));
        assert!(!is_find_status_error("Searching..."));

        assert!(is_find_status_error("0 matches"));
        assert!(is_find_status_error("Pattern not found"));
        assert!(is_find_status_error("Invalid regex"));
    }
}
