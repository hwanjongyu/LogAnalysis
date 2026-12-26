use gpui::*;

use super::render_kbd_badge;
use crate::workspace::LogAnalysisWorkspace;

/// Renders the floating Overflow Menu popover for consolidated secondary toolbar actions.
pub fn render_overflow_menu(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.is_overflow_menu_open {
        return None;
    }
    let theme = workspace.theme;

    Some(
        div()
            .id("popover-toolbar-overflow-menu")
            .occlude()
            .absolute()
            .top(px(32.0))
            .right(px(0.0))
            .w(px(220.0))
            .bg(theme.bg_panel)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_xl()
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap_1()
            // Item 1: Load Profile... (Ctrl+Shift+O)
            .child(
                div()
                    .id("menu-item-load-profile")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_overflow_menu(cx);
                        this.prompt_load_filters(Some(window), cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child("Load Profile..."),
                    )
                    .child(render_kbd_badge("Ctrl+Shift+O", theme)),
            )
            // Item 2: Save Profile... (Ctrl+S)
            .child(
                div()
                    .id("menu-item-save-profile")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_overflow_menu(cx);
                        this.prompt_save_filters(Some(window), cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child("Save Profile..."),
                    )
                    .child(render_kbd_badge("Ctrl+S", theme)),
            )
            // Item 3: Clear Logs (Ctrl+K)
            .child(
                div()
                    .id("menu-item-clear-logs")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.close_overflow_menu(cx);
                        this.clear_logs(cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child("Clear Logs"),
                    )
                    .child(render_kbd_badge("Ctrl+K", theme)),
            )
            // Divider
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .bg(theme.border_subtle)
                    .my(px(2.0)),
            )
            // Item 4: Dock Position: Bottom / Left / Right (Ctrl+Shift+L)
            .child(
                div()
                    .id("menu-item-toggle-dock")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.close_overflow_menu(cx);
                        this.toggle_filter_panel_position(cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(workspace.filter_dock.position.menu_label()),
                    )
                    .child(render_kbd_badge("Ctrl+Shift+L", theme)),
            )
            // Item 5: Toggle Horizontal Scroll (Alt+Z)
            .child(
                div()
                    .id("menu-item-toggle-hscroll")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.close_overflow_menu(cx);
                        this.toggle_full_line_display(cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(if workspace.full_line_display {
                                "H-Scroll: On"
                            } else {
                                "H-Scroll: Off"
                            }),
                    )
                    .child(render_kbd_badge("Alt+Z", theme)),
            )
            // Item 5b: Toggle Line Detail Inspector (Ctrl+Shift+D)
            .child(
                div()
                    .id("menu-item-toggle-line-detail")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.close_overflow_menu(cx);
                        this.toggle_line_detail(cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(if workspace.line_detail.is_open {
                                "Line Detail: On"
                            } else {
                                "Line Detail: Off"
                            }),
                    )
                    .child(render_kbd_badge("Ctrl+Shift+D", theme)),
            )
            // Item 6: Toggle Theme (Ctrl+U)
            .child(
                div()
                    .id("menu-item-toggle-theme")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded_md()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.close_overflow_menu(cx);
                        this.toggle_theme(cx);
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(if workspace.is_dark_theme {
                                "Theme: Light"
                            } else {
                                "Theme: Dark"
                            }),
                    )
                    .child(render_kbd_badge("Ctrl+U", theme)),
            ),
    )
}
