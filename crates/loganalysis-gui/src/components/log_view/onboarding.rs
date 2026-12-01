use gpui::prelude::FluentBuilder;
use gpui::*;

use super::scroll_math::{
    compute_recent_list_height_px, compute_recent_scrollbar_thumb, format_compact_recent_path,
    resolve_recent_scroll_wheel, visible_recent_files_slice, RECENT_PATH_MAX_CHARS,
    RECENT_WORKSPACES_COLLAPSED_COUNT, RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX,
    RECENT_WORKSPACE_ROW_GAP_PX, RECENT_WORKSPACE_ROW_HEIGHT_PX,
};
use crate::components::tooltip::render_tooltip;
use crate::workspace::LogAnalysisWorkspace;

/// Secondary pane empty state when no file is loaded in Pane B
pub(super) fn render_secondary_empty_state(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;

    div()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .bg(theme.bg_dark)
        .child(
            div()
                .w(px(400.0))
                .rounded_xl()
                .bg(theme.bg_panel)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(1.0))
                        .w_full()
                        .bg(theme.border_highlight),
                )
                .child(
                    div()
                        .p(px(22.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_4()
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child("📂 Secondary Split Pane"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_muted)
                                .text_align(TextAlign::Center)
                                .child("Load a reference log file or previous session capture to compare side-by-side with microsecond timestamp correlation."),
                        )
                        .child(
                            div()
                                .id("btn-secondary-empty-open")
                                .px(px(16.0))
                                .py(px(8.0))
                                .rounded_md()
                                .bg(theme.accent)
                                .hover(move |s| s.bg(theme.accent_hover))
                                .text_color(rgb(0xffffff))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.prompt_open_secondary_file(Some(window), cx);
                                }))
                                .child("📂 Choose Log File..."),
                        ),
                ),
        )
}

/// Helper to render a keyboard shortcut chip with label
pub(super) fn render_kbd_chip(
    shortcut: &'static str,
    label: &'static str,
    theme: crate::theme::Theme,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(crate::components::toolbar::render_kbd_badge(
            shortcut, theme,
        ))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child(label),
        )
}

/// Primary pane onboarding layout (3 Pillars + Recent Workspaces + Cheat Sheet)
pub(super) fn render_onboarding_empty_state(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let selected_dev_info = workspace.get_selected_device_info();
    let has_devices = !workspace.adb.device_details.is_empty();
    let is_scanning = workspace.adb.is_scanning;

    div()
        .id("onboarding-scroll-container")
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .justify_start()
        .p(px(16.0))
        .child(
            div()
                .w_full()
                .max_w(px(860.0))
                .flex_shrink_0()
                .my_auto()
                .flex()
                .flex_col()
                .items_center()
                .gap_3p5()
                // Title Header
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(12.0))
                                        .h(px(12.0))
                                        .rounded_sm()
                                        .bg(theme.accent)
                                        .shadow_sm(),
                                )
                                .child(
                                    div()
                                        .text_size(px(22.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child("LogAnalysis Studio"),
                                )
                                .child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded_xs()
                                        .bg(theme.bg_badge)
                                        .text_size(px(9.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.accent)
                                        .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(theme.text_muted)
                                .child("GPU-Accelerated High-Performance Exploration for Android & System Logs"),
                        ),
                )
                // 3-Pillar Ingestion Grid
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .gap_3p5()
                        // Pillar 1: Local File Ingestion
                        .child(
                            div()
                                .flex_1()
                                .rounded_xl()
                                .bg(theme.bg_panel)
                                .border_1()
                                .border_color(theme.border)
                                .shadow_md()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(1.0))
                                        .w_full()
                                        .bg(theme.border_highlight),
                                )
                                .child(
                                    div()
                                        .p(px(14.0))
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .text_size(px(14.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_primary)
                                                        .child("📂 Local Log File"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_muted)
                                                        .child("Inspect local dumps, logcat, and crash logs."),
                                                )
                                                .child(
                                                    div()
                                                        .id("drop-zone-local-file")
                                                        .mt(px(4.0))
                                                        .p(px(10.0))
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_dashed()
                                                        .border_color(theme.border_subtle)
                                                        .bg(theme.bg_card)
                                                        .hover(|s| s.bg(theme.btn_hover).border_color(theme.accent))
                                                        .cursor_pointer()
                                                        .flex()
                                                        .flex_col()
                                                        .items_center()
                                                        .justify_center()
                                                        .gap_1()
                                                        .on_click(cx.listener(|this, _, window, cx| {
                                                            this.prompt_open_file(Some(window), cx);
                                                        }))
                                                        .child(div().text_size(px(18.0)).child("📂"))
                                                        .child(
                                                            div()
                                                                .text_size(px(10.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(theme.text_primary)
                                                                .child("Drop file or click here"),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-empty-state-open")
                                                .w_full()
                                                .py(px(7.5))
                                                .rounded_md()
                                                .bg(theme.accent)
                                                .hover(move |s| s.bg(theme.accent_hover))
                                                .text_color(rgb(0xffffff))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .gap_1p5()
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.prompt_open_file(Some(window), cx);
                                                }))
                                                .child("Open File")
                                                .child(crate::components::toolbar::render_kbd_badge_on_accent("Ctrl+O")),
                                        ),
                                ),
                        )
                        // Pillar 2: Multi-File Interleaved Merge
                        .child(
                            div()
                                .flex_1()
                                .rounded_xl()
                                .bg(theme.bg_panel)
                                .border_1()
                                .border_color(theme.border)
                                .shadow_md()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(1.0))
                                        .w_full()
                                        .bg(theme.border_highlight),
                                )
                                .child(
                                    div()
                                        .p(px(14.0))
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .text_size(px(14.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_primary)
                                                        .child("🔀 Multi-File Merge"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_muted)
                                                        .child("Interleave multiple logs chronologically."),
                                                )
                                                .child(
                                                    div()
                                                        .mt(px(4.0))
                                                        .p(px(10.0))
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_color(theme.border_subtle)
                                                        .bg(theme.bg_card)
                                                        .flex()
                                                        .flex_col()
                                                        .justify_center()
                                                        .gap_1()
                                                        .child(
                                                            div()
                                                                .text_size(px(10.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(theme.text_muted)
                                                                .child("⚡ Chronological Stable Sort"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(theme.text_muted)
                                                                .child("⏱️ Microsecond Interleaving"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(theme.text_muted)
                                                                .child("🔗 Stack Trace Continuity"),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-empty-state-merge")
                                                .w_full()
                                                .py(px(7.5))
                                                .rounded_md()
                                                .bg(theme.accent)
                                                .hover(move |s| s.bg(theme.accent_hover))
                                                .text_color(rgb(0xffffff))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .gap_1p5()
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.prompt_open_merged_files(Some(window), cx);
                                                }))
                                                .child("Merge Files")
                                                .child(crate::components::toolbar::render_kbd_badge_on_accent("Ctrl+Shift+M")),
                                        ),
                                ),
                        )
                        // Pillar 3: Live Android ADB Stream
                        .child(
                            div()
                                .flex_1()
                                .rounded_xl()
                                .bg(theme.bg_panel)
                                .border_1()
                                .border_color(theme.border)
                                .shadow_md()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(1.0))
                                        .w_full()
                                        .bg(theme.border_highlight),
                                )
                                .child(
                                    div()
                                        .p(px(14.0))
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .gap_3()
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
                                                                .text_size(px(14.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(theme.text_primary)
                                                                .child("📱 Live Android ADB"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("btn-welcome-rescan-adb")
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
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_muted)
                                                        .child("Stream live logcat with process isolation."),
                                                )
                                                .child(
                                                    if is_scanning {
                                                        div()
                                                            .mt(px(4.0))
                                                            .p(px(10.0))
                                                            .rounded_md()
                                                            .bg(theme.bg_card)
                                                            .text_size(px(11.0))
                                                            .text_color(theme.text_muted)
                                                            .child("Scanning for connected devices...")
                                                    } else if has_devices {
                                                        let dev_info = selected_dev_info;
                                                        let dev_name = dev_info.map(|d| d.short_name()).unwrap_or_else(|| "Connected Device".to_string());
                                                        let dev_serial = dev_info.map(|d| d.serial.clone()).unwrap_or_default();
                                                        let is_ready = dev_info.map(|d| d.is_ready()).unwrap_or(false);

                                                        div()
                                                            .mt(px(4.0))
                                                            .p(px(10.0))
                                                            .rounded_md()
                                                            .bg(theme.bg_card)
                                                            .border_1()
                                                            .border_color(theme.border_subtle)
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
                                                                            .flex()
                                                                            .items_center()
                                                                            .gap_2()
                                                                            .child(
                                                                                div()
                                                                                    .w(px(7.0))
                                                                                    .h(px(7.0))
                                                                                    .rounded_full()
                                                                                    .bg(if is_ready { theme.success_green } else { theme.warning_amber }),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_size(px(11.5))
                                                                                    .font_weight(FontWeight::BOLD)
                                                                                    .text_color(theme.text_primary)
                                                                                    .child(dev_name),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_size(px(10.0))
                                                                            .text_color(if is_ready { theme.success_green } else { theme.warning_text })
                                                                            .child(if is_ready { "Ready" } else { "Unauthorized" }),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(9.5))
                                                                    .font_family("monospace")
                                                                    .text_color(theme.text_muted)
                                                                    .child(format!("Serial: {} • {} found", dev_serial, workspace.adb.device_details.len())),
                                                            )
                                                    } else {
                                                        div()
                                                            .mt(px(4.0))
                                                            .p(px(10.0))
                                                            .rounded_md()
                                                            .bg(theme.bg_card)
                                                            .border_1()
                                                            .border_color(theme.border_subtle)
                                                            .flex()
                                                            .flex_col()
                                                            .gap_1()
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.0))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(theme.warning_text)
                                                                    .child("No Android devices detected"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(9.5))
                                                                    .text_color(theme.text_muted)
                                                                    .child("Enable USB Debugging in Developer Options"),
                                                            )
                                                    },
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-empty-state-adb")
                                                .w_full()
                                                .py(px(7.5))
                                                .rounded_md()
                                                .bg(if has_devices { theme.success_green } else { theme.bg_card })
                                                .hover(move |s| {
                                                    if has_devices {
                                                        s.bg(theme.success_hover)
                                                    } else {
                                                        s.bg(theme.btn_hover)
                                                    }
                                                })
                                                .text_color(if has_devices { theme.on_success } else { theme.text_muted })
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                    if !this.adb.device_details.is_empty() {
                                                        this.start_adb_stream(cx);
                                                    } else {
                                                        this.refresh_adb_devices(cx);
                                                    }
                                                }))
                                                .child(
                                                    if is_scanning {
                                                        "📱 Scanning ADB...".to_string()
                                                    } else if let Some(info) = selected_dev_info {
                                                        format!("⚡ Stream from {}", info.short_name())
                                                    } else if has_devices {
                                                        "⚡ Start Live ADB Stream".to_string()
                                                    } else {
                                                        "🔄 Scan for Devices".to_string()
                                                    },
                                                ),
                                        ),
                                ),
                        ),
                )
                // Recent Workspaces Shelf (when recent_files is not empty)
                .children(if !workspace.recent_files.is_empty() {
                    let total = workspace.recent_files.len();
                    let is_expanded = workspace.is_recent_workspaces_expanded;
                    let (visible_recents, hidden_count) =
                        visible_recent_files_slice(&workspace.recent_files, is_expanded);
                    let list_height_opt = compute_recent_list_height_px(total, is_expanded);

                    let recent_items: Vec<AnyElement> = visible_recents
                        .iter()
                        .map(|path_buf| {
                            let path_clone = path_buf.clone();
                            let path_for_remove = path_buf.clone();
                            let path_display = path_buf.to_string_lossy().to_string();
                            let file_name = path_buf
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .filter(|n| !n.is_empty())
                                .unwrap_or_else(|| path_display.clone());
                            let compact_parent =
                                format_compact_recent_path(path_buf, RECENT_PATH_MAX_CHARS);

                            div()
                                .id(ElementId::Name(
                                    format!("recent-item-{path_display}").into(),
                                ))
                                .h(px(RECENT_WORKSPACE_ROW_HEIGHT_PX))
                                .flex_shrink_0()
                                .px(px(10.0))
                                .rounded_md()
                                .bg(theme.bg_card)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| {
                                    s.bg(theme.btn_hover)
                                        .border_color(theme.accent)
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .tooltip(render_tooltip(
                                    path_display.clone(),
                                    None,
                                    theme,
                                ))
                                .on_click(cx.listener(move |this, _, _window, cx| {
                                    this.open_file(&path_clone, cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .flex_shrink_0()
                                                .child("📄"),
                                        )
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(11.5))
                                                .text_color(theme.text_primary)
                                                .whitespace_nowrap()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .child(file_name),
                                        )
                                        .when(!compact_parent.is_empty(), |s| {
                                            s.child(
                                                div()
                                                    .font_family("monospace")
                                                    .text_size(px(10.0))
                                                    .text_color(theme.kbd_fg)
                                                    .whitespace_nowrap()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .child(compact_parent),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent_muted_fg)
                                                .whitespace_nowrap()
                                                .child("Open ➔"),
                                        )
                                        .child(
                                            div()
                                                .id(ElementId::Name(
                                                    format!(
                                                        "btn-remove-recent-{path_display}"
                                                    )
                                                    .into(),
                                                ))
                                                .px(px(5.0))
                                                .py(px(1.5))
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .text_size(px(10.5))
                                                .text_color(theme.kbd_fg)
                                                .hover(|s| {
                                                    s.bg(theme.error_red)
                                                        .text_color(theme.on_error)
                                                })
                                                .tooltip(render_tooltip(
                                                    "Remove from recent workspaces",
                                                    None,
                                                    theme,
                                                ))
                                                .on_click(cx.listener(
                                                    move |this, _, _window, cx| {
                                                        cx.stop_propagation();
                                                        this.remove_recent_file_async(
                                                            &path_for_remove,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child("✕"),
                                        ),
                                )
                                .into_any_element()
                        })
                        .collect();

                    let list_container = if let Some(list_height_px) = list_height_opt {
                        let rendered_track_height: f32 =
                            workspace.recent_workspaces_scroll_handle.bounds().size.height.into();
                        let rendered_max_scroll_y: f32 = workspace
                            .recent_workspaces_scroll_handle
                            .max_offset()
                            .height
                            .into();
                        let rendered_scroll_y: f32 =
                            (-workspace.recent_workspaces_scroll_handle.offset().y).into();
                        let thumb_opt = compute_recent_scrollbar_thumb(
                            rendered_track_height,
                            rendered_max_scroll_y,
                            rendered_scroll_y,
                        );
                        let handle_for_prepaint =
                            workspace.recent_workspaces_scroll_handle.clone();
                        let weak_for_prepaint = cx.entity().downgrade();

                        div()
                            .h(px(list_height_px))
                            .w_full()
                            .flex()
                            .flex_row()
                            .gap_1p5()
                            .on_children_prepainted(move |_, window, _cx| {
                                let latest_track_height: f32 =
                                    handle_for_prepaint.bounds().size.height.into();
                                let latest_max_scroll_y: f32 =
                                    handle_for_prepaint.max_offset().height.into();
                                let latest_scroll_y: f32 =
                                    (-handle_for_prepaint.offset().y).into();
                                if (latest_max_scroll_y - rendered_max_scroll_y).abs() > 0.5
                                    || (latest_scroll_y - rendered_scroll_y).abs() > 0.5
                                    || (latest_track_height - rendered_track_height).abs() > 0.5
                                {
                                    let weak = weak_for_prepaint.clone();
                                    window.on_next_frame(move |_, cx| {
                                        let _ = weak.update(cx, |_, cx| cx.notify());
                                    });
                                }
                            })
                            .child(
                                div()
                                    .id("recent-workspaces-scroll-list")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&workspace.recent_workspaces_scroll_handle)
                                    .on_scroll_wheel(cx.listener(
                                        |this, event: &ScrollWheelEvent, window, cx| {
                                            let delta_y = f32::from(
                                                event.delta.pixel_delta(window.line_height()).y,
                                            );
                                            let max_scroll_y = f32::from(
                                                this.recent_workspaces_scroll_handle
                                                    .max_offset()
                                                    .height,
                                            )
                                            .max(0.0);
                                            let (next_offset_y, consume) =
                                                resolve_recent_scroll_wheel(
                                                    this.recent_workspaces_last_offset_y,
                                                    delta_y,
                                                    max_scroll_y,
                                                );
                                            this.recent_workspaces_scroll_handle
                                                .set_offset(point(px(0.0), px(next_offset_y)));
                                            this.recent_workspaces_last_offset_y = next_offset_y;
                                            if consume {
                                                cx.stop_propagation();
                                            }
                                        },
                                    ))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .w_full()
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(RECENT_WORKSPACE_ROW_GAP_PX))
                                            .pb(px(RECENT_WORKSPACE_LIST_BOTTOM_PAD_PX))
                                            .children(recent_items),
                                    ),
                            )
                            .children(thumb_opt.map(|(thumb_top, thumb_height)| {
                                let thumb_color = if workspace.is_dragging_recent_scrollbar {
                                    theme.accent
                                } else if workspace.is_dark_theme {
                                    rgba(0xffffff38)
                                } else {
                                    rgba(0x00000038)
                                };
                                div()
                                    .id("recent-workspaces-scrollbar-track")
                                    .flex_shrink_0()
                                    .w(px(8.0))
                                    .h_full()
                                    .relative()
                                    .rounded_full()
                                    .bg(theme.bg_gutter)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                                            this.is_dragging_recent_scrollbar = true;
                                            this.scroll_recent_workspaces_to_mouse_y(
                                                event.position.y,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(
                                        div()
                                            .id("recent-workspaces-scrollbar-thumb")
                                            .absolute()
                                            .left(px(1.0))
                                            .right(px(1.0))
                                            .top(px(thumb_top))
                                            .h(px(thumb_height))
                                            .rounded_full()
                                            .bg(thumb_color)
                                            .hover(move |s| s.bg(theme.accent)),
                                    )
                            }))
                            .into_any_element()
                    } else {
                        div()
                            .id("recent-workspaces-scroll-list")
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(RECENT_WORKSPACE_ROW_GAP_PX))
                            .children(recent_items)
                            .into_any_element()
                    };

                    Some(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .rounded_xl()
                            .bg(theme.bg_panel)
                            .border_1()
                            .border_color(theme.border)
                            .shadow_sm()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(1.0))
                                    .w_full()
                                    .bg(theme.border_highlight),
                            )
                            .child(
                                div()
                                    .p(px(12.0))
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_muted)
                                                    .child(format!(
                                                        "🕒 RECENT WORKSPACES ({total})"
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_3()
                                                    .when(
                                                        total > RECENT_WORKSPACES_COLLAPSED_COUNT,
                                                        |s| {
                                                            s.child(
                                                                div()
                                                                    .id("btn-toggle-recent-workspaces")
                                                                    .px(px(6.0))
                                                                    .py(px(1.5))
                                                                    .rounded_sm()
                                                                    .bg(theme.accent_muted)
                                                                    .cursor_pointer()
                                                                    .text_size(px(10.0))
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(theme.accent_muted_fg)
                                                                    .hover(|s| {
                                                                        s.bg(theme.accent_hover)
                                                                            .text_color(gpui::white())
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        |this, _, _window, cx| {
                                                                            this.toggle_recent_workspaces_expanded(cx);
                                                                        },
                                                                    ))
                                                                    .child(if is_expanded {
                                                                        "Show less ▴".to_string()
                                                                    } else {
                                                                        format!(
                                                                            "Show all ({total}) ▾"
                                                                        )
                                                                    }),
                                                            )
                                                        },
                                                    )
                                                    .child(
                                                        div()
                                                            .id("btn-clear-recent-files")
                                                            .cursor_pointer()
                                                            .text_size(px(10.0))
                                                            .text_color(theme.text_muted)
                                                            .hover(|s| {
                                                                s.text_color(theme.error_red)
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, _window, cx| {
                                                                    this.clear_recent_files_async(
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child("Clear history"),
                                                    ),
                                            ),
                                    )
                                    .child(list_container)
                                    .when(!is_expanded && hidden_count > 0, |s| {
                                        s.child(
                                            div()
                                                .id("btn-recent-workspaces-more-hint")
                                                .w_full()
                                                .pt(px(2.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent_muted_fg)
                                                .hover(|s| s.text_color(theme.accent))
                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                    this.toggle_recent_workspaces_expanded(cx);
                                                }))
                                                .child(format!(
                                                    "+ {hidden_count} more recent — Show all ▾"
                                                )),
                                        )
                                    }),
                            ),
                    )
                } else {
                    None
                })
                // Interactive Keyboard Shortcut Cheat Sheet Bar
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .pt(px(10.0))
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(render_kbd_chip("Ctrl+O", "Open", theme))
                        .child(render_kbd_chip("Ctrl+P", "Palette", theme))
                        .child(render_kbd_chip("Ctrl+F", "Find", theme))
                        .child(render_kbd_chip("Ctrl+H", "Filter Mode", theme))
                        .child(render_kbd_chip("Ctrl+J", "Toggle Dock", theme))
                        .child(render_kbd_chip("Ctrl+\\", "Dual Split", theme))
                        .child(render_kbd_chip("Ctrl+Shift+M", "Merge", theme))
                        .child(render_kbd_chip("Ctrl+B", "Bookmarks", theme))
                        .child(render_kbd_chip("Ctrl+Shift+R", "Live ADB", theme)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::super::scroll_math::{
        compute_recent_list_height_px, visible_recent_files_slice,
        RECENT_WORKSPACES_COLLAPSED_COUNT, RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX,
    };

    #[test]
    fn test_onboarding_recent_shelf_collapsed_and_expanded_bounds() {
        let paths = ["a.log", "b.log", "c.log", "d.log", "e.log", "f.log"];
        let (collapsed, hidden) = visible_recent_files_slice(&paths, false);
        assert_eq!(collapsed.len(), RECENT_WORKSPACES_COLLAPSED_COUNT);
        assert_eq!(hidden, 3);
        assert_eq!(compute_recent_list_height_px(paths.len(), false), None);

        let (expanded, hidden_exp) = visible_recent_files_slice(&paths, true);
        assert_eq!(expanded.len(), 6);
        assert_eq!(hidden_exp, 0);
        assert_eq!(
            compute_recent_list_height_px(paths.len(), true),
            Some(RECENT_WORKSPACES_EXPANDED_MAX_HEIGHT_PX)
        );
    }
}
