use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::LogSource;

use crate::components::tooltip::render_tooltip;
use crate::theme::Theme;
use crate::workspace::updater::{
    format_display_tag, should_show_toolbar_update_badge, UpdateCheckState, UpdateSettings,
};
use crate::workspace::LogAnalysisWorkspace;

pub fn render_kbd_badge(shortcut: &'static str, theme: Theme) -> impl IntoElement {
    div()
        .px(px(4.0))
        .py(px(0.5))
        .rounded_xs()
        .bg(theme.kbd_bg)
        .border_1()
        .border_color(theme.kbd_border)
        .text_size(px(9.0))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family("monospace")
        .text_color(theme.kbd_fg)
        .child(shortcut)
}

pub fn render_kbd_badge_on_accent(shortcut: &'static str) -> impl IntoElement {
    div()
        .px(px(4.0))
        .py(px(0.5))
        .rounded_xs()
        .bg(rgba(0xffffff2e))
        .text_size(px(9.0))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family("monospace")
        .text_color(rgb(0xffffff))
        .child(shortcut)
}

/// Target height in logical pixels for the unified compact header bar.
pub const UNIFIED_HEADER_HEIGHT: f32 = 38.0;

/// Target dimensions in logical pixels for the app branding logo pill.
pub const LOGO_PILL_SIZE: f32 = 18.0;

/// Canonical DOM element ID for the conditional top-toolbar update badge.
pub const TOOLBAR_UPDATE_BADGE_DOM_ID: &str = "btn-toolbar-update";

/// Returns the formatted display tag (e.g. `"v0.2.8"`) for `btn-toolbar-update`,
/// or `None` when the toolbar update badge should be hidden.
pub(crate) fn resolve_toolbar_update_badge_tag(
    state: &UpdateCheckState,
    settings: &UpdateSettings,
    is_zen_mode: bool,
) -> Option<String> {
    if !should_show_toolbar_update_badge(state, settings, is_zen_mode) {
        return None;
    }
    match state {
        UpdateCheckState::UpdateAvailable(info) => Some(format_display_tag(&info.tag_name)),
        _ => None,
    }
}

/// Canonical DOM element IDs for the 16 controls/sections inside the unified compact header.
pub const HEADER_CONTRACT_DOM_IDS: [&str; 16] = [
    "unified-header-bar",
    "header-left-section",
    "header-branding",
    "btn-toolbar-open",
    "header-adb-controls",
    "btn-toolbar-pause-adb",
    "btn-toolbar-adb-devices",
    "btn-toolbar-adb",
    "header-center-section",
    "titlebar-breadcrumb-pill",
    "header-right-section",
    "seg-view-toggle",
    "seg-all-lines",
    "seg-filtered-only",
    "btn-toolbar-find",
    "btn-toolbar-overflow-menu",
];

/// Renders the unified 38px compact header bar integrating branding, log sources,
/// centralized draggable breadcrumb status pill, view toggles, find, overflow menu,
/// and CSD window controls.
pub fn render_unified_header(
    workspace: &LogAnalysisWorkspace,
    is_csd: bool,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;

    div()
        .id(HEADER_CONTRACT_DOM_IDS[0])
        .h(px(UNIFIED_HEADER_HEIGHT))
        .w_full()
        .bg(theme.bg_header)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_between()
        .pl(px(10.0))
        .when(!is_csd, |s| s.pr(px(10.0)))
        .when(is_csd, |s| s.pr(px(0.0)))
        // =====================================================================
        // Left Section: Branding + Open Button + Live ADB Controls
        // =====================================================================
        .child(
            div()
                .id(HEADER_CONTRACT_DOM_IDS[1])
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                // App Branding: 18x18px logo pill "L" + "LogAnalysis" (12px semibold)
                .child(
                    div()
                        .id(HEADER_CONTRACT_DOM_IDS[2])
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .pr(px(2.0))
                        .cursor_default()
                        .on_mouse_down(MouseButton::Left, cx.listener(|_, event: &MouseDownEvent, window, _| {
                            if event.click_count == 2 {
                                window.zoom_window();
                            } else if event.click_count == 1 {
                                window.start_window_move();
                            }
                        }))
                        .child(
                            div()
                                .w(px(LOGO_PILL_SIZE))
                                .h(px(LOGO_PILL_SIZE))
                                .rounded_sm()
                                .bg(theme.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff))
                                .child("L"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child("LogAnalysis"),
                        ),
                )
                // File Open Button (btn-toolbar-open, Ctrl+O)
                .child(
                    div()
                        .id(HEADER_CONTRACT_DOM_IDS[3])
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_sm()
                        .bg(theme.accent)
                        .hover(move |s| s.bg(theme.accent_hover))
                        .tooltip(render_tooltip("Open log file from disk", Some("Ctrl+O"), theme))
                        .text_color(rgb(0xffffff))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.prompt_open_file(Some(window), cx);
                        }))
                        .child("Open"),
                )
                // Live ADB Control Group (Device selector + Pause + Live ADB toggle)
                .child(
                    div()
                        .id(HEADER_CONTRACT_DOM_IDS[4])
                        .flex()
                        .items_center()
                        .gap_1p5()
                        // Pause Stream Button (when streaming)
                        .children(if workspace.adb.is_streaming {
                            Some(
                                div()
                                    .id(HEADER_CONTRACT_DOM_IDS[5])
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_sm()
                                    .bg(if workspace.adb.is_paused {
                                        theme.warning_amber
                                    } else {
                                        theme.bg_panel
                                    })
                                    .text_color(if workspace.adb.is_paused {
                                        rgb(0x000000)
                                    } else {
                                        theme.text_primary
                                    })
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .tooltip(render_tooltip(
                                        if workspace.adb.is_paused { "Resume streaming logcat" } else { "Pause streaming logcat" },
                                        Some("Ctrl+Space"),
                                        theme,
                                    ))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.toggle_pause_stream(cx);
                                    }))
                                    .child(if workspace.adb.is_paused {
                                        "▶ Resume"
                                    } else {
                                        "⏸ Pause"
                                    }),
                            )
                        } else {
                            None
                        })
                        // Auto-Scroll Follow / Pinned Toggle Button (when streaming)
                        .children(if workspace.adb.is_streaming {
                            Some(
                                div()
                                    .id("btn-adb-auto-scroll")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_sm()
                                    .border_1()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .bg(if workspace.adb.auto_scroll {
                                        theme.accent_muted
                                    } else {
                                        theme.bg_panel
                                    })
                                    .text_color(if workspace.adb.auto_scroll {
                                        theme.accent_muted_fg
                                    } else {
                                        theme.warning_text
                                    })
                                    .border_color(if workspace.adb.auto_scroll {
                                        theme.accent
                                    } else {
                                        theme.warning_amber
                                    })
                                    .hover(move |s| s.bg(theme.btn_hover))
                                    .tooltip(render_tooltip(
                                        if workspace.adb.auto_scroll {
                                            "Auto-scroll ON: following latest logs (click or scroll up to pin)"
                                        } else {
                                            "Auto-scroll PINNED: viewport locked for inspection (click to follow)"
                                        },
                                        Some("Ctrl+Shift+A"),
                                        theme,
                                    ))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.toggle_auto_scroll(cx);
                                    }))
                                    .child(if workspace.adb.auto_scroll {
                                        "⬇ Follow"
                                    } else {
                                        "📌 Pinned"
                                    }),
                            )
                        } else {
                            None
                        })
                        // ADB Device Selector with Dropdown Popover
                        .child(
                            div()
                                .relative()
                                .child(
                                    div()
                                        .id(HEADER_CONTRACT_DOM_IDS[6])
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded_sm()
                                        .bg(if workspace.adb.is_device_selector_open {
                                            theme.btn_hover
                                        } else {
                                            theme.bg_panel
                                        })
                                        .border_1()
                                        .border_color(if workspace.adb.is_device_selector_open {
                                            theme.accent
                                        } else {
                                            theme.border_subtle
                                        })
                                        .hover(move |s| s.bg(theme.btn_hover))
                                        .tooltip(render_tooltip("Select connected Android device or emulator", None, theme))
                                        .text_size(px(11.0))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .on_click(cx.listener(|this, _, _window, cx| {
                                            this.toggle_device_selector(cx);
                                        }))
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(
                                                    if let Some(info) = workspace.get_selected_device_info() {
                                                        if info.is_ready() {
                                                            theme.success_green
                                                        } else {
                                                            theme.warning_amber
                                                        }
                                                    } else if !workspace.adb.devices.is_empty() {
                                                        theme.success_green
                                                    } else {
                                                        theme.text_muted
                                                    },
                                                ),
                                        )
                                        .child(
                                            div()
                                                .max_w(px(180.0))
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .child(
                                                    if workspace.adb.is_scanning {
                                                        "📱 Scanning...".to_string()
                                                    } else if let Some(info) = workspace.get_selected_device_info() {
                                                        format!("📱 {} ▾", info.short_name())
                                                    } else if let Some(dev) = &workspace.adb.selected_device {
                                                        format!("📱 {} ▾", dev)
                                                    } else if !workspace.adb.devices.is_empty() {
                                                        format!("📱 ({} found) ▾", workspace.adb.devices.len())
                                                    } else {
                                                        "📱 No Device ▾".to_string()
                                                    },
                                                ),
                                        ),
                                    )
                                    .children(if workspace.adb.is_device_selector_open {
                                        Some(render_device_dropdown(workspace, cx))
                                    } else {
                                        None
                                    }),
                        )
                        // Start / Stop ADB Stream Button
                        .child(
                            div()
                                .id(HEADER_CONTRACT_DOM_IDS[7])
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded_sm()
                                .bg(if workspace.adb.is_streaming {
                                    theme.error_red
                                } else {
                                    theme.success_green
                                })
                                .hover(move |s| {
                                    if workspace.adb.is_streaming {
                                        s.bg(theme.error_hover)
                                    } else {
                                        s.bg(theme.success_hover)
                                    }
                                })
                                .tooltip(render_tooltip(
                                    if workspace.adb.is_streaming { "Stop live ADB logcat stream" } else { "Start live ADB logcat stream" },
                                    Some("Ctrl+Shift+R"),
                                    theme,
                                ))
                                .text_color(if workspace.adb.is_streaming {
                                    theme.on_error
                                } else {
                                    theme.on_success
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    if this.adb.is_streaming {
                                        this.stop_adb_stream(cx);
                                    } else {
                                        this.start_adb_stream(cx);
                                    }
                                }))
                                .child(if workspace.adb.is_streaming {
                                    "⏹ Stop ADB"
                                } else {
                                    "⚡ Live ADB"
                                }),
                        ),
                ),
        )
        // =====================================================================
        // Center Section: Draggable Central Breadcrumb Pill
        // =====================================================================
        .child(
            div()
                .id(HEADER_CONTRACT_DOM_IDS[8])
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|_, event: &MouseDownEvent, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else if event.click_count == 1 {
                        window.start_window_move();
                    }
                }))
                .child(
                    div()
                        .id(HEADER_CONTRACT_DOM_IDS[9])
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .px(px(10.0))
                        .py(px(2.5))
                        .rounded_full()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_size(px(11.0))
                        .child(if let Some(name) = &workspace.active_file_name {
                            let lines = workspace.log_source.as_ref().map(|s| s.line_count()).unwrap_or(0);
                            let matched = workspace.filter_result.as_ref().map(|r| r.total_matched_lines).unwrap_or(0);
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().text_size(px(12.0)).child("📄"))
                                .child(
                                    div()
                                        .max_w(px(220.0))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(name.clone()),
                                )
                                .child(div().text_color(theme.text_muted).child("•"))
                                .child(
                                    div()
                                        .font_family("monospace")
                                        .text_color(theme.text_muted)
                                        .child(format!("{} lines", lines)),
                                )
                                .when(matched > 0, |parent| {
                                    parent
                                        .child(div().text_color(theme.text_muted).child("•"))
                                        .child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(0.5))
                                                .rounded_xs()
                                                .bg(theme.accent_muted)
                                                .font_family("monospace")
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.accent_muted_fg)
                                                .text_size(px(10.0))
                                                .child(format!("{} matches", matched)),
                                        )
                                })
                                .into_any_element()
                        } else if workspace.adb.is_streaming {
                            let dev_name = workspace
                                .get_selected_device_info()
                                .map(|i| i.short_name())
                                .or_else(|| workspace.adb.selected_device.clone())
                                .unwrap_or_else(|| "Android Device".to_string());
                            let lines = workspace.log_source.as_ref().map(|s| s.line_count()).unwrap_or(0);
                            let status = if workspace.adb.is_paused { "Paused" } else { "Live" };
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .w(px(6.5))
                                        .h(px(6.5))
                                        .rounded_full()
                                        .bg(if workspace.adb.is_paused {
                                            theme.warning_amber
                                        } else {
                                            theme.success_green
                                        }),
                                )
                                .child(
                                    div()
                                        .max_w(px(180.0))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(format!("📱 {}", dev_name)),
                                )
                                .child(div().text_color(theme.text_muted).child("•"))
                                .child(
                                    div()
                                        .font_family("monospace")
                                        .text_color(if workspace.adb.is_paused {
                                            theme.warning_amber
                                        } else {
                                            theme.success_green
                                        })
                                        .child(format!("{} • {} lines", status, lines)),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().text_size(px(11.0)).child("⚡"))
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child("LogAnalysis — Ready"),
                                )
                                .into_any_element()
                        }),
                ),
        )
        // =====================================================================
        // Right Section: View Toggles + Find + Overflow Menu + Window Controls
        // =====================================================================
        .child(
            div()
                .id(HEADER_CONTRACT_DOM_IDS[10])
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .h_full()
                // Segmented Control: All Lines vs Filtered Only (Ctrl+H)
                .child(
                    div()
                        .id(HEADER_CONTRACT_DOM_IDS[11])
                        .flex()
                        .items_center()
                        .p(px(2.0))
                        .rounded_md()
                        .bg(theme.bg_panel)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .child(
                            div()
                                .id(HEADER_CONTRACT_DOM_IDS[12])
                                .px(px(8.0))
                                .py(px(2.5))
                                .rounded_sm()
                                .bg(if !workspace.filters.show_only_filtered {
                                    theme.accent
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(move |s| {
                                    if workspace.filters.show_only_filtered {
                                        s.bg(theme.btn_hover)
                                    } else {
                                        s
                                    }
                                })
                                .tooltip(render_tooltip("Display all ingested log lines", Some("Ctrl+H"), theme))
                                .text_color(if !workspace.filters.show_only_filtered {
                                    rgb(0xffffff)
                                } else {
                                    theme.text_muted
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    if this.filters.show_only_filtered {
                                        this.toggle_filtered_only(cx);
                                    }
                                }))
                                .child("All Lines"),
                        )
                        .child(
                            div()
                                .id(HEADER_CONTRACT_DOM_IDS[13])
                                .px(px(8.0))
                                .py(px(2.5))
                                .rounded_sm()
                                .bg(if workspace.filters.show_only_filtered {
                                    theme.accent
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(move |s| {
                                    if !workspace.filters.show_only_filtered {
                                        s.bg(theme.btn_hover)
                                    } else {
                                        s
                                    }
                                })
                                .tooltip(render_tooltip("Display only lines matching active filters", Some("Ctrl+H"), theme))
                                .text_color(if workspace.filters.show_only_filtered {
                                    rgb(0xffffff)
                                } else {
                                    theme.text_muted
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    if !this.filters.show_only_filtered {
                                        this.toggle_filtered_only(cx);
                                    }
                                }))
                                .child("Filtered Only"),
                        ),
                )
                // Find Toggle Button (btn-toolbar-find, Ctrl+F)
                .child(
                    div()
                        .id(HEADER_CONTRACT_DOM_IDS[14])
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_md()
                        .border_1()
                        .border_color(if workspace.search_ctrl.is_visible {
                            theme.accent
                        } else {
                            theme.border_subtle
                        })
                        .bg(if workspace.search_ctrl.is_visible {
                            theme.accent_muted
                        } else {
                            theme.bg_panel
                        })
                        .hover(move |s| {
                            if !workspace.search_ctrl.is_visible {
                                s.bg(theme.btn_hover)
                            } else {
                                s
                            }
                        })
                        .tooltip(render_tooltip("Search text in log buffer", Some("Ctrl+F"), theme))
                        .text_color(if workspace.search_ctrl.is_visible {
                            theme.accent_muted_fg
                        } else {
                            theme.text_primary
                        })
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.toggle_search_bar(cx);
                        }))
                        .child("🔍 Find"),
                )
                // Conditional Update Available Badge (btn-toolbar-update)
                .when_some(
                    resolve_toolbar_update_badge_tag(
                        &workspace.updater.check_state,
                        &workspace.updater.settings,
                        workspace.is_zen_mode,
                    ),
                    |parent, tag| {
                        let tooltip_text = format!(
                            "Update available ({tag}) — click to view release notes"
                        );
                        parent.child(
                            div()
                                .id(TOOLBAR_UPDATE_BADGE_DOM_ID)
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded_md()
                                .border_1()
                                .border_color(theme.accent)
                                .bg(theme.accent_muted)
                                .hover(move |s| s.bg(theme.accent_hover).text_color(rgb(0xffffff)))
                                .tooltip(render_tooltip(tooltip_text, None, theme))
                                .text_color(theme.accent_muted_fg)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_shrink_0()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.open_update_modal(cx);
                                }))
                                .child(format!("↑ {tag}")),
                        )
                    },
                )
                // Overflow Menu Button (btn-toolbar-overflow-menu, ⋯)
                .child(
                    div()
                        .relative()
                        .child(
                            div()
                                .id(HEADER_CONTRACT_DOM_IDS[15])
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded_md()
                                .bg(if workspace.is_overflow_menu_open {
                                    theme.btn_hover
                                } else {
                                    theme.bg_panel
                                })
                                .border_1()
                                .border_color(if workspace.is_overflow_menu_open {
                                    theme.accent
                                } else {
                                    theme.border_subtle
                                })
                                .hover(move |s| s.bg(theme.btn_hover))
                                .tooltip(render_tooltip("More options and actions", None, theme))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if workspace.is_overflow_menu_open {
                                    theme.accent
                                } else {
                                    theme.text_primary
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.toggle_overflow_menu(cx);
                                }))
                                .child("⋯"),
                        )
                        .children(render_overflow_menu(workspace, cx)),
                )
                // CSD Window Controls (Min, Max, Close) when should_render_csd is true
                .children(crate::components::titlebar::render_window_controls(is_csd, theme, cx)),
        )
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

/// Renders the floating ADB device selector popover menu
fn render_device_dropdown(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let selected_serial = workspace.adb.selected_device.clone();

    div()
        .id("dropdown-adb-devices")
        .occlude()
        .absolute()
        .top(px(30.0))
        .left(px(0.0))
        .w(px(290.0))
        .bg(theme.bg_panel)
        .border_1()
        .border_color(theme.border)
        .rounded_lg()
        .shadow_lg()
        .p(px(6.0))
        .flex()
        .flex_col()
        .gap_1()
        // Header
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.0))
                .py(px(4.0))
                .border_b_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_muted)
                        .child(format!(
                            "CONNECTED DEVICES ({})",
                            workspace.adb.device_details.len()
                        )),
                )
                .child(
                    div()
                        .id("btn-dropdown-rescan")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_sm()
                        .bg(theme.bg_card)
                        .hover(move |s| s.bg(theme.btn_hover))
                        .text_size(px(10.0))
                        .text_color(theme.accent)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.refresh_adb_devices(cx);
                        }))
                        .child("🔄 Rescan"),
                ),
        )
        // Device Items List
        .children(if workspace.adb.device_details.is_empty() {
            vec![div()
                .px(px(8.0))
                .py(px(12.0))
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .text_size(px(11.0))
                .text_color(theme.text_muted)
                .child(if workspace.adb.is_scanning {
                    "Scanning for devices..."
                } else {
                    "No Android devices detected"
                })
                .child(
                    div()
                        .text_size(px(9.5))
                        .text_color(theme.text_muted)
                        .child("Check USB cable & Developer Options"),
                )
                .into_any_element()]
        } else {
            workspace
                .adb
                .device_details
                .iter()
                .map(|dev| {
                    let serial = dev.serial.clone();
                    let is_selected = selected_serial.as_ref() == Some(&serial);
                    let is_ready = dev.is_ready();

                    div()
                        .id(ElementId::Name(format!("device-item-{}", serial).into()))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded_md()
                        .bg(if is_selected {
                            theme.bg_card
                        } else {
                            theme.bg_panel
                        })
                        .border_1()
                        .border_color(if is_selected {
                            theme.border
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(move |s| s.bg(theme.btn_hover))
                        .cursor_pointer()
                        .on_click(cx.listener({
                            let s = serial.clone();
                            move |this, _, _window, cx| {
                                this.select_adb_device(s.clone(), cx);
                            }
                        }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(if is_ready {
                                    theme.success_green
                                } else {
                                    theme.warning_amber
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(if is_selected {
                                                    FontWeight::BOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(theme.text_primary)
                                                .child(dev.short_name()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(9.5))
                                                .font_family("monospace")
                                                .text_color(theme.text_muted)
                                                .child(format!("{} • {}", dev.serial, dev.state)),
                                        ),
                                ),
                        )
                        .child(if is_selected {
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.accent)
                                .font_weight(FontWeight::BOLD)
                                .child("✓")
                        } else {
                            div()
                        })
                        .into_any_element()
                })
                .collect()
        })
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would pull in `gpui::test`, shadowing the std `#[test]` attribute.
    use super::{resolve_toolbar_update_badge_tag, TOOLBAR_UPDATE_BADGE_DOM_ID};
    use crate::theme::{rgba_to_rgb24, Theme};
    use crate::workspace::updater::{ReleaseInfo, UpdateCheckState, UpdateSettings};

    #[test]
    fn test_resolve_toolbar_update_badge_tag() {
        assert_eq!(TOOLBAR_UPDATE_BADGE_DOM_ID, "btn-toolbar-update");

        let release = ReleaseInfo {
            tag_name: "0.2.8".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8".to_string(),
            ..Default::default()
        };
        let available = UpdateCheckState::UpdateAvailable(release);
        let default_settings = UpdateSettings::default();

        // Visible when UpdateAvailable, unskipped, and not in Zen mode
        assert_eq!(
            resolve_toolbar_update_badge_tag(&available, &default_settings, false),
            Some("v0.2.8".to_string())
        );

        // Hidden in Zen mode
        assert_eq!(
            resolve_toolbar_update_badge_tag(&available, &default_settings, true),
            None
        );

        // Hidden when skipped (with case/prefix normalization)
        let skipped = UpdateSettings {
            skipped_version: Some("V0.2.8".to_string()),
            ..Default::default()
        };
        assert_eq!(
            resolve_toolbar_update_badge_tag(&available, &skipped, false),
            None
        );

        // Newer release bypasses older skipped version
        let newer_available = UpdateCheckState::UpdateAvailable(ReleaseInfo {
            tag_name: "v0.2.9".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.9".to_string(),
            ..Default::default()
        });
        assert_eq!(
            resolve_toolbar_update_badge_tag(&newer_available, &skipped, false),
            Some("v0.2.9".to_string())
        );

        // Hidden for non-available states
        for state in [
            UpdateCheckState::Idle,
            UpdateCheckState::Checking,
            UpdateCheckState::UpToDate {
                checked_version: "0.2.8".to_string(),
                release: None,
            },
            UpdateCheckState::Error("network error".to_string()),
        ] {
            assert_eq!(
                resolve_toolbar_update_badge_tag(&state, &default_settings, false),
                None
            );
        }

        // Resting and hover WCAG AA contrast in both Dark and Light themes
        for (name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
            assert!(
                loganalysis_core::contrast_ratio(
                    rgba_to_rgb24(theme.accent_muted),
                    rgba_to_rgb24(theme.accent_muted_fg)
                ) >= 4.5,
                "{name} theme: btn-toolbar-update resting contrast must meet WCAG AA >= 4.5:1"
            );
            assert!(
                loganalysis_core::contrast_ratio(rgba_to_rgb24(theme.accent_hover), 0xffffff)
                    >= 4.5,
                "{name} theme: btn-toolbar-update hover contrast must meet WCAG AA >= 4.5:1"
            );
        }
    }
}
