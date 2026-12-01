use std::backtrace::Backtrace;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

#[derive(Default)]
pub(crate) struct LogWriterState {
    cached: Option<(PathBuf, BufWriter<File>)>,
}

static LOG_STATE: Mutex<LogWriterState> = Mutex::new(LogWriterState { cached: None });

pub use loganalysis_core::format_epoch_utc;

/// Returns current UTC timestamp string
pub fn now_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_epoch_utc(secs)
}

/// Resolves the user-specific directory for persistent application logs.
/// Checks the following in order of precedence:
/// 1. `HOME` -> `~/.local/share/loganalysis` (Unix/Linux/macOS)
/// 2. `LOCALAPPDATA` -> `%LOCALAPPDATA%\loganalysis` (Windows local app data)
/// 3. `APPDATA` -> `%APPDATA%\loganalysis` (Windows roaming app data fallback)
/// 4. `USERPROFILE` -> `%USERPROFILE%\AppData\Local\loganalysis` (Windows user profile fallback)
pub fn resolve_user_log_dir() -> Option<PathBuf> {
    resolve_user_log_dir_from_env(|k| std::env::var(k).ok())
}

pub(crate) fn resolve_user_log_dir_from_env<F>(get_env: F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<String>,
{
    resolve_user_log_dir_from_env_for_os(cfg!(windows), get_env)
}

pub(crate) fn resolve_user_log_dir_from_env_for_os<F>(
    is_windows: bool,
    get_env: F,
) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<String>,
{
    let non_empty = |key: &str| get_env(key).filter(|s| !s.is_empty());
    if is_windows {
        if let Some(local_app_data) = non_empty("LOCALAPPDATA") {
            Some(PathBuf::from(local_app_data).join("loganalysis"))
        } else if let Some(app_data) = non_empty("APPDATA") {
            Some(PathBuf::from(app_data).join("loganalysis"))
        } else if let Some(user_profile) = non_empty("USERPROFILE") {
            Some(
                PathBuf::from(user_profile)
                    .join("AppData")
                    .join("Local")
                    .join("loganalysis"),
            )
        } else {
            non_empty("HOME").map(|home| {
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("loganalysis")
            })
        }
    } else if let Some(home) = non_empty("HOME") {
        Some(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("loganalysis"),
        )
    } else if let Some(local_app_data) = non_empty("LOCALAPPDATA") {
        Some(PathBuf::from(local_app_data).join("loganalysis"))
    } else if let Some(app_data) = non_empty("APPDATA") {
        Some(PathBuf::from(app_data).join("loganalysis"))
    } else {
        non_empty("USERPROFILE").map(|user_profile| {
            PathBuf::from(user_profile)
                .join("AppData")
                .join("Local")
                .join("loganalysis")
        })
    }
}

/// Resolves standard log directory paths exclusively from user data environment variables
/// (`~/.local/share/loganalysis` on Unix, or `%LOCALAPPDATA%\loganalysis` / `%APPDATA%\loganalysis` /
/// `%USERPROFILE%\AppData\Local\loganalysis` on Windows). Returns an empty list if none resolve.
pub fn resolve_log_paths(filename: &str) -> Vec<PathBuf> {
    resolve_log_paths_with_lookup(
        filename,
        None,
        |k| std::env::var(k).ok(),
        create_secure_dir_all,
    )
}

pub(crate) fn resolve_log_paths_with_lookup<F, C>(
    filename: &str,
    _cwd: Option<PathBuf>,
    get_env: F,
    mut create_dir: C,
) -> Vec<PathBuf>
where
    F: Fn(&str) -> Option<String>,
    C: FnMut(&Path),
{
    let mut paths = Vec::new();

    if let Some(user_share) = resolve_user_log_dir_from_env(get_env) {
        create_dir(&user_share);
        paths.push(user_share.join(filename));
    }

    paths
}

fn create_secure_dir_all(dir: &Path) {
    if std::fs::create_dir_all(dir).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
}

fn ensure_parent_dir(path: &Path) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            create_secure_dir_all(parent);
        }
    }
}

fn open_log_file_secure(path: &Path) -> std::io::Result<File> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Refusing to open symlink log target",
        ));
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

#[inline]
fn is_path_boundary_char(ch: char) -> bool {
    ch == '/'
        || ch == '\\'
        || ch.is_whitespace()
        || matches!(ch, '"' | '\'' | ':' | ')' | ']' | ',' | ';' | '>' | '}')
}

fn match_user_path_prefix(s: &str) -> Option<&str> {
    if s.starts_with("/home/") {
        return Some("/home/");
    }
    if s.starts_with("/Users/") {
        return Some("/Users/");
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 9
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && bytes[3..8].eq_ignore_ascii_case(b"Users")
        && bytes[8] == b'\\'
    {
        return Some(&s[..9]);
    }
    None
}

/// Redacts local user home directories and OS username path segments before persisting logs or crash reports.
pub(crate) fn redact_sensitive_paths(input: &str) -> String {
    let mut owned_homes = Vec::new();
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(val) = std::env::var(key) {
            if !val.is_empty() {
                owned_homes.push(val);
            }
        }
    }
    let refs: Vec<&str> = owned_homes.iter().map(String::as_str).collect();
    redact_sensitive_paths_with_homes(input, &refs)
}

pub(crate) fn redact_sensitive_paths_with_homes(input: &str, home_dirs: &[&str]) -> String {
    let mut homes: Vec<&str> = home_dirs
        .iter()
        .copied()
        .map(|h| {
            let trimmed = h.trim_end_matches(['/', '\\']);
            if trimmed.is_empty() {
                h
            } else {
                trimmed
            }
        })
        .filter(|h| !h.is_empty() && *h != "/")
        .collect();
    homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
    homes.dedup();

    let mut stage1 = if homes.is_empty() {
        input.to_string()
    } else {
        let mut out = String::with_capacity(input.len());
        let mut idx = 0;
        while idx < input.len() {
            let rest = &input[idx..];
            let prev_ok = idx == 0
                || input[..idx]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_alphanumeric());
            let mut matched_home: Option<&str> = None;
            if prev_ok {
                for &home in &homes {
                    if let Some(after) = rest.strip_prefix(home) {
                        if after.chars().next().is_none_or(is_path_boundary_char) {
                            matched_home = Some(home);
                            break;
                        }
                    }
                }
            }
            if let Some(home) = matched_home {
                out.push('~');
                idx += home.len();
            } else if let Some(ch) = rest.chars().next() {
                out.push(ch);
                idx += ch.len_utf8();
            } else {
                break;
            }
        }
        out
    };

    if !stage1.contains("/home/") && !stage1.contains("/Users/") && !stage1.contains(":\\") {
        return stage1;
    }

    let mut out = String::with_capacity(stage1.len());
    let mut idx = 0;
    while idx < stage1.len() {
        let rest = &stage1[idx..];
        if let Some(prefix) = match_user_path_prefix(rest) {
            let after_prefix = &rest[prefix.len()..];
            if after_prefix
                .strip_prefix("<redacted>")
                .is_some_and(|tail| tail.chars().next().is_none_or(is_path_boundary_char))
            {
                out.push_str(prefix);
                out.push_str("<redacted>");
                idx += prefix.len() + "<redacted>".len();
                continue;
            }
            let seg_len = after_prefix
                .char_indices()
                .find(|&(_, ch)| is_path_boundary_char(ch))
                .map_or(after_prefix.len(), |(pos, _)| pos);
            let user_seg = &after_prefix[..seg_len];
            if !user_seg.is_empty() {
                out.push_str(prefix);
                out.push_str("<redacted>");
                idx += prefix.len() + seg_len;
                continue;
            }
        }
        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            idx += ch.len_utf8();
        } else {
            break;
        }
    }
    std::mem::swap(&mut stage1, &mut out);
    stage1
}

impl LogWriterState {
    fn write_line(&mut self, path: &Path, line: &str, immediate_flush: bool) {
        let needs_reopen = match &self.cached {
            Some((cached_path, _)) => cached_path.as_path() != path,
            None => true,
        };

        if needs_reopen {
            if let Some((_, mut prev_writer)) = self.cached.take() {
                let _ = prev_writer.flush();
            }
            ensure_parent_dir(path);
            if let Ok(file) = open_log_file_secure(path) {
                self.cached = Some((path.to_path_buf(), BufWriter::new(file)));
            }
        }

        if let Some((_, writer)) = self.cached.as_mut() {
            if writer.write_all(line.as_bytes()).is_err() {
                self.cached = None;
                return;
            }
            if immediate_flush && writer.flush().is_err() {
                self.cached = None;
            }
        }
    }

    fn flush(&mut self) {
        if let Some((_, writer)) = self.cached.as_mut() {
            if writer.flush().is_err() {
                self.cached = None;
            }
        }
    }

    #[cfg(test)]
    fn close(&mut self) {
        if let Some((_, mut writer)) = self.cached.take() {
            let _ = writer.flush();
        }
    }
}

fn append_to_file(path: &Path, content: &str) {
    ensure_parent_dir(path);
    if let Ok(mut file) = open_log_file_secure(path) {
        let _ = file.write_all(content.as_bytes());
        let _ = file.flush();
    }
}

#[inline]
fn should_flush_immediately(level: &str) -> bool {
    level.eq_ignore_ascii_case("ERROR")
        || level.eq_ignore_ascii_case("CRITICAL")
        || level.eq_ignore_ascii_case("CRITICAL_PANIC")
        || level.eq_ignore_ascii_case("FATAL")
}

/// Flushes any buffered log entries held by the global log writer to disk.
pub fn flush_logs() {
    let mut state = LOG_STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.flush();
}

/// Safely writes bytes to stderr, silently ignoring BrokenPipe (os error 32) or other I/O errors.
pub fn safe_write_stderr(bytes: &[u8]) {
    let mut stderr = std::io::stderr();
    let _ = stderr.write_all(bytes);
    let _ = stderr.flush();
}

/// Appends a structured log event using an optional explicit target path override.
/// When `path_override` is `None`, resolves the standard application log path.
pub(crate) fn log_event_to_path(level: &str, message: &str, path_override: Option<&Path>) {
    let timestamp = now_timestamp();
    let redacted_message = redact_sensitive_paths(message);
    let formatted = format!("[{timestamp}] [{level}] {redacted_message}\n");
    let immediate_flush = should_flush_immediately(level);

    let target_path = path_override
        .map(PathBuf::from)
        .or_else(|| resolve_log_paths("loganalysis.log").into_iter().next());

    let mut state = LOG_STATE.lock().unwrap_or_else(|e| e.into_inner());
    safe_write_stderr(formatted.as_bytes());
    if let Some(path) = target_path {
        state.write_line(&path, &formatted, immediate_flush);
    }
}

/// Appends a structured log event to the persistent `loganalysis.log` file.
pub fn log_event(level: &str, message: &str) {
    log_event_to_path(level, message, None);
}

#[cfg(test)]
pub(crate) fn reset_log_writer_for_test() {
    let mut state = LOG_STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.close();
}

pub(crate) fn record_crash_report(
    crash_paths: &[PathBuf],
    log_paths: &[PathBuf],
    timestamp: &str,
    thread_name: &str,
    location: &str,
    payload: &str,
    report: &str,
) {
    let redacted_location = redact_sensitive_paths(location);
    let redacted_payload = redact_sensitive_paths(payload);
    let redacted_report = redact_sensitive_paths(report);

    for path in crash_paths {
        append_to_file(path, &redacted_report);
    }

    let error_line = format!(
        "[{timestamp}] [CRITICAL_PANIC] Thread '{thread_name}' at {redacted_location}: {redacted_payload}\n"
    );

    let state_opt = match LOG_STATE.try_lock() {
        Ok(guard) => Some(guard),
        Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    };

    if let Some(mut state) = state_opt {
        // Flush any previously buffered events before appending and flushing CRITICAL_PANIC
        state.flush();
        for path in log_paths {
            state.write_line(path, &error_line, true);
        }
        state.flush();
    } else {
        // LOG_STATE is currently held by this panicking thread or another thread; bypass it
        // so the panic hook never deadlocks.
        for path in log_paths {
            append_to_file(path, &error_line);
        }
    }
}

/// Initializes global panic hook to guarantee all crashes and stack traces are captured to disk
pub fn init_crash_handler() {
    let default_hook = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |panic_info| {
        let timestamp = now_timestamp();

        let payload = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
            *s
        } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
            s.as_str()
        } else {
            "Unknown panic payload (Box<dyn Any>)"
        };

        let location = if let Some(loc) = panic_info.location() {
            format!("{}:{}:{}", loc.file(), loc.line(), loc.column())
        } else {
            "unknown location".to_string()
        };

        let thread_name = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();

        let backtrace = Backtrace::force_capture();
        let redacted_location = redact_sensitive_paths(&location);
        let redacted_payload = redact_sensitive_paths(payload);
        let redacted_backtrace = redact_sensitive_paths(&backtrace.to_string());

        let report = format!(
            "================================================================================\n\
             LOGANALYSIS CRASH REPORT\n\
             Timestamp: {timestamp}\n\
             Thread:    {thread_name}\n\
             Location:  {redacted_location}\n\
             Panic:     {redacted_payload}\n\
             --------------------------------------------------------------------------------\n\
             Backtrace:\n\
             {redacted_backtrace}\n\
             ================================================================================\n\n"
        );

        let crash_paths = resolve_log_paths("crash.log");
        let log_paths = resolve_log_paths("loganalysis.log");
        record_crash_report(
            &crash_paths,
            &log_paths,
            &timestamp,
            &thread_name,
            &redacted_location,
            &redacted_payload,
            &report,
        );

        let crash_paths_str = redact_sensitive_paths(
            &crash_paths
                .iter()
                .map(|p| format!("  - {}", p.display()))
                .collect::<Vec<_>>()
                .join("\n"),
        );

        let notice = format!(
            "\n🚨 [LogAnalysis Fatal Crash]\n\
             Time:     {timestamp}\n\
             Thread:   {thread_name}\n\
             Location: {redacted_location}\n\
             Panic:    {redacted_payload}\n\n\
             Crash report and backtrace successfully written to:\n\
             {crash_paths_str}\n"
        );
        safe_write_stderr(notice.as_bytes());

        default_hook(panic_info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    static LOG_TEST_MUTEX: Mutex<()> = Mutex::new(());

    struct ResetLogWriterOnDrop;

    impl Drop for ResetLogWriterOnDrop {
        fn drop(&mut self) {
            reset_log_writer_for_test();
        }
    }

    #[test]
    fn test_format_epoch_utc_epoch_zero() {
        assert_eq!(format_epoch_utc(0), "1970-01-01 00:00:00 UTC");
    }

    #[test]
    fn test_format_epoch_utc_known_date() {
        // 2026-11-03 16:00:00 UTC
        // days between 1970-01-01 and 2026-11-03: 20760 days -> 20760 * 86400 + 16 * 3600 = 1793721600
        let timestamp = 1793721600;
        let formatted = format_epoch_utc(timestamp);
        assert_eq!(formatted, "2026-11-03 16:00:00 UTC");
    }

    #[test]
    fn test_resolve_log_paths_non_empty() {
        let paths = resolve_log_paths("test.log");
        assert!(
            !paths.is_empty(),
            "Log paths should have at least user or cwd path"
        );
        assert_eq!(paths.len(), 1);
        assert!(paths[0].ends_with("test.log"));
        if let Some(user_dir) = resolve_user_log_dir() {
            assert_eq!(paths[0], user_dir.join("test.log"));
            if let Ok(cwd) = std::env::current_dir() {
                if cwd != user_dir {
                    assert!(!paths[0].starts_with(&cwd));
                }
            }
        }
    }

    #[test]
    fn test_resolve_user_log_dir_precedence() {
        // Verify resolve_user_log_dir calls the resolver
        let _ = resolve_user_log_dir();
        let _ = resolve_user_log_dir_from_env(|_| None);

        // --- Unix (`is_windows = false`): HOME > LOCALAPPDATA > APPDATA > USERPROFILE ---
        let dir = resolve_user_log_dir_from_env_for_os(false, |k| match k {
            "HOME" => Some("/home/testuser".into()),
            "LOCALAPPDATA" => Some("/mock/appdata/local".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(
                PathBuf::from("/home/testuser")
                    .join(".local")
                    .join("share")
                    .join("loganalysis")
            )
        );

        let dir = resolve_user_log_dir_from_env_for_os(false, |k| match k {
            "LOCALAPPDATA" => Some("/mock/appdata/local".into()),
            "APPDATA" => Some("/mock/appdata/roaming".into()),
            "USERPROFILE" => Some("/mock/userprofile".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(PathBuf::from("/mock/appdata/local").join("loganalysis"))
        );

        let dir = resolve_user_log_dir_from_env_for_os(false, |k| match k {
            "APPDATA" => Some("/mock/appdata/roaming".into()),
            "USERPROFILE" => Some("/mock/userprofile".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(PathBuf::from("/mock/appdata/roaming").join("loganalysis"))
        );

        let dir = resolve_user_log_dir_from_env_for_os(false, |k| match k {
            "USERPROFILE" => Some("/mock/userprofile".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(
                PathBuf::from("/mock/userprofile")
                    .join("AppData")
                    .join("Local")
                    .join("loganalysis")
            )
        );

        // --- Windows (`is_windows = true`): LOCALAPPDATA > APPDATA > USERPROFILE > HOME ---
        let dir = resolve_user_log_dir_from_env_for_os(true, |k| match k {
            "HOME" => Some("C:\\msys64\\home\\testuser".into()),
            "LOCALAPPDATA" => Some("C:\\Users\\test\\AppData\\Local".into()),
            "APPDATA" => Some("C:\\Users\\test\\AppData\\Roaming".into()),
            "USERPROFILE" => Some("C:\\Users\\test".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(PathBuf::from("C:\\Users\\test\\AppData\\Local").join("loganalysis"))
        );

        let dir = resolve_user_log_dir_from_env_for_os(true, |k| match k {
            "HOME" => Some("C:\\msys64\\home\\testuser".into()),
            "APPDATA" => Some("C:\\Users\\test\\AppData\\Roaming".into()),
            "USERPROFILE" => Some("C:\\Users\\test".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(PathBuf::from("C:\\Users\\test\\AppData\\Roaming").join("loganalysis"))
        );

        let dir = resolve_user_log_dir_from_env_for_os(true, |k| match k {
            "HOME" => Some("C:\\msys64\\home\\testuser".into()),
            "USERPROFILE" => Some("C:\\Users\\test".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(
                PathBuf::from("C:\\Users\\test")
                    .join("AppData")
                    .join("Local")
                    .join("loganalysis")
            )
        );

        let dir = resolve_user_log_dir_from_env_for_os(true, |k| match k {
            "HOME" => Some("C:\\msys64\\home\\testuser".into()),
            _ => None,
        });
        assert_eq!(
            dir,
            Some(
                PathBuf::from("C:\\msys64\\home\\testuser")
                    .join(".local")
                    .join("share")
                    .join("loganalysis")
            )
        );

        // None when no environment variables set
        assert_eq!(resolve_user_log_dir_from_env_for_os(false, |_| None), None);
        assert_eq!(resolve_user_log_dir_from_env_for_os(true, |_| None), None);
    }

    #[test]
    fn test_resolve_log_paths_with_lookup_windows() {
        let mut created_dirs = Vec::new();
        let cwd = PathBuf::from("/mock/install/dir");
        let paths = resolve_log_paths_with_lookup(
            "app.log",
            Some(cwd.clone()),
            |k| match k {
                "USERPROFILE" => Some("/mock/userprofile".into()),
                _ => None,
            },
            |dir| created_dirs.push(dir.to_path_buf()),
        );

        let expected_user_dir = PathBuf::from("/mock/userprofile")
            .join("AppData")
            .join("Local")
            .join("loganalysis");
        assert_eq!(paths.len(), 1);
        assert_eq!(paths, vec![expected_user_dir.join("app.log")]);
        assert!(!paths.contains(&cwd.join("app.log")));
        assert_eq!(created_dirs, vec![expected_user_dir]);
    }

    #[test]
    fn test_safe_write_stderr_resilience() {
        let _guard = LOG_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let log_dir = TempDir::new().expect("create temp test dir");
        let _reset = ResetLogWriterOnDrop;
        reset_log_writer_for_test();

        let temp_log = log_dir.path().join("loganalysis.log");

        // Must never panic regardless of bytes or stdio state
        safe_write_stderr(b"Test safe stderr write\n");
        safe_write_stderr(&[]);
        log_event_to_path(
            "TEST",
            "Unit test message via safe_write_stderr",
            Some(&temp_log),
        );
        flush_logs();
        reset_log_writer_for_test();

        let written = std::fs::read_to_string(&temp_log).expect("read temp log");
        assert!(written.contains("[TEST] Unit test message via safe_write_stderr\n"));

        if let Ok(cwd) = std::env::current_dir() {
            assert!(
                !cwd.join("loganalysis.log").exists(),
                "Repository cwd loganalysis.log must not be created during tests"
            );
        }
    }

    #[test]
    fn test_resolve_log_paths_with_lookup_cwd_fallback_when_no_env() {
        let mut created_dirs = Vec::new();
        let cwd = PathBuf::from("/mock/fallback/cwd");

        // 1. No user env vars set -> returns empty list (never writes into cwd)
        let paths = resolve_log_paths_with_lookup(
            "app.log",
            Some(cwd.clone()),
            |_| None,
            |dir| created_dirs.push(dir.to_path_buf()),
        );
        assert!(paths.is_empty());
        assert!(created_dirs.is_empty());

        // 2. Empty env values are ignored and return empty list
        let empty_env_paths = resolve_log_paths_with_lookup(
            "app.log",
            Some(cwd),
            |k| match k {
                "HOME" | "LOCALAPPDATA" | "APPDATA" | "USERPROFILE" => Some(String::new()),
                _ => None,
            },
            |dir| created_dirs.push(dir.to_path_buf()),
        );
        assert!(empty_env_paths.is_empty());
        assert!(created_dirs.is_empty());

        // 3. Both env and cwd absent -> empty path list
        let none_paths = resolve_log_paths_with_lookup(
            "app.log",
            None,
            |_| None,
            |dir| created_dirs.push(dir.to_path_buf()),
        );
        assert!(none_paths.is_empty());
        assert!(created_dirs.is_empty());
    }

    #[test]
    fn test_buffered_logging_defers_until_flush_and_flushes_errors_immediately() {
        let _guard = LOG_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let log_dir = TempDir::new().expect("create temp test dir");
        let _reset = ResetLogWriterOnDrop;
        reset_log_writer_for_test();

        let log1 = log_dir.path().join("first.log");
        let log2 = log_dir.path().join("second.log");

        // INFO stays buffered in BufWriter until flush_logs()
        log_event_to_path("INFO", "buffered info line", Some(&log1));
        let before_flush = std::fs::read_to_string(&log1).expect("read log1 before flush");
        assert!(
            before_flush.is_empty(),
            "INFO event should stay buffered before flush, got: {before_flush:?}"
        );

        flush_logs();
        let after_flush = std::fs::read_to_string(&log1).expect("read log1 after flush");
        assert!(after_flush.contains("[INFO] buffered info line\n"));

        // Buffer another INFO then write ERROR -> ERROR flushes both immediately
        log_event_to_path("INFO", "queued before error", Some(&log1));
        assert!(!std::fs::read_to_string(&log1)
            .expect("read log1 before error")
            .contains("queued before error"));

        log_event_to_path("ERROR", "immediate error line", Some(&log1));
        let after_error = std::fs::read_to_string(&log1).expect("read log1 after error");
        assert!(after_error.contains("[INFO] queued before error\n"));
        assert!(after_error.contains("[ERROR] immediate error line\n"));

        // CRITICAL also flushes immediately without explicit flush_logs()
        log_event_to_path("CRITICAL", "immediate critical line", Some(&log1));
        let after_critical = std::fs::read_to_string(&log1).expect("read log1 after critical");
        assert!(after_critical.contains("[CRITICAL] immediate critical line\n"));

        // Switching target paths flushes the previous writer before opening the new file
        log_event_to_path("INFO", "pending before switch", Some(&log1));
        assert!(!std::fs::read_to_string(&log1)
            .expect("read log1 before path switch")
            .contains("pending before switch"));

        log_event_to_path("INFO", "buffered on second path", Some(&log2));
        let log1_after_switch =
            std::fs::read_to_string(&log1).expect("read log1 after path switch");
        assert!(log1_after_switch.contains("[INFO] pending before switch\n"));

        let log2_before_flush = std::fs::read_to_string(&log2).expect("read log2 before flush");
        assert!(log2_before_flush.is_empty());

        flush_logs();
        let log2_after_flush = std::fs::read_to_string(&log2).expect("read log2 after flush");
        assert!(log2_after_flush.contains("[INFO] buffered on second path\n"));

        // Also verify LogWriterState directly for isolated unit state transitions
        let log3 = log_dir.path().join("direct_state.log");
        let mut state = LogWriterState::default();
        state.write_line(&log3, "direct buffered\n", false);
        assert!(std::fs::read_to_string(&log3)
            .expect("read log3")
            .is_empty());
        state.flush();
        assert_eq!(
            std::fs::read_to_string(&log3).expect("read log3 after flush"),
            "direct buffered\n"
        );
        state.close();

        if let Ok(cwd) = std::env::current_dir() {
            assert!(!cwd.join("loganalysis.log").exists());
        }
    }

    #[test]
    fn test_record_crash_report_flushes_buffered_logs_first() {
        let _guard = LOG_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let log_dir = TempDir::new().expect("create temp test dir");
        let _reset = ResetLogWriterOnDrop;
        reset_log_writer_for_test();

        let crash_log = log_dir.path().join("crash.log");
        let app_log = log_dir.path().join("loganalysis.log");

        // Buffer a non-error log event first; verify it is not yet on disk
        log_event_to_path("INFO", "pre-crash buffered context", Some(&app_log));
        let pre_crash_disk = std::fs::read_to_string(&app_log).expect("read app_log pre-crash");
        assert!(
            pre_crash_disk.is_empty(),
            "INFO event should be buffered before crash report"
        );

        let report = "LOGANALYSIS CRASH REPORT\nPanic: simulated panic\n";
        record_crash_report(
            std::slice::from_ref(&crash_log),
            std::slice::from_ref(&app_log),
            "2026-11-15 00:00:00 UTC",
            "worker-thread",
            "src/lib.rs:10:1",
            "simulated panic",
            report,
        );

        // Crash report file written directly
        let crash_written = std::fs::read_to_string(&crash_log).expect("read crash_log");
        assert_eq!(crash_written, report);

        // Buffered INFO entry must appear on disk chronologically before [CRITICAL_PANIC]
        let log_written = std::fs::read_to_string(&app_log).expect("read app_log post-crash");
        let info_marker = "[INFO] pre-crash buffered context\n";
        let panic_marker =
            "[2026-11-15 00:00:00 UTC] [CRITICAL_PANIC] Thread 'worker-thread' at src/lib.rs:10:1: simulated panic\n";

        let info_pos = log_written
            .find(info_marker)
            .expect("buffered INFO log must be flushed into loganalysis.log");
        let panic_pos = log_written
            .find(panic_marker)
            .expect("CRITICAL_PANIC line must be flushed into loganalysis.log");
        assert!(
            info_pos < panic_pos,
            "buffered INFO event must precede CRITICAL_PANIC entry"
        );

        if let Ok(cwd) = std::env::current_dir() {
            assert!(!cwd.join("loganalysis.log").exists());
        }
    }

    #[test]
    fn test_record_crash_report_no_deadlock_when_log_state_held() {
        let _guard = LOG_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let log_dir = TempDir::new().expect("create temp test dir");
        let _reset = ResetLogWriterOnDrop;
        reset_log_writer_for_test();

        let crash_log = log_dir.path().join("crash.log");
        let app_log = log_dir.path().join("loganalysis.log");

        // Hold LOG_STATE on the current thread to simulate a panic while LOG_STATE is locked.
        let held_state = LOG_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let report = "LOGANALYSIS CRASH REPORT\nDeadlock check\n";
        record_crash_report(
            std::slice::from_ref(&crash_log),
            std::slice::from_ref(&app_log),
            "2026-11-23 00:00:00 UTC",
            "main",
            "src/lib.rs:42:5",
            "panic while holding LOG_STATE",
            report,
        );
        drop(held_state);

        assert_eq!(std::fs::read_to_string(&crash_log).unwrap(), report);
        let app_written = std::fs::read_to_string(&app_log).unwrap();
        assert!(app_written.contains("[CRITICAL_PANIC]"));
        assert!(app_written.contains("panic while holding LOG_STATE"));
    }

    #[cfg(unix)]
    #[test]
    fn test_logging_unix_permissions_and_symlink_rejection() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let _guard = LOG_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let dir = TempDir::new().expect("create temp test dir");
        let _reset = ResetLogWriterOnDrop;
        reset_log_writer_for_test();

        let log_subdir = dir.path().join("secure_logs");
        let app_log = log_subdir.join("loganalysis.log");
        log_event_to_path("ERROR", "permission check", Some(&app_log));
        reset_log_writer_for_test();

        let dir_mode = std::fs::metadata(&log_subdir).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(&app_log).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "log directory must have 0o700 mode");
        assert_eq!(file_mode, 0o600, "log file must have 0o600 mode");

        let crash_subdir = dir.path().join("secure_crash");
        let crash_log = crash_subdir.join("crash.log");
        record_crash_report(
            std::slice::from_ref(&crash_log),
            &[],
            "2026-12-01 00:00:00 UTC",
            "main",
            "src/lib.rs:1:1",
            "crash test",
            "CRASH REPORT\n",
        );
        let crash_dir_mode = std::fs::metadata(&crash_subdir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let crash_file_mode = std::fs::metadata(&crash_log).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            crash_dir_mode, 0o700,
            "crash directory must have 0o700 mode"
        );
        assert_eq!(crash_file_mode, 0o600, "crash file must have 0o600 mode");

        // Symlink target at log or crash path must be refused without overwriting target
        let secret_target = dir.path().join("secret_target.txt");
        std::fs::write(&secret_target, "DO_NOT_OVERWRITE").unwrap();
        let sym_log = dir.path().join("sym_loganalysis.log");
        let sym_crash = dir.path().join("sym_crash.log");
        symlink(&secret_target, &sym_log).unwrap();
        symlink(&secret_target, &sym_crash).unwrap();

        log_event_to_path("ERROR", "symlink injection", Some(&sym_log));
        reset_log_writer_for_test();
        record_crash_report(
            std::slice::from_ref(&sym_crash),
            std::slice::from_ref(&sym_log),
            "2026-12-01 00:00:00 UTC",
            "main",
            "src/lib.rs:2:1",
            "symlink crash",
            "INJECTED CRASH\n",
        );

        assert_eq!(
            std::fs::read_to_string(&secret_target).unwrap(),
            "DO_NOT_OVERWRITE"
        );
    }

    #[test]
    fn test_redact_sensitive_paths_with_homes() {
        let homes = ["/home/alice", "C:\\Users\\carol\\"];

        // Configured home directories -> ~
        assert_eq!(
            redact_sensitive_paths_with_homes("/home/alice/projects/app.log", &homes),
            "~/projects/app.log"
        );
        assert_eq!(
            redact_sensitive_paths_with_homes("C:\\Users\\carol\\AppData\\log.txt", &homes),
            "~\\AppData\\log.txt"
        );

        // Home boundary safety: /home/alice2 must NOT become ~2, and must still redact username
        assert_eq!(
            redact_sensitive_paths_with_homes("/home/alice2/projects/app.log", &homes),
            "/home/<redacted>/projects/app.log"
        );

        // Other Unix, macOS, and Windows user paths -> <redacted>
        assert_eq!(
            redact_sensitive_paths_with_homes("/home/bob/secret/file.txt", &homes),
            "/home/<redacted>/secret/file.txt"
        );
        assert_eq!(
            redact_sensitive_paths_with_homes("/Users/dave/Library/Logs/app.log", &homes),
            "/Users/<redacted>/Library/Logs/app.log"
        );
        assert_eq!(
            redact_sensitive_paths_with_homes("c:\\users\\eve\\Desktop\\trace.log", &homes),
            "c:\\users\\<redacted>\\Desktop\\trace.log"
        );

        // Already redacted segment stays idempotent across Unix, macOS, and Windows
        assert_eq!(
            redact_sensitive_paths_with_homes("at /home/<redacted>/repo/main.rs", &homes),
            "at /home/<redacted>/repo/main.rs"
        );
        assert_eq!(
            redact_sensitive_paths_with_homes("at /Users/<redacted>/Library/Logs/app.log", &homes),
            "at /Users/<redacted>/Library/Logs/app.log"
        );
        assert_eq!(
            redact_sensitive_paths_with_homes(
                "at C:\\Users\\<redacted>\\Desktop\\trace.log",
                &homes
            ),
            "at C:\\Users\\<redacted>\\Desktop\\trace.log"
        );
        assert_eq!(
            redact_sensitive_paths_with_homes("/home/<redacted>", &homes),
            "/home/<redacted>"
        );
    }

    #[test]
    fn test_log_event_and_crash_report_redact_sensitive_paths() {
        let _guard = LOG_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let dir = TempDir::new().expect("create temp test dir");
        let _reset = ResetLogWriterOnDrop;
        reset_log_writer_for_test();

        let app_log = dir.path().join("loganalysis.log");
        let crash_log = dir.path().join("crash.log");

        log_event_to_path(
            "ERROR",
            "open failed for /home/alice/secret.log and /Users/bob/app.log and C:\\Users\\carol\\trace.log",
            Some(&app_log),
        );
        reset_log_writer_for_test();

        let log_contents = std::fs::read_to_string(&app_log).expect("read redacted app_log");
        assert!(!log_contents.contains("/home/alice/"));
        assert!(!log_contents.contains("/Users/bob/"));
        assert!(!log_contents.contains("C:\\Users\\carol\\"));
        assert!(log_contents.contains("/home/<redacted>/secret.log"));
        assert!(log_contents.contains("/Users/<redacted>/app.log"));
        assert!(log_contents.contains("C:\\Users\\<redacted>\\trace.log"));

        record_crash_report(
            std::slice::from_ref(&crash_log),
            std::slice::from_ref(&app_log),
            "2026-12-01 00:00:00 UTC",
            "worker",
            "/home/alice/repo/src/main.rs:42:5",
            "panic opening /Users/bob/file.log",
            "Backtrace:\n  0: /home/alice/repo/src/lib.rs:10\n  1: C:\\Users\\carol\\work\\mod.rs:5\n",
        );

        let crash_written = std::fs::read_to_string(&crash_log).expect("read redacted crash_log");
        assert!(!crash_written.contains("/home/alice/"));
        assert!(!crash_written.contains("C:\\Users\\carol\\"));
        assert!(crash_written.contains("/home/<redacted>/repo/src/lib.rs:10"));
        assert!(crash_written.contains("C:\\Users\\<redacted>\\work\\mod.rs:5"));

        let app_after_crash = std::fs::read_to_string(&app_log).expect("read app_log after crash");
        assert!(!app_after_crash.contains("/home/alice/"));
        assert!(!app_after_crash.contains("/Users/bob/"));
        assert!(app_after_crash.contains("/home/<redacted>/repo/src/main.rs:42:5"));
        assert!(app_after_crash.contains("/Users/<redacted>/file.log"));

        if let Ok(home) = std::env::var("HOME") {
            let trimmed_home = home.trim_end_matches(['/', '\\']);
            if !trimmed_home.is_empty() && trimmed_home != "/" {
                let msg = format!("env home leak check: {trimmed_home}/private.key");
                log_event_to_path("ERROR", &msg, Some(&app_log));
                reset_log_writer_for_test();
                let updated = std::fs::read_to_string(&app_log).expect("read updated app_log");
                assert!(!updated.contains(trimmed_home));
                assert!(updated.contains("~/private.key"));
            }
        }
    }
}
