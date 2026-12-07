use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::workspace::LogAnalysisWorkspace;

/// Steps a 0-based list selection index forward (`down`) or backward (`up`) within `0..len`.
pub(crate) fn step_list_selection(current: usize, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if forward {
        (current + 1 < len).then_some(current + 1)
    } else {
        (current > 0).then(|| current.min(len) - 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteCommandId {
    OpenFile,
    LoadFilters,
    SaveFilters,
    SaveFiltersAs,
    Find,
    ClearLogs,
    ToggleFilteredOnly,
    AddFilterRule,
    AddFilterTab,
    DeleteFilterTab,
    RenameFilterTab,
    StartAdbStream,
    StopAdbStream,
    TogglePauseStream,
    ToggleAutoScroll,
    JumpToLatest,
    RescanAdbDevices,
    ToggleFilterPanelPosition,
    ToggleFilterDock,
    ToggleFacetsBar,
    ToggleFullLineDisplay,
    ToggleLineDetail,
    ToggleTheme,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleBookmark,
    NextBookmark,
    PrevBookmark,
    ClearBookmarks,
    ClearPatternHistory,
    ExportHtmlReport,
    ToggleBookmarkDrawer,
    EditBookmarkNote,
    ToggleEpsTimeline,
    ToggleSplitView,
    ToggleSplitOrientation,
    ToggleSyncedScroll,
    OpenSecondaryLog,
    ToggleColumnView,
    OpenMergedLogs,
    ToggleZenMode,
    CheckForUpdates,
    ToggleAutoUpdateCheck,
}

/// Maps a [`PaletteCommandId`] to its canonical GPUI action identifier string.
pub fn palette_command_action_name(id: PaletteCommandId) -> &'static str {
    use crate::actions::*;
    match id {
        PaletteCommandId::OpenFile => gpui::Action::name(&OpenFile),
        PaletteCommandId::LoadFilters => gpui::Action::name(&LoadFilters),
        PaletteCommandId::SaveFilters => gpui::Action::name(&SaveFilters),
        PaletteCommandId::SaveFiltersAs => gpui::Action::name(&SaveFiltersAs),
        PaletteCommandId::Find => gpui::Action::name(&Find),
        PaletteCommandId::ClearLogs => gpui::Action::name(&ClearLogs),
        PaletteCommandId::ToggleFilteredOnly => gpui::Action::name(&ToggleFilteredOnly),
        PaletteCommandId::AddFilterRule => gpui::Action::name(&AddFilter),
        PaletteCommandId::AddFilterTab => gpui::Action::name(&AddFilterTab),
        PaletteCommandId::DeleteFilterTab => gpui::Action::name(&DeleteFilterTab),
        PaletteCommandId::RenameFilterTab => gpui::Action::name(&RenameFilterTab),
        PaletteCommandId::StartAdbStream => gpui::Action::name(&StartAdb),
        PaletteCommandId::StopAdbStream => gpui::Action::name(&StopAdb),
        PaletteCommandId::TogglePauseStream => gpui::Action::name(&TogglePauseStream),
        PaletteCommandId::ToggleAutoScroll => gpui::Action::name(&ToggleAutoScroll),
        PaletteCommandId::JumpToLatest => gpui::Action::name(&JumpToLatest),
        PaletteCommandId::RescanAdbDevices => gpui::Action::name(&RefreshAdbDevices),
        PaletteCommandId::ToggleFilterPanelPosition => {
            gpui::Action::name(&ToggleFilterPanelPosition)
        }
        PaletteCommandId::ToggleFilterDock => gpui::Action::name(&ToggleFilterDock),
        PaletteCommandId::ToggleFacetsBar => gpui::Action::name(&ToggleFacetsBar),
        PaletteCommandId::ToggleFullLineDisplay => gpui::Action::name(&ToggleFullLineDisplay),
        PaletteCommandId::ToggleLineDetail => gpui::Action::name(&ToggleLineDetail),
        PaletteCommandId::ToggleTheme => gpui::Action::name(&ToggleTheme),
        PaletteCommandId::ZoomIn => gpui::Action::name(&ZoomIn),
        PaletteCommandId::ZoomOut => gpui::Action::name(&ZoomOut),
        PaletteCommandId::ResetZoom => gpui::Action::name(&ResetZoom),
        PaletteCommandId::ToggleBookmark => gpui::Action::name(&ToggleBookmark),
        PaletteCommandId::NextBookmark => gpui::Action::name(&NextBookmark),
        PaletteCommandId::PrevBookmark => gpui::Action::name(&PrevBookmark),
        PaletteCommandId::ClearBookmarks => gpui::Action::name(&ClearBookmarks),
        PaletteCommandId::ClearPatternHistory => gpui::Action::name(&ClearPatternHistory),
        PaletteCommandId::ExportHtmlReport => gpui::Action::name(&ExportHtmlReport),
        PaletteCommandId::ToggleBookmarkDrawer => gpui::Action::name(&ToggleBookmarkDrawer),
        PaletteCommandId::EditBookmarkNote => gpui::Action::name(&EditBookmarkNote),
        PaletteCommandId::ToggleEpsTimeline => gpui::Action::name(&ToggleEpsTimeline),
        PaletteCommandId::ToggleSplitView => gpui::Action::name(&ToggleSplitView),
        PaletteCommandId::ToggleSplitOrientation => gpui::Action::name(&ToggleSplitOrientation),
        PaletteCommandId::ToggleSyncedScroll => gpui::Action::name(&ToggleSyncedScroll),
        PaletteCommandId::OpenSecondaryLog => gpui::Action::name(&OpenSecondaryLog),
        PaletteCommandId::ToggleColumnView => gpui::Action::name(&ToggleColumnView),
        PaletteCommandId::OpenMergedLogs => gpui::Action::name(&OpenMergedLogs),
        PaletteCommandId::ToggleZenMode => gpui::Action::name(&ToggleZenMode),
        PaletteCommandId::CheckForUpdates => gpui::Action::name(&CheckForUpdates),
        PaletteCommandId::ToggleAutoUpdateCheck => gpui::Action::name(&ToggleAutoUpdateCheck),
    }
}

#[derive(Clone, Debug)]
pub struct PaletteCommand {
    pub id: PaletteCommandId,
    pub title: &'static str,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
}

pub fn get_palette_commands() -> Vec<PaletteCommand> {
    vec![
        PaletteCommand {
            id: PaletteCommandId::OpenFile,
            title: "File: Open Log File...",
            category: "FILE",
            shortcut: Some("Ctrl+O"),
        },
        PaletteCommand {
            id: PaletteCommandId::LoadFilters,
            title: "File: Load Filters Profile...",
            category: "FILE",
            shortcut: Some("Ctrl+Shift+O"),
        },
        PaletteCommand {
            id: PaletteCommandId::SaveFilters,
            title: "File: Save Filters Profile",
            category: "FILE",
            shortcut: Some("Ctrl+S"),
        },
        PaletteCommand {
            id: PaletteCommandId::SaveFiltersAs,
            title: "File: Save Filters Profile As...",
            category: "FILE",
            shortcut: Some("Ctrl+Shift+S"),
        },
        PaletteCommand {
            id: PaletteCommandId::Find,
            title: "Log: Find / Search in Log",
            category: "LOG",
            shortcut: Some("Ctrl+F"),
        },
        PaletteCommand {
            id: PaletteCommandId::ClearLogs,
            title: "Log: Clear Loaded Logs",
            category: "LOG",
            shortcut: Some("Ctrl+K"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleFilteredOnly,
            title: "Filter: Toggle Show Only Filtered Lines",
            category: "FILTER",
            shortcut: Some("Ctrl+H"),
        },
        PaletteCommand {
            id: PaletteCommandId::AddFilterRule,
            title: "Filter: Add New Filter Rule...",
            category: "FILTER",
            shortcut: Some("Ctrl+Shift+F"),
        },
        PaletteCommand {
            id: PaletteCommandId::ClearPatternHistory,
            title: "Filter: Clear Pattern History",
            category: "FILTER",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::AddFilterTab,
            title: "Filter: Add New Filter Tab",
            category: "FILTER",
            shortcut: Some("Ctrl+T"),
        },
        PaletteCommand {
            id: PaletteCommandId::DeleteFilterTab,
            title: "Filter: Delete Current Filter Tab",
            category: "FILTER",
            shortcut: Some("Ctrl+D"),
        },
        PaletteCommand {
            id: PaletteCommandId::RenameFilterTab,
            title: "Filter: Rename Current Filter Tab",
            category: "FILTER",
            shortcut: Some("Ctrl+R"),
        },
        PaletteCommand {
            id: PaletteCommandId::StartAdbStream,
            title: "ADB: Start Live Logcat Stream",
            category: "ADB",
            shortcut: Some("Ctrl+Shift+R"),
        },
        PaletteCommand {
            id: PaletteCommandId::StopAdbStream,
            title: "ADB: Stop Live Logcat Stream",
            category: "ADB",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::TogglePauseStream,
            title: "ADB: Toggle Pause / Resume Stream",
            category: "ADB",
            shortcut: Some("Ctrl+Space"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleAutoScroll,
            title: "ADB: Toggle Auto-Scroll to Bottom",
            category: "ADB",
            shortcut: Some("Ctrl+Shift+A"),
        },
        PaletteCommand {
            id: PaletteCommandId::JumpToLatest,
            title: "ADB: Jump to Latest Log (Resume Auto-Scroll)",
            category: "ADB",
            shortcut: Some("Ctrl+End"),
        },
        PaletteCommand {
            id: PaletteCommandId::RescanAdbDevices,
            title: "ADB: Rescan Connected Devices",
            category: "ADB",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleFilterPanelPosition,
            title: "View: Toggle Filter Dock Position (Bottom / Left / Right)",
            category: "VIEW",
            shortcut: Some("Ctrl+Shift+L"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleFilterDock,
            title: "View: Toggle Filter Rules Dock Visibility",
            category: "VIEW",
            shortcut: Some("Ctrl+J"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleFacetsBar,
            title: "View: Toggle Forensic Facets Bar",
            category: "VIEW",
            shortcut: Some("Alt+F"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleFullLineDisplay,
            title: "View: Toggle Full Line Horizontal Scroll",
            category: "VIEW",
            shortcut: Some("Alt+Z"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleLineDetail,
            title: "View: Toggle Line Detail Inspector (Word Wrap)",
            category: "VIEW",
            shortcut: Some("Ctrl+Shift+D"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleTheme,
            title: "View: Toggle Dark / Light Theme",
            category: "VIEW",
            shortcut: Some("Ctrl+U"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleEpsTimeline,
            title: "View: Toggle Throughput & EPS Timeline Sparkline",
            category: "VIEW",
            shortcut: Some("Ctrl+Shift+T"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleZenMode,
            title: "View: Toggle Zen Focus Mode",
            category: "VIEW",
            shortcut: Some("F11"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleSplitView,
            title: "View: Toggle Dual Split View (Side-by-Side)",
            category: "VIEW",
            shortcut: Some("Ctrl+\\"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleSplitOrientation,
            title: "View: Toggle Split Orientation (Vertical / Horizontal)",
            category: "VIEW",
            shortcut: Some("Ctrl+Alt+\\"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleSyncedScroll,
            title: "View: Toggle Synchronized Timestamp Scrolling",
            category: "VIEW",
            shortcut: Some("Ctrl+Alt+S"),
        },
        PaletteCommand {
            id: PaletteCommandId::OpenSecondaryLog,
            title: "File: Open Log in Secondary Split Pane...",
            category: "FILE",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::OpenMergedLogs,
            title: "File: Open and Merge Multiple Log Files (Chronological)...",
            category: "FILE",
            shortcut: Some("Ctrl+Shift+M"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleColumnView,
            title: "View: Toggle Structured Column Grid View",
            category: "VIEW",
            shortcut: Some("Ctrl+G"),
        },
        PaletteCommand {
            id: PaletteCommandId::ZoomIn,
            title: "View: Zoom In (+)",
            category: "VIEW",
            shortcut: Some("Ctrl+="),
        },
        PaletteCommand {
            id: PaletteCommandId::ZoomOut,
            title: "View: Zoom Out (-)",
            category: "VIEW",
            shortcut: Some("Ctrl+-"),
        },
        PaletteCommand {
            id: PaletteCommandId::ResetZoom,
            title: "View: Reset Zoom (Default 12px)",
            category: "VIEW",
            shortcut: Some("Ctrl+0"),
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleBookmark,
            title: "Bookmark: Toggle Bookmark on Selected Line",
            category: "BOOKMARK",
            shortcut: Some("F2"),
        },
        PaletteCommand {
            id: PaletteCommandId::NextBookmark,
            title: "Bookmark: Jump to Next Bookmark",
            category: "BOOKMARK",
            shortcut: Some("Alt+F2"),
        },
        PaletteCommand {
            id: PaletteCommandId::PrevBookmark,
            title: "Bookmark: Jump to Previous Bookmark",
            category: "BOOKMARK",
            shortcut: Some("Shift+F2"),
        },
        PaletteCommand {
            id: PaletteCommandId::ClearBookmarks,
            title: "Bookmark: Clear All Bookmarks",
            category: "BOOKMARK",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleBookmarkDrawer,
            title: "Bookmark: Toggle Bookmarks Drawer",
            category: "BOOKMARK",
            shortcut: Some("Ctrl+B"),
        },
        PaletteCommand {
            id: PaletteCommandId::EditBookmarkNote,
            title: "Bookmark: Edit Note on Selected Line",
            category: "BOOKMARK",
            shortcut: Some("Alt+Enter"),
        },
        PaletteCommand {
            id: PaletteCommandId::ExportHtmlReport,
            title: "Export: Generate & Export HTML Incident Report...",
            category: "EXPORT",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::CheckForUpdates,
            title: "App: Check for Updates...",
            category: "APP",
            shortcut: None,
        },
        PaletteCommand {
            id: PaletteCommandId::ToggleAutoUpdateCheck,
            title: "App: Toggle Auto-Check for Updates",
            category: "APP",
            shortcut: None,
        },
    ]
}

/// Renders the floating Command Palette modal.
pub fn render_command_palette(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.command_palette.is_open {
        return None;
    }

    let theme = workspace.theme;
    let query = workspace.palette_input.read(cx).text().to_string();
    let commands = workspace.get_filtered_palette_commands(&query);
    let selected_idx = workspace
        .command_palette
        .selected_index
        .min(commands.len().saturating_sub(1));

    let items_el = if commands.is_empty() {
        div()
            .w_full()
            .p_4()
            .bg(theme.bg_card)
            .text_sm()
            .text_color(theme.text_muted)
            .child("No matching commands found.")
            .into_any_element()
    } else {
        div()
            .id("palette-items-list")
            .w_full()
            .flex_1()
            .flex()
            .flex_col()
            .max_h(px(380.0))
            .bg(theme.bg_card)
            .overflow_y_scroll()
            .track_scroll(&workspace.palette_scroll_handle)
            .children(commands.iter().enumerate().map(|(idx, cmd)| {
                let is_selected = idx == selected_idx;
                let cmd_id = cmd.id;

                let category_bg = match cmd.category {
                    "FILE" => rgba(0x3b82f625),
                    "ADB" => rgba(0x10b98125),
                    "FILTER" => rgba(0xf59e0b25),
                    "VIEW" => rgba(0x8b5cf625),
                    "APP" => theme.accent_muted,
                    _ => rgba(0x6b728025),
                };

                let category_fg = match cmd.category {
                    "FILE" => rgb(0x3b82f6),
                    "ADB" => rgb(0x10b981),
                    "FILTER" => theme.warning_text,
                    "VIEW" => rgb(0x8b5cf6),
                    "APP" => theme.accent_muted_fg,
                    _ => rgb(0x9ca3af),
                };

                div()
                    .id(ElementId::NamedInteger("palette-item".into(), idx as u64))
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .when(is_selected, |s| {
                        s.bg(rgba(0x3b82f622))
                            .border_l_2()
                            .border_color(theme.accent)
                    })
                    .when(!is_selected, |s| s.hover(|h| h.bg(rgba(0xffffff08))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_palette_command(cmd_id, Some(window), cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            // Category Badge
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_xs()
                                    .bg(category_bg)
                                    .text_color(category_fg)
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(cmd.category),
                            )
                            // Command Title
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(if is_selected {
                                        theme.text_primary
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(cmd.title),
                            ),
                    )
                    // Shortcut Badge
                    .child(if let Some(shortcut) = cmd.shortcut {
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(theme.bg_dark)
                            .border_1()
                            .border_color(theme.border)
                            .font_family("monospace")
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child(shortcut)
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
            }))
            .into_any_element()
    };

    Some(
        div()
            .id("modal-overlay-command-palette")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000088))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(72.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _window, cx| {
                    this.close_command_palette(cx);
                }),
            )
            .child(
                div()
                    .id("command-palette-card")
                    .w(px(600.0))
                    .max_h(px(480.0))
                    .bg(theme.bg_card)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .shadow_xl()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(div().h(px(1.0)).w_full().bg(theme.border_highlight))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            this.close_command_palette(cx);
                            cx.stop_propagation();
                        } else if event.keystroke.key == "up" {
                            let query = this.palette_input.read(cx).text().to_string();
                            let matches_len = this.get_filtered_palette_commands(&query).len();
                            if let Some(next) = step_list_selection(
                                this.command_palette.selected_index,
                                matches_len,
                                false,
                            ) {
                                this.command_palette.selected_index = next;
                                this.palette_scroll_handle.scroll_to_item(next);
                                cx.notify();
                            }
                            cx.stop_propagation();
                        } else if event.keystroke.key == "down" {
                            let query = this.palette_input.read(cx).text().to_string();
                            let matches = this.get_filtered_palette_commands(&query);
                            if let Some(next) = step_list_selection(
                                this.command_palette.selected_index,
                                matches.len(),
                                true,
                            ) {
                                this.command_palette.selected_index = next;
                                this.palette_scroll_handle.scroll_to_item(next);
                                cx.notify();
                            }
                            cx.stop_propagation();
                        } else if event.keystroke.key == "enter" {
                            this.submit_command_palette(Some(window), cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Top Input Row
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_2p5()
                            .bg(theme.bg_card)
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(theme.accent)
                                    .child(">"),
                            )
                            .child(div().flex_1().child(workspace.palette_input.clone())),
                    )
                    // Commands List
                    .child(items_el)
                    // Bottom Keyboard Hint Footer
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .py_1p5()
                            .bg(theme.bg_header)
                            .border_t_1()
                            .border_color(theme.border)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child("↑↓ navigate")
                                    .child("↵ select")
                                    .child("esc dismiss"),
                            )
                            .child(format!("{} commands", commands.len())),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::step_list_selection;
    use gpui::{Point, ScrollHandle};

    #[test]
    fn test_step_list_selection_navigation_bounds() {
        assert_eq!(step_list_selection(0, 0, false), None);
        assert_eq!(step_list_selection(0, 0, true), None);
        assert_eq!(step_list_selection(0, 3, false), None);
        assert_eq!(step_list_selection(2, 3, true), None);
        assert_eq!(step_list_selection(0, 3, true), Some(1));
        assert_eq!(step_list_selection(1, 3, true), Some(2));
        assert_eq!(step_list_selection(2, 3, false), Some(1));
        assert_eq!(step_list_selection(1, 3, false), Some(0));
        assert_eq!(step_list_selection(5, 3, false), Some(2));
        assert_eq!(step_list_selection(5, 3, true), None);
    }

    #[test]
    fn test_palette_scroll_handle_unpainted_safety() {
        let handle = ScrollHandle::new();
        handle.scroll_to_item(0);
        handle.scroll_to_item(25);
        handle.scroll_to_item(usize::MAX);
        assert_eq!(handle.bounds_for_item(0), None);
        assert_eq!(handle.offset(), Point::default());
    }
}
