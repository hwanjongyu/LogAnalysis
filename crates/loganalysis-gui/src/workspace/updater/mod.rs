pub mod client;
pub mod model;

use std::time::Duration;

use gpui::*;

use super::persistence::global_update_settings_save_registry;
use super::LogAnalysisWorkspace;
use crate::types::InputFocusTarget;

pub use client::{apply_fallback_release_to_settings, check_github_latest_release};
pub use model::{
    build_conditional_etag, current_epoch_secs, format_display_tag, format_published_date,
    is_newer_version, is_update_check_current, is_update_toast_dismissed,
    load_update_settings_from_path, merge_check_outcome_into_settings,
    merge_loaded_update_settings, next_update_check_gen, parse_github_release_json,
    parse_redirect_location_release, parse_semver_core, parse_sha256_sums, platform_asset_name,
    reconcile_dismissed_toast_tag, resolve_check_outcome_from_304,
    resolve_update_notification_visibility, sanitize_release_notes, save_update_settings_to_path,
    should_run_auto_check, should_show_status_update_pill, should_show_toolbar_update_badge,
    should_show_update_toast, tags_match, update_settings_path, validate_github_api_redirect_url,
    validate_release_url, ReleaseAsset, ReleaseInfo, SemVerCore, UpdateCheckState, UpdateError,
    UpdateNotificationVisibility, UpdateSettings, ALLOWED_RELEASE_URL_PREFIX,
    GITHUB_API_LATEST_URL, GITHUB_WEB_LATEST_URL, MANUAL_CHECK_TIMEOUT_SECS,
    MAX_GITHUB_RESPONSE_BYTES, MAX_RELEASE_NOTES_CHARS, MAX_RELEASE_URL_BYTES,
    MAX_UPDATE_SETTINGS_BYTES, STARTUP_CHECK_TIMEOUT_SECS, UPDATE_CHECK_INTERVAL_SECS,
    UPDATE_SETTINGS_VERSION,
};

impl LogAnalysisWorkspace {
    fn apply_update_check_state(&mut self, new_state: UpdateCheckState) {
        reconcile_dismissed_toast_tag(
            &mut self.dismissed_update_toast_tag,
            &new_state,
            self.is_update_modal_open,
        );
        self.update_check_state = new_state;
    }

    /// Loads `update_settings.json` asynchronously and performs a throttled silent startup check.
    pub fn load_update_settings_and_maybe_check_async(&mut self, cx: &mut Context<Self>) {
        let bg_executor = cx.background_executor().clone();
        let Some(settings_path) = update_settings_path() else {
            self.update_settings_loaded = true;
            return;
        };

        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let loaded = bg_executor
                .spawn(async move { load_update_settings_from_path(&settings_path) })
                .await;

            let now_secs = current_epoch_secs();
            let mut next_check: Option<(u64, UpdateSettings)> = None;

            let _ = this.update(cx, |workspace, cx| {
                let had_user_edits = workspace.update_settings_user_edit_gen > 0;
                let live_cache_was_empty =
                    workspace.update_settings.last_checked_epoch_secs.is_none()
                        && workspace.update_settings.etag.is_none()
                        && workspace.update_settings.cached_latest_release.is_none();
                let loaded_had_cache = loaded.last_checked_epoch_secs.is_some()
                    || loaded.etag.is_some()
                    || loaded.cached_latest_release.is_some();

                merge_loaded_update_settings(
                    &mut workspace.update_settings,
                    loaded,
                    workspace.update_settings_user_edit_gen,
                );
                workspace.update_settings_loaded = true;

                if workspace.update_check_gen == 0 {
                    if let Some(cached) = workspace.update_settings.cached_latest_release.clone() {
                        if is_newer_version(&cached.tag_name, env!("CARGO_PKG_VERSION")) {
                            workspace.apply_update_check_state(UpdateCheckState::UpdateAvailable(
                                cached,
                            ));
                        }
                    }

                    if should_run_auto_check(&workspace.update_settings, now_secs) {
                        let check_gen = next_update_check_gen(&mut workspace.update_check_gen);
                        next_check = Some((check_gen, workspace.update_settings.clone()));
                    }
                }

                if had_user_edits && live_cache_was_empty && loaded_had_cache {
                    workspace.persist_update_settings_async(cx);
                }

                cx.notify();
            });

            let Some((check_gen, settings_snapshot)) = next_check else {
                return;
            };

            let check_result = bg_executor
                .spawn(async move {
                    check_github_latest_release(
                        settings_snapshot,
                        env!("CARGO_PKG_VERSION"),
                        Duration::from_secs(STARTUP_CHECK_TIMEOUT_SECS),
                        current_epoch_secs(),
                    )
                })
                .await;

            let _ = this.update(cx, |workspace, cx| {
                if !is_update_check_current(workspace.update_check_gen, check_gen) {
                    return;
                }
                match check_result {
                    Ok((outcome_settings, new_state)) => {
                        merge_check_outcome_into_settings(
                            &mut workspace.update_settings,
                            outcome_settings,
                        );
                        workspace.apply_update_check_state(new_state);
                        workspace.persist_update_settings_async(cx);
                        cx.notify();
                    }
                    Err(err) => {
                        // Silent background failure rule: never surface error modal/state on startup.
                        crate::logging::log_event(
                            "UPDATE",
                            &format!("Background update check skipped: {err}"),
                        );
                    }
                }
            });
        })
        .detach();
    }

    /// Triggers an immediate manual update check, bypassing the 24-hour throttle.
    pub fn check_for_updates_manual(&mut self, cx: &mut Context<Self>) {
        if !should_start_manual_update_check(&self.update_check_state) {
            cx.notify();
            return;
        }
        let check_gen = next_update_check_gen(&mut self.update_check_gen);
        let settings_snapshot = self.update_settings.clone();
        self.apply_update_check_state(UpdateCheckState::Checking);
        cx.notify();

        let bg_executor = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let check_result = bg_executor
                .spawn(async move {
                    check_github_latest_release(
                        settings_snapshot,
                        env!("CARGO_PKG_VERSION"),
                        Duration::from_secs(MANUAL_CHECK_TIMEOUT_SECS),
                        current_epoch_secs(),
                    )
                })
                .await;

            let _ = this.update(cx, |workspace, cx| {
                if !is_update_check_current(workspace.update_check_gen, check_gen) {
                    return;
                }
                match check_result {
                    Ok((outcome_settings, new_state)) => {
                        merge_check_outcome_into_settings(
                            &mut workspace.update_settings,
                            outcome_settings,
                        );
                        workspace.apply_update_check_state(new_state);
                        workspace.persist_update_settings_async(cx);
                    }
                    Err(err) => {
                        crate::logging::log_event(
                            "UPDATE",
                            &format!("Manual update check failed: {err}"),
                        );
                        workspace
                            .apply_update_check_state(UpdateCheckState::Error(err.to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prepare_update_modal_open(&mut self, cx: &mut Context<Self>) {
        self.is_overflow_menu_open = false;
        self.adb.is_device_selector_open = false;
        self.is_command_palette_open = false;
        self.bookmarks.is_drawer_open = false;
        self.bookmarks.is_note_modal_open = false;
        self.dismiss_tab_rename_modal_if_open();
        if self.filter_edit_modal.is_open {
            self.close_filter_modal(cx);
        }
        self.input_focus = InputFocusTarget::None;
        self.is_update_modal_open = true;
        if let UpdateCheckState::UpdateAvailable(info) = &self.update_check_state {
            self.dismissed_update_toast_tag = Some(info.tag_name.clone());
        }
        self.update_notes_scroll_handle
            .set_offset(point(px(0.0), px(0.0)));
    }

    /// Opens the Software Update modal, dismissing mutually exclusive popovers/modals.
    pub fn open_update_modal(&mut self, cx: &mut Context<Self>) {
        self.prepare_update_modal_open(cx);
        if matches!(self.update_check_state, UpdateCheckState::Idle) {
            self.check_for_updates_manual(cx);
        } else {
            cx.notify();
        }
    }

    /// Opens the Software Update modal and immediately runs a manual GitHub check.
    pub fn open_update_modal_and_check(&mut self, cx: &mut Context<Self>) {
        self.prepare_update_modal_open(cx);
        self.check_for_updates_manual(cx);
    }

    /// Closes the Software Update modal.
    pub fn close_update_modal(&mut self, cx: &mut Context<Self>) {
        if self.is_update_modal_open {
            self.is_update_modal_open = false;
            if let UpdateCheckState::UpdateAvailable(info) = &self.update_check_state {
                self.dismissed_update_toast_tag = Some(info.tag_name.clone());
            }
            cx.notify();
        }
    }

    /// Dismisses the floating bottom-right update toast for the currently available
    /// release version for the remainder of the session.
    pub fn dismiss_update_toast(&mut self, cx: &mut Context<Self>) {
        let tag = match &self.update_check_state {
            UpdateCheckState::UpdateAvailable(info) => Some(info.tag_name.clone()),
            _ => None,
        };
        if let Some(tag) = tag {
            self.dismissed_update_toast_tag = Some(tag);
            cx.notify();
        }
    }

    /// Toggles automatic startup update checks and persists `update_settings.json` asynchronously.
    pub fn toggle_auto_check_updates(&mut self, cx: &mut Context<Self>) {
        self.update_settings.auto_check_updates = !self.update_settings.auto_check_updates;
        self.update_settings_user_edit_gen = self.update_settings_user_edit_gen.wrapping_add(1);
        let enabled = self.update_settings.auto_check_updates;
        self.status_text = if enabled {
            "Auto-check for updates on startup: ON".into()
        } else {
            "Auto-check for updates on startup: OFF".into()
        };
        self.persist_update_settings_async(cx);
        cx.notify();
    }

    /// Marks the currently available release version as skipped and persists the preference.
    pub fn skip_available_update_version(&mut self, cx: &mut Context<Self>) {
        let tag = match &self.update_check_state {
            UpdateCheckState::UpdateAvailable(info) => Some(info.tag_name.clone()),
            _ => None,
        };
        let Some(tag) = tag else {
            return;
        };
        self.update_settings.skipped_version = Some(tag.clone());
        self.update_settings_user_edit_gen = self.update_settings_user_edit_gen.wrapping_add(1);
        self.dismissed_update_toast_tag = None;
        let display = format_display_tag(&tag);
        self.status_text = format!("Skipped update notification for {display}").into();
        self.persist_update_settings_async(cx);
        self.is_update_modal_open = false;
        cx.notify();
    }

    /// Validates the release URL against the strict GitHub allowlist and opens it in the OS browser.
    pub fn open_verified_release_page(&mut self, cx: &mut Context<Self>) {
        let candidate_url = match &self.update_check_state {
            UpdateCheckState::UpdateAvailable(info) => Some(info.html_url.clone()),
            UpdateCheckState::UpToDate {
                release: Some(info),
                ..
            } => Some(info.html_url.clone()),
            _ => self
                .update_settings
                .cached_latest_release
                .as_ref()
                .map(|r| r.html_url.clone()),
        };

        let Some(raw_url) = candidate_url else {
            return;
        };

        let validated_url = match validate_release_url(&raw_url) {
            Ok(u) => u,
            Err(err) => {
                crate::logging::log_event("UPDATE", &err.to_string());
                self.apply_update_check_state(UpdateCheckState::Error(err.to_string()));
                cx.notify();
                return;
            }
        };

        let bg_executor = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let launch_res = bg_executor
                .spawn(async move { open::that_detached(&validated_url) })
                .await;

            if let Err(err) = launch_res {
                let msg = UpdateError::BrowserLaunch(err.to_string()).to_string();
                crate::logging::log_event("UPDATE", &msg);
                let _ = this.update(cx, |workspace, cx| {
                    workspace.status_text = msg.clone().into();
                    workspace.apply_update_check_state(UpdateCheckState::Error(msg));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn persist_update_settings_async(&self, cx: &mut Context<Self>) {
        let Some(path) = update_settings_path() else {
            return;
        };
        let snapshot = self.update_settings.clone();
        let (_slot, save_gen) = global_update_settings_save_registry().next_generation_for(&path);
        let bg_executor = cx.background_executor().clone();
        bg_executor
            .spawn(async move {
                let _slot = _slot;
                model::save_update_settings_serialized(&snapshot, &path, save_gen);
            })
            .detach();
    }
}

/// Returns `true` when a manual update check should start a new HTTP request
/// rather than coalescing into an already-active manual check.
#[inline]
pub(crate) fn should_start_manual_update_check(state: &UpdateCheckState) -> bool {
    !matches!(state, UpdateCheckState::Checking)
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would pull in `gpui::test`, shadowing the std `#[test]` attribute.
    use super::{should_start_manual_update_check, ReleaseInfo, UpdateCheckState};

    #[test]
    fn test_should_start_manual_update_check() {
        let sample_release = ReleaseInfo {
            tag_name: "v0.2.7".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.7".to_string(),
            ..Default::default()
        };

        assert!(!should_start_manual_update_check(
            &UpdateCheckState::Checking
        ));
        assert!(should_start_manual_update_check(&UpdateCheckState::Idle));
        assert!(should_start_manual_update_check(
            &UpdateCheckState::UpToDate {
                checked_version: "0.2.6".to_string(),
                release: None,
            }
        ));
        assert!(should_start_manual_update_check(
            &UpdateCheckState::UpdateAvailable(sample_release)
        ));
        assert!(should_start_manual_update_check(&UpdateCheckState::Error(
            "network timeout".to_string()
        )));
    }
}
