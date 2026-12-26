use gpui::*;

use super::render_kbd_badge;
use crate::theme::Theme;
use crate::workspace::LogAnalysisWorkspace;

#[derive(Clone, Copy)]
enum OverflowMenuAction {
    LoadProfile,
    SaveProfile,
    ClearLogs,
    ToggleDock,
    ToggleHScroll,
    ToggleLineDetail,
    ToggleTheme,
}

fn render_overflow_menu_item(
    id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    theme: Theme,
    action: OverflowMenuAction,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(5.0))
        .rounded_md()
        .hover(move |s| s.bg(theme.btn_hover))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_overflow_menu(cx);
            match action {
                OverflowMenuAction::LoadProfile => this.prompt_load_filters(Some(window), cx),
                OverflowMenuAction::SaveProfile => this.prompt_save_filters(Some(window), cx),
                OverflowMenuAction::ClearLogs => this.clear_logs(cx),
                OverflowMenuAction::ToggleDock => this.toggle_filter_panel_position(cx),
                OverflowMenuAction::ToggleHScroll => this.toggle_full_line_display(cx),
                OverflowMenuAction::ToggleLineDetail => this.toggle_line_detail(cx),
                OverflowMenuAction::ToggleTheme => this.toggle_theme(cx),
            }
        }))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .child(label),
        )
        .child(render_kbd_badge(shortcut, theme))
}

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
            .child(render_overflow_menu_item(
                "menu-item-load-profile",
                "Load Profile...",
                "Ctrl+Shift+O",
                theme,
                OverflowMenuAction::LoadProfile,
                cx,
            ))
            // Item 2: Save Profile... (Ctrl+S)
            .child(render_overflow_menu_item(
                "menu-item-save-profile",
                "Save Profile...",
                "Ctrl+S",
                theme,
                OverflowMenuAction::SaveProfile,
                cx,
            ))
            // Item 3: Clear Logs (Ctrl+K)
            .child(render_overflow_menu_item(
                "menu-item-clear-logs",
                "Clear Logs",
                "Ctrl+K",
                theme,
                OverflowMenuAction::ClearLogs,
                cx,
            ))
            // Divider
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .bg(theme.border_subtle)
                    .my(px(2.0)),
            )
            // Item 4: Dock Position: Bottom / Left / Right (Ctrl+Shift+L)
            .child(render_overflow_menu_item(
                "menu-item-toggle-dock",
                workspace.filter_dock.position.menu_label(),
                "Ctrl+Shift+L",
                theme,
                OverflowMenuAction::ToggleDock,
                cx,
            ))
            // Item 5: Toggle Horizontal Scroll (Alt+Z)
            .child(render_overflow_menu_item(
                "menu-item-toggle-hscroll",
                if workspace.full_line_display {
                    "H-Scroll: On"
                } else {
                    "H-Scroll: Off"
                },
                "Alt+Z",
                theme,
                OverflowMenuAction::ToggleHScroll,
                cx,
            ))
            // Item 5b: Toggle Line Detail Inspector (Ctrl+Shift+D)
            .child(render_overflow_menu_item(
                "menu-item-toggle-line-detail",
                if workspace.line_detail.is_open {
                    "Line Detail: On"
                } else {
                    "Line Detail: Off"
                },
                "Ctrl+Shift+D",
                theme,
                OverflowMenuAction::ToggleLineDetail,
                cx,
            ))
            // Item 6: Toggle Theme (Ctrl+U)
            .child(render_overflow_menu_item(
                "menu-item-toggle-theme",
                if workspace.is_dark_theme {
                    "Theme: Light"
                } else {
                    "Theme: Dark"
                },
                "Ctrl+U",
                theme,
                OverflowMenuAction::ToggleTheme,
                cx,
            )),
    )
}
