use gpui::Window;

pub const LOG_FILTER_LABEL: &str = "Log Files (*.log, *.txt)";
pub const LOG_FILTER_EXTENSIONS: &[&str] = &["log", "txt"];

pub const ALL_FILES_LABEL: &str = "All Files (*.*)";
pub const ALL_FILES_EXTENSIONS: &[&str] = &["*"];

pub const PROFILE_FILTER_LABEL: &str = "JSON Profile (*.json)";
pub const PROFILE_FILTER_EXTENSIONS: &[&str] = &["json"];

pub const HTML_FILTER_LABEL: &str = "HTML Report (*.html)";
pub const HTML_FILTER_EXTENSIONS: &[&str] = &["html"];

/// Attaches the parent window handle directly to an `rfd::AsyncFileDialog` across all platforms.
///
/// Under GPUI 0.3.0, Linux (X11 and Wayland), Windows, and macOS windows implement both
/// `HasWindowHandle` and `HasDisplayHandle`, allowing `rfd` to establish native modal parenting
/// (`xdg-foreign` on Wayland, XID on X11, Win32 `HWND` on Windows, and AppKit sheet/parent on
/// macOS) without platform-specific handle shims or `unsafe` code.
pub fn attach_dialog_parent(
    mut dialog: rfd::AsyncFileDialog,
    parent: Option<&Window>,
) -> rfd::AsyncFileDialog {
    if let Some(w) = parent {
        dialog = dialog.set_parent(w);
    }
    dialog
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

/// Attaches the active OS parent window handle synchronously via [`attach_dialog_parent`].
pub fn prepare_dialog_with_parent(
    dialog: rfd::AsyncFileDialog,
    parent: Option<&Window>,
) -> rfd::AsyncFileDialog {
    attach_dialog_parent(dialog, parent)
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
        let _report_attached = attach_dialog_parent(
            build_export_html_report_dialog_base("incident_report.html"),
            None,
        );
    }
}
