use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::workspace::updater::{
    format_display_tag, format_published_date, validate_release_url, ReleaseInfo, UpdateCheckState,
    UpdateSettings,
};
use crate::workspace::LogAnalysisWorkspace;

fn active_release_info(state: &UpdateCheckState) -> Option<&ReleaseInfo> {
    match state {
        UpdateCheckState::UpdateAvailable(info) => Some(info),
        UpdateCheckState::UpToDate {
            release: Some(info),
            ..
        } => Some(info),
        _ => None,
    }
}

/// Pure presentation state derived from update check state, persisted settings, and theme.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UpdateModalViewModel {
    pub(crate) current_version: String,
    pub(crate) is_checking: bool,
    pub(crate) pill_label: &'static str,
    pub(crate) pill_bg: Rgba,
    pub(crate) pill_fg: Rgba,
    pub(crate) pill_border: Rgba,
    pub(crate) latest_version_text: String,
    pub(crate) published_date: Option<String>,
    pub(crate) is_skipped: bool,
    pub(crate) can_skip: bool,
    pub(crate) has_valid_release_url: bool,
    pub(crate) release_url: Option<String>,
    pub(crate) check_button_label: &'static str,
    pub(crate) auto_check_label: &'static str,
    pub(crate) notes_section: Option<String>,
    pub(crate) error_message: Option<String>,
}

/// Computes the pure view model for the Software Update modal.
pub(crate) fn build_update_modal_view_model(
    state: &UpdateCheckState,
    settings: &UpdateSettings,
    current_version: &str,
    theme: crate::theme::Theme,
) -> UpdateModalViewModel {
    let current_version = format!("v{}", current_version.trim_start_matches(['v', 'V']));
    let is_checking = matches!(state, UpdateCheckState::Checking);
    let release_info = active_release_info(state);

    let (pill_label, pill_bg, pill_fg, pill_border) = match state {
        UpdateCheckState::Idle => ("Ready", theme.bg_dark, theme.text_muted, theme.border),
        UpdateCheckState::Checking => (
            "Checking...",
            theme.accent_muted,
            theme.accent_muted_fg,
            theme.accent,
        ),
        UpdateCheckState::UpdateAvailable(_) => (
            "Update Available",
            theme.accent_muted,
            theme.accent_muted_fg,
            theme.accent,
        ),
        UpdateCheckState::UpToDate { .. } => (
            "Up to Date",
            rgba(0x10b98122),
            theme.success_green,
            theme.success_green,
        ),
        UpdateCheckState::Error(_) => (
            "Check Failed",
            rgba(0xef444422),
            theme.error_red,
            theme.error_red,
        ),
    };

    let latest_version_text = release_info
        .map(|info| format_display_tag(&info.tag_name))
        .unwrap_or_else(|| "—".to_string());
    let published_date =
        release_info.and_then(|info| format_published_date(info.published_at.as_deref()));
    let is_skipped = release_info.is_some_and(|info| settings.is_version_skipped(&info.tag_name));
    let can_skip = matches!(
        state,
        UpdateCheckState::UpdateAvailable(info) if !settings.is_version_skipped(&info.tag_name)
    );
    let release_url = release_info.and_then(|info| validate_release_url(&info.html_url).ok());
    let has_valid_release_url = release_url.is_some();

    let check_button_label = match state {
        UpdateCheckState::Idle => "Check Now",
        UpdateCheckState::Checking => "Checking...",
        _ => "Check Again",
    };

    let auto_check_label = if settings.auto_check_updates {
        "[✓] Auto-check for updates on startup (every 24h)"
    } else {
        "[ ] Auto-check for updates on startup"
    };

    let notes_section = match state {
        UpdateCheckState::UpdateAvailable(info) => Some(info.body.clone().unwrap_or_else(|| {
            "Release notes unavailable (rate-limit fallback or empty release description)."
                .to_string()
        })),
        UpdateCheckState::UpToDate {
            release: Some(info),
            ..
        } => info.body.clone(),
        _ => None,
    };

    let error_message = match state {
        UpdateCheckState::Error(msg) => Some(msg.clone()),
        _ => None,
    };

    UpdateModalViewModel {
        current_version,
        is_checking,
        pill_label,
        pill_bg,
        pill_fg,
        pill_border,
        latest_version_text,
        published_date,
        is_skipped,
        can_skip,
        has_valid_release_url,
        release_url,
        check_button_label,
        auto_check_label,
        notes_section,
        error_message,
    }
}

/// Renders the floating Software Update modal showing release status, notes, and actions.
pub fn render_update_modal(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !workspace.updater.is_modal_open {
        return None;
    }

    let theme = workspace.theme;
    let vm = build_update_modal_view_model(
        &workspace.updater.check_state,
        &workspace.updater.settings,
        env!("CARGO_PKG_VERSION"),
        theme,
    );

    Some(
        div()
            .id("modal-overlay-update")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000088))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(90.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _window, cx| {
                    this.close_update_modal(cx);
                }),
            )
            .child(
                div()
                    .id("update-modal-card")
                    .w(px(540.0))
                    .bg(theme.bg_card)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .shadow_xl()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _window, cx| {
                        cx.stop_propagation();
                    })
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                        if event.keystroke.key == "escape" {
                            this.close_update_modal(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(div().h(px(1.0)).w_full().bg(theme.border_highlight))
                    // Header
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(16.0))
                            .bg(theme.bg_header)
                            .border_b_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .child("Software Update"),
                                    )
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded_xs()
                                            .bg(vm.pill_bg)
                                            .border_1()
                                            .border_color(vm.pill_border)
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(vm.pill_fg)
                                            .child(vm.pill_label),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-update-modal")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_xs()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .hover(|s| s.bg(theme.row_hover).text_color(theme.text_primary))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.close_update_modal(cx);
                                    }))
                                    .child("✕"),
                            ),
                    )
                    // Body
                    .child(
                        div()
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap_3()
                            // Version Comparison Strip
                            .child(
                                div()
                                    .px(px(12.0))
                                    .py(px(10.0))
                                    .bg(theme.bg_dark)
                                    .border_1()
                                    .border_color(theme.border)
                                    .rounded_xs()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child("Current Version"),
                                            )
                                            .child(
                                                div()
                                                    .font_family("monospace")
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(vm.current_version),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(if let Some(date) = vm.published_date {
                                                        format!("Latest Release ({date})")
                                                    } else {
                                                        "Latest Release".to_string()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .when(vm.is_skipped, |parent| {
                                                        parent.child(
                                                            div()
                                                                .px_1p5()
                                                                .py_0p5()
                                                                .rounded_xs()
                                                                .bg(rgba(0xf59e0b22))
                                                                .text_size(px(10.0))
                                                                .text_color(theme.warning_text)
                                                                .child("Skipped"),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .font_family("monospace")
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(theme.text_primary)
                                                            .child(vm.latest_version_text),
                                                    ),
                                            ),
                                    ),
                            )
                            // State-specific message
                            .when(vm.is_checking, |parent| {
                                parent.child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(10.0))
                                        .rounded_xs()
                                        .bg(theme.bg_dark)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .text_size(px(12.0))
                                        .text_color(theme.text_muted)
                                        .child("Contacting GitHub Releases (api.github.com)..."),
                                )
                            })
                            .when(
                                matches!(
                                    workspace.updater.check_state,
                                    UpdateCheckState::UpToDate { .. }
                                ),
                                |parent| {
                                    parent.child(
                                        div()
                                            .px(px(12.0))
                                            .py(px(10.0))
                                            .rounded_xs()
                                            .bg(rgba(0x10b98114))
                                            .border_1()
                                            .border_color(theme.success_green)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .child("You are running the latest version of LogAnalysis."),
                                    )
                                },
                            )
                            .when_some(vm.error_message, |parent, msg| {
                                parent.child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(10.0))
                                        .rounded_xs()
                                        .bg(rgba(0xef444416))
                                        .border_1()
                                        .border_color(theme.error_red)
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.error_red)
                                                .child(msg),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child("Check your network connection or proxy settings and click Check Again."),
                                        ),
                                )
                            })
                            // Scrollable Release Notes Preview
                            .when_some(vm.notes_section, |parent, notes| {
                                parent.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_muted)
                                                .child("RELEASE NOTES"),
                                        )
                                        .child(
                                            div()
                                                .id("update-release-notes-scroll")
                                                .w_full()
                                                .max_h(px(200.0))
                                                .p(px(10.0))
                                                .rounded_xs()
                                                .bg(theme.bg_dark)
                                                .border_1()
                                                .border_color(theme.border)
                                                .overflow_y_scroll()
                                                .track_scroll(&workspace.update_notes_scroll_handle)
                                                .text_size(px(11.5))
                                                .line_height(px(17.0))
                                                .text_color(theme.text_primary)
                                                .child(notes),
                                        ),
                                )
                            })
                            // Startup Auto-Check Preference Toggle
                            .child(
                                div()
                                    .id("btn-toggle-auto-update-check")
                                    .cursor_pointer()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded_xs()
                                    .bg(theme.bg_dark)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .text_size(px(11.5))
                                    .text_color(theme.text_primary)
                                    .hover(|s| s.bg(theme.row_hover))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.toggle_auto_check_updates(cx);
                                    }))
                                    .child(vm.auto_check_label),
                            ),
                    )
                    // Footer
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
                            .child(div().when(vm.can_skip, |parent| {
                                parent.child(
                                    div()
                                        .id("btn-skip-update-version")
                                        .cursor_pointer()
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded_xs()
                                        .border_1()
                                        .border_color(theme.border)
                                        .bg(theme.bg_card)
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .hover(|s| {
                                            s.bg(theme.row_hover).text_color(theme.text_primary)
                                        })
                                        .on_click(cx.listener(|this, _, _window, cx| {
                                            this.skip_available_update_version(cx);
                                        }))
                                        .child("Skip This Version"),
                                )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("btn-check-updates-now")
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded_xs()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(theme.bg_card)
                                            .text_size(px(12.0))
                                            .text_color(if vm.is_checking {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .when(!vm.is_checking, |s| {
                                                s.cursor_pointer()
                                                    .hover(|h| h.bg(theme.row_hover))
                                                    .on_click(cx.listener(|this, _, _window, cx| {
                                                        this.check_for_updates_manual(cx);
                                                    }))
                                            })
                                            .child(vm.check_button_label),
                                    )
                                    .when(vm.has_valid_release_url && vm.release_url.is_some(), |parent| {
                                        parent.child(
                                            div()
                                                .id("btn-open-release-page")
                                                .cursor_pointer()
                                                .px(px(14.0))
                                                .py(px(5.0))
                                                .rounded_xs()
                                                .bg(theme.accent)
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0xffffff))
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                    this.open_verified_release_page(cx);
                                                }))
                                                .child("Open Release Page"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("btn-update-modal-close")
                                            .cursor_pointer()
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded_xs()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(theme.bg_card)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_muted)
                                            .hover(|s| {
                                                s.bg(theme.row_hover).text_color(theme.text_primary)
                                            })
                                            .on_click(cx.listener(|this, _, _window, cx| {
                                                this.close_update_modal(cx);
                                            }))
                                            .child("Close"),
                                    ),
                            ),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use gpui::rgba;

    use super::{build_update_modal_view_model, UpdateModalViewModel};
    use crate::theme::Theme;
    use crate::workspace::updater::{ReleaseInfo, UpdateCheckState, UpdateSettings};

    fn sample_release(tag: &str, url: &str, body: Option<&str>) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: tag.to_string(),
            html_url: url.to_string(),
            body: body.map(str::to_string),
            published_at: Some("2026-12-01T10:15:00Z".to_string()),
            assets: Vec::new(),
        }
    }

    #[test]
    fn test_view_model_all_five_update_check_states() {
        let theme = Theme::dark();
        let settings = UpdateSettings::default();

        // 1. Idle
        let idle: UpdateModalViewModel =
            build_update_modal_view_model(&UpdateCheckState::Idle, &settings, "0.2.6", theme);
        assert_eq!(idle.current_version, "v0.2.6");
        assert!(!idle.is_checking);
        assert_eq!(idle.pill_label, "Ready");
        assert_eq!(idle.pill_bg, theme.bg_dark);
        assert_eq!(idle.pill_fg, theme.text_muted);
        assert_eq!(idle.pill_border, theme.border);
        assert_eq!(idle.latest_version_text, "—");
        assert_eq!(idle.published_date, None);
        assert!(!idle.is_skipped);
        assert!(!idle.can_skip);
        assert!(!idle.has_valid_release_url);
        assert_eq!(idle.release_url, None);
        assert_eq!(idle.check_button_label, "Check Now");
        assert_eq!(
            idle.auto_check_label,
            "[✓] Auto-check for updates on startup (every 24h)"
        );
        assert_eq!(idle.notes_section, None);
        assert_eq!(idle.error_message, None);

        // 2. Checking (also verifies leading 'v'/'V' normalization on current_version)
        let checking =
            build_update_modal_view_model(&UpdateCheckState::Checking, &settings, "V0.2.6", theme);
        assert_eq!(checking.current_version, "v0.2.6");
        assert!(checking.is_checking);
        assert_eq!(checking.pill_label, "Checking...");
        assert_eq!(checking.pill_bg, theme.accent_muted);
        assert_eq!(checking.pill_fg, theme.accent_muted_fg);
        assert_eq!(checking.pill_border, theme.accent);
        assert_eq!(checking.check_button_label, "Checking...");
        assert!(!checking.can_skip);
        assert!(!checking.has_valid_release_url);
        assert_eq!(checking.notes_section, None);
        assert_eq!(checking.error_message, None);

        // 3. UpdateAvailable
        let avail_release = sample_release(
            "0.2.7",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.7",
            Some("- Faster log parsing"),
        );
        let available = build_update_modal_view_model(
            &UpdateCheckState::UpdateAvailable(avail_release),
            &settings,
            "0.2.6",
            theme,
        );
        assert!(!available.is_checking);
        assert_eq!(available.pill_label, "Update Available");
        assert_eq!(available.pill_bg, theme.accent_muted);
        assert_eq!(available.pill_fg, theme.accent_muted_fg);
        assert_eq!(available.pill_border, theme.accent);
        assert_eq!(available.latest_version_text, "v0.2.7");
        assert_eq!(available.published_date.as_deref(), Some("2026-12-01"));
        assert!(!available.is_skipped);
        assert!(available.can_skip);
        assert!(available.has_valid_release_url);
        assert_eq!(
            available.release_url.as_deref(),
            Some("https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.7")
        );
        assert_eq!(available.check_button_label, "Check Again");
        assert_eq!(
            available.notes_section.as_deref(),
            Some("- Faster log parsing")
        );
        assert_eq!(available.error_message, None);

        // 4a. UpToDate with release: Some(_)
        let up_to_date_some = build_update_modal_view_model(
            &UpdateCheckState::UpToDate {
                checked_version: "0.2.6".to_string(),
                release: Some(sample_release(
                    "v0.2.6",
                    "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6",
                    Some("Current release notes"),
                )),
            },
            &settings,
            "0.2.6",
            theme,
        );
        assert_eq!(up_to_date_some.pill_label, "Up to Date");
        assert_eq!(up_to_date_some.pill_bg, rgba(0x10b98122));
        assert_eq!(up_to_date_some.pill_fg, theme.success_green);
        assert_eq!(up_to_date_some.pill_border, theme.success_green);
        assert_eq!(up_to_date_some.latest_version_text, "v0.2.6");
        assert_eq!(
            up_to_date_some.published_date.as_deref(),
            Some("2026-12-01")
        );
        assert!(!up_to_date_some.can_skip);
        assert!(up_to_date_some.has_valid_release_url);
        assert_eq!(up_to_date_some.check_button_label, "Check Again");
        assert_eq!(
            up_to_date_some.notes_section.as_deref(),
            Some("Current release notes")
        );
        assert_eq!(up_to_date_some.error_message, None);

        // 4b. UpToDate with release: None
        let up_to_date_none = build_update_modal_view_model(
            &UpdateCheckState::UpToDate {
                checked_version: "0.2.6".to_string(),
                release: None,
            },
            &settings,
            "0.2.6",
            theme,
        );
        assert_eq!(up_to_date_none.pill_label, "Up to Date");
        assert_eq!(up_to_date_none.latest_version_text, "—");
        assert_eq!(up_to_date_none.published_date, None);
        assert!(!up_to_date_none.can_skip);
        assert!(!up_to_date_none.has_valid_release_url);
        assert_eq!(up_to_date_none.release_url, None);
        assert_eq!(up_to_date_none.notes_section, None);

        // 5. Error
        let err = build_update_modal_view_model(
            &UpdateCheckState::Error("Network unreachable".to_string()),
            &settings,
            "0.2.6",
            theme,
        );
        assert_eq!(err.pill_label, "Check Failed");
        assert_eq!(err.pill_bg, rgba(0xef444422));
        assert_eq!(err.pill_fg, theme.error_red);
        assert_eq!(err.pill_border, theme.error_red);
        assert_eq!(err.check_button_label, "Check Again");
        assert_eq!(err.notes_section, None);
        assert_eq!(err.error_message.as_deref(), Some("Network unreachable"));
    }

    #[test]
    fn test_view_model_skip_url_notes_fallback_and_auto_check_labels() {
        let theme = Theme::light();

        // Skipped version matching with/without leading 'v' + invalid release URL + notes fallback
        let settings_skipped = UpdateSettings {
            auto_check_updates: false,
            skipped_version: Some("0.2.8".to_string()),
            ..Default::default()
        };
        let invalid_url_release = sample_release("v0.2.8", "https://evil.com/phish", None);
        let vm_skipped = build_update_modal_view_model(
            &UpdateCheckState::UpdateAvailable(invalid_url_release),
            &settings_skipped,
            "0.2.6",
            theme,
        );
        assert!(vm_skipped.is_skipped);
        assert!(!vm_skipped.can_skip);
        assert!(!vm_skipped.has_valid_release_url);
        assert_eq!(vm_skipped.release_url, None);
        assert_eq!(
            vm_skipped.notes_section.as_deref(),
            Some("Release notes unavailable (rate-limit fallback or empty release description).")
        );
        assert_eq!(
            vm_skipped.auto_check_label,
            "[ ] Auto-check for updates on startup"
        );

        // Unskipped version + UpToDate with empty notes (must remain None, no fallback banner)
        let settings_unskipped = UpdateSettings {
            auto_check_updates: true,
            skipped_version: Some("v0.2.7".to_string()),
            ..Default::default()
        };
        let valid_empty_notes = sample_release(
            "v0.2.8",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8",
            None,
        );
        let vm_unskipped = build_update_modal_view_model(
            &UpdateCheckState::UpdateAvailable(valid_empty_notes.clone()),
            &settings_unskipped,
            "0.2.6",
            theme,
        );
        assert!(!vm_unskipped.is_skipped);
        assert!(vm_unskipped.can_skip);
        assert!(vm_unskipped.has_valid_release_url);
        assert_eq!(
            vm_unskipped.release_url.as_deref(),
            Some("https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8")
        );
        assert_eq!(
            vm_unskipped.auto_check_label,
            "[✓] Auto-check for updates on startup (every 24h)"
        );

        let vm_uptodate_empty_notes = build_update_modal_view_model(
            &UpdateCheckState::UpToDate {
                checked_version: "0.2.8".to_string(),
                release: Some(valid_empty_notes),
            },
            &settings_unskipped,
            "0.2.8",
            theme,
        );
        assert_eq!(vm_uptodate_empty_notes.notes_section, None);
        assert!(!vm_uptodate_empty_notes.can_skip);
    }
}
