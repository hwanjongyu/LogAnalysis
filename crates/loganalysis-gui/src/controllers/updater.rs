use crate::workspace::updater::{
    merge_loaded_update_settings, next_update_check_gen, reconcile_dismissed_toast_tag,
    UpdateCheckState, UpdateSettings,
};

/// Controller managing Stage 1 GitHub release check state, settings, and toast/modal flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdaterController {
    pub settings: UpdateSettings,
    pub settings_loaded: bool,
    pub settings_user_edit_gen: u64,
    pub check_state: UpdateCheckState,
    pub check_gen: u64,
    pub is_modal_open: bool,
    pub dismissed_toast_tag: Option<String>,
}

impl Default for UpdaterController {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdaterController {
    /// Creates a new `UpdaterController` in the idle state with default settings.
    pub fn new() -> Self {
        Self {
            settings: UpdateSettings::default(),
            settings_loaded: false,
            settings_user_edit_gen: 0,
            check_state: UpdateCheckState::Idle,
            check_gen: 0,
            is_modal_open: false,
            dismissed_toast_tag: None,
        }
    }

    /// Reconciles `dismissed_toast_tag` and transitions `check_state` atomically (`[INV-17]`).
    pub fn apply_check_state(&mut self, new_state: UpdateCheckState) {
        reconcile_dismissed_toast_tag(
            &mut self.dismissed_toast_tag,
            &new_state,
            self.is_modal_open,
        );
        self.check_state = new_state;
    }

    /// Merges disk-loaded settings without clobbering earlier user edits and marks loaded.
    pub fn merge_loaded_settings(&mut self, loaded: UpdateSettings) {
        merge_loaded_update_settings(&mut self.settings, loaded, self.settings_user_edit_gen);
        self.settings_loaded = true;
    }

    /// Advances and returns the monotonic update check generation token.
    pub fn next_check_gen(&mut self) -> u64 {
        next_update_check_gen(&mut self.check_gen)
    }

    /// Marks the update modal open and suppresses the floating toast for any active update tag.
    pub fn open_modal(&mut self) {
        self.is_modal_open = true;
        if let UpdateCheckState::UpdateAvailable(info) = &self.check_state {
            self.dismissed_toast_tag = Some(info.tag_name.clone());
        }
    }

    /// Closes the update modal if open; returns `true` when visibility changed.
    pub fn close_modal(&mut self) -> bool {
        if self.is_modal_open {
            self.is_modal_open = false;
            if let UpdateCheckState::UpdateAvailable(info) = &self.check_state {
                self.dismissed_toast_tag = Some(info.tag_name.clone());
            }
            true
        } else {
            false
        }
    }

    /// Dismisses the floating update toast for the currently available release tag.
    pub fn dismiss_toast(&mut self) -> bool {
        if let UpdateCheckState::UpdateAvailable(info) = &self.check_state {
            self.dismissed_toast_tag = Some(info.tag_name.clone());
            true
        } else {
            false
        }
    }

    /// Toggles `auto_check_updates` and advances `settings_user_edit_gen`.
    pub fn toggle_auto_check(&mut self) -> bool {
        self.settings.auto_check_updates = !self.settings.auto_check_updates;
        self.settings_user_edit_gen = self.settings_user_edit_gen.wrapping_add(1);
        self.settings.auto_check_updates
    }

    /// Marks the currently available release tag as skipped and closes the update modal.
    pub fn skip_available_version(&mut self) -> Option<String> {
        let tag = match &self.check_state {
            UpdateCheckState::UpdateAvailable(info) => info.tag_name.clone(),
            _ => return None,
        };
        self.settings.skipped_version = Some(tag.clone());
        self.settings_user_edit_gen = self.settings_user_edit_gen.wrapping_add(1);
        self.dismissed_toast_tag = None;
        self.is_modal_open = false;
        Some(tag)
    }

    /// Returns a read-only state snapshot of the updater controller.
    pub fn state(&self) -> crate::types::UpdaterState {
        crate::types::UpdaterState {
            settings_loaded: self.settings_loaded,
            auto_check_updates: self.settings.auto_check_updates,
            skipped_version: self.settings.skipped_version.clone(),
            check_state: self.check_state.clone(),
            is_update_modal_open: self.is_modal_open,
            dismissed_update_toast_tag: self.dismissed_toast_tag.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::updater::ReleaseInfo;

    fn sample_release(tag: &str) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: tag.to_string(),
            html_url: format!("https://github.com/hwanjongyu/LogAnalysis/releases/tag/{tag}"),
            body: Some("Bug fixes".to_string()),
            published_at: None,
            assets: Vec::new(),
        }
    }

    #[test]
    fn test_updater_controller_apply_check_state_and_toast_reconciliation() {
        let mut ctrl = UpdaterController::new();
        assert!(!ctrl.settings_loaded);
        assert!(ctrl.settings.auto_check_updates);
        assert_eq!(ctrl.check_state, UpdateCheckState::Idle);
        assert_eq!(ctrl.next_check_gen(), 1);
        assert_eq!(ctrl.next_check_gen(), 2);

        // Dismissing toast without an available release returns false
        assert!(!ctrl.dismiss_toast());

        ctrl.apply_check_state(UpdateCheckState::UpdateAvailable(sample_release("v9.9.0")));
        assert!(ctrl.dismissed_toast_tag.is_none());
        assert!(ctrl.dismiss_toast());
        assert_eq!(ctrl.dismissed_toast_tag.as_deref(), Some("v9.9.0"));

        // A newer release clears stale dismissal
        ctrl.apply_check_state(UpdateCheckState::UpdateAvailable(sample_release("v9.9.1")));
        assert!(ctrl.dismissed_toast_tag.is_none());

        // Opening modal while update is available suppresses toast for that tag
        ctrl.open_modal();
        assert!(ctrl.is_modal_open);
        assert_eq!(ctrl.dismissed_toast_tag.as_deref(), Some("v9.9.1"));
        assert!(ctrl.close_modal());
        assert!(!ctrl.is_modal_open);
        assert_eq!(ctrl.dismissed_toast_tag.as_deref(), Some("v9.9.1"));
        assert!(!ctrl.close_modal());
    }

    #[test]
    fn test_updater_controller_settings_merge_toggle_and_skip() {
        // 1. Clean merge (user_edit_gen == 0) adopts disk preferences and cache
        let mut clean_ctrl = UpdaterController::new();
        let clean_disk = UpdateSettings {
            auto_check_updates: false,
            skipped_version: Some("v1.0.0".to_string()),
            etag: Some("\"etag-0\"".to_string()),
            ..UpdateSettings::default()
        };
        clean_ctrl.merge_loaded_settings(clean_disk);
        assert!(clean_ctrl.settings_loaded);
        assert!(!clean_ctrl.settings.auto_check_updates);
        assert_eq!(
            clean_ctrl.settings.skipped_version.as_deref(),
            Some("v1.0.0")
        );
        assert_eq!(clean_ctrl.settings.etag.as_deref(), Some("\"etag-0\""));

        // 2. User toggles auto-check before disk settings arrive -> user preferences preserved
        let mut ctrl = UpdaterController::new();
        assert!(!ctrl.toggle_auto_check());
        assert_eq!(ctrl.settings_user_edit_gen, 1);

        let disk_settings = UpdateSettings {
            auto_check_updates: true,
            skipped_version: Some("v1.0.0".to_string()),
            etag: Some("\"etag-1\"".to_string()),
            ..UpdateSettings::default()
        };
        ctrl.merge_loaded_settings(disk_settings);
        assert!(ctrl.settings_loaded);
        assert!(!ctrl.settings.auto_check_updates);
        assert!(ctrl.settings.skipped_version.is_none());
        assert_eq!(ctrl.settings.etag.as_deref(), Some("\"etag-1\""));

        // 3. Skip available version clears toast dismissal, records tag, and closes modal
        assert!(ctrl.skip_available_version().is_none());
        ctrl.apply_check_state(UpdateCheckState::UpdateAvailable(sample_release("v9.9.2")));
        ctrl.open_modal();
        assert_eq!(ctrl.skip_available_version().as_deref(), Some("v9.9.2"));
        assert!(!ctrl.is_modal_open);
        assert!(ctrl.dismissed_toast_tag.is_none());
        assert_eq!(ctrl.settings.skipped_version.as_deref(), Some("v9.9.2"));

        let snap = ctrl.state();
        assert!(snap.settings_loaded);
        assert!(!snap.auto_check_updates);
        assert_eq!(snap.skipped_version.as_deref(), Some("v9.9.2"));
        assert!(!snap.is_update_modal_open);
    }
}
