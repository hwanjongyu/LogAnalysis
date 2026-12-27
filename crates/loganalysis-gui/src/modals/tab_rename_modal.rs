use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::components::primitives::{
    modal_action_button, modal_backdrop, modal_card, modal_close_button, modal_header,
    ModalButtonVariant,
};
use crate::workspace::LogAnalysisWorkspace;

/// Renders the floating modal for renaming a filter tab.
pub fn render_tab_rename_modal(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.filters.is_tab_rename_modal_open {
        return None;
    }

    let tab_idx = workspace.filters.tab_rename_index?;
    let current_name = workspace
        .filters
        .tabs
        .get(tab_idx)
        .map(|t| t.name.as_str())
        .unwrap_or("Tab");
    let theme = workspace.theme;
    let rename_error = workspace.filters.tab_rename_error.as_deref();

    Some(
        modal_backdrop(
            "modal-overlay-tab-rename",
            rgba(0x00000088),
            Some(px(110.0)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _window, cx| {
                this.close_tab_rename_modal(cx);
            }),
        )
        .child(
            modal_card("tab-rename-card", 440.0, theme.bg_card, theme)
                // Header
                .child(modal_header(
                    div().flex().items_center().gap_2().min_w_0().child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!(
                                "✎ Rename Filter Tab #{}: {}",
                                tab_idx + 1,
                                current_name
                            )),
                    ),
                    modal_close_button("btn-close-tab-rename-modal", theme).on_click(cx.listener(
                        |this, _, _window, cx| {
                            this.close_tab_rename_modal(cx);
                        },
                    )),
                    theme,
                ))
                // Content Body
                .child(
                    div()
                        .p(px(16.0))
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_muted)
                                .child("TAB NAME:"),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(36.0))
                                .rounded_xs()
                                .border_1()
                                .border_color(if rename_error.is_some() {
                                    theme.error_red
                                } else {
                                    theme.accent
                                })
                                .bg(theme.bg_dark)
                                .p_1()
                                .child(workspace.tab_rename_input.clone()),
                        )
                        .when_some(rename_error, |s, err| {
                            s.child(
                                div()
                                    .id("tab-rename-error")
                                    .text_size(px(11.0))
                                    .text_color(theme.error_red)
                                    .child(err.to_string()),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(theme.text_muted)
                                .child("↵ Save • Esc Cancel"),
                        ),
                )
                // Footer Actions
                .child(
                    div()
                        .h(px(46.0))
                        .px(px(16.0))
                        .bg(theme.bg_header)
                        .border_t_1()
                        .border_color(theme.border)
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .id("btn-cancel-tab-rename")
                                .cursor_pointer()
                                .px(px(12.0))
                                .py(px(5.0))
                                .rounded_xs()
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.bg_card)
                                .text_size(px(12.0))
                                .text_color(theme.text_primary)
                                .hover(|s| s.bg(theme.row_hover))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.close_tab_rename_modal(cx);
                                }))
                                .child("Cancel"),
                        )
                        .child(
                            modal_action_button(
                                "btn-save-tab-rename",
                                "Rename",
                                ModalButtonVariant::Primary,
                                theme,
                            )
                            .on_click(cx.listener(
                                |this, _, _window, cx| {
                                    this.save_tab_rename(cx);
                                },
                            )),
                        ),
                ),
        ),
    )
}
