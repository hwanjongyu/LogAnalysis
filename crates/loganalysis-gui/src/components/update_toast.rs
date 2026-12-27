use gpui::*;

use crate::components::primitives::card_top_accent;
use crate::components::tooltip::render_tooltip;
use crate::theme::{rgba_to_rgb24, Theme};
use crate::workspace::updater::{
    format_display_tag, format_published_date, should_show_update_toast, UpdateCheckState,
    UpdateSettings,
};
use crate::workspace::LogAnalysisWorkspace;

/// Pure presentation state for the floating bottom-right update notification toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateToastViewModel {
    pub(crate) display_tag: String,
    pub(crate) title: &'static str,
    pub(crate) subtitle: String,
    pub(crate) view_cta_label: &'static str,
    pub(crate) skip_cta_label: &'static str,
    pub(crate) skip_tooltip: String,
}

/// Returns `(resting_bg, hover_bg, fg)` for the primary toast CTA (`btn-update-toast-view`),
/// guaranteeing strict WCAG AA contrast (>= 4.5:1) with white text in both resting and hover states.
pub(crate) fn primary_cta_colors(theme: Theme) -> (Rgba, Rgba, Rgba) {
    let hover_bg = if rgba_to_rgb24(theme.accent_hover) == 0x2563eb {
        rgb(0x1d4ed8)
    } else {
        rgb(0x1e40af)
    };
    (theme.accent_hover, hover_bg, rgb(0xffffff))
}

/// Builds [`UpdateToastViewModel`] when the toast should be shown, or `None` otherwise.
pub(crate) fn build_update_toast_view_model(
    state: &UpdateCheckState,
    settings: &UpdateSettings,
    dismissed_toast_tag: Option<&str>,
    is_zen_mode: bool,
    has_blocking_modal_open: bool,
    is_bookmark_drawer_open: bool,
) -> Option<UpdateToastViewModel> {
    if !should_show_update_toast(
        state,
        settings,
        dismissed_toast_tag,
        is_zen_mode,
        has_blocking_modal_open,
        is_bookmark_drawer_open,
    ) {
        return None;
    }

    let UpdateCheckState::UpdateAvailable(info) = state else {
        return None;
    };

    let display_tag = format_display_tag(&info.tag_name);
    let subtitle = match format_published_date(info.published_at.as_deref()) {
        Some(date) => format!("A new version is ready (released {date})."),
        None => "A new version of LogAnalysis is ready.".to_string(),
    };
    let skip_tooltip =
        format!("Skip {display_tag} permanently — hides all update notifications for this version");

    Some(UpdateToastViewModel {
        display_tag,
        title: "Update Available",
        subtitle,
        view_cta_label: "View Release",
        skip_cta_label: "Skip",
        skip_tooltip,
    })
}

/// Renders the non-blocking, bottom-right floating update notification toast when an unskipped,
/// undismissed newer release is available and unobstructed by Zen mode, blocking modals, or the
/// bookmark drawer.
pub fn render_update_toast(
    workspace: &LogAnalysisWorkspace,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    let vm = build_update_toast_view_model(
        &workspace.updater.check_state,
        &workspace.updater.settings,
        workspace.updater.dismissed_toast_tag.as_deref(),
        workspace.is_zen_mode,
        workspace.has_blocking_modal_open(),
        workspace.bookmarks.is_drawer_open,
    )?;

    let theme = workspace.theme;
    let (cta_bg, cta_hover, cta_fg) = primary_cta_colors(theme);

    Some(
        div()
            .id("update-toast-card")
            .occlude()
            .absolute()
            .right(px(12.0))
            .bottom(px(36.0))
            .w(px(332.0))
            .bg(theme.bg_card)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _window, cx| {
                cx.stop_propagation();
            })
            .child(card_top_accent(theme))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    // Header row: version pill + title + dismiss button
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded_xs()
                                            .bg(theme.accent_muted)
                                            .border_1()
                                            .border_color(theme.accent)
                                            .text_size(px(10.5))
                                            .font_family("monospace")
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_muted_fg)
                                            .child(format!("↑ {}", vm.display_tag)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .child(vm.title),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-update-toast-dismiss")
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_xs()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .hover(move |s| {
                                        s.bg(theme.btn_hover).text_color(theme.text_primary)
                                    })
                                    .tooltip(render_tooltip(
                                        "Dismiss for this session",
                                        None,
                                        theme,
                                    ))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.dismiss_update_toast(cx);
                                    }))
                                    .child("✕"),
                            ),
                    )
                    // Subtitle
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(16.0))
                            .text_color(theme.text_muted)
                            .child(vm.subtitle),
                    )
                    // Action row: Skip on left, View Release primary CTA on right
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pt(px(2.0))
                            .child(
                                div()
                                    .id("btn-update-toast-skip")
                                    .cursor_pointer()
                                    .px(px(10.0))
                                    .py(px(4.5))
                                    .rounded_xs()
                                    .border_1()
                                    .border_color(theme.border)
                                    .bg(theme.bg_dark)
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .hover(move |s| {
                                        s.bg(theme.btn_hover).text_color(theme.text_primary)
                                    })
                                    .tooltip(render_tooltip(vm.skip_tooltip, None, theme))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.skip_available_update_version(cx);
                                    }))
                                    .child(vm.skip_cta_label),
                            )
                            .child(
                                div()
                                    .id("btn-update-toast-view")
                                    .cursor_pointer()
                                    .px(px(12.0))
                                    .py(px(4.5))
                                    .rounded_xs()
                                    .bg(cta_bg)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cta_fg)
                                    .hover(move |s| s.bg(cta_hover))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.open_update_modal(cx);
                                    }))
                                    .child(vm.view_cta_label),
                            ),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would pull in `gpui::test`, shadowing the std `#[test]` attribute.
    use super::{build_update_toast_view_model, primary_cta_colors};
    use crate::theme::{rgba_to_rgb24, Theme};
    use crate::workspace::updater::{ReleaseInfo, UpdateCheckState, UpdateSettings};

    fn sample_release(tag: &str, published_at: Option<&str>) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: tag.to_string(),
            html_url: format!("https://github.com/hwanjongyu/LogAnalysis/releases/tag/{tag}"),
            body: None,
            published_at: published_at.map(str::to_string),
            assets: Vec::new(),
        }
    }

    #[test]
    fn test_build_update_toast_view_model_variants() {
        let settings = UpdateSettings::default();
        let with_date = UpdateCheckState::UpdateAvailable(sample_release(
            "0.2.8",
            Some("2026-12-01T10:20:30Z"),
        ));
        let vm = build_update_toast_view_model(&with_date, &settings, None, false, false, false)
            .expect("toast view-model should be built");
        assert_eq!(vm.display_tag, "v0.2.8");
        assert_eq!(vm.title, "Update Available");
        assert_eq!(vm.subtitle, "A new version is ready (released 2026-12-01).");
        assert_eq!(vm.view_cta_label, "View Release");
        assert_eq!(vm.skip_cta_label, "Skip");
        assert_eq!(
            vm.skip_tooltip,
            "Skip v0.2.8 permanently — hides all update notifications for this version"
        );

        let without_date = UpdateCheckState::UpdateAvailable(sample_release("V0.2.9", None));
        let vm_fallback =
            build_update_toast_view_model(&without_date, &settings, None, false, false, false)
                .expect("toast view-model should be built without published_at");
        assert_eq!(vm_fallback.display_tag, "v0.2.9");
        assert_eq!(
            vm_fallback.subtitle,
            "A new version of LogAnalysis is ready."
        );

        // Suppressed when dismissed, skipped, Zen mode, blocking modal, or bookmark drawer open
        assert!(build_update_toast_view_model(
            &with_date,
            &settings,
            Some("v0.2.8"),
            false,
            false,
            false
        )
        .is_none());
        let skipped = UpdateSettings {
            skipped_version: Some("v0.2.8".to_string()),
            ..Default::default()
        };
        assert!(
            build_update_toast_view_model(&with_date, &skipped, None, false, false, false)
                .is_none()
        );
        assert!(
            build_update_toast_view_model(&with_date, &settings, None, true, false, false)
                .is_none()
        );
        assert!(
            build_update_toast_view_model(&with_date, &settings, None, false, true, false)
                .is_none()
        );
        assert!(
            build_update_toast_view_model(&with_date, &settings, None, false, false, true)
                .is_none()
        );
        assert!(build_update_toast_view_model(
            &UpdateCheckState::Idle,
            &settings,
            None,
            false,
            false,
            false
        )
        .is_none());
    }

    #[test]
    fn test_update_toast_wcag_aa_contrast() {
        for (name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
            let bg_card = rgba_to_rgb24(theme.bg_card);
            let bg_dark = rgba_to_rgb24(theme.bg_dark);
            let btn_hover = rgba_to_rgb24(theme.btn_hover);
            let text_primary = rgba_to_rgb24(theme.text_primary);
            let text_muted = rgba_to_rgb24(theme.text_muted);
            let accent_muted = rgba_to_rgb24(theme.accent_muted);
            let accent_muted_fg = rgba_to_rgb24(theme.accent_muted_fg);

            // Card text & version pill
            assert!(
                loganalysis_core::contrast_ratio(bg_card, text_primary) >= 4.5,
                "{name} theme: bg_card vs text_primary must meet WCAG AA >= 4.5:1"
            );
            assert!(
                loganalysis_core::contrast_ratio(bg_card, text_muted) >= 4.5,
                "{name} theme: bg_card vs text_muted must meet WCAG AA >= 4.5:1"
            );
            assert!(
                loganalysis_core::contrast_ratio(accent_muted, accent_muted_fg) >= 4.5,
                "{name} theme: accent_muted vs accent_muted_fg must meet WCAG AA >= 4.5:1"
            );

            // Primary CTA (btn-update-toast-view): resting + hover
            let (cta_bg, cta_hover, cta_fg) = primary_cta_colors(theme);
            let cta_bg_hex = rgba_to_rgb24(cta_bg);
            let cta_hover_hex = rgba_to_rgb24(cta_hover);
            let cta_fg_hex = rgba_to_rgb24(cta_fg);
            assert_ne!(
                cta_bg_hex, cta_hover_hex,
                "{name} theme: primary CTA hover color must differ from resting color"
            );
            assert!(
                loganalysis_core::contrast_ratio(cta_bg_hex, cta_fg_hex) >= 4.5,
                "{name} theme: primary CTA resting contrast must meet WCAG AA >= 4.5:1"
            );
            assert!(
                loganalysis_core::contrast_ratio(cta_hover_hex, cta_fg_hex) >= 4.5,
                "{name} theme: primary CTA hover contrast must meet WCAG AA >= 4.5:1"
            );

            // Dismiss button (btn-update-toast-dismiss): resting + hover
            assert!(
                loganalysis_core::contrast_ratio(bg_card, text_muted) >= 4.5,
                "{name} theme: dismiss button resting contrast must meet WCAG AA >= 4.5:1"
            );
            assert!(
                loganalysis_core::contrast_ratio(btn_hover, text_primary) >= 4.5,
                "{name} theme: dismiss button hover contrast must meet WCAG AA >= 4.5:1"
            );
            assert_ne!(
                bg_card, btn_hover,
                "{name} theme: dismiss button hover surface must be visually distinct from bg_card"
            );

            // Skip button (btn-update-toast-skip): resting + hover
            assert!(
                loganalysis_core::contrast_ratio(bg_dark, text_muted) >= 4.5,
                "{name} theme: skip button resting contrast must meet WCAG AA >= 4.5:1"
            );
            assert!(
                loganalysis_core::contrast_ratio(btn_hover, text_primary) >= 4.5,
                "{name} theme: skip button hover contrast must meet WCAG AA >= 4.5:1"
            );
        }
    }
}
