use gpui::*;

use crate::theme::Theme;

/// Renders the 1px top highlight accent line shared by modal cards and floating toasts.
pub fn card_top_accent(theme: Theme) -> Div {
    div().h(px(1.0)).w_full().bg(theme.border_highlight)
}

/// Renders a 1px horizontal subtle divider line.
pub fn horizontal_divider(theme: Theme) -> Div {
    div().h(px(1.0)).w_full().bg(theme.border_subtle)
}

/// Renders a blocking, full-screen modal backdrop overlay.
///
/// Do not use this for non-modal overlays such as `update-toast-card` (`[INV-18]`).
pub fn modal_backdrop(id: &'static str, bg: Rgba, top_padding: Option<Pixels>) -> Stateful<Div> {
    let base = div().id(id).occlude().absolute().inset_0().bg(bg).flex();
    match top_padding {
        Some(top) => base.flex_col().items_center().pt(top),
        None => base.items_center().justify_center(),
    }
}

/// Renders a standard floating modal card with top accent line and click-propagation guard.
pub fn modal_card(id: &'static str, width: f32, bg: Rgba, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .bg(bg)
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .shadow_xl()
        .overflow_hidden()
        .child(card_top_accent(theme))
        .on_mouse_down(MouseButton::Left, |_, _window, cx| {
            cx.stop_propagation();
        })
}

/// Renders the standard modal header `✕` close button.
pub fn modal_close_button(id: &'static str, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_0p5()
        .rounded_xs()
        .text_size(px(12.0))
        .text_color(theme.text_muted)
        .hover(move |s| s.bg(theme.row_hover).text_color(theme.text_primary))
        .child("✕")
}

/// Renders a standard 44px modal header bar with title and close button slots.
pub fn modal_header(title: impl IntoElement, close_btn: impl IntoElement, theme: Theme) -> Div {
    div()
        .h(px(44.0))
        .px(px(16.0))
        .bg(theme.bg_header)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_between()
        .child(title)
        .child(close_btn)
}

/// Visual variant for standard modal footer action buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalButtonVariant {
    Primary,
    Secondary,
}

/// Renders a standard modal footer action button.
pub fn modal_action_button(
    id: &'static str,
    label: impl IntoElement,
    variant: ModalButtonVariant,
    theme: Theme,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .cursor_pointer()
        .py(px(5.0))
        .rounded_xs()
        .text_size(px(12.0));

    match variant {
        ModalButtonVariant::Primary => base
            .px(px(14.0))
            .bg(theme.accent)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(0xffffff))
            .hover(|s| s.opacity(0.9)),
        ModalButtonVariant::Secondary => base
            .px(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.bg_card)
            .text_color(theme.text_muted)
            .hover(move |s| s.bg(theme.row_hover).text_color(theme.text_primary)),
    }
    .child(label)
}
