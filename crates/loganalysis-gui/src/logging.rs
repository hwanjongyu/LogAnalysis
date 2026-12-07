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
#[path = "logging_tests.rs"]
mod tests;
