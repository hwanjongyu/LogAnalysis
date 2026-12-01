use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Per-path serialization slot preventing concurrent writes to the same file while
/// allowing independent save destinations to complete without cancelling one another.
pub(crate) struct PathSaveSlot {
    lock: Mutex<()>,
    latest_gen: AtomicU64,
}

impl PathSaveSlot {
    pub(crate) fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            latest_gen: AtomicU64::new(0),
        }
    }

    /// Acquires the per-path mutex and invokes `write_fn` only if `save_gen` is still
    /// the latest generation for this slot; returns `Ok(false)` when superseded.
    pub(crate) fn save_if_current(
        &self,
        path: &Path,
        save_gen: u64,
        write_fn: impl FnOnce(&Path) -> std::io::Result<()>,
    ) -> std::io::Result<bool> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.latest_gen.load(Ordering::SeqCst) != save_gen {
            return Ok(false);
        }
        write_fn(path)?;
        Ok(true)
    }
}

/// Process-wide registry mapping lexically normalized destination paths to [`PathSaveSlot`]s.
#[derive(Default)]
pub(crate) struct PathSaveRegistry {
    slots: Mutex<HashMap<PathBuf, Arc<PathSaveSlot>>>,
}

impl PathSaveRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns the per-path slot and advances its monotonic save generation.
    pub(crate) fn next_generation_for(&self, path: &Path) -> (Arc<PathSaveSlot>, u64) {
        let key = normalize_save_key(path);
        let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 64 {
            map.retain(|existing_key, slot| {
                existing_key == &key || Arc::strong_count(slot) > 1 || slot.lock.try_lock().is_err()
            });
        }
        let slot = map
            .entry(key)
            .or_insert_with(|| Arc::new(PathSaveSlot::new()))
            .clone();
        drop(map);
        let save_gen = slot.latest_gen.fetch_add(1, Ordering::SeqCst) + 1;
        (slot, save_gen)
    }

    /// Looks up the slot for `path` (normalized) and executes `write_fn` only if `save_gen`
    /// has not been superseded.
    pub(crate) fn save_if_current(
        &self,
        path: &Path,
        save_gen: u64,
        write_fn: impl FnOnce(&Path) -> std::io::Result<()>,
    ) -> std::io::Result<bool> {
        let key = normalize_save_key(path);
        let slot = {
            let mut map = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(key)
                .or_insert_with(|| Arc::new(PathSaveSlot::new()))
                .clone()
        };
        slot.save_if_current(path, save_gen, write_fn)
    }
}

static FILTER_SAVE_REGISTRY: OnceLock<PathSaveRegistry> = OnceLock::new();
static RECENT_FILES_SAVE_REGISTRY: OnceLock<PathSaveRegistry> = OnceLock::new();
static PATTERN_HISTORY_SAVE_REGISTRY: OnceLock<PathSaveRegistry> = OnceLock::new();
static UPDATE_SETTINGS_SAVE_REGISTRY: OnceLock<PathSaveRegistry> = OnceLock::new();

pub(crate) fn global_filter_save_registry() -> &'static PathSaveRegistry {
    FILTER_SAVE_REGISTRY.get_or_init(PathSaveRegistry::new)
}

pub(crate) fn global_recent_files_save_registry() -> &'static PathSaveRegistry {
    RECENT_FILES_SAVE_REGISTRY.get_or_init(PathSaveRegistry::default)
}

pub(crate) fn global_pattern_history_save_registry() -> &'static PathSaveRegistry {
    PATTERN_HISTORY_SAVE_REGISTRY.get_or_init(PathSaveRegistry::default)
}

pub(crate) fn global_update_settings_save_registry() -> &'static PathSaveRegistry {
    UPDATE_SETTINGS_SAVE_REGISTRY.get_or_init(PathSaveRegistry::default)
}

/// Purely lexical path normalization safe for UI-thread execution (`[INV-02-B]`):
/// prepends `std::env::current_dir()` only when relative and collapses `.` / `..` components
/// without performing any filesystem I/O or `canonicalize()`.
pub(crate) fn normalize_save_key(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::Normal(_)) => {
                    normalized.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => normalized.push(comp),
            },
            other => normalized.push(other),
        }
    }
    normalized
}

/// Builds a unique hidden temporary file path adjacent to `target` for crash-safe atomic writes.
pub fn build_unique_temp_path(target: &Path) -> PathBuf {
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("temp");
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let unique_nanos = nanos.wrapping_add(seq as u128);
    target.with_file_name(format!(".{file_name}.{pid}.{unique_nanos}.tmp"))
}

/// Atomically replaces `to` with `from` across platforms (including Windows where `std::fs::rename`
/// fails if the destination file already exists unless `MOVEFILE_REPLACE_EXISTING` is passed).
pub fn atomic_replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(
                lpExistingFileName: *const u16,
                lpNewFileName: *const u16,
                dwFlags: u32,
            ) -> i32;
        }
        let from_wide: Vec<u16> = from
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let to_wide: Vec<u16> = to
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `from_wide` and `to_wide` are valid null-terminated UTF-16 `Vec<u16>` buffers
        // that remain alive and unmutated across the synchronous Win32 `MoveFileExW` call.
        let res = unsafe {
            MoveFileExW(
                from_wide.as_ptr(),
                to_wide.as_ptr(),
                MOVEFILE_REPLACE_EXISTING,
            )
        };
        if res == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(from, to)
    }
}

/// Atomically writes `bytes` to `path` via a unique adjacent temporary file (`O_EXCL` + `0o600` on Unix),
/// creating missing parent directories and removing temp artifacts on failure.
pub(crate) fn write_file_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    const MAX_TEMP_ATTEMPTS: usize = 8;
    let mut last_err = None;
    for _ in 0..MAX_TEMP_ATTEMPTS {
        let tmp_path = build_unique_temp_path(path);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&tmp_path) {
            Ok(mut file) => {
                let res = file
                    .write_all(bytes)
                    .and_then(|_| file.flush())
                    .and_then(|_| {
                        drop(file);
                        atomic_replace_file(&tmp_path, path)
                    });
                if res.is_err() {
                    let _ = std::fs::remove_file(&tmp_path);
                }
                return res;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "Failed to create unique temporary file after bounded attempts",
        )
    }))
}

/// Reads a UTF-8 file up to `max_bytes` bytes to prevent unbounded allocations on oversized files.
pub(crate) fn read_to_string_bounded(path: &Path, max_bytes: usize) -> std::io::Result<String> {
    let file = std::fs::File::open(path)?;
    let meta_len = file.metadata()?.len();
    if meta_len > max_bytes as u64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("File exceeds maximum size ({meta_len} > {max_bytes} bytes)"),
        ));
    }
    let mut bytes = Vec::with_capacity((meta_len as usize).min(64 * 1024));
    file.take(max_bytes as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("File exceeds maximum size ({max_bytes} bytes)"),
        ));
    }
    String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::{
        atomic_replace_file, build_unique_temp_path, normalize_save_key, read_to_string_bounded,
        write_file_atomically, PathSaveRegistry,
    };
    use std::path::Path;
    use std::sync::{Arc, Barrier};

    #[test]
    fn test_build_unique_temp_path() {
        let target = Path::new("/tmp/filters.json");
        let p1 = build_unique_temp_path(target);
        let p2 = build_unique_temp_path(target);
        assert_ne!(p1, p2);
        assert_eq!(p1.parent(), target.parent());
        let name = p1.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(".filters.json."));
        assert!(name.ends_with(".tmp"));
    }

    #[test]
    fn test_atomic_replace_file_overwrites_existing() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let target = dir.path().join("atomic_replace_target.json");
        let tmp1 = build_unique_temp_path(&target);
        let tmp2 = build_unique_temp_path(&target);

        std::fs::write(&tmp1, b"first").unwrap();
        atomic_replace_file(&tmp1, &target).unwrap();
        assert!(!tmp1.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"first");

        std::fs::write(&tmp2, b"second").unwrap();
        atomic_replace_file(&tmp2, &target).unwrap();
        assert!(!tmp2.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"second");
    }

    #[test]
    fn test_read_to_string_bounded() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let ok_path = dir.path().join("ok.json");
        std::fs::write(&ok_path, "{\"tabs\":[]}").unwrap();
        let content = read_to_string_bounded(&ok_path, 64).unwrap();
        assert_eq!(content, "{\"tabs\":[]}");

        let oversized_path = dir.path().join("oversized.json");
        std::fs::write(&oversized_path, "0123456789").unwrap();
        let err = read_to_string_bounded(&oversized_path, 5).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);

        let invalid_utf8_path = dir.path().join("bad_utf8.bin");
        std::fs::write(&invalid_utf8_path, [0xff, 0xfe, 0xfd]).unwrap();
        let err = read_to_string_bounded(&invalid_utf8_path, 64).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn test_per_path_save_coordinator_independent_paths_and_same_path_supersede() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let path_a = dir.path().join("a.json");
        let path_a_dot = dir.path().join(".").join("a.json");
        let path_b = dir.path().join("b.json");

        assert_eq!(normalize_save_key(&path_a), normalize_save_key(&path_a_dot));
        assert_ne!(normalize_save_key(&path_a), normalize_save_key(&path_b));

        let registry = PathSaveRegistry::new();
        let (slot_a, gen_a1) = registry.next_generation_for(&path_a);
        let (slot_b, gen_b1) = registry.next_generation_for(&path_b);
        assert_eq!(gen_a1, 1);
        assert_eq!(gen_b1, 1);
        assert!(!Arc::ptr_eq(&slot_a, &slot_b));

        // Independent paths run concurrently and BOTH succeed (neither cancels the other).
        let barrier = Arc::new(Barrier::new(2));
        let (res_a, res_b) = std::thread::scope(|s| {
            let ba = Arc::clone(&barrier);
            let pa = path_a.clone();
            let sa = Arc::clone(&slot_a);
            let h_a = s.spawn(move || {
                ba.wait();
                sa.save_if_current(&pa, gen_a1, |p| write_file_atomically(p, br#"{"tab":"A"}"#))
            });

            let bb = Arc::clone(&barrier);
            let pb = path_b.clone();
            let sb = Arc::clone(&slot_b);
            let h_b = s.spawn(move || {
                bb.wait();
                sb.save_if_current(&pb, gen_b1, |p| write_file_atomically(p, br#"{"tab":"B"}"#))
            });

            (h_a.join().unwrap(), h_b.join().unwrap())
        });
        assert!(res_a.unwrap());
        assert!(res_b.unwrap());
        assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"A"}"#);
        assert_eq!(std::fs::read(&path_b).unwrap(), br#"{"tab":"B"}"#);

        // Lexical alias dir/./a.json resolves to the SAME slot and supersedes stale gen on dir/a.json.
        let (slot_a_stale, gen_stale) = registry.next_generation_for(&path_a);
        let (slot_a_fresh, gen_fresh) = registry.next_generation_for(&path_a_dot);
        assert!(Arc::ptr_eq(&slot_a, &slot_a_stale));
        assert!(Arc::ptr_eq(&slot_a_stale, &slot_a_fresh));
        assert_eq!(gen_stale, 2);
        assert_eq!(gen_fresh, 3);

        let stale_ok = registry
            .save_if_current(&path_a, gen_stale, |p| {
                write_file_atomically(p, br#"{"tab":"STALE"}"#)
            })
            .unwrap();
        assert!(!stale_ok, "superseded generation on same path must abort");
        assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"A"}"#);

        let fresh_ok = registry
            .save_if_current(&path_a_dot, gen_fresh, |p| {
                write_file_atomically(p, br#"{"tab":"FRESH"}"#)
            })
            .unwrap();
        assert!(fresh_ok);
        assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"FRESH"}"#);
    }

    #[test]
    fn test_write_file_atomically_permissions_cleanup_and_create_new_symlink_safety() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let target = dir.path().join("nested").join("profile.json");

        write_file_atomically(&target, br#"{"v":1}"#).expect("atomic write v1");
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":1}"#);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode, 0o600,
                "atomic target file must have 0o600 permissions"
            );
        }

        // Overwrite existing target cleanly
        write_file_atomically(&target, br#"{"v":2}"#).expect("atomic overwrite v2");
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":2}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // No leftover .tmp files in target parent directory
        let nested_entries: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(nested_entries.is_empty(), "leftover tmp files found");

        // Error during replace (target is an existing directory) removes temp artifact
        let dir_target = dir.path().join("existing_dir");
        std::fs::create_dir(&dir_target).unwrap();
        assert!(write_file_atomically(&dir_target, b"should_fail").is_err());
        let root_tmp_entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            root_tmp_entries.is_empty(),
            "temp file must be removed on atomic write failure"
        );

        // Verify O_EXCL / create_new(true) never follows a pre-planted symlink
        #[cfg(unix)]
        {
            let secret = dir.path().join("secret_outside.txt");
            std::fs::write(&secret, b"UNTOUCHED").unwrap();
            let preplanted_tmp = dir.path().join(".colliding.tmp");
            std::os::unix::fs::symlink(&secret, &preplanted_tmp).unwrap();

            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            let open_res = opts.open(&preplanted_tmp);
            assert!(
                open_res
                    .as_ref()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists),
                "create_new(true) must reject pre-planted symlink with AlreadyExists"
            );
            assert_eq!(std::fs::read(&secret).unwrap(), b"UNTOUCHED");
        }
    }
}
