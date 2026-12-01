use gpui::*;

use super::LogAnalysisWorkspace;

/// Maximum number of recent file paths retained in history.
pub const MAX_RECENT_FILES: usize = 10;
/// Maximum on-disk `recent_files.json` size (1 MiB).
pub const MAX_RECENT_FILES_BYTES: usize = 1024 * 1024;

/// Inserts `path` at the front of `recent_files`, deduplicating and capping at `MAX_RECENT_FILES` entries.
pub fn push_recent_path(recent_files: &mut Vec<std::path::PathBuf>, path: std::path::PathBuf) {
    recent_files.retain(|p| p != &path);
    recent_files.insert(0, path);
    recent_files.truncate(MAX_RECENT_FILES);
}

/// Removes `target` from `recent_files` if present, returning `true` when at least one entry was removed.
pub fn remove_recent_path(
    recent_files: &mut Vec<std::path::PathBuf>,
    target: &std::path::Path,
) -> bool {
    let before = recent_files.len();
    recent_files.retain(|p| p != target);
    recent_files.len() != before
}

impl LogAnalysisWorkspace {
    fn collapse_recent_workspaces_if_needed(&mut self) {
        if self.recent_files.len() <= crate::components::log_view::RECENT_WORKSPACES_COLLAPSED_COUNT
        {
            self.is_recent_workspaces_expanded = false;
            self.recent_workspaces_scroll_handle
                .set_offset(Point::default());
            self.recent_workspaces_last_offset_y = 0.0;
            self.is_dragging_recent_scrollbar = false;
        }
    }

    /// Asynchronously loads persisted recent file paths on startup without blocking the UI thread.
    pub fn load_recent_files_async(&mut self, cx: &mut Context<Self>) {
        let load_gen = self.recent_files_gen;
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();

            async move {
                let loaded = bg_executor.spawn(async move { load_recent_files() }).await;
                let _ = this.update(&mut async_cx, |workspace, cx| {
                    if workspace.recent_files_gen == load_gen {
                        workspace.recent_files = loaded;
                        workspace.collapse_recent_workspaces_if_needed();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Records a file in recent history while offloading canonicalization and persistence to a background thread.
    pub fn add_recent_file_async(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.recent_files_gen = self.recent_files_gen.wrapping_add(1);
        push_recent_path(&mut self.recent_files, path.clone());
        self.collapse_recent_workspaces_if_needed();
        cx.notify();

        let raw_path = path.clone();
        let update_gen = self.recent_files_gen;
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();

            async move {
                let canonical = bg_executor
                    .spawn(async move { std::fs::canonicalize(&path).unwrap_or(path) })
                    .await;

                let mut snapshot_to_save: Option<(
                    Vec<std::path::PathBuf>,
                    std::path::PathBuf,
                    std::sync::Arc<super::persistence::PathSaveSlot>,
                    u64,
                )> = None;
                let _ = this.update(&mut async_cx, |workspace, cx| {
                    if workspace.recent_files_gen != update_gen {
                        return;
                    }
                    workspace
                        .recent_files
                        .retain(|p| p != &raw_path && p != &canonical);
                    push_recent_path(&mut workspace.recent_files, canonical);
                    workspace.collapse_recent_workspaces_if_needed();
                    if let Some(save_path) = get_recent_files_path() {
                        let (slot, save_gen) =
                            super::persistence::global_recent_files_save_registry()
                                .next_generation_for(&save_path);
                        snapshot_to_save =
                            Some((workspace.recent_files.clone(), save_path, slot, save_gen));
                    }
                    cx.notify();
                });

                if let Some((files, save_path, _slot, save_gen)) = snapshot_to_save {
                    bg_executor
                        .spawn(async move {
                            let _ = save_recent_files_to_path_serialized_with(
                                &save_path,
                                &files,
                                save_gen,
                                super::persistence::global_recent_files_save_registry(),
                            );
                        })
                        .await;
                }
            }
        })
        .detach();
    }

    /// Removes a single path from recent history immediately and persists the updated list asynchronously.
    pub fn remove_recent_file_async(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        if !remove_recent_path(&mut self.recent_files, path) {
            return;
        }
        self.recent_files_gen = self.recent_files_gen.wrapping_add(1);
        self.collapse_recent_workspaces_if_needed();
        let snapshot = self.recent_files.clone();
        cx.notify();

        let Some(save_path) = get_recent_files_path() else {
            return;
        };
        let (_slot, save_gen) =
            super::persistence::global_recent_files_save_registry().next_generation_for(&save_path);

        cx.spawn(move |_this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            async move {
                let _slot = _slot;
                bg_executor
                    .spawn(async move {
                        let _ = save_recent_files_to_path_serialized_with(
                            &save_path,
                            &snapshot,
                            save_gen,
                            super::persistence::global_recent_files_save_registry(),
                        );
                    })
                    .await;
            }
        })
        .detach();
    }

    /// Clears the recent files list immediately and persists the empty list asynchronously.
    pub fn clear_recent_files_async(&mut self, cx: &mut Context<Self>) {
        self.recent_files_gen = self.recent_files_gen.wrapping_add(1);
        self.recent_files.clear();
        self.is_recent_workspaces_expanded = false;
        self.recent_workspaces_scroll_handle
            .set_offset(Point::default());
        self.recent_workspaces_last_offset_y = 0.0;
        self.is_dragging_recent_scrollbar = false;
        cx.notify();

        let Some(save_path) = get_recent_files_path() else {
            return;
        };
        let (_slot, save_gen) =
            super::persistence::global_recent_files_save_registry().next_generation_for(&save_path);

        cx.spawn(move |_this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            async move {
                let _slot = _slot;
                bg_executor
                    .spawn(async move {
                        let _ = save_recent_files_to_path_serialized_with(
                            &save_path,
                            &[],
                            save_gen,
                            super::persistence::global_recent_files_save_registry(),
                        );
                    })
                    .await;
            }
        })
        .detach();
    }
}

pub(crate) fn get_recent_files_path() -> Option<std::path::PathBuf> {
    config_file_path("recent_files.json")
}

/// Resolves `<config dir>/loganalysis/<name>` with OS-appropriate environment variable precedence.
pub(crate) fn config_file_path(name: &str) -> Option<std::path::PathBuf> {
    config_file_path_from_env_for_os(name, cfg!(windows), |k| std::env::var(k).ok())
}

pub(crate) fn config_file_path_from_env_for_os<F>(
    name: &str,
    is_windows: bool,
    get_env: F,
) -> Option<std::path::PathBuf>
where
    F: Fn(&str) -> Option<String>,
{
    let non_empty = |key: &str| get_env(key).filter(|s| !s.is_empty());
    if is_windows {
        if let Some(appdata) = non_empty("APPDATA") {
            Some(
                std::path::PathBuf::from(appdata)
                    .join("loganalysis")
                    .join(name),
            )
        } else if let Some(local_appdata) = non_empty("LOCALAPPDATA") {
            Some(
                std::path::PathBuf::from(local_appdata)
                    .join("loganalysis")
                    .join(name),
            )
        } else if let Some(config_home) = non_empty("XDG_CONFIG_HOME") {
            Some(
                std::path::PathBuf::from(config_home)
                    .join("loganalysis")
                    .join(name),
            )
        } else {
            non_empty("HOME").map(|home| {
                std::path::PathBuf::from(home)
                    .join(".config")
                    .join("loganalysis")
                    .join(name)
            })
        }
    } else if let Some(config_home) = non_empty("XDG_CONFIG_HOME") {
        Some(
            std::path::PathBuf::from(config_home)
                .join("loganalysis")
                .join(name),
        )
    } else if let Some(home) = non_empty("HOME") {
        Some(
            std::path::PathBuf::from(home)
                .join(".config")
                .join("loganalysis")
                .join(name),
        )
    } else {
        non_empty("APPDATA").map(|appdata| {
            std::path::PathBuf::from(appdata)
                .join("loganalysis")
                .join(name)
        })
    }
}

/// Returns `true` for Windows UNC, verbatim/device namespace (`\\...`), or
/// network-share (`//...`) paths so `Path::exists()` never probes SMB shares.
pub(crate) fn is_network_unc_path(path: &std::path::Path) -> bool {
    let raw = path.to_string_lossy();
    raw.starts_with(r"\\") || raw.starts_with("//")
}

/// Loads up to `MAX_RECENT_FILES` existing recent file paths from a JSON file at `path`.
/// Nonexistent entries and malformed/unreadable/oversized JSON files resolve to an empty/filtered list.
pub fn load_recent_files_from_path(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    if let Ok(data) = super::persistence::read_to_string_bounded(path, MAX_RECENT_FILES_BYTES) {
        if let Ok(paths) = serde_json::from_str::<Vec<std::path::PathBuf>>(&data) {
            return paths
                .into_iter()
                .filter(|p| !is_network_unc_path(p) && p.exists())
                .take(MAX_RECENT_FILES)
                .collect();
        }
    }
    Vec::new()
}

/// Atomically persists `files` as pretty JSON to `path` using `write_file_atomically`.
pub fn save_recent_files_to_path(
    path: &std::path::Path,
    files: &[std::path::PathBuf],
) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(files)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    super::persistence::write_file_atomically(path, &json)
}

pub(crate) fn load_recent_files() -> Vec<std::path::PathBuf> {
    get_recent_files_path()
        .map(|path| load_recent_files_from_path(&path))
        .unwrap_or_default()
}

pub(crate) fn save_recent_files_to_path_serialized_with(
    path: &std::path::Path,
    files: &[std::path::PathBuf],
    save_gen: u64,
    registry: &super::persistence::PathSaveRegistry,
) -> std::io::Result<bool> {
    registry.save_if_current(path, save_gen, |p| save_recent_files_to_path(p, files))
}

#[cfg(test)]
mod tests {
    use super::{
        is_network_unc_path, load_recent_files_from_path, push_recent_path, remove_recent_path,
        save_recent_files_to_path, MAX_RECENT_FILES,
    };
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[test]
    fn test_push_recent_path_lru_dedup_and_cap() {
        assert_eq!(MAX_RECENT_FILES, 10);
        let mut recent = Vec::new();
        for i in 1..=12 {
            push_recent_path(&mut recent, PathBuf::from(format!("/tmp/file{i}.log")));
        }
        assert_eq!(recent.len(), MAX_RECENT_FILES);
        assert_eq!(recent[0], PathBuf::from("/tmp/file12.log"));
        assert_eq!(
            recent[MAX_RECENT_FILES - 1],
            PathBuf::from("/tmp/file3.log")
        );

        push_recent_path(&mut recent, PathBuf::from("/tmp/file5.log"));
        assert_eq!(recent.len(), MAX_RECENT_FILES);
        assert_eq!(recent[0], PathBuf::from("/tmp/file5.log"));
    }

    #[test]
    fn test_remove_recent_path() {
        let mut empty: Vec<PathBuf> = Vec::new();
        assert!(!remove_recent_path(
            &mut empty,
            &PathBuf::from("/tmp/a.log")
        ));
        assert!(empty.is_empty());

        let p1 = PathBuf::from("/tmp/1.log");
        let p2 = PathBuf::from("/tmp/2.log");
        let p3 = PathBuf::from("/tmp/3.log");
        let p4 = PathBuf::from("/tmp/4.log");
        let mut recent = vec![p1.clone(), p2.clone(), p3.clone(), p4.clone()];

        // Non-existent target leaves list unchanged
        assert!(!remove_recent_path(
            &mut recent,
            &PathBuf::from("/tmp/missing.log")
        ));
        assert_eq!(recent, vec![p1.clone(), p2.clone(), p3.clone(), p4.clone()]);

        // Remove middle entry
        assert!(remove_recent_path(&mut recent, &p2));
        assert_eq!(recent, vec![p1.clone(), p3.clone(), p4.clone()]);

        // Remove first entry
        assert!(remove_recent_path(&mut recent, &p1));
        assert_eq!(recent, vec![p3.clone(), p4.clone()]);

        // Remove last entry
        assert!(remove_recent_path(&mut recent, &p4));
        assert_eq!(recent, vec![p3.clone()]);

        // Remove final remaining entry
        assert!(remove_recent_path(&mut recent, &p3));
        assert!(recent.is_empty());
    }

    #[test]
    fn test_load_recent_files_from_path_caps_at_max_recent_files() {
        let dir = TempDir::new().expect("create temp dir");
        let mut paths = Vec::new();
        for i in 1..=12 {
            let p = dir.path().join(format!("f{i}.log"));
            std::fs::write(&p, b"x").unwrap();
            paths.push(p);
        }
        let store_path = dir.path().join("recent_files.json");
        save_recent_files_to_path(&store_path, &paths).expect("save should succeed");

        let loaded = load_recent_files_from_path(&store_path);
        assert_eq!(loaded.len(), MAX_RECENT_FILES);
        assert_eq!(loaded, paths[..MAX_RECENT_FILES]);
    }

    #[test]
    fn test_save_and_load_recent_files_from_path_with_tempfile() {
        let dir = TempDir::new().expect("create temp dir");
        let existing_a = dir.path().join("a.log");
        let existing_b = dir.path().join("b.log");
        let missing = dir.path().join("missing.log");
        std::fs::write(&existing_a, b"a").unwrap();
        std::fs::write(&existing_b, b"b").unwrap();

        let store_path = dir.path().join("nested/recent_files.json");
        save_recent_files_to_path(
            &store_path,
            &[existing_a.clone(), missing, existing_b.clone()],
        )
        .expect("atomic save should succeed");

        let loaded = load_recent_files_from_path(&store_path);
        assert_eq!(loaded, vec![existing_a, existing_b]);

        std::fs::write(&store_path, b"{not-valid-json").unwrap();
        assert!(load_recent_files_from_path(&store_path).is_empty());
    }

    #[test]
    fn test_load_recent_files_rejects_oversized_and_serialized_save_skips_stale_gen() {
        use super::{save_recent_files_to_path_serialized_with, MAX_RECENT_FILES_BYTES};
        use crate::workspace::persistence::PathSaveRegistry;

        let dir = TempDir::new().expect("create temp dir");
        let oversized_path = dir.path().join("oversized_recent.json");
        let oversized_bytes = vec![b' '; MAX_RECENT_FILES_BYTES + 1];
        std::fs::write(&oversized_path, &oversized_bytes).unwrap();
        assert!(load_recent_files_from_path(&oversized_path).is_empty());

        let save_path = dir.path().join("recent.json");
        let entry = dir.path().join("kept.log");
        std::fs::write(&entry, b"x").unwrap();

        let registry = PathSaveRegistry::new();
        let (_slot_stale, stale_gen) = registry.next_generation_for(&save_path);
        let (_slot_fresh, fresh_gen) = registry.next_generation_for(&save_path);

        assert!(!save_recent_files_to_path_serialized_with(
            &save_path,
            std::slice::from_ref(&entry),
            stale_gen,
            &registry,
        )
        .unwrap());
        assert!(!save_path.exists());

        assert!(save_recent_files_to_path_serialized_with(
            &save_path,
            std::slice::from_ref(&entry),
            fresh_gen,
            &registry,
        )
        .unwrap());
        assert_eq!(load_recent_files_from_path(&save_path), vec![entry]);
    }

    #[test]
    fn test_config_file_path_from_env_for_os_precedence() {
        use super::config_file_path_from_env_for_os;
        use std::path::PathBuf;

        // Unix: XDG_CONFIG_HOME > HOME > APPDATA
        let p = config_file_path_from_env_for_os("recent.json", false, |k| match k {
            "XDG_CONFIG_HOME" => Some("/xdg".into()),
            "HOME" => Some("/home/u".into()),
            "APPDATA" => Some("C:\\AppData".into()),
            _ => None,
        });
        assert_eq!(
            p,
            Some(
                PathBuf::from("/xdg")
                    .join("loganalysis")
                    .join("recent.json")
            )
        );

        let p = config_file_path_from_env_for_os("recent.json", false, |k| match k {
            "HOME" => Some("/home/u".into()),
            "APPDATA" => Some("C:\\AppData".into()),
            _ => None,
        });
        assert_eq!(
            p,
            Some(
                PathBuf::from("/home/u")
                    .join(".config")
                    .join("loganalysis")
                    .join("recent.json")
            )
        );

        // Windows: APPDATA > LOCALAPPDATA > XDG_CONFIG_HOME > HOME
        let p = config_file_path_from_env_for_os("recent.json", true, |k| match k {
            "APPDATA" => Some("C:\\Users\\u\\AppData\\Roaming".into()),
            "LOCALAPPDATA" => Some("C:\\Users\\u\\AppData\\Local".into()),
            "XDG_CONFIG_HOME" => Some("/xdg".into()),
            "HOME" => Some("/home/u".into()),
            _ => None,
        });
        assert_eq!(
            p,
            Some(
                PathBuf::from("C:\\Users\\u\\AppData\\Roaming")
                    .join("loganalysis")
                    .join("recent.json")
            )
        );

        let p = config_file_path_from_env_for_os("recent.json", true, |k| match k {
            "LOCALAPPDATA" => Some("C:\\Users\\u\\AppData\\Local".into()),
            "HOME" => Some("/home/u".into()),
            _ => None,
        });
        assert_eq!(
            p,
            Some(
                PathBuf::from("C:\\Users\\u\\AppData\\Local")
                    .join("loganalysis")
                    .join("recent.json")
            )
        );

        assert_eq!(
            config_file_path_from_env_for_os("recent.json", false, |_| None),
            None
        );
        assert_eq!(
            config_file_path_from_env_for_os("recent.json", true, |_| None),
            None
        );
    }

    #[test]
    fn test_is_network_unc_path_and_load_recent_files_filters_unc() {
        use std::path::Path;

        for unc in [
            r"\\server\share\a.log",
            r"\\?\UNC\server\share\a.log",
            r"\\.\pipe\foo",
            "//server/share/a.log",
        ] {
            assert!(
                is_network_unc_path(Path::new(unc)),
                "expected is_network_unc_path({unc:?}) == true"
            );
        }

        for local in ["/var/log/a.log", r"C:\logs\a.log", "relative/path.log"] {
            assert!(
                !is_network_unc_path(Path::new(local)),
                "expected is_network_unc_path({local:?}) == false"
            );
        }

        let dir = TempDir::new().expect("create temp dir");
        let existing_local = dir.path().join("local.log");
        let missing_local = dir.path().join("missing.log");
        std::fs::write(&existing_local, b"ok").unwrap();

        let store_path = dir.path().join("recent_files.json");
        let entries = vec![
            PathBuf::from(r"\\server\share\a.log"),
            PathBuf::from(r"\\?\UNC\server\share\a.log"),
            PathBuf::from(r"\\.\pipe\foo"),
            PathBuf::from("//server/share/a.log"),
            missing_local,
            existing_local.clone(),
        ];
        save_recent_files_to_path(&store_path, &entries).expect("save should succeed");

        let loaded = load_recent_files_from_path(&store_path);
        assert_eq!(loaded, vec![existing_local]);
    }
}
