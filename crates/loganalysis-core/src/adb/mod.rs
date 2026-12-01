pub mod device;
pub mod logcat;

use std::path::PathBuf;

pub use device::{
    is_valid_device_serial, parse_adb_devices_output, run_command_with_timeout,
    scan_adb_device_details, scan_adb_devices, AdbDeviceInfo,
};
pub use logcat::{start_logcat_stream, stream_log_lines, LogcatStreamHandle};

/// Prevents a console window from flashing/staying open when a console subprocess
/// (e.g. `adb.exe`) is spawned from the GUI-subsystem process on Windows (`CREATE_NO_WINDOW`).
#[cfg(windows)]
pub(crate) fn configure_no_console_window(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// No-op on non-Windows platforms.
#[cfg(not(windows))]
pub(crate) fn configure_no_console_window(_cmd: &mut std::process::Command) {}

/// Configures Linux `PR_SET_PDEATHSIG` (`SIGKILL`) on `cmd` with a post-fork `getppid()`
/// race guard (`[INV-12]`) so child ADB processes never survive unexpected parent exit.
#[cfg(target_os = "linux")]
pub(crate) fn configure_linux_pdeathsig(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    unsafe {
        let parent_pid = libc::getpid();
        cmd.pre_exec(move || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            if libc::getppid() != parent_pid {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

pub(crate) fn resolve_adb_in_path_env(
    path_var: &std::ffi::OsStr,
    exe_name: &str,
    cwd: Option<&std::path::Path>,
) -> Option<PathBuf> {
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            continue;
        }
        if let Some(current_dir) = cwd {
            if dir == current_dir {
                continue;
            }
            if let (Ok(canon_dir), Ok(canon_cwd)) = (dir.canonicalize(), current_dir.canonicalize())
            {
                if canon_dir == canon_cwd {
                    continue;
                }
            }
        }
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Resolves an absolute, verified executable path to `adb` without falling back to a bare
/// relative binary name (`CWD` / untrusted relative `PATH` binary planting protection).
///
/// Inspects `$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, absolute `$HOME` / `$USERPROFILE` SDK paths,
/// standard Unix system paths, and trusted absolute non-CWD `$PATH` directories.
pub fn resolve_adb_path_checked() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "adb.exe" } else { "adb" };

    // 1. Check $ANDROID_HOME/platform-tools/adb
    if let Ok(android_home) = std::env::var("ANDROID_HOME") {
        let base = PathBuf::from(&android_home);
        if !android_home.is_empty() && base.is_absolute() {
            let p = base.join("platform-tools").join(exe_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    // 2. Check $ANDROID_SDK_ROOT/platform-tools/adb
    if let Ok(sdk_root) = std::env::var("ANDROID_SDK_ROOT") {
        let base = PathBuf::from(&sdk_root);
        if !sdk_root.is_empty() && base.is_absolute() {
            let p = base.join("platform-tools").join(exe_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    // 3. Check standard user home Android SDK paths (critical for GUI sessions without .bashrc)
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(key) {
            let home_path = PathBuf::from(&home);
            if !home.is_empty() && home_path.is_absolute() {
                for sub in [
                    "Android/Sdk/platform-tools",
                    "Android/sdk/platform-tools",
                    "android-sdk/platform-tools",
                    ".android/platform-tools",
                    "AppData/Local/Android/Sdk/platform-tools",
                    "Library/Android/sdk/platform-tools",
                ] {
                    let p = home_path.join(sub).join(exe_name);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }

    // 4. Check standard system directories on Unix
    #[cfg(not(windows))]
    for standard_path in [
        "/usr/bin/adb",
        "/usr/local/bin/adb",
        "/opt/android-sdk/platform-tools/adb",
        "/opt/android-studio/bin/adb",
    ] {
        let p = PathBuf::from(standard_path);
        if p.is_file() {
            return Some(p);
        }
    }

    // 5. Check trusted absolute non-CWD PATH directories
    if let Some(path_var) = std::env::var_os("PATH") {
        let cwd = std::env::current_dir().ok();
        if let Some(found) = resolve_adb_in_path_env(&path_var, exe_name, cwd.as_deref()) {
            return Some(found);
        }
    }

    None
}

/// Resolves the executable path to `adb`.
/// Inspects $ANDROID_HOME, $ANDROID_SDK_ROOT, user home standard SDK paths, standard UNIX paths,
/// and trusted PATH directories, falling back to the bare executable name for legacy callers.
pub fn resolve_adb_path() -> PathBuf {
    let exe_name = if cfg!(windows) { "adb.exe" } else { "adb" };
    resolve_adb_path_checked().unwrap_or_else(|| PathBuf::from(exe_name))
}

#[cfg(test)]
mod tests {
    use super::{resolve_adb_in_path_env, resolve_adb_path_checked};
    use std::ffi::OsString;
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[test]
    fn test_resolve_adb_in_path_env_skips_empty_relative_and_cwd() {
        let cwd_dir = TempDir::new().expect("create cwd temp dir");
        let trusted_dir = TempDir::new().expect("create trusted temp dir");
        let exe_name = if cfg!(windows) { "adb.exe" } else { "adb" };

        // Plant decoy executable in cwd_dir and legitimate executable in trusted_dir
        let cwd_decoy = cwd_dir.path().join(exe_name);
        std::fs::write(&cwd_decoy, b"decoy").expect("write decoy");
        let trusted_bin = trusted_dir.path().join(exe_name);
        std::fs::write(&trusted_bin, b"trusted").expect("write trusted");

        // Build PATH with empty segment, relative '.', relative 'rel/bin', exact cwd, and trusted_dir
        let mut entries: Vec<PathBuf> = vec![
            PathBuf::from(""),
            PathBuf::from("."),
            PathBuf::from("rel/bin"),
            cwd_dir.path().to_path_buf(),
        ];
        // Also test a non-canonical alias of cwd (cwd/.)
        entries.push(cwd_dir.path().join("."));

        // When only empty, relative, and cwd entries are present, resolution must return None
        let untrusted_path = std::env::join_paths(&entries).expect("join untrusted PATH");
        assert_eq!(
            resolve_adb_in_path_env(&untrusted_path, exe_name, Some(cwd_dir.path())),
            None
        );

        // Appending an absolute non-CWD directory resolves that directory's executable
        entries.push(trusted_dir.path().to_path_buf());
        let mut raw_segments: Vec<OsString> = vec![OsString::from("")];
        for p in &entries[1..] {
            raw_segments.push(p.as_os_str().to_os_string());
        }
        let sep = if cfg!(windows) { ";" } else { ":" };
        let mut combined = OsString::new();
        for (i, seg) in raw_segments.iter().enumerate() {
            if i > 0 {
                combined.push(sep);
            }
            combined.push(seg);
        }

        let resolved = resolve_adb_in_path_env(&combined, exe_name, Some(cwd_dir.path()));
        assert_eq!(resolved, Some(trusted_bin));
    }

    #[test]
    fn test_resolve_adb_path_checked_never_returns_relative() {
        let resolved = resolve_adb_path_checked();
        assert!(
            resolved.as_ref().is_none_or(|p| p.is_absolute()),
            "resolve_adb_path_checked must return None or an absolute path, got: {resolved:?}"
        );
    }
}
