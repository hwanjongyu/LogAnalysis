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
    let log1_after_switch = std::fs::read_to_string(&log1).expect("read log1 after path switch");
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
        redact_sensitive_paths_with_homes("at C:\\Users\\<redacted>\\Desktop\\trace.log", &homes),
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
