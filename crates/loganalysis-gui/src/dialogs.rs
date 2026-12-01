use gpui::Window;

pub const LOG_FILTER_LABEL: &str = "Log Files (*.log, *.txt)";
pub const LOG_FILTER_EXTENSIONS: &[&str] = &["log", "txt"];

pub const ALL_FILES_LABEL: &str = "All Files (*.*)";
pub const ALL_FILES_EXTENSIONS: &[&str] = &["*"];

pub const PROFILE_FILTER_LABEL: &str = "JSON Profile (*.json)";
pub const PROFILE_FILTER_EXTENSIONS: &[&str] = &["json"];

pub const HTML_FILTER_LABEL: &str = "HTML Report (*.html)";
pub const HTML_FILTER_EXTENSIONS: &[&str] = &["html"];

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy)]
pub(crate) struct CustomX11WindowHandle(pub(crate) std::os::raw::c_ulong);

#[cfg(target_os = "linux")]
impl raw_window_handle::HasWindowHandle for CustomX11WindowHandle {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let handle = raw_window_handle::XlibWindowHandle::new(self.0);
        let raw = raw_window_handle::RawWindowHandle::Xlib(handle);
        // SAFETY: `self.0` holds a live non-zero X11 window ID for the duration of the synchronous
        // `rfd::AsyncFileDialog::set_parent` handle-binding call, and `WindowHandle<'_>` borrows `&self`.
        unsafe { Ok(raw_window_handle::WindowHandle::borrow_raw(raw)) }
    }
}

#[cfg(target_os = "linux")]
impl raw_window_handle::HasDisplayHandle for CustomX11WindowHandle {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

/// Safe wrapper around GPUI's `Window` for Windows platforms.
///
/// In GPUI 0.2.2, `WindowsWindow::display_handle` calls `unimplemented!()`, which panics inside
/// Win32's `CallWindowProcW` callback (`extern "system" fn` cannot unwind) and aborts the process
/// whenever `rfd::AsyncFileDialog::set_parent` queries `HasDisplayHandle::display_handle()`.
///
/// This wrapper forwards `HasWindowHandle::window_handle()` to the underlying `Window` (or any
/// `HasWindowHandle` source) to preserve the Win32 `HWND` modal parent relationship while
/// returning a valid `WindowsDisplayHandle` from `display_handle()`.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
pub(crate) struct SafeDialogParent<'a, W: ?Sized>(pub(crate) &'a W);

impl<W: raw_window_handle::HasWindowHandle + ?Sized> raw_window_handle::HasWindowHandle
    for SafeDialogParent<'_, W>
{
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        self.0.window_handle()
    }
}

impl<W: ?Sized> raw_window_handle::HasDisplayHandle for SafeDialogParent<'_, W> {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let handle = raw_window_handle::WindowsDisplayHandle::new();
        let raw = raw_window_handle::RawDisplayHandle::Windows(handle);
        // SAFETY: `WindowsDisplayHandle` is a zero-field ZST with no borrowed pointers, and
        // `DisplayHandle<'_>` is tied to `&self` for the duration of the handle-binding call.
        unsafe { Ok(raw_window_handle::DisplayHandle::borrow_raw(raw)) }
    }
}

/// Parses an explicit X11 window ID from decimal or `0x`-prefixed hexadecimal notation.
/// Rejects empty, unparseable, or zero values.
pub fn parse_x11_window_id(raw: Option<&str>) -> Option<std::os::raw::c_ulong> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        std::os::raw::c_ulong::from_str_radix(hex, 16).ok()?
    } else {
        trimmed.parse::<std::os::raw::c_ulong>().ok()?
    };
    (parsed > 0).then_some(parsed)
}

/// Reads the explicit active X11 window ID override from `LOGANALYSIS_X11_WINDOW_ID`.
///
/// Intentionally does not read `$WINDOWID`, which belongs to the launching terminal emulator
/// rather than the GPUI application window.
pub fn get_active_x11_window_id() -> Option<std::os::raw::c_ulong> {
    parse_x11_window_id(std::env::var("LOGANALYSIS_X11_WINDOW_ID").ok().as_deref())
}

/// Returns `true` when GPUI's Linux backend is actively targeting Wayland
/// (`WAYLAND_DISPLAY` is non-empty and `ZED_HEADLESS` is unset), matching
/// `gpui::guess_compositor() == "Wayland"`.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
#[inline]
pub(crate) fn is_wayland_display_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("ZED_HEADLESS").is_none()
            && std::env::var_os("WAYLAND_DISPLAY")
                .map(|v| !v.is_empty())
                .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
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

/// Safely attaches a parent window handle to an AsyncFileDialog across Linux (X11 & Wayland), macOS, and Windows.
///
/// - On Linux X11, GPUI 0.2.2's `X11Window::window_handle` invokes `unimplemented!()`.
///   To prevent a fatal crash while keeping the file dialog positioned in front of `LogAnalysis`,
///   X11 attachment is deferred to `attach_dialog_x11_id` via `CustomX11WindowHandle`.
/// - On Windows, GPUI 0.2.2's `WindowsWindow::display_handle` invokes `unimplemented!()`, which panics
///   inside `CallWindowProcW` (`extern "system" fn` cannot unwind) when `rfd` calls `display_handle()`.
///   `SafeDialogParent` wraps the window to forward the Win32 `HWND` (`window_handle()`) while returning
///   a valid `WindowsDisplayHandle`.
pub fn attach_dialog_parent(
    mut dialog: rfd::AsyncFileDialog,
    parent: Option<&Window>,
) -> rfd::AsyncFileDialog {
    #[cfg(target_os = "linux")]
    {
        if is_wayland_display_active() {
            if let Some(w) = parent {
                dialog = dialog.set_parent(w);
            }
        } else {
            // Under X11, GPUI 0.2.2 panics if window_handle is called on Window.
            // X11 dialog attachment must be performed asynchronously via attach_dialog_x11_id
            // on the background executor to prevent blocking the UI render thread (INV-02-B).
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(w) = parent {
            let safe_parent = SafeDialogParent(w);
            dialog = dialog.set_parent(&safe_parent);
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        if let Some(w) = parent {
            dialog = dialog.set_parent(w);
        }
    }

    dialog
}

/// Checks if the current desktop session is running on Linux X11
#[inline]
pub fn is_x11_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        !is_wayland_display_active()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Attaches an optional X11 window ID to an AsyncFileDialog via CustomX11WindowHandle.
pub fn attach_dialog_x11_id(
    dialog: rfd::AsyncFileDialog,
    xid: Option<std::os::raw::c_ulong>,
) -> rfd::AsyncFileDialog {
    #[cfg(target_os = "linux")]
    {
        let mut dialog = dialog;
        if let Some(id) = xid.filter(|&id| id != 0) {
            let handle = CustomX11WindowHandle(id);
            dialog = dialog.set_parent(&handle);
        }
        dialog
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = xid;
        dialog
    }
}

/// Builds the base Open Log File dialog with mandatory extensions (*.log, *.txt, and *.*).
pub fn build_open_log_dialog_base() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title("Open Log File")
        .add_filter(LOG_FILTER_LABEL, LOG_FILTER_EXTENSIONS)
        .add_filter(ALL_FILES_LABEL, ALL_FILES_EXTENSIONS)
}

/// Builds the base Save Filter Profile dialog with mandatory extensions (*.json and *.*).
pub fn build_save_filters_dialog_base() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title("Save Filter Profile")
        .set_file_name("filters.json")
        .add_filter(PROFILE_FILTER_LABEL, PROFILE_FILTER_EXTENSIONS)
        .add_filter(ALL_FILES_LABEL, ALL_FILES_EXTENSIONS)
}

/// Builds the base Export Incident Report (HTML) dialog.
pub fn build_export_html_report_dialog_base(default_name: &str) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title("Export Incident Report (HTML)")
        .set_file_name(default_name)
        .add_filter(HTML_FILTER_LABEL, HTML_FILTER_EXTENSIONS)
        .add_filter(ALL_FILES_LABEL, ALL_FILES_EXTENSIONS)
}

/// Builds the base Load Filter Profile dialog with mandatory extensions (*.json and *.*).
pub fn build_load_filters_dialog_base() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title("Load Filter Profile")
        .add_filter(PROFILE_FILTER_LABEL, PROFILE_FILTER_EXTENSIONS)
        .add_filter(ALL_FILES_LABEL, ALL_FILES_EXTENSIONS)
}

/// Attaches active OS parent window handle synchronously outside X11; on X11,
/// parent attachment is deferred to [`resolve_dialog_for_display`].
pub fn prepare_dialog_with_parent(
    dialog: rfd::AsyncFileDialog,
    parent: Option<&Window>,
) -> rfd::AsyncFileDialog {
    if is_x11_session() {
        dialog
    } else {
        attach_dialog_parent(dialog, parent)
    }
}

/// Resolves deferred X11 window parent attachment cleanly on the background executor
/// prior to presenting the native file dialog.
pub async fn resolve_dialog_for_display(
    dialog: rfd::AsyncFileDialog,
    bg_executor: &gpui::BackgroundExecutor,
) -> rfd::AsyncFileDialog {
    if is_x11_session() {
        let xid = bg_executor
            .spawn(async move {
                #[cfg(target_os = "linux")]
                {
                    get_active_x11_window_id()
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None
                }
            })
            .await;
        attach_dialog_x11_id(dialog, xid)
    } else {
        dialog
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invariant_dialog_filter_specifications() {
        // Enforce [INV-01-A]: Log files must include log and txt extensions
        assert!(LOG_FILTER_EXTENSIONS.contains(&"log"));
        assert!(LOG_FILTER_EXTENSIONS.contains(&"txt"));
        assert_eq!(ALL_FILES_EXTENSIONS, &["*"]);

        // Enforce [INV-01-A]: Profile files must include json extension
        assert!(PROFILE_FILTER_EXTENSIONS.contains(&"json"));
        assert!(HTML_FILTER_EXTENSIONS.contains(&"html"));
    }

    #[test]
    fn test_build_dialogs_without_panic() {
        // Even with parent = None, dialog builders + parent attachment helpers must initialize without panic
        let _open_dlg = prepare_dialog_with_parent(build_open_log_dialog_base(), None);
        let _save_dlg = prepare_dialog_with_parent(build_save_filters_dialog_base(), None);
        let _load_dlg = prepare_dialog_with_parent(build_load_filters_dialog_base(), None);
        let _report_dlg = prepare_dialog_with_parent(
            build_export_html_report_dialog_base("incident_report.html"),
            None,
        );

        let _open_attached = attach_dialog_parent(build_open_log_dialog_base(), None);
        let _save_attached = attach_dialog_parent(build_save_filters_dialog_base(), None);
        let _load_attached = attach_dialog_parent(build_load_filters_dialog_base(), None);

        // Test base dialogs and X11 ID attachment without panic
        let base_open = build_open_log_dialog_base();
        let _ = attach_dialog_x11_id(base_open, Some(0x12345));
        let base_save = build_save_filters_dialog_base();
        let _ = attach_dialog_x11_id(base_save, None);
        let _base_load = build_load_filters_dialog_base();
        let _ = is_x11_session();
    }

    #[test]
    fn test_async_x11_id_attachment_nonblocking() {
        // Verify that attach_dialog_x11_id safely attaches XID or gracefully skips on None
        let dlg = build_open_log_dialog_base();
        let dlg = attach_dialog_x11_id(dlg, None);
        let dlg = attach_dialog_x11_id(dlg, Some(0xDEADBEEF));
        let _ = dlg;
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_custom_x11_window_handle_raw_types() {
        use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};
        let handle = CustomX11WindowHandle(0x3200004);
        let win = handle
            .window_handle()
            .expect("Window handle should succeed");
        match win.as_raw() {
            RawWindowHandle::Xlib(xlib) => {
                assert_eq!(xlib.window, 0x3200004);
            }
            _ => panic!("Expected Xlib window handle"),
        }
        assert!(handle.display_handle().is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_get_active_x11_window_id_no_panic() {
        // Querying X11 active window must be non-panicking even in headless/container environments
        let _ = get_active_x11_window_id();
    }

    /// Regression test for Windows crash at `gpui-0.2.2\src\platform\windows\window.rs:497:9`.
    /// Simulates GPUI's `WindowsWindow` where `window_handle()` returns a valid `Win32WindowHandle`
    /// while `display_handle()` invokes `unimplemented!()`, verifying that `SafeDialogParent`
    /// intercepts `display_handle()` and allows `rfd::AsyncFileDialog::set_parent` to succeed without panic.
    #[test]
    fn test_safe_dialog_parent_prevents_windows_display_handle_panic() {
        use raw_window_handle::{
            DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
            RawWindowHandle, Win32WindowHandle, WindowHandle,
        };
        use std::num::NonZeroIsize;

        struct MockWindowsWindowWithUnimplementedDisplay;

        impl HasWindowHandle for MockWindowsWindowWithUnimplementedDisplay {
            fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
                let raw = RawWindowHandle::Win32(Win32WindowHandle::new(
                    NonZeroIsize::new(0x0012_3456).unwrap(),
                ));
                // SAFETY: Mock Win32 handle with a non-zero synthetic HWND used only in unit tests
                // to verify `SafeDialogParent` forwards `window_handle()` without panicking.
                unsafe { Ok(WindowHandle::borrow_raw(raw)) }
            }
        }

        impl HasDisplayHandle for MockWindowsWindowWithUnimplementedDisplay {
            fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
                unimplemented!("simulates gpui-0.2.2 WindowsWindow::display_handle panic")
            }
        }

        let mock_win = MockWindowsWindowWithUnimplementedDisplay;
        let safe_parent = SafeDialogParent(&mock_win);

        // 1. Verify window_handle forwards the underlying Win32 HWND
        let wh = safe_parent
            .window_handle()
            .expect("window_handle should forward Win32 handle");
        match wh.as_raw() {
            RawWindowHandle::Win32(h) => assert_eq!(h.hwnd.get(), 0x0012_3456),
            _ => panic!("Expected Win32 window handle"),
        }

        // 2. Verify display_handle returns a valid WindowsDisplayHandle instead of panicking
        let dh = safe_parent
            .display_handle()
            .expect("display_handle should return valid WindowsDisplayHandle");
        assert!(matches!(dh.as_raw(), RawDisplayHandle::Windows(_)));

        // 3. Verify rfd::AsyncFileDialog::set_parent does not panic when given SafeDialogParent
        let _dlg = build_open_log_dialog_base().set_parent(&safe_parent);
    }

    static DIALOG_ENV_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());
    const TERMINAL_WINDOW_ID_ENV: &str = concat!("WINDOW", "ID");

    #[test]
    fn test_parse_x11_window_id_ignores_terminal_windowid() {
        struct EnvRestoreGuard {
            prev_windowid: Option<String>,
            prev_loganalysis_x11: Option<String>,
        }

        impl EnvRestoreGuard {
            fn capture() -> Self {
                Self {
                    prev_windowid: std::env::var(TERMINAL_WINDOW_ID_ENV).ok(),
                    prev_loganalysis_x11: std::env::var("LOGANALYSIS_X11_WINDOW_ID").ok(),
                }
            }
        }

        impl Drop for EnvRestoreGuard {
            fn drop(&mut self) {
                match &self.prev_windowid {
                    Some(v) => std::env::set_var(TERMINAL_WINDOW_ID_ENV, v),
                    None => std::env::remove_var(TERMINAL_WINDOW_ID_ENV),
                }
                match &self.prev_loganalysis_x11 {
                    Some(v) => std::env::set_var("LOGANALYSIS_X11_WINDOW_ID", v),
                    None => std::env::remove_var("LOGANALYSIS_X11_WINDOW_ID"),
                }
            }
        }

        // Pure parser checks (decimal, hex, zero-rejection, malformed inputs)
        assert_eq!(parse_x11_window_id(None), None);
        assert_eq!(parse_x11_window_id(Some("")), None);
        assert_eq!(parse_x11_window_id(Some("   \t\n")), None);
        assert_eq!(parse_x11_window_id(Some("0")), None);
        assert_eq!(parse_x11_window_id(Some("0x0")), None);
        assert_eq!(parse_x11_window_id(Some("0X0")), None);
        assert_eq!(parse_x11_window_id(Some("not-a-number")), None);
        assert_eq!(parse_x11_window_id(Some("0xZZZZ")), None);
        assert_eq!(parse_x11_window_id(Some("-42")), None);
        assert_eq!(parse_x11_window_id(Some("123456")), Some(123_456));
        assert_eq!(parse_x11_window_id(Some(" 4194305 ")), Some(4_194_305));
        assert_eq!(
            parse_x11_window_id(Some("  0x03200004  ")),
            Some(0x0320_0004)
        );
        assert_eq!(parse_x11_window_id(Some("0XDEADBEEF")), Some(0xDEAD_BEEF));

        // Env var precedence checks: terminal emulator window ID must be ignored
        let _lock = DIALOG_ENV_MUTEX
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _restore = EnvRestoreGuard::capture();

        std::env::remove_var(TERMINAL_WINDOW_ID_ENV);
        std::env::remove_var("LOGANALYSIS_X11_WINDOW_ID");
        assert_eq!(get_active_x11_window_id(), None);

        std::env::set_var(TERMINAL_WINDOW_ID_ENV, "0x12345");
        assert_eq!(
            get_active_x11_window_id(),
            None,
            "terminal emulator window ID hex must never be returned"
        );

        std::env::set_var(TERMINAL_WINDOW_ID_ENV, "9999999");
        assert_eq!(
            get_active_x11_window_id(),
            None,
            "terminal emulator window ID decimal must never be returned"
        );

        std::env::set_var("LOGANALYSIS_X11_WINDOW_ID", "0x420001");
        assert_eq!(get_active_x11_window_id(), Some(0x42_0001));

        std::env::set_var("LOGANALYSIS_X11_WINDOW_ID", "0");
        assert_eq!(get_active_x11_window_id(), None);

        std::env::set_var("LOGANALYSIS_X11_WINDOW_ID", "invalid");
        assert_eq!(get_active_x11_window_id(), None);
    }

    #[test]
    fn test_prepare_dialog_with_parent_handles_x11_and_wayland_env_no_panic() {
        struct WaylandRestoreGuard {
            wayland_display: Option<std::ffi::OsString>,
            xdg_session_type: Option<std::ffi::OsString>,
            zed_headless: Option<std::ffi::OsString>,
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
                match &self.zed_headless {
                    Some(v) => std::env::set_var("ZED_HEADLESS", v),
                    None => std::env::remove_var("ZED_HEADLESS"),
                }
            }
        }

        let _lock = DIALOG_ENV_MUTEX
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _restore = WaylandRestoreGuard {
            wayland_display: std::env::var_os("WAYLAND_DISPLAY"),
            xdg_session_type: std::env::var_os("XDG_SESSION_TYPE"),
            zed_headless: std::env::var_os("ZED_HEADLESS"),
        };

        // 1. X11 env (WAYLAND_DISPLAY unset, XDG_SESSION_TYPE=x11, ZED_HEADLESS unset)
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::set_var("XDG_SESSION_TYPE", "x11");
        std::env::remove_var("ZED_HEADLESS");
        assert_eq!(is_x11_session(), cfg!(target_os = "linux"));
        assert!(!is_wayland_display_active());
        assert!(!is_wayland_session());
        let _ = prepare_dialog_with_parent(build_open_log_dialog_base(), None);
        let _ = prepare_dialog_with_parent(build_save_filters_dialog_base(), None);
        let _ = prepare_dialog_with_parent(build_load_filters_dialog_base(), None);
        let _ =
            prepare_dialog_with_parent(build_export_html_report_dialog_base("incident.html"), None);

        // 2. Wayland env via WAYLAND_DISPLAY with ZED_HEADLESS unset
        std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
        std::env::remove_var("ZED_HEADLESS");
        assert!(!is_x11_session());
        assert_eq!(is_wayland_display_active(), cfg!(target_os = "linux"));
        assert_eq!(is_wayland_session(), cfg!(target_os = "linux"));
        let _ = prepare_dialog_with_parent(build_open_log_dialog_base(), None);
        let _ = prepare_dialog_with_parent(build_save_filters_dialog_base(), None);
        let _ = prepare_dialog_with_parent(build_load_filters_dialog_base(), None);
        let _ =
            prepare_dialog_with_parent(build_export_html_report_dialog_base("incident.html"), None);

        // 3. Forced X11 / XWayland with WAYLAND_DISPLAY unset & XDG_SESSION_TYPE=wayland
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        std::env::remove_var("ZED_HEADLESS");
        assert_eq!(is_x11_session(), cfg!(target_os = "linux"));
        assert!(!is_wayland_display_active());
        assert_eq!(is_wayland_session(), cfg!(target_os = "linux"));
        let _ = prepare_dialog_with_parent(build_open_log_dialog_base(), None);

        // 3b. Forced X11 with empty WAYLAND_DISPLAY="" & XDG_SESSION_TYPE=wayland
        std::env::set_var("WAYLAND_DISPLAY", "");
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        std::env::remove_var("ZED_HEADLESS");
        assert!(!is_wayland_display_active());
        assert_eq!(is_x11_session(), cfg!(target_os = "linux"));

        // 4. WAYLAND_DISPLAY=wayland-0 with ZED_HEADLESS=1 or ZED_HEADLESS="" (GPUI falls back off Wayland)
        std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
        std::env::set_var("ZED_HEADLESS", "1");
        assert!(!is_wayland_display_active());
        assert_eq!(is_x11_session(), cfg!(target_os = "linux"));
        let _ = prepare_dialog_with_parent(build_open_log_dialog_base(), None);

        std::env::set_var("ZED_HEADLESS", "");
        assert!(!is_wayland_display_active());
        assert_eq!(is_x11_session(), cfg!(target_os = "linux"));
        let _ = prepare_dialog_with_parent(build_open_log_dialog_base(), None);
    }

    #[test]
    fn test_attach_dialog_x11_id_filters_zero_xid() {
        assert_eq!(parse_x11_window_id(Some("0")), None);
        let _dlg = attach_dialog_x11_id(build_open_log_dialog_base(), Some(0));
        let _dlg_none = attach_dialog_x11_id(build_open_log_dialog_base(), None);
    }
}
