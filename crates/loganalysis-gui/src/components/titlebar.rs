use gpui::*;

use crate::theme::Theme;
use crate::workspace::LogAnalysisWorkspace;

/// Target hex color for the window close button hover state (#e81123 / Windows/GNOME crimson).
pub const WINDOW_CLOSE_HOVER_COLOR: u32 = 0xe81123;

/// Canonical DOM element IDs for the custom window titlebar control cluster.
pub const WINDOW_CONTROL_DOM_IDS: [&str; 4] = [
    "titlebar-window-controls",
    "btn-window-minimize",
    "btn-window-maximize",
    "btn-window-close",
];

/// Returns explicit override for CSD rendering from environment variables.
/// Priority hierarchy:
/// 1. `LOGANALYSIS_DISABLE_CSD` => Some(false) (takes top priority)
/// 2. `LOGANALYSIS_FORCE_CSD` => Some(true)
/// 3. Neither set => None (defers to window decoration / OS detection)
pub fn check_csd_env_override() -> Option<bool> {
    if std::env::var("LOGANALYSIS_DISABLE_CSD")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        Some(false)
    } else if std::env::var("LOGANALYSIS_FORCE_CSD")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        Some(true)
    } else {
        None
    }
}

/// Returns `true` when running inside a Linux Wayland session (`WAYLAND_DISPLAY` is non-empty
/// or `XDG_SESSION_TYPE` equals `"wayland"` case-insensitively).
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
#[inline]
pub(crate) fn is_wayland_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("WAYLAND_DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
            || std::env::var("XDG_SESSION_TYPE")
                .map(|v| v.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Returns whether Client-Side Decorations (CSD) titlebar/window controls should be rendered.
/// Automatically enabled when the compositor/OS does not provide server-side decorations (e.g. Wayland GNOME).
pub fn should_render_csd(window: &Window) -> bool {
    if let Some(forced) = check_csd_env_override() {
        return forced;
    }
    if matches!(window.window_decorations(), Decorations::Client { .. }) {
        return true;
    }

    #[cfg(target_os = "linux")]
    {
        // Fail-safe defense-in-depth: If running under Wayland, ensure CSD titlebar is always rendered
        is_wayland_session()
    }

    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Renders CSD window controls (minimize, maximize, close) for integration into the far-right
/// of the 38px unified header bar. Returns None if Server-Side Decorations (SSD) are active.
pub fn render_window_controls(
    is_csd: bool,
    theme: Theme,
    cx: &mut Context<LogAnalysisWorkspace>,
) -> Option<impl IntoElement> {
    if !is_csd {
        return None;
    }

    Some(
        div()
            .id(WINDOW_CONTROL_DOM_IDS[0])
            .flex()
            .flex_row()
            .items_center()
            .h_full()
            // Minimize Button (Crisp horizontal bar, 40px)
            .child(
                div()
                    .id(WINDOW_CONTROL_DOM_IDS[1])
                    .w(px(40.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .on_click(cx.listener(|_, _, window, _| {
                        window.minimize_window();
                    }))
                    .child(div().w(px(10.0)).h(px(1.5)).bg(theme.text_muted)),
            )
            // Maximize / Restore Button (Crisp square outline, 40px)
            .child(
                div()
                    .id(WINDOW_CONTROL_DOM_IDS[2])
                    .w(px(40.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(theme.btn_hover))
                    .on_click(cx.listener(|_, _, window, _| {
                        window.zoom_window();
                    }))
                    .child(
                        div()
                            .w(px(9.5))
                            .h(px(9.5))
                            .border_1()
                            .border_color(theme.text_muted)
                            .rounded_xs(),
                    ),
            )
            // Close Button (Smooth red hover on close, 44px)
            .child(
                div()
                    .id(WINDOW_CONTROL_DOM_IDS[3])
                    .w(px(44.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_muted)
                    .hover(|s| {
                        s.bg(rgb(WINDOW_CLOSE_HOVER_COLOR))
                            .text_color(rgb(0xffffff))
                    })
                    .on_click(cx.listener(|_, _, window, cx| {
                        window.remove_window();
                        cx.quit();
                    }))
                    .child(div().text_xs().font_weight(FontWeight::BOLD).child("✕")),
            ),
    )
}

#[cfg(test)]
mod tests {
    // Explicit import: `super::*` would pull in `gpui::test`, shadowing the std `#[test]` attribute.
    use super::is_wayland_session;

    static WAYLAND_ENV_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn test_is_wayland_session_env_detection() {
        struct WaylandRestoreGuard {
            wayland_display: Option<std::ffi::OsString>,
            xdg_session_type: Option<std::ffi::OsString>,
        }
        impl Drop for WaylandRestoreGuard {
            fn drop(&mut self) {
                match &self.wayland_display {
                    Some(v) => std::env::set_var("WAYLAND_DISPLAY", v),
                    None => std::env::remove_var("WAYLAND_DISPLAY"),
                }
                match &self.xdg_session_type {
                    Some(v) => std::env::set_var("XDG_SESSION_TYPE", v),
                    None => std::env::remove_var("XDG_SESSION_TYPE"),
                }
            }
        }

        let _lock = WAYLAND_ENV_MUTEX
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _restore = WaylandRestoreGuard {
            wayland_display: std::env::var_os("WAYLAND_DISPLAY"),
            xdg_session_type: std::env::var_os("XDG_SESSION_TYPE"),
        };

        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::set_var("XDG_SESSION_TYPE", "x11");
        assert!(!is_wayland_session());

        std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
        assert_eq!(is_wayland_session(), cfg!(target_os = "linux"));

        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        assert_eq!(is_wayland_session(), cfg!(target_os = "linux"));
    }
}
