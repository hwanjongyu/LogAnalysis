use gpui::prelude::FluentBuilder;
use gpui::*;
use loganalysis_core::LogSource;

use crate::components::tooltip::render_tooltip;
use crate::workspace::updater::{
    format_display_tag, should_show_status_update_pill, UpdateCheckState,
};
use crate::workspace::LogAnalysisWorkspace;

pub fn render_status_bar(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> impl IntoElement {
    let theme = workspace.theme;
    let row_count = workspace
        .filter_result
        .as_ref()
        .map(|r| r.visible_indices.len())
        .unwrap_or(0);
    let total_lines = workspace
        .log_source
        .as_ref()
        .map(|s| s.line_count())
        .unwrap_or(0);
    let total_matched: usize = workspace
        .filter_result
        .as_ref()
        .map(|r| r.total_matched_lines)
        .unwrap_or(0);
    let (total_errors, total_warnings) = workspace
        .heatmap_data
        .as_ref()
        .map(|h| (h.total_errors, h.total_warnings))
        .unwrap_or((0, 0));
    let selected_dt = workspace.get_selected_delta_time();
    let font_size = workspace.font_size;
    let font_size_f32: f32 = font_size.into();
    let selected_real_line = workspace
        .resolve_active_selected_line()
        .map(|sel| sel.source_idx);
    let bookmark_count = workspace.bookmarks.len();
    let (mem_str, mem_backend) = workspace.get_buffer_memory_display();

    let visible_pct = if total_lines > 0 {
        (row_count as f64 / total_lines as f64) * 100.0
    } else {
        0.0
    };

    div()
        .h(px(28.0))
        .w_full()
        .bg(theme.bg_header)
        .border_t_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.0))
        // Left: Live Status Indicator Dot + Status Message
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(
                    if workspace.adb.is_streaming {
                        if workspace.adb.is_paused {
                            theme.warning_amber
                        } else {
                            theme.success_green
                        }
                    } else {
                        theme.accent
                    },
                ))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child(workspace.status_text.clone()),
                ),
        )
        // Right: Telemetry Metrics & Interactive Font Zoom
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_family("monospace")
                .text_size(px(10.5))
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_xs()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().text_color(theme.text_muted).child("Visible:"))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(format!("{}/{}", row_count, total_lines)),
                        )
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .text_size(px(9.5))
                                .child(format!("({:.1}%)", visible_pct)),
                        ),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_xs()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().text_color(theme.text_muted).child("Matched:"))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if total_matched > 0 {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                })
                                .child(format!("{}", total_matched)),
                        ),
                )
                // Buffer Storage & Memory Telemetry
                .child(
                    div()
                        .id("status-storage-telemetry")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_xs()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .items_center()
                        .gap_1()
                        .tooltip(render_tooltip(
                            &format!("Buffer storage mode: {mem_backend} zero-copy engine"),
                            None,
                            theme,
                        ))
                        .child(div().text_color(theme.text_muted).child("💾"))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(mem_str),
                        )
                        .child(
                            div()
                                .text_color(theme.accent)
                                .text_size(px(9.0))
                                .child(format!("[{}]", mem_backend)),
                        ),
                )
                .when(total_errors > 0 || total_warnings > 0, |parent| {
                    parent.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(theme.bg_card)
                            .border_1()
                            .border_color(theme.border)
                            .when(total_errors > 0, |s| {
                                s.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_color(theme.error_red)
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(theme.error_red),
                                        )
                                        .child(format!("{} err", total_errors)),
                                )
                            })
                            .when(total_warnings > 0, |s| {
                                s.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_color(theme.warning_text)
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(theme.warning_text),
                                        )
                                        .child(format!("{} warn", total_warnings)),
                                )
                            }),
                    )
                })
                .when(bookmark_count > 0, |parent| {
                    parent.child(
                        div()
                            .id("btn-status-bookmarks")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(theme.accent_muted)
                            .border_1()
                            .border_color(theme.accent)
                            .text_color(theme.accent_muted_fg)
                            .hover(move |s| s.bg(theme.accent_hover).text_color(rgb(0xffffff)))
                            .tooltip(render_tooltip(
                                "Open triage bookmarks drawer",
                                Some("Ctrl+B"),
                                theme,
                            ))
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_bookmark_drawer(cx);
                            }))
                            .child("🔖")
                            .child(format!("{} bm", bookmark_count)),
                    )
                })
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_xs()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().text_color(theme.text_muted).child("Line:"))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(if let Some(line_idx) = selected_real_line {
                                    format!("{}", line_idx + 1)
                                } else {
                                    "-".to_string()
                                }),
                        ),
                )
                .when_some(selected_dt, |parent, (dt_str, latency, _)| {
                    let (badge_bg, badge_fg, icon) = match latency {
                        loganalysis_core::LatencyLevel::Normal => {
                            (theme.bg_card, theme.text_muted, "⏱️")
                        }
                        loganalysis_core::LatencyLevel::Warning => {
                            (rgba(0xf59e0b25), theme.warning_text, "▲")
                        }
                        loganalysis_core::LatencyLevel::Critical => {
                            (rgba(0xef444425), theme.error_red, "⚠️")
                        }
                    };
                    parent.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(badge_bg)
                            .border_1()
                            .border_color(theme.border)
                            .text_color(badge_fg)
                            .child(icon)
                            .child(format!("Δt: {dt_str}")),
                    )
                })
                // Interactive Zoom Controls
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id("btn-status-zoom-out")
                                .px(px(5.0))
                                .rounded_sm()
                                .bg(theme.bg_card)
                                .cursor_pointer()
                                .tooltip(render_tooltip(
                                    "Decrease font size",
                                    Some("Ctrl+-"),
                                    theme,
                                ))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.zoom(-1.0, cx);
                                }))
                                .child("-"),
                        )
                        .child(div().px(px(4.0)).child(format!("{:.0}px", font_size_f32)))
                        .child(
                            div()
                                .id("btn-status-zoom-in")
                                .px(px(5.0))
                                .rounded_sm()
                                .bg(theme.bg_card)
                                .cursor_pointer()
                                .tooltip(render_tooltip(
                                    "Increase font size",
                                    Some("Ctrl+="),
                                    theme,
                                ))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.zoom(1.0, cx);
                                }))
                                .child("+"),
                        ),
                )
                // Shortcut Guide / Command Palette Quick Trigger
                .child(
                    div()
                        .id("btn-status-help")
                        .px(px(6.0))
                        .py_0p5()
                        .rounded_xs()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.btn_hover).text_color(theme.text_primary))
                        .tooltip(render_tooltip(
                            "Command Palette & shortcuts",
                            Some("Ctrl+P"),
                            theme,
                        ))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_muted)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_command_palette(cx);
                            if this.command_palette.is_open {
                                let fh = this.palette_input.read(cx).focus_handle.clone();
                                window.focus(&fh, cx);
                            }
                        }))
                        .child("?"),
                )
                // Update-Available Pill (hidden when version is skipped)
                .when_some(
                    if should_show_status_update_pill(
                        &workspace.updater.check_state,
                        &workspace.updater.settings,
                    ) {
                        match &workspace.updater.check_state {
                            UpdateCheckState::UpdateAvailable(info) => {
                                Some(format_display_tag(&info.tag_name))
                            }
                            _ => None,
                        }
                    } else {
                        None
                    },
                    |parent, normalized_tag| {
                        let tooltip_text = format!(
                            "Update available ({normalized_tag}) — click to view release details"
                        );
                        parent.child(
                            div()
                                .id("btn-status-update-available")
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_1p5()
                                .py_0p5()
                                .rounded_xs()
                                .bg(theme.accent_muted)
                                .border_1()
                                .border_color(theme.accent)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.accent_muted_fg)
                                .hover(move |s| s.bg(theme.accent_hover).text_color(rgb(0xffffff)))
                                .tooltip(render_tooltip(tooltip_text, None, theme))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.open_update_modal(cx);
                                }))
                                .child(format!("↑ {normalized_tag}")),
                        )
                    },
                )
                // Interactive App Version Badge
                .child(
                    div()
                        .id("btn-status-version")
                        .cursor_pointer()
                        .px_1p5()
                        .py_0p5()
                        .rounded_xs()
                        .bg(theme.bg_card)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .hover(|s| s.bg(theme.btn_hover).text_color(theme.text_primary))
                        .tooltip(render_tooltip(
                            "Check for updates / view release status",
                            None,
                            theme,
                        ))
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.open_update_modal(cx);
                        }))
                        .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                ),
        )
}
