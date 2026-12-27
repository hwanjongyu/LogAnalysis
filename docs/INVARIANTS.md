# LogAnalysis System Invariants & Regression Prevention Guide

> **Purpose**: This document specifies the core architectural invariants designed to prevent **silent functional regressions**—ensuring that essential system behaviors and stability guarantees are never inadvertently removed or degraded during feature development or bug fixes.

---

## 1. Native File Dialogs

### `[INV-01-A]` Extension Filter Preservation
- **Open Log File Dialog (`prompt_open_file`)**:
  - `Log Files (*.log, *.txt)` (`&["log", "txt"]`)
  - `All Files (*.*)` (`&["*"]`)
- **Open / Save Filter Profile Dialog (`prompt_load_filters`, `prompt_save_filters`)**:
  - `JSON Profile (*.json)` (`&["json"]`)
  - `All Files (*.*)` (`&["*"]`)
- **Export HTML Report Dialog (`prompt_export_html_report`)**:
  - `HTML Report (*.html)` (`&["html"]`)
  - `All Files (*.*)` (`&["*"]`)
- **Prohibition**: GPUI's built-in `cx.prompt_for_paths` does not support file extension filter dropdowns and must never be used alone for dialogs requiring extension filtering.

### `[INV-01-B]` Modal Hierarchy & Direct Parent Attachment (GPUI `0.3.0`)
- Under GPUI `0.3.0` (`gpui_platform_linux 0.3.0`, `gpui_platform_windows 0.3.0`, and macOS), native windows implement both `HasWindowHandle` and `HasDisplayHandle`, and `rfd 0.17.2` supports native modal parenting across Wayland (`xdg-foreign`), X11 (XID), Win32 (`HWND`), and AppKit.
- `attach_dialog_parent` and `prepare_dialog_with_parent` (`dialogs.rs`) call `dialog.set_parent(w)` directly on all platforms with zero `unsafe` blocks, superseding the removed GPUI `0.2.2` workarounds (`CustomX11WindowHandle`, `SafeDialogParent`, `parse_x11_window_id`, `get_active_x11_window_id`, `attach_dialog_x11_id`, `resolve_dialog_for_display`, and `LOGANALYSIS_X11_WINDOW_ID`).
- Command Palette <kbd>Enter</kbd> submission (`palette_input` `TextInputEvent::Submit` in `workspace/mod.rs`) resolves the active window handle (`cx.active_window().or_else(|| cx.windows().first().copied())`) via a detached foreground task and `AnyWindowHandle::update`, ensuring file dialogs invoked from the Command Palette always attach to the parent `LogAnalysis` window instead of falling back to `parent = None`.
- Linux Wayland CSD detection (`is_wayland_session()`) lives in `components/titlebar.rs` for header/decoration control independently of file dialog parenting.
- Dialogs must always open modally above the parent `LogAnalysis` window.

---

## 2. Concurrency & Asynchronous Task Cancellation

### `[INV-02-A]` Cancellation Token Independence
- The filter cancellation token (`filters.cancel_gen: Arc<AtomicU64>` in `controllers/filter.rs`) and search cancellation token (`search_ctrl.cancel_gen: Arc<AtomicU64>` in `controllers/search.rs`) must be **strictly independent**.
- Analytics (`analytics_cancel_gen` in `workspace/mod.rs`) and secondary-pane filtering (`secondary_filter_cancel_gen` in `workspace/mod.rs`) maintain their own independent cancellation tokens.
- Typing into or closing the Find Bar must never abort or invalidate an ongoing large-scale background Rayon log filtering pass.

### `[INV-02-B]` UI Main Thread Non-Blocking Rule
- All disk I/O (filter profile JSON load/save, mmap operations, reading large log files) must execute within asynchronous background tasks (via `background_executor`), guaranteeing that the UI rendering thread never stutters or drops frames.

---

## 3. Streaming & Memory Safety

### `[INV-03-A]` ADB Streaming Bounded Line Reader
- `MAX_STREAM_LINE_BYTES` (64 KB): To prevent out-of-memory (OOM) panics caused by infinite streams omitting newline characters, the streaming line reader must enforce a strict per-line byte upper bound.

### `[INV-03-B]` Ring Buffer Trim Hysteresis
- When the live streaming ring buffer reaches maximum capacity (`MAX_MONITOR_LINES = 200,000` lines), it must drain in chunks of at least 10% (`MONITOR_TRIM_BATCH = 20,000` lines down to `180,000` lines) to prevent per-line re-allocation performance degradation.

### `[INV-03-C]` On-Disk `Mmap` Truncation (`SIGBUS`) Defense & 64 MiB Heap Default
- `SAFE_HEAP_FILE_THRESHOLD_BYTES` (64 MiB): `FileLogBuffer::open` and `MergedLogBuffer::open_multiple` default to heap-backed storage for files at or below 64 MiB, eliminating external on-disk truncation `SIGBUS` exposure for normal logs.
- For larger `mmap`-backed files (`> 64 MiB`), `primary_source_truncated` / `secondary_source_truncated` latches combined with a single per-frame (never per-row `fstat`) check in `render_log_list` (`components/log_view/mod.rs`) replace unsafe slice reads with `TRUNCATED_SOURCE_ROW_PLACEHOLDER` via `safe_render_row_line_text` (`components/log_view/line_detail.rs`).
- Selection copy, $\Delta t$ calculations, line detail panes, the bookmark note modal (`modals/note_edit_modal.rs`), facet computation, split view, search, and background filtering must all respect the truncation latches.

### `[INV-03-D]` ADB Pause→Resume, Initial Burst, Smart Auto-Scroll & Bookmark Trim Sync
- `start_adb_stream` pre-initializes `FilterResult::empty_for_rules` and `PagedAnalyticsRows::new` so initial streaming bursts filter incrementally instead of entering background cancellation starvation.
- `AdbController::pending_full_reapply_gen` gates incremental appends while a full streaming `reapply_filters` task is in flight, and `toggle_pause_stream` synchronously head-trims `filter_result` and `analytics_rows_mirror` so `visible_indices` stays sorted and `analytics_rows_mirror` remains duplicate-free.
- `BookmarkController::shift_on_trim` shifts `note_editing_source_idx` (closing the note modal and clearing `InputFocusTarget::BookmarkNote` if the target line is trimmed) and clamps `drawer_selected_index`.
- Smart auto-pin / snap-back enforces `AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS = 1.5` (`components/log_view/scroll_math.rs`).

---

## 4. Text Layout & CJK Alignment

### `[INV-04]` CJK / East Asian 2-Column Monospace Width
- Monospace column alignment in the viewport must treat East Asian characters (Korean, Japanese, Chinese) as occupying 2 column cells rather than 1 ASCII column cell (grounded via `unicode-width`).

---

## 5. CLI Flags & System Identity

### `[INV-05]` CLI Flags, Multi-File Launch & Version Identity
- Executing `loganalysis --help` or `-h` outputs CLI usage and exits cleanly (`0`).
- Executing `loganalysis --version`, `-V`, or `-v` in a terminal must immediately output `LogAnalysis 0.2.9` (or `CARGO_PKG_VERSION`) to stdout and terminate cleanly (exit code `0`) without initializing the GPU window or GUI runtime.
- Unrecognized leading `-...` flags exit with status code `2` (`CliAction::UnknownFlag` in `cli.rs` / `lib.rs`).
- Positional path arguments (including arguments after `--`) open directly via `open_file` when 1 path is provided, or merge chronologically via `open_merged_files` when 2+ paths are provided.
- Consistent version badges (`v0.2.9`) are displayed in the status bar (`components/status_bar.rs`) and onboarding view (`components/log_view/` — `onboarding.rs`).

---

## 6. Subprocess Lifecycle & Resource Cleanup

### `[INV-06]` ADB Subprocess Termination on Source Transition & Clear
- When triggering `open_file`, `open_merged_files`, drag-and-drop, or `clear_logs`, source switches go through `begin_primary_source_transition` (`workspace/mod.rs`), which checks `is_streaming` and invokes `stop_adb_stream(cx)` **before clearing/setting the new source**.
- Async source completions verify monotonic generation tokens (`primary_source_gen` for primary loads and `SplitViewController::secondary_source_gen` for secondary split loads) so stale background tasks never overwrite newer sources.
- Failure to invoke cleanup leaves background `adb logcat` processes orphaned/zombified, continuously consuming CPU resources and blocking subsequent streaming sessions.

### `[INV-07]` ADB Serial Validation, Binary-Planting Defense & Timeout Reaper
- ADB device serial numbers must pass strict alphanumeric/safe punctuation validation (`^[a-zA-Z0-9._:-]+$`) before interpolation into command arguments (neutralizing command injection).
- `resolve_adb_path_checked()` (`adb/mod.rs`) excludes empty, relative, and current-working-directory `PATH` entries; `adb/device.rs` and `adb/logcat.rs` must never invoke bare `"adb"` or `"adb.exe"` (blocking Windows CWD binary planting).
- Linux desktop integration helpers (`update-desktop-database`, `gtk-update-icon-cache`) are restricted via `resolve_trusted_linux_tool` (`lib.rs`) to trusted system directories (`/usr/bin`, `/usr/local/bin`, `/bin`).
- Device scans (`scan_adb_device_details` invoked in `workspace/adb.rs`) enforce a strict `2`-second timeout (`Duration::from_secs(2)`), reaping (`kill`) child processes if the ADB daemon becomes unresponsive; `run_command_with_timeout` (`adb/device.rs`) uses a `reader_started` 25ms startup handshake, a 5ms post-read grace drain, and a 16 MiB stdout cap.

### `[INV-12]` Linux Process Kernel Reaper & Parent Race Defense (`PR_SET_PDEATHSIG`)
- When spawning child subprocesses on Linux (`adb logcat`, `adb devices -l`), commands must invoke `configure_linux_pdeathsig` (`adb/mod.rs`) to set `cmd.pre_exec` with `libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL)` so the Linux kernel terminates the child immediately if the parent crashes or terminates unexpectedly.
- Furthermore, to close the post-fork reparenting race condition (where the parent terminates before `pre_exec` executes, reparenting the child to `init` or a subreaper), the parent PID must be captured prior to fork (`let parent_pid = libc::getpid()`), and `pre_exec` must verify `if libc::getppid() != parent_pid { libc::_exit(1); }`.

---

## 7. Text Input & IME Safety

### `[INV-08-A]` UTF-16 to UTF-8 Character Boundary Alignment
- In the `TextInput` component supporting multi-byte IME preedit (Korean, Japanese, Chinese), UTF-16 code unit offsets must always be mapped to valid UTF-8 byte boundaries using `char_indices()`.
- Misaligned slicing across multi-byte characters triggers fatal Rust runtime panics (`byte index is not a char boundary`).

### `[INV-08-B]` IME Commit Enter Event Stop Propagation
- When pressing <kbd>Enter</kbd> to commit an in-progress IME composition syllable, `cx.stop_propagation()` must be invoked to prevent key bubbling to parent containers.
- Unstopped propagation causes accidental search triggers or unintended modal dismissals upon syllable completion.

---

## 8. Streaming Hit Counter Synchronization

### `[INV-09]` Exact Counter Subtraction on Ring Buffer Trim
- During extended ADB live streaming, when excess lines are drained from the ring buffer head (`trimmed_count > 0`), both `total_matched_lines` and individual filter hit counters (`filter_counts` and `rule_counts`) must be decremented by the exact number of matches contained in the dropped lines.
- Omitting per-rule counter subtraction causes hit badge counts to drift unbounded above the actual visible lines retained in memory.

---

## 9. File System Atomicity & Visual Contrast

### `[INV-10]` Atomic Persistence, Schema Bounds & Log Privacy
- Filter profiles, recent-file histories, pattern histories, bookmarks, and updater settings must never overwrite existing files in place. `write_file_atomically` (`workspace/persistence.rs`, shared across `filters.rs`, `recent_files.rs`, `pattern_history.rs`, `bookmarks.rs`, and `updater/`) creates a temporary file using bounded `create_new(true)` (`O_EXCL`) retries with Unix `0o600` permissions and replaces targets atomically via `atomic_replace_file` (`MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` on Windows; `std::fs::rename` on Unix).
- Concurrent writes are serialized per lexically normalized target path via `PathSaveRegistry` so unrelated files never cancel each other, and persistence loads enforce bounded reads (`read_to_string_bounded`) and strict schema version rejection (`pattern_history.rs`, `updater/model.rs`).
- `recent_files.rs` rejects Windows UNC/SMB paths via `is_network_unc_path` before synchronous `Path::exists()` checks.
- Diagnostic and crash logging (`logging.rs`) disallows writable CWD fallbacks, enforces Unix `0o700` directory and `0o600` file permissions, refuses symlinks via `open_log_file_secure`, and applies idempotent home/username path redaction via `redact_sensitive_paths`.

### `[INV-11]` Contrast & Theme Inheritance
- Filter rules specifying only a text foreground color must inherit the system theme background, and rules specifying only a background color must inherit the theme text color.
- Theme switching (<kbd>Ctrl+U</kbd> / <kbd>F10</kbd>) must never result in identical text and background colors (invisible text) and must satisfy WCAG AA contrast standards ($\ge 4.5:1$).

---

## 10. Extended Feature Invariants

### `[INV-13]` Dual-Pane Split View Lockstep Correlation
- When scrolling with lockstep synchronization enabled (<kbd>Ctrl+Alt+S</kbd>), correlating secondary rows must execute an $O(\log N)$ binary search over parsed microsecond timestamps (`find_nearest_timestamp_row`), preceded by a bounded **10-line backward** probe (`probe_parent_timestamp` in `workspace/split_view.rs`) for unparsed multi-line exception stack traces.

### `[INV-14]` Multi-File Chronological Merge Stability
- Merging multiple files must preserve causal order using a stable sort over parsed microsecond timestamps. Unparsed lines (such as multiline stack traces) must inherit the timestamp and file origin of their parent log event.

### `[INV-15]` Standalone Zero-Dependency HTML Incident Dossier Export
- Exported investigation dossier reports must be 100% offline and self-contained (zero CDN dependencies). All user-provided text (file names, notes, and log lines) must undergo strict HTML escaping to prevent cross-site scripting (XSS).
- Every exported HTML document must embed the offline Content Security Policy header `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; object-src 'none'; form-action 'none'; frame-ancestors 'none';">`.

### `[INV-16]` Regex ReDoS & Matcher Resource Bounds (`filter/matcher.rs`)
- Linear-time `regex::bytes::Regex` (2 MiB DFA limit) is preferred by default; case-insensitive plain literals use the `memmem`-backed `LiteralUnicodeInsensitive` path.
- Strict matcher bounds are enforced across compilation and execution: `MAX_REGEX_PATTERN_BYTES = 4_096`, `MAX_FANCY_REPEAT_COUNT = 256`, `FANCY_REGEX_BACKTRACK_LIMIT = 4_096`, `MAX_FANCY_FIND_BYTES = 65_536`, and `MAX_FANCY_FIND_MATCHES = 128`.
- Static AST validation rejects nested repetitions, `{0,1}` optional nesting inside repeats, and ambiguous overlapping `Alt` branches inside repeats (`has_ambiguous_alt_branches`), while preserving disjoint alternations.

### `[INV-17]` Stage 1 Update Checker Security & Transport Bounds (`workspace/updater/`)
- Network checks use HTTPS-only `rustls` with native root certificates, a 256 KiB response body cap, 5s/8s timeouts, printable-ASCII ETag normalization, and strict SemVer leading-zero rejection (`parse_semver_core`).
- Redirects use `max_redirects(0)` inside a manual 5-hop loop gated by host-pinned `validate_github_api_redirect_url`; user-facing release links pass the `validate_release_url` allowlist.
- Stage 1 never downloads or executes release binaries, and manual checks coalesce in-flight requests via `should_start_manual_update_check`.
- Update notifications follow a dual-tier model: session-only `dismissed_update_toast_tag` (in-memory only, never persisted to `update_settings.json`, reconciled across all `UpdateCheckState` transitions via `reconcile_dismissed_toast_tag`) suppresses only `update-toast-card` for matching SemVer tags (`tags_match`), while `UpdateSettings.skipped_version` persists atomically (`[INV-10]`) and suppresses all notification surfaces (`update-toast-card`, `btn-toolbar-update`, `btn-status-update-available`).

### `[INV-18]` Modal Focus Exclusivity, Escape Priority & Year-Rollover Timestamp Integrity
- Keyboard dispatch isolates active overlays via `ModalKeyLayer` / `EscapeAction` (`workspace/mod.rs`) and `InputFocusTarget::FilterRuleSearch` (`lib.rs`) so Escape and text input only affect the top-most target.
- `update-toast-card` is strictly non-blocking and non-modal: it never uses a full-screen `.inset_0()` backdrop, never enters `is_blocking_modal_open`, never steals `InputFocusTarget`, and never intercepts `Escape` (`determine_escape_action`).
- Chronological year-rollover normalization preserves order independence in `MergedLogBuffer`, avoids Feb 29 leap-year panics, and routes timestamp reads uniformly through `LogSource::get_timestamp_micros`.

### `[INV-19]` CI / Release Supply-Chain & Packaging Gates
- Every `uses:` step in `.github/workflows/ci.yml` and `.github/workflows/release.yml` must pin an immutable 40-character commit SHA with `# <tag>` comments and least-privilege permissions (top-level `contents: read`; `contents: write`, `id-token: write`, and `attestations: write` scoped strictly to `publish-release` for SLSA provenance via `actions/attest-build-provenance`), enforced by `test_workflows_pin_immutable_40_char_shas_and_least_privilege_permissions`.
- `release.yml` `preflight` enforces SemVer tag/Cargo parity, tag-pinned checkout (`ref:`), formatting, Clippy, tests, `cargo audit` (`.cargo/audit.toml` synced 1:1 with `deny.toml`), and `cargo deny check` (`unknown-git = "deny"`).
- `scripts/build-deb.sh` fails closed on missing Cargo metadata versions, and `scripts/build-appimage.sh` avoids empty-environment `LD_LIBRARY_PATH` CWD library hijacking.

### `[INV-20]` Interval-Backed Multi-Line Selection & Bounded Async Clipboard Copy
- `SelectionModel` (`selection.rs`) maintains sorted, disjoint, non-adjacent inclusive intervals (`selected_ranges`), O(1) `select_all`, O(log K) `is_row_selected` lookup, and Invariant 5 (`selected_ranges.is_empty()` implies `selected_row.is_none()`), enforced defensively across `shift_on_trim` and `clamp_to_visible_len`.
- Nearest-anchor re-sync (`preserve_selection_anchor_only` in `workspace/mod.rs`) keeps `anchor_source_idx` sticky so clearing a filter snaps back to the original line, while `refresh_status_line` (`resolve_status_source_idx`), bookmark jumps, and single-line inspectors resolve the visible row's current `source_idx`.
- Multi-line clipboard copy (`workspace/selection.rs`) snapshots at most `MAX_CLIPBOARD_COPY_LINES + 1` (`100,000` + 1) source indices via `snapshot_selected_source_indices` so `background_executor` never retains an `Arc<FilterResult>` clone, enforces `MAX_CLIPBOARD_COPY_LINES` (`100,000`) and `MAX_CLIPBOARD_COPY_BYTES` (`16 MiB`, UTF-8 char-boundary safe) caps, and invalidates in-flight copies / status timers via `copy_generation` across selection changes, source transitions, and clear actions.

---

## 11. Verification Checklist

Before committing changes, the following quality gates must be satisfied:
1. **Formatting**: `cargo fmt --all -- --check` (0 diffs).
2. **Workspace Compilation**: `cargo check --workspace --all-targets` (0 warnings).
3. **Strict Lints**: `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings).
4. **Automated Test Suite**: `cargo test --workspace` (620/620 tests pass, 0 failed, 0 ignored).
5. **Rustdoc Validation**: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` (0 warnings).
6. **Supply Chain & Dependency Checks**: `cargo audit` and `cargo deny check`.
7. **Dialog Specifications**: Verify `*.log`, `*.txt`, `*.json`, `*.html`, `*.*` filters are tested in `dialogs::tests`.
8. **Packaging Verification**: Validate `bash -n scripts/build-deb.sh` and confirm build scripts (`./scripts/build-appimage.sh`, `./scripts/build-deb.sh`) generate clean release artifacts.
