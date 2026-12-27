# Changelog

All notable changes to the **LogAnalysis** project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [0.2.9] - 2026-12-26

### Added
- **Zero-Dependency 500k-Line Release Benchmarks (`fa27a3a`)**: Added a zero-dependency benchmark harness (`crates/loganalysis-core/benches/core_benchmarks.rs`) targeting 500k-line core workloads.
- **Track A Stateful Property Test Suites (`02358a9`)**: Added deterministic `SplitMix64` stateful property tests (`crates/loganalysis-core/tests/state_machine_property_tests.rs` and `crates/loganalysis-gui/tests/state_machine_property_tests.rs`), documenting 24 implicit invariants (`IMP-01..IMP-24`) with deterministic `>64` matcher fallback and exhaustive `1,024`-state `EscapeContext` verification.

### Changed
- **GPUI `0.2.2` → `0.3.0` Migration (`40aad81`)**: Upgraded to `gpui 0.3.0` + `gpui_platform 0.3.0` (`font-kit`, `wayland`, `x11`), retired 6 of 11 `RUSTSEC` ignores (`deny.toml` ↔ `.cargo/audit.toml` 1:1 synced on 5 IDs), and eliminated the `proc-macro-error2` future-incompat notice.
- **Core Filtering, Timeline & Heatmap Performance (`fa27a3a`, `ee9cfba`)**: Consolidated severity scanning into overlap-safe `AhoCorasickKind::DFA` (`heatmap_compute_500k` `36.93 ms`, `eps_timeline_compute_500k` `43.69 ms` — 6.05× faster than baseline), shrunk `CachedTimelineRow` from 24B to 16B, and optimized `execute_filtering`.
- **Native File Dialog Direct-Parent Refactor (`cf7bd99`, `5b33c71`)**: Removed obsolete GPUI `0.2.2` X11/Wayland dialog workarounds, both `unsafe` blocks in `dialogs.rs`, `resolve_dialog_for_display` across 6 callers, and unused `raw-window-handle` direct dependency; moved `is_wayland_session()` to `components::titlebar` with a pure `is_wayland_session_from_env` helper.
- **GUI Modularization & Deduplication (`2bbdfe2`, `9f45697`, `3191966`, `b2b4714`, `e03688b`, `ef22058`, `0e889b0`, `58c1b2d`)**: Removed all 6 `#[allow(clippy::too_many_arguments)]` suppressions; split `log_view/{row,scrollbar}.rs`, `workspace/keyboard.rs`, `components/toolbar/`, and `modals/filter_edit_modal/`; extracted `components/primitives.rs` across 8 modal/chrome files; deduplicated overflow menu items, modal flags, and live log highlight theme helpers.
- **CI & Documentation Sync (`1a8e1a6`, `f7f0e42`, `5b33c71`)**: Added `workflow_dispatch` and `concurrency` (`cancel-in-progress: true`), switched macOS CI/release runners to `macos-latest`, restricted `cargo doc` to Linux, and aligned `README.md` (`FANCY_REGEX_BACKTRACK_LIMIT` & `620/620` tests) and `docs/INVARIANTS.md`.

### Fixed
- **Security Advisories & Yanked Crates (`50f6589`)**: Patched `serde_json` (`1.0.154` → `1.0.157`, resolving `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, `RUSTSEC-2026-0659`) and updated yanked `serde` / `serde_core` / `serde_derive` (`1.0.229` → `1.0.230`) and `pin-project-lite` (`0.2.17` → `0.2.19`).
- **Dialog Behind-Window Fixes (`cf7bd99`)**: Attached native GPUI `Window` directly as dialog parent (`dialog.set_parent(w)`) and resolved the active window asynchronously via `AnyWindowHandle::update` on Command Palette `TextInputEvent::Submit`.
- **Edge-Case & Lifecycle Fixes (`02358a9`, `ee9cfba`)**: Fixed `FilterController::move_rule_down_in_active_tab(usize::MAX)` overflow, `BookmarkController::toggle_bookmark` clamp on removal, routed F2 bookmark toggle through `BookmarkController::toggle_bookmark`, and flushed logs + quit cleanly on startup `open_window` failure.

---

## [0.2.8] - 2026-12-06

### Added
- **Cross-Platform Multi-Line Log Selection & Bounded Async Clipboard Copy (`ea2e2a6`, `0019e0e`)**: Replaced single-row selection with an interval-backed `SelectionModel` supporting `Shift+Click` range extension, `Ctrl/Cmd+Click` disjoint toggles, and `Ctrl/Cmd+A` select-all (`O(1)` range update, `O(log K)` lookup), plus bounded async clipboard copy (`100,000`-line and `16 MiB` UTF-8 safe caps) using `copy_generation` invalidation and capped source-index snapshots (`[INV-20]`).
- **Non-Blocking Update Toast & Top Toolbar Update Badge (`0d513ec`)**: Surfaced available GitHub releases via a floating bottom-right `#update-toast-card` (with session-only dismiss vs. persisted `skipped_version`) and a persistent `#btn-toolbar-update` badge alongside the status bar pill, with WCAG AA contrast in Dark/Light themes and strict non-modal focus/Escape isolation (`[INV-17]`, `[INV-18]`).

### Changed
- **Workspace Controller Extractions & `EscapeContext` (`28f5abe`, `a08247e`, `2a3fece`)**: Extracted six headless controllers (`LineDetailController`, `CommandPaletteController`, `FilterDockController`, `UpdaterController`, `ViewportScrollController`, `FilterController`) with read-only `*State` snapshots in `types.rs` and `EscapeContext` in `workspace/mod.rs`, reducing `LogAnalysisWorkspace` field sprawl while keeping GPUI runtime handles on the workspace.
- **Inline Unit Test Modularization (`a08247e`, `2a3fece`)**: Split nine large inline `#[cfg(test)]` suites (`workspace/updater/model.rs`, `workspace/selection.rs`, `workspace/filters.rs`, `components/text_input.rs`, `modals/filter_edit_modal.rs`, `workspace/mod.rs`, `workspace/adb.rs`, `components/log_view/scroll_math.rs`, `logging.rs`) into sibling `*_tests.rs` files via `#[path = "..."]`, preserving module paths and visibility.
- **Documentation & Screenshots Refresh (`b117111`, `03dbfcf`, `28f5abe`, `a08247e`, `2a3fece`)**: Refreshed Light Theme `README.md` screenshots and synchronized `docs/INVARIANTS.md` (`[INV-02-A]`, `[INV-17]`, `[INV-18]`, `[INV-20]`) and `README.md` (`605/605` tests).

### Fixed
- **Modal Z-Order, Escape Priority & Key-Layer Alignment (`2a882f2`)**: Aligned DOM overlay paint order in `lib.rs` with `determine_escape_action` and `resolve_modal_key_layer` so blocking modals (including `CommandPalette`) always render and dismiss above the non-blocking `BookmarkDrawer`, verified by an exhaustive 64-case parity test.
- **Multi-Line Selection & Windows CI Hardening (`0019e0e`)**: Enforced `SelectionModel` Invariant 5 on ring-buffer trims, decoupled status bar and bookmark row resolution from sticky `anchor_source_idx`, avoided retaining `Arc<FilterResult>` clones on background copy threads, and resolved Windows Clippy unused-item warnings.

---

## [0.2.7] - 2026-12-01

### Added
- **Right Filter Dock Layout (`758af02`)**: Added `FilterPanelPosition::Right` (`Bottom -> Left -> Right -> Bottom` cycle), signed right-dock resize delta handling, and CSD right padding.
- **Smart ADB Auto-Scroll & Jump-to-Live (`8ab4ec7`)**: Added live viewport auto-pinning when scrolling away from bottom (`AUTO_SCROLL_BOTTOM_THRESHOLD_ROWS = 1.5` snap-back), ring-buffer trim scroll adjustment, `#floating-jump-to-live` pill with unseen line badge, `#btn-adb-auto-scroll` toggle, and `JumpToLatest` (`Ctrl+End` / `Cmd+Down`, `Ctrl+Shift+A` / `Cmd+Shift+A`).
- **Floating Filter Tab Rename Modal (`#5`)**: Replaced the `_renamed` stub with `modals/tab_rename_modal.rs` (`Ctrl+R` / `Cmd+R`, Command Palette, double-click tab header, `#btn-rename-tab`), enforcing 64-char validation, IME safety (`[INV-08-A/B]`), `EscapeAction::CloseTabRenameModal`, `ModalKeyLayer::TabRenameModal`, and modal mutual exclusivity.
- **Release Preflight & CI Formatting Gates (`#1`)**: Added `cargo fmt --all -- --check` gate in `.github/workflows/ci.yml` and a `preflight` job in `.github/workflows/release.yml` verifying strict semver tag/workspace `cargo metadata` version parity and running Linux `fmt`/`clippy`/`cargo test --workspace` before multi-platform release builds.
- **P2-C Deterministic Test & Property Suites**: Extracted `UpdateModalViewModel` (`modals/update_modal.rs`) with full 5-state unit tests, added local `127.0.0.1:0` HTTP/1.1 mock-server updater client tests (`workspace/updater/client.rs`), and added zero-dependency seeded `SplitMix64` property/fuzz suites (`crates/loganalysis-core/tests/property_fuzz_tests.rs` and `workspace/updater/model.rs::tests`).

### Changed
- **Streaming Analytics CoW Snapshot & Lazy Timeline (`#3`, `#7`)**: Skipped `EpsTimelineData::compute` inside `reapply_filters` when the timeline ribbon is hidden, added `filter_result_revision` / `last_analytics_snapshot` deduplication, and introduced `PagedAnalyticsRows` (`1024`-entry CoW pages) plus `SnapshotPayload::SharedResult` to eliminate multi-MB UI-thread clones in `prepare_stream_analytics_job`.
- **Per-Path Filter Save Coordinator (`#9`)**: Replaced process-global `FILTER_PROFILE_SAVE_LOCK` / `FILTER_PROFILE_SAVE_GEN` with `FilterProfileSaveRegistry` keyed by lexically normalized paths (`normalize_save_key`, `[INV-02-B]`), preventing saves to independent destinations from cancelling each other while preserving same-path atomic ordering (`[INV-10]`).
- **P2-B Architectural Refactoring**: Expanded `LogSource` polymorphic metadata (`is_truncated_on_disk`, `get_line_source_info`, etc.) and added `append_stream_chunks_cow` CoW stream batching; unified atomic persistence into `workspace/persistence.rs` (`PathSaveRegistry`, bounded reads, strict schema versioning across filters, recent files, pattern history, bookmarks, and updater settings); decomposed god-files into `components/log_view/`, `components/filter_dock/`, and `workspace/updater/`; relocated `compute_facet_tags` to `loganalysis-core`.
- **P2-C CI Timing Stability & Documentation Sync**: Replaced brittle sub-100ms wall-clock and debug-sensitive relative speedup assertions across core/adversarial tests with `2s`–`5s` hang guards and exact match-count parity assertions, and synchronized `README.md`, `docs/INVARIANTS.md`, and `CHANGELOG.md` (`554/554` passing tests).

### Fixed
- **P0 / P1 Hardening (`d2e4afb`, `6587383`)**: Resolved crash, safety, concurrency, and UI correctness defects including `fancy_regex` nested-repetition/backtrack guards and case-insensitive ASCII `RequiredLiteral`, disk truncation guards, async generation guards, 64 MiB heap-backed default in `FileLogBuffer::open` / `MergedLogBuffer::open_multiple`, XWayland/Win32 dialog/process hardening, AppImage `AppRun` `${VAR:+:${VAR}}` empty-env handling, and IME `Backspace`/`Delete` preedit/`pivot`/`last_layout` handling.
- **Windows CI `#[cfg(unix)]` Mmap Test Gating**: Gated Unix-only live file-truncation mmap tests behind `#[cfg(unix)]` so `cargo test --workspace` executes cleanly on Windows CI runners.
- **P2-A Security, Error-Handling & UX Polish**: Hardened updater URL/redirect host pinning (`validate_github_api_redirect_url`) and `If-None-Match` ETag hygiene, `FilterEditModal` inline `#modal-pattern-error` validation, Command Palette / Bookmark Drawer `ScrollHandle` auto-scroll, and Recent Workspaces scroll-chaining safeguards.
- **Disk Truncation Guards & Memory Telemetry Accuracy (`#2`)**: Exposed `is_truncated_on_disk` on `MergedLogBuffer` and `ActiveLogSource`, guarded non-hot-path GUI readers against shrunk mmap files, and updated `format_source_memory_display` to report `"Heap"` vs `"MMap"` accurately via `is_heap_backed()`.
- **Manual Update Check Coalescing (`#4`)**: Added `should_start_manual_update_check` so repeated triggers while `UpdateCheckState::Checking` coalesce onto the active request instead of spawning duplicate HTTP checks.
- **Pause-Resume Unseen Line Count (`#8`)**: Tracked `pending_resume_unseen_gen` on `AdbController` and computed the exact pre-reconcile filtered `newly_visible` delta on ADB stream resume (`compute_resume_unseen_delta`) without double-counting concurrent live batches.

---

## [0.2.6] - 2026-11-23

### Added
- **Stage 1 GitHub Release Update Checker (`dfaadd6`)**: Asynchronous startup release check (ON by default, 24h throttled via `update_settings.json`, `5s` timeout, silent offline failure) and on-demand manual check via `ureq` (`rustls-no-provider` + `ring` + `rustls-native-certs`) with `If-None-Match` ETag / `304` handling and HTTP `403`/`429` redirect fallback. Added Update Modal (`modals/update_modal.rs`) with sanitized release notes preview, `[Open Release Page]` (verified `https://github.com/hwanjongyu/LogAnalysis/releases...` allowlist + `open::that_detached`), `[Skip This Version]`, and auto-check toggle, plus Command Palette actions (`App: Check for Updates...`, `App: Toggle Auto-Check for Updates`) and clickable Status Bar version / `↑` update-available pills.
- **Scrollable Recent Workspaces Shelf (`8fc3f29`)**: Capped persisted recent workspaces at 10 (`MAX_RECENT_FILES`), displayed 3 rows collapsed with a `"Show all (N)"` / `"Show less"` toggle, interactive vertical scrollbar, and boundary-aware wheel scroll chaining inside a clipped-safe scrollable viewport.

### Changed
- **Flat Dense Filter List UI (`8fc3f29`)**: Consolidated Filter Dock header chrome to `56px` (`28px` Tab Bar + `28px` unified Search/Add toolbar with `11px` non-clipping `TextInput`) in both Left and Bottom Dock modes, transitioned filter cards to `24px` full-bleed flat hairline rows synced with DnD hit-testing, and revealed inline `✎`/`✕` controls on row hover.

### Fixed
- **P0–P2 Reliability, Correctness & Packaging (`cfa0538`, `19fa410`, `021400f`)**:
  - **P0**: Startup env race, ADB timeout hang, filter style inheritance, and modal/input edge cases.
  - **P1**: Timestamp year-rollover ordering, matcher limits, streaming analytics reconciliation, persistence locking, search sync, and rendering defects.
  - **P2**: Core ring-buffer/parser edge cases, WCAG AA theme contrast, cross-platform atomic I/O, UI polish, and AppImage/Debian packaging scripts.

---

## [0.2.5] - 2026-11-19

### Added
- **Extended Filter Color Palette & Custom `#RRGGBB` Hex Inputs**: Expanded the New/Edit Filter Rule modal to a 24+24 Light/Dark WCAG AA-balanced background and text swatch grid (adding 11 dark-surface colors to `COLOR_MAP` and 13 light/dark-optimized colors to `TEXT_COLOR_MAP`), added dynamic BG checkmark contrast, adaptive FG swatch backing plates, hover tooltips (`Name (#RRGGBB)`), and inline custom `#RRGGBB` hex inputs with live preview, `Tab`/`Shift+Tab` focus cycling, and validation.
- **Filter Pattern History & Autocomplete Suggestions**: The New/Edit Filter Rule modal now remembers saved patterns (MRU, deduplicated by pattern+Regex+Case, capped at 200, persisted atomically to `~/.config/loganalysis/pattern_history.json`) and shows a dropdown of up to 8 matches (prefix before substring) while typing. Selecting restores the Regex/Case toggles (colors are not stored). Keyboard: Up/Down, Enter/Tab select, Esc closes only the dropdown, Shift+Delete or the row ✕ removes an entry. New Command Palette command `filter:clear_pattern_history`.
- **Filter List UX Redesign & Line Detail Inspector**: Redesigned the filter rules list with double-click editing, toggle checkboxes, full-span color strips, and drag-and-drop rule reordering; added the Line Detail inspector panel and Windows application icon embedding.
- **Root `LICENSE` & `cliff.toml`**: Added standard MIT License file (`Copyright (c) 2026 Drew Yu`) and `git-cliff` release configuration.
- **Extracted Production Helpers & Coverage**: Extracted reusable workspace and GUI helpers (`apply_facet_filter_to_tab`, `clamp_filter_dock_width`, `clamp_filter_dock_height`, `default_filter_dock_size`, `compute_highlight_ranges`, `LOG_ROW_HEIGHT_MULTIPLIER`, `log_row_height_px`, `format_byte_size`, `format_source_memory_display`, `QUICK_FILTER_PRESETS`, `push_recent_path`, `load_recent_files_from_path`, `save_recent_files_to_path`, `build_desktop_entry_content`, `write_if_changed`) along with comprehensive `contrast.rs` and `searcher.rs` unit test suites.

### Changed
- **CI & Documentation Alignment**: Upgraded GitHub Actions to Node.js 24 versions, configured YAML `env` for `RUSTDOCFLAGS`, and synchronized `README.md`, `PROJECT.md`, `CHANGELOG.md`, `docs/INVARIANTS.md`, `deny.toml`, and `scripts/status_dashboard.sh` with verified codebase behavior.
- **Deduplication & Build/Startup Polish**: Unified viewport builders, unstructured line wrappers, heatmap tick coalescing (`build_heatmap_ticks`), scrollbar ratio dragging (`scroll_handle_to_mouse_y`), split-view timestamp correlation (`sync_pane_to_timestamp`), filter dock search boxes (`render_filter_rule_search_box`), atomic file writes (`write_file_atomically`), Linux `PR_SET_PDEATHSIG` configuration (`configure_linux_pdeathsig`), multi-arch `libxkbcommon-x11` discovery in `build.rs`, and conditional non-blocking desktop integration in `ensure_desktop_integration`.
- **Test Quality Strengthening**: Replaced local simulation tests with calls to real production symbols, migrated temporary file tests to `tempfile`, and replaced `std::thread::sleep` synchronization in tests with deterministic signaling/yield loops.

### Fixed
- **Windows ADB Console Popup & Full-Line Horizontal Scroll**: Hidden the console window (`CREATE_NO_WINDOW`) when spawning `adb` subprocesses on Windows and fixed horizontal scrolling in Full Line view mode.
- **Async Source Races, ADB Timeout/Pause, & Timestamp Rollover (`fix-all-bugs`)**: Remediated async source generation races, ADB timeout/pause bugs, year-end timestamp rollover ordering, and UI/filter defects.
- **Facet Dirty Flag Parity**: Fixed `add_facet_filter` / `apply_facet_filter_to_tab` so toggling or switching an existing facet rule always marks filter tabs as modified.
- **Dead Code & Lint Cleanup**: Removed obsolete stubs (`render_titlebar`, `render_toolbar`, `update_analytics_data`, `build_*_dialog`), stale `#[allow(...)]` attributes, and stale doc comments.

---

## [0.2.4] - 2026-11-14

### Added
- **Extensible Log Format Parser SPI (`INF-01`)**: Added zero-copy `LogFormatParser` (`Send + Sync`), `ThreadtimeColumnParser`, `BriefColumnParser`, `DEFAULT_COLUMN_PARSERS`, `parse_column_line_with_parsers`, and `parse_column_line_auto` in `loganalysis-core`, wired into GUI structured column rendering and forensic facet extraction.
- **Pre-Compiled Streaming Filters (`MAJ-06`)**: Added `CompiledStreamFilters` and `append_streaming_batch_with_matcher` in `filter::engine`, cached in `LogAnalysisWorkspace` to avoid per-batch regex and Aho-Corasick recompilation.
- **Cross-Platform Subprocess & Atomic Persistence (`MAJ-03`, `MAJ-04`)**: Added `atomic_replace_file` (Win32 `MoveFileExW` on Windows) and cross-platform `run_command_with_timeout` in `adb::device` using bounded `crossbeam_channel` readers.

### Changed
- **Streaming CoW Buffer & GUI Modularization (`MAJ-07`, `MAJ-11`, `MAJ-02`)**: Refactored `StreamLogBuffer` to `1024`-line Copy-on-Write (`Arc<Vec<Arc<str>>>`) pages with `SharedStreamBuffer`, wired headless controllers (`AdbController`, `BookmarkController`, `SearchController`, `SplitViewController`), and split `loganalysis-gui` into `[lib]` and thin `[[bin]]` targets.
- **Buffered Logging & OS User Dir Precedence (`MIN-03`)**: Switched `loganalysis-gui` logging to cache `BufWriter<File>` (`LogWriterState`), prefer the OS user log directory exclusively (`cwd` fallback only when env lookup returns `None`), flush immediately on `ERROR`/`CRITICAL`/`CRITICAL_PANIC`/`FATAL` and clean exit, flush buffered logs ahead of crash reports, and isolate tests from repo checkout files.
- **Supply Chain & CI Hardening (`MAJ-01`, `MAJ-12`, `INF-06`)**: Enforced `cargo clippy -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc`, `cargo audit`, and `cargo deny check` in CI; pinned `appimagetool` to tag `1.9.1` with SHA256 verification; pinned `crates.io-index` allowlist in `deny.toml`.

### Fixed
- **Streaming Filter Reconciliation & Selection Sync (`CRIT-01`, `CRIT-02`)**: Tracked cumulative ring-buffer trims via `reconcile_snapshot_filter_result` and decoupled `SelectionModel::shift_on_trim(dropped_visible_rows, raw_trimmed_count)`.
- **Excluded-Line Trim Counter Parity (`[INV-09]`)**: Tracked `excluded_filter_matches` across parallel `execute_filtering` and streaming append, ensuring excluded filter counters and line indices shift accurately during trims even when `visible_indices` is empty.
- **Non-Blocking Child Process Reaping**: Released `self.child` mutex before calling `reap_child_nonblocking` in `LogcatStreamHandle::stop` with a `try_wait()` fast path and detached reaper thread fallback.
- **Gregorian Leap-Year & Mmap Safety (`MAJ-10`, `MAJ-05`, `INF-03`)**: Fixed ISO-8601 leap-year and Unix epoch day math (`div_euclid`), added heap fallback (`open_heap`) and truncation detection in `FileLogBuffer`, rewound existing `File` handles on mmap fallback, unified `Regex Error` feedback (`MAJ-08`) with modal filter validation (`MAJ-09`), and replaced X11/Win32 dialog/menu unwrap edge cases (`MIN-04`..`MIN-10`).

---

## [0.2.3] - 2026-11-08

### Added
- **Unified 38px Header Bar**: Merged the CSD titlebar (34px) and toolbar (44px) into a single compact header with branding, smart ADB combo button, active document pill, view toggles, find trigger, overflow menu, and integrated window controls.
- **Zen / Focus Mode (`F11` / `Ctrl+Shift+Z`)**: Hides the activity bar, filter dock, timeline ribbon, and status bar for distraction-free log reading.
- **Contextual Selection Mini-Bar**: Floating Copy / Filter Selection / Clear actions with dynamic collision offset relative to the Find widget and Forensic Facets bar.
- **Overflow Menu (`⋯`)**: Low-frequency actions (load/save filter profiles, clear logs, dock layout, H-scroll, theme switch) relocated into a popover.
- **Collapsible Timeline (`Ctrl+Shift+T`)**: Timeline sparkline can be collapsed to reclaim vertical viewport space.
- **Resizable Filter Rules Dock**: Drag splitter with `col-resize`/`row-resize` cursors, clamped to 180–800px width / 100–700px height, and double-click reset to defaults (310px / 220px).
- **Stack Trace Timestamp Probing**: `probe_parent_timestamp` scans up to 10 lines backward so dual-pane lockstep correlation works on multi-line stack trace rows.
- **Windows Log Paths**: `%LOCALAPPDATA%` / `%APPDATA%` fallbacks in log path resolution.

### Changed
- **Background Streaming Analytics**: `HeatmapData` and `EpsTimelineData` computation moved off the GPUI main thread, with an `analytics_cancel_gen` monotonic guard against out-of-order batch results.
- **Workspace Modularization**: Split the ~3,200-line `workspace.rs` into focused `src/workspace/` and `src/controllers/` modules.
- **Decluttered Toolbar**: Inline shortcut badges removed from action buttons; shortcuts are surfaced via tooltips and the Command Palette.
- **CI**: macOS runners migrated from `macos-13` to `macos-15`; fixed release workflow input tag fallback.

### Fixed
- **ADB Stream Shutdown Deadlock (CRIT-01)**: Replaced blocking channel sends with a `send_timeout(20ms)` loop that checks the stop flag, and removed synchronous UI-thread joins in `LogcatStreamHandle::drop`.
- **TextInput UTF-8 Boundary Panics (CRIT-02)**: All slice and cursor operations clamp to char boundaries, fixing crashes when editing Korean, Japanese, Chinese, and emoji input.
- **Year-End Rollover Ordering (CRIT-04)**: Backward timestamp jumps across Dec 31 → Jan 01 are normalized with a 1-year offset in `MergedLogBuffer` and the EPS timeline.
- **Merged Buffer Source Overflow**: `MergedLogBuffer` now rejects more than 255 sources, preventing `u8` source index overflow.

### Security
- **Regex ReDoS Mitigation (CRIT-03)**: Linear DFA regexes are preferred. The `fancy_regex` fallback rejects nested unbounded quantifiers at compile time and enforces a runtime `backtrack_limit(250)`.

---

## [0.2.2] - 2026-11-07

### Added
- **Workstation Navigation Activity Bar (Phase 3)**: Left-docked quick navigation bar with dedicated modes for Explorer, Filters, Bookmarks, Forensic Facets, and Telemetry.
- **Forensic Facets Bar (Phase 3)**: Interactive horizontal tag & process frequency distribution bar with instant single-click include/exclude filter creation and toggle deduplication.
- **Live Buffer Telemetry Ribbon (Phase 3)**: Status telemetry displaying active memory footprint, total parsed lines, visible filtered rows, and throughput counters.
- **Welcome Onboarding Grid (Phase 2)**: 3-pillar quick ingestion hero grid (Open File, Stream ADB Logcat, Merge Chronological Logs).
- **Recent Files Shelf (Phase 2)**: Quick-launch shelf tracking up to 5 recently opened files with canonical path deduplication and LRU ordering.
- **Contextual Breadcrumbs Bar (Phase 2)**: Monospace path breadcrumbs showing active file origin, ingestion mode, and row status.
- **Micro-Hover Tooltip System (Phase 1)**: Instant zero-delay tooltips with keyboard shortcut badges for all action buttons.
- **Exception Stack Trace Indentation (Phase 1)**: Visual hierarchy and left border indentation for multiline exception traces and causal chains.

### Changed
- **Dual-Pane Split Scrolling & Dragging**: Replaced discontinuous 0.98 ratio jump with smooth continuous top-index mapping, implemented full mouse drag lifecycle for Pane B scrollbar, and added strict center alignment to timestamp lockstep synchronization.
- **Active Split Pane Focus & Navigation**: Added active pane state tracking with visual header indicators and Up/Down arrow key routing to the currently focused pane.

### Fixed
- **Sub-Pixel Border Alignment**: Standardized 1px borders and container dividers to eliminate 2px doubling artifacts across nested panels.

---

## [0.2.1] - 2026-11-06

### Added
- **Exact Stream Trim Counter Decrement (`[INV-09]`)**: Track `visible_filter_matches` in `FilterResult` to decrement `filter_counts` and `rule_counts` when rolling buffer lines are trimmed, achieving 100% pass across all 15 system invariants.
- **Structured Controller State Architecture**: Modularized window controller state into domain-specific structs (`SplitViewState`, `AdbStreamState`, `SearchState`, `BookmarkDrawerState`) in `crates/loganalysis-gui/src/types.rs`.
- **English Documentation**: Fully translated all architectural specifications, system invariants (`docs/INVARIANTS.md`), and QA verification reports to technical English.

### Changed
- **Zero-Allocation Viewport Rendering**: Refactored `render_highlighted_text` to accept `SharedString` and directly return `into_any_element()` when unhighlighted, eliminating ~3,600 heap allocations per second during smooth scrolling.
- **Scrollbar Heatmap Quad Coalescing**: Culled `LineSeverity::Normal` buckets and coalesced contiguous severity buckets in `render_log_list`, reducing GPU heatmap quad allocations per render tick.
- **EPS Timeline Profiling Throttling**: Guarded `EpsTimelineData::compute` behind `is_timeline_visible` during live ADB streaming (`workspace/adb.rs`) and `toggle_eps_timeline`, whereas `reapply_filters` (`workspace/mod.rs`) computes timeline bins eagerly.
- **Column Parser Pointer Slicing**: Replaced fragile substring matching with subslice pointer arithmetic in `parse_logcat_column_line`, strictly enforcing standard logcat severities (`V`, `D`, `I`, `W`, `E`, `F`).

### Security
- **ADB Process Lifecycle Isolation (`[INV-12]`)**: Hardened ADB subprocess spawning with Linux `PR_SET_PDEATHSIG` and added post-fork parent PID verification (`getppid() == parent_pid`) in both device scanner and logcat streamer to eliminate daemon reparenting races.
- **Desktop Entry Sanitization**: Sanitized executable and working directory paths in `ensure_desktop_integration` to prevent quote and control character injection in `~/.local/share/applications/loganalysis.desktop`.

---

## [0.2.0] - 2026-11-06

### Added
- **Dual-Pane Split View (`Ctrl+\`)**: Side-by-side or stacked split view with timestamp lockstep synchronization (`[INV-11]`) for cross-log causal comparison.
- **Chronological Multi-File Merge View (`Ctrl+Shift+M`)**: Interleaves multiple asynchronous log files into a unified timeline using stable chronological sorting (`entries.sort_by_key(...)`).
- **Structured Column Grid View (`Ctrl+G`)**: High-performance grid mode parsing logcat timestamps, PID/TID, tags, and severity levels into dedicated fixed-width columns.
- **Interactive Command Palette (`Ctrl+P` / `Ctrl+Shift+P`)**: Fuzzy-searchable catalog of all application actions, filter presets, and viewing modes.
- **Interactive Bookmarks & Notes (`F2`, `Ctrl+B`)**: Slide-over bookmark drawer with inline annotations (`Alt+Enter`), `F2` / `Ctrl+F2` toggle, and `Shift+F2` / `Alt+F2` previous/next cyclic navigation.
- **Interactive Offline HTML Incident Reports**: Export self-contained HTML reports with embedded CSS styling, filter tags, and bookmarks.
- **Real-Time Throughput Sparkline & EPS Timeline**: Live events-per-second visual histogram with statistical 3σ anomaly spike detection.
- **Delta-Time Inspector (Δt)**: Real-time visual latency badges measuring microsecond intervals between consecutive log lines.
- **Built-In Quick Filter Presets**: Modal quick-import presets (`ERROR`, `WARN`, `INFO`, `DEBUG`, `TRACE`, `FATAL`, `SUCCESS`, `ActivityTaskManager`, `System`) defined in `modals/filter_edit_modal.rs`.
- **GPU Scrollbar Error Heatmap**: Overview rail displaying distribution of errors and warnings across the entire log buffer.

### Changed
- **Professional UI Design System**: Overhauled theme with 4-tier elevation surfaces, sub-pixel borders, and deterministic tag color hashing.
- **Floating Find Widget**: Replaced embedded search bar with non-intrusive floating find panel to avoid layout shifts.

---

## [0.1.1] - 2026-11-05

### Added
- **Interactive Window Resize Borders**: 8-direction resize handles for Wayland Client-Side Decorations (CSD).
- **CLI Flags**: Added `--version` / `-V` / `-v` support with status bar and onboarding view version badges.
- **Auto-Detection for Wayland CSD**: Automatically detects window manager capabilities and adapts decorations.
- **Custom X11 Window Handle**: Non-blocking asynchronous window attachment resolving native file dialog lockups.

### Fixed
- **Filter Rule Search**: Fixed in-tab search input focus stealing and filter list selection reset.
- **CJK Display Width Calculation**: Corrected character count measurement for Chinese, Japanese, and Korean glyphs.

---

## [0.1.0] - 2026-11-04

### Added
- **Pure Rust + GPUI Desktop Engine**: Native 120 FPS+ GPU-accelerated rendering pipeline replacing legacy PyQt5 architecture.
- **Zero-Copy Memory-Mapped Buffer (`memmap2`)**: Instant sub-100ms loading of multi-gigabyte log files.
- **Parallel SIMD Filtering (`rayon`)**: Multi-core regex and literal matching with independent foreground/background color inheritance.
- **Android ADB Streaming**: Real-time `adb logcat` ingestion with 200,000-line rolling buffer and hysteresis trimming.
- **Multi-Tab Filter Management**: 100% backward-compatible loading of legacy 3-tier JSON filter formats.
- **WCAG 2.1 Contrast Ratio Verification**: Built-in luminance calculator warning against unreadable color rules.
