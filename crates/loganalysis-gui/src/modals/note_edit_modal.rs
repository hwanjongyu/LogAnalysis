use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::LogSource;

use crate::components::primitives::{
    modal_action_button, modal_backdrop, modal_card, modal_close_button, modal_header,
    ModalButtonVariant,
};
use crate::workspace::LogAnalysisWorkspace;

/// Renders the floating modal for adding/editing a triage note on a bookmarked line.
pub fn render_note_edit_modal(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.bookmarks.is_note_modal_open {
        return None;
    }

    let theme = workspace.theme;
    let source_idx = workspace.bookmarks.note_editing_source_idx?;
    let line_number = source_idx + 1;

    let line_text = (!workspace.primary_source_truncated)
        .then_some(workspace.log_source.as_ref())
        .flatten()
        .filter(|s| !s.is_truncated_on_disk())
        .and_then(|s| s.get_line(source_idx))
        .map(|s| s.to_string())
        .or_else(|| workspace.bookmarks.get(source_idx).map(|b| b.text.clone()))
        .unwrap_or_else(|| format!("Line {line_number}"));

    let existing_note = workspace
        .bookmarks
        .get(source_idx)
        .and_then(|b| b.note.as_deref());

    Some(
        modal_backdrop("modal-overlay-note-edit", rgba(0x00000088), Some(px(90.0)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _window, cx| {
                    this.close_note_modal(cx);
                }),
            )
            .child(
                modal_card("note-edit-card", 560.0, theme.bg_card, theme)
                    // Header
                    .child(modal_header(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!("📝 Bookmark Note — Line {line_number}")),
                            ),
                        modal_close_button("btn-close-note-modal", theme).on_click(cx.listener(
                            |this, _, _window, cx| {
                                this.close_note_modal(cx);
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
                            .gap_3()
                            // Log Line Preview Box
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_muted)
                                            .child("LOG STATEMENT:"),
                                    )
                                    .child(
                                        div()
                                            .p(px(8.0))
                                            .rounded_xs()
                                            .bg(theme.bg_dark)
                                            .border_1()
                                            .border_color(theme.border)
                                            .font_family("monospace")
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .max_h(px(60.0))
                                            .overflow_hidden()
                                            .child(line_text),
                                    ),
                            )
                            // Note Input Section
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_muted)
                                            .child("TRIAGE NOTE / ROOT CAUSE:"),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(36.0))
                                            .rounded_xs()
                                            .border_1()
                                            .border_color(theme.accent)
                                            .bg(theme.bg_dark)
                                            .p_1()
                                            .child(workspace.note_input.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("↵ Save • Esc Cancel • Notes are automatically included in HTML incident exports"),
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
                            .justify_between()
                            .child(
                                div().when(existing_note.is_some(), |parent| {
                                    parent.child(
                                        div()
                                            .id("btn-clear-bookmark-note")
                                            .cursor_pointer()
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded_xs()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(theme.bg_card)
                                            .text_size(px(11.0))
                                            .text_color(theme.error_red)
                                            .hover(|s| s.bg(rgba(0xef444415)))
                                            .on_click(cx.listener(|this, _, _window, cx| {
                                                this.clear_bookmark_note(cx);
                                            }))
                                            .child("Clear Note"),
                                    )
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        modal_action_button(
                                            "btn-cancel-note-modal",
                                            "Cancel",
                                            ModalButtonVariant::Secondary,
                                            theme,
                                        )
                                        .on_click(cx.listener(|this, _, _window, cx| {
                                            this.close_note_modal(cx);
                                        })),
                                    )
                                    .child(
                                        modal_action_button(
                                            "btn-save-bookmark-note",
                                            "Save Note",
                                            ModalButtonVariant::Primary,
                                            theme,
                                        )
                                        .on_click(cx.listener(|this, _, _window, cx| {
                                            this.save_bookmark_note(cx);
                                        })),
                                    ),
                            ),
                    ),
            ),
    )
}
