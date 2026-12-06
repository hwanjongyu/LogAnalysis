use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::workspace::persistence::{
    global_update_settings_save_registry, read_to_string_bounded, write_file_atomically,
    PathSaveRegistry,
};
use crate::workspace::recent_files::config_file_path;

/// Current on-disk schema version for `update_settings.json`.
pub const UPDATE_SETTINGS_VERSION: u32 = 1;
/// Throttle interval between automatic startup update checks (24 hours).
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 86_400;
/// Maximum allowed file size when reading `update_settings.json` (64 KiB).
pub const MAX_UPDATE_SETTINGS_BYTES: usize = 64 * 1024;
/// Maximum allowed HTTP response body size from GitHub Releases API (256 KiB).
pub const MAX_GITHUB_RESPONSE_BYTES: usize = 256 * 1024;
/// Maximum number of Unicode scalar characters retained in release notes preview.
pub const MAX_RELEASE_NOTES_CHARS: usize = 4_000;
/// Timeout for silent background startup update checks.
pub const STARTUP_CHECK_TIMEOUT_SECS: u64 = 5;
/// Timeout for user-initiated manual update checks.
pub const MANUAL_CHECK_TIMEOUT_SECS: u64 = 8;
/// Maximum byte length allowed for a validated release URL.
pub const MAX_RELEASE_URL_BYTES: usize = 512;

/// Primary GitHub REST API endpoint for the latest published release.
pub const GITHUB_API_LATEST_URL: &str =
    "https://api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest";
/// Secondary web endpoint used for single-hop redirect fallback on rate limits (`403`/`429`).
pub const GITHUB_WEB_LATEST_URL: &str = "https://github.com/hwanjongyu/LogAnalysis/releases/latest";
/// Strict URL prefix allowlist for release pages opened in the OS browser.
pub const ALLOWED_RELEASE_URL_PREFIX: &str = "https://github.com/hwanjongyu/LogAnalysis/releases";

fn default_schema_version() -> u32 {
    UPDATE_SETTINGS_VERSION
}

fn default_true() -> bool {
    true
}

/// Core semantic version `(major, minor, patch)` parsed strictly for stable releases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVerCore(pub u64, pub u64, pub u64);

/// Release downloadable asset metadata (Stage 2 seam; unused by Stage 1 UI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

/// Sanitized GitHub release metadata cached on disk and displayed in the Update Modal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub body: Option<String>,
    pub published_at: Option<String>,
    /// Stage 2 seam: release assets parsed from GitHub `assets[]` (unused by Stage 1 UI).
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

/// Persisted user preferences and ETag cache stored in `update_settings.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    #[serde(default = "default_schema_version")]
    pub version: u32,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    pub last_checked_epoch_secs: Option<u64>,
    pub etag: Option<String>,
    pub cached_latest_release: Option<ReleaseInfo>,
    pub skipped_version: Option<String>,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            version: UPDATE_SETTINGS_VERSION,
            auto_check_updates: true,
            last_checked_epoch_secs: None,
            etag: None,
            cached_latest_release: None,
            skipped_version: None,
        }
    }
}

impl UpdateSettings {
    /// Returns `true` if `tag` matches `skipped_version`, normalizing an optional leading `v`/`V`.
    pub fn is_version_skipped(&self, tag: &str) -> bool {
        self.skipped_version
            .as_deref()
            .is_some_and(|skipped| tags_match(skipped, tag))
    }
}

/// UI state machine for the Stage 1 GitHub Release Update Checker.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum UpdateCheckState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_version: String,
        release: Option<ReleaseInfo>,
    },
    UpdateAvailable(ReleaseInfo),
    Error(String),
}

/// Sanitized error domain for update validation, network checks, and browser launches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    ResponseTooLarge,
    InvalidUrl(String),
    InvalidVersion(String),
    DraftOrPrerelease,
    InvalidJson(String),
    HttpStatus(u16),
    Network(String),
    MissingRedirectLocation,
    TlsUnavailable,
    BrowserLaunch(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::ResponseTooLarge => {
                write!(f, "GitHub release response exceeded size limit.")
            }
            UpdateError::InvalidUrl(reason) => {
                write!(f, "Release URL failed security allowlist: {reason}")
            }
            UpdateError::InvalidVersion(tag) => {
                write!(
                    f,
                    "Release version tag is not a stable SemVer release: {tag}"
                )
            }
            UpdateError::DraftOrPrerelease => {
                write!(f, "Latest GitHub release is a draft or prerelease.")
            }
            UpdateError::InvalidJson(reason) => {
                write!(f, "Invalid GitHub release payload: {reason}")
            }
            UpdateError::HttpStatus(code) => {
                write!(f, "GitHub returned unexpected HTTP status {code}.")
            }
            UpdateError::Network(reason) => {
                write!(f, "Unable to reach GitHub Releases: {reason}")
            }
            UpdateError::MissingRedirectLocation => {
                write!(
                    f,
                    "GitHub fallback response did not include a redirect location."
                )
            }
            UpdateError::TlsUnavailable => {
                write!(f, "No system TLS root certificates are available.")
            }
            UpdateError::BrowserLaunch(reason) => {
                write!(f, "Could not launch web browser: {reason}")
            }
        }
    }
}

impl std::error::Error for UpdateError {}

#[derive(Debug, Deserialize)]
struct GithubLatestReleasePayload {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

fn normalize_raw_tag(tag: &str) -> &str {
    let trimmed = tag.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

/// Returns `true` when two release tags refer to the same release version.
/// Stable SemVer tags compare by `(major, minor, patch)` (ignoring leading `v`/`V` and `+build`),
/// falling back to trimmed leading-`v`/`V`-stripped exact comparison for non-SemVer strings.
pub fn tags_match(a: &str, b: &str) -> bool {
    if let (Some(sa), Some(sb)) = (parse_semver_core(a), parse_semver_core(b)) {
        return sa == sb;
    }
    let norm_a = normalize_raw_tag(a);
    let norm_b = normalize_raw_tag(b);
    !norm_a.is_empty() && norm_a == norm_b
}

/// Returns `true` when `dismissed_tag` matches `candidate_tag` under [`tags_match`] semantics.
pub fn is_update_toast_dismissed(dismissed_tag: Option<&str>, candidate_tag: &str) -> bool {
    dismissed_tag.is_some_and(|dismissed| tags_match(dismissed, candidate_tag))
}

/// Pure visibility decision across all three Option A update notification surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateNotificationVisibility {
    /// Whether the floating bottom-right update toast (`update-toast-card`) should be visible.
    pub show_toast: bool,
    /// Whether the compact top-toolbar update badge (`btn-toolbar-update`) should be visible.
    pub show_toolbar_badge: bool,
    /// Whether the status bar update pill (`btn-status-update-available`) should be visible.
    pub show_status_pill: bool,
}

/// Evaluates whether the floating bottom-right update toast should be rendered.
#[allow(clippy::too_many_arguments)]
pub fn should_show_update_toast(
    state: &UpdateCheckState,
    settings: &UpdateSettings,
    dismissed_toast_tag: Option<&str>,
    is_zen_mode: bool,
    has_blocking_modal_open: bool,
    is_bookmark_drawer_open: bool,
) -> bool {
    if is_zen_mode || has_blocking_modal_open || is_bookmark_drawer_open {
        return false;
    }
    match state {
        UpdateCheckState::UpdateAvailable(info) => {
            !settings.is_version_skipped(&info.tag_name)
                && !is_update_toast_dismissed(dismissed_toast_tag, &info.tag_name)
        }
        _ => false,
    }
}

/// Evaluates whether the compact top-toolbar update badge (`btn-toolbar-update`) should be rendered.
pub fn should_show_toolbar_update_badge(
    state: &UpdateCheckState,
    settings: &UpdateSettings,
    is_zen_mode: bool,
) -> bool {
    if is_zen_mode {
        return false;
    }
    match state {
        UpdateCheckState::UpdateAvailable(info) => !settings.is_version_skipped(&info.tag_name),
        _ => false,
    }
}

/// Evaluates whether the status bar update pill (`btn-status-update-available`) should be rendered.
/// Note: The status bar itself is unmounted when `is_zen_mode` is `true` in `lib.rs`.
pub fn should_show_status_update_pill(state: &UpdateCheckState, settings: &UpdateSettings) -> bool {
    match state {
        UpdateCheckState::UpdateAvailable(info) => !settings.is_version_skipped(&info.tag_name),
        _ => false,
    }
}

/// Resolves combined visibility across all three Option A update notification surfaces.
#[allow(clippy::too_many_arguments)]
pub fn resolve_update_notification_visibility(
    state: &UpdateCheckState,
    settings: &UpdateSettings,
    dismissed_toast_tag: Option<&str>,
    is_zen_mode: bool,
    has_blocking_modal_open: bool,
    is_bookmark_drawer_open: bool,
) -> UpdateNotificationVisibility {
    UpdateNotificationVisibility {
        show_toast: should_show_update_toast(
            state,
            settings,
            dismissed_toast_tag,
            is_zen_mode,
            has_blocking_modal_open,
            is_bookmark_drawer_open,
        ),
        show_toolbar_badge: should_show_toolbar_update_badge(state, settings, is_zen_mode),
        show_status_pill: !is_zen_mode && should_show_status_update_pill(state, settings),
    }
}

/// Reconciles `dismissed_tag` across every `UpdateCheckState` transition.
pub fn reconcile_dismissed_toast_tag(
    dismissed_tag: &mut Option<String>,
    new_state: &UpdateCheckState,
    is_update_modal_open: bool,
) {
    match new_state {
        UpdateCheckState::UpdateAvailable(info) => {
            if is_update_modal_open {
                *dismissed_tag = Some(info.tag_name.clone());
            } else if dismissed_tag
                .as_deref()
                .is_some_and(|dismissed| !tags_match(dismissed, &info.tag_name))
            {
                *dismissed_tag = None;
            }
        }
        UpdateCheckState::Checking => {}
        UpdateCheckState::Idle | UpdateCheckState::UpToDate { .. } | UpdateCheckState::Error(_) => {
            *dismissed_tag = None;
        }
    }
}

/// Formats a tag cleanly with a single lowercase `v` prefix for display.
pub fn format_display_tag(tag: &str) -> String {
    if let Some(SemVerCore(maj, min, pat)) = parse_semver_core(tag) {
        format!("v{maj}.{min}.{pat}")
    } else {
        format!("v{}", normalize_raw_tag(tag))
    }
}

/// Formats an ISO-8601 `published_at` timestamp as `YYYY-MM-DD` when present.
pub fn format_published_date(published_at: Option<&str>) -> Option<String> {
    let raw = published_at?.trim();
    let date_prefix = raw.get(..10)?;
    let bytes = date_prefix.as_bytes();
    if bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        Some(date_prefix.to_string())
    } else {
        None
    }
}

/// Parses a strict stable `SemVerCore` (`[v|V]MAJOR.MINOR.PATCH[+build]`).
/// Rejects pre-release suffixes (`-rc.1`), whitespace, non-ASCII digits, and non-3-part tags.
pub fn parse_semver_core(tag: &str) -> Option<SemVerCore> {
    if tag.is_empty() || tag.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }

    let without_prefix = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);

    if without_prefix.is_empty() || without_prefix.contains('-') {
        return None;
    }

    let core = match without_prefix.split_once('+') {
        Some((c, build)) => {
            if build.is_empty() || !build.is_ascii() {
                return None;
            }
            c
        }
        None => without_prefix,
    };

    let mut parts = core.split('.');
    let major_s = parts.next()?;
    let minor_s = parts.next()?;
    let patch_s = parts.next()?;
    if parts.next().is_some() {
        return None;
    }

    let parse_component = |s: &str| -> Option<u64> {
        if s.is_empty()
            || !s.bytes().all(|b| b.is_ascii_digit())
            || (s.len() > 1 && s.starts_with('0'))
        {
            return None;
        }
        s.parse::<u64>().ok()
    };

    Some(SemVerCore(
        parse_component(major_s)?,
        parse_component(minor_s)?,
        parse_component(patch_s)?,
    ))
}

/// Returns `true` when `candidate_tag` and `current_version` are valid stable SemVer tags
/// and `candidate_tag` is strictly greater than `current_version`.
pub fn is_newer_version(candidate_tag: &str, current_version: &str) -> bool {
    match (
        parse_semver_core(candidate_tag),
        parse_semver_core(current_version),
    ) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// Strictly validates that `raw` is an `https://github.com/hwanjongyu/LogAnalysis/releases...`
/// URL with no whitespace, control chars, backslashes, userinfo, port, query/fragment, percent-encoding,
/// non-ASCII path bytes, or path traversal.
pub fn validate_release_url(raw: &str) -> Result<String, UpdateError> {
    if raw.is_empty() || raw.len() > MAX_RELEASE_URL_BYTES {
        return Err(UpdateError::InvalidUrl(
            "URL is empty or exceeds maximum length".to_string(),
        ));
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(UpdateError::InvalidUrl(
            "URL contains whitespace or control characters".to_string(),
        ));
    }
    if raw.contains(['%', '?', '#', '\\']) {
        return Err(UpdateError::InvalidUrl(
            "URL contains disallowed characters (%, ?, #, or \\)".to_string(),
        ));
    }

    let Some(after_scheme) = raw.strip_prefix("https://") else {
        return Err(UpdateError::InvalidUrl(
            "URL must use https:// scheme".to_string(),
        ));
    };

    let split_idx = after_scheme.find('/').unwrap_or(after_scheme.len());
    let authority = &after_scheme[..split_idx];
    let path = &after_scheme[split_idx..];

    if authority != "github.com" {
        return Err(UpdateError::InvalidUrl(
            "URL authority must be github.com".to_string(),
        ));
    }

    if !path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'/' | b'-'))
    {
        return Err(UpdateError::InvalidUrl(
            "URL path contains disallowed non-allowlisted characters".to_string(),
        ));
    }

    if path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return Err(UpdateError::InvalidUrl(
            "URL path contains relative traversal segments".to_string(),
        ));
    }

    const RELEASES_PREFIX: &str = "/hwanjongyu/LogAnalysis/releases";
    let valid_route = if path == RELEASES_PREFIX {
        true
    } else if let Some(tag) = path.strip_prefix("/hwanjongyu/LogAnalysis/releases/tag/") {
        !tag.is_empty() && !tag.contains('/') && parse_semver_core(tag).is_some()
    } else if let Some(rest) = path.strip_prefix("/hwanjongyu/LogAnalysis/releases/download/") {
        if let Some((tag, safe_filename)) = rest.split_once('/') {
            !tag.is_empty()
                && parse_semver_core(tag).is_some()
                && !safe_filename.is_empty()
                && !safe_filename.contains('/')
                && safe_filename != "."
                && safe_filename != ".."
        } else {
            false
        }
    } else {
        false
    };

    if !valid_route {
        return Err(UpdateError::InvalidUrl(
            "URL path is outside permitted LogAnalysis release routes".to_string(),
        ));
    }

    Ok(raw.to_string())
}

/// Strictly validates an HTTP redirect `Location` returned by the GitHub REST API,
/// pinning the target host to `api.github.com` over `https://` (or root-relative `/...`)
/// and rejecting protocol-relative URLs, userinfo, custom ports, fragments, backslashes,
/// whitespace/control/non-ASCII chars, and dot/encoded-dot traversal segments.
pub fn validate_github_api_redirect_url(raw: &str) -> Result<String, UpdateError> {
    if raw.is_empty() || raw.len() > MAX_RELEASE_URL_BYTES {
        return Err(UpdateError::InvalidUrl(
            "Redirect URL is empty or exceeds maximum length".to_string(),
        ));
    }
    if !raw.is_ascii()
        || raw
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(UpdateError::InvalidUrl(
            "Redirect URL contains non-ASCII, whitespace, or control characters".to_string(),
        ));
    }
    if raw.contains(['#', '\\']) {
        return Err(UpdateError::InvalidUrl(
            "Redirect URL contains disallowed fragment or backslash characters".to_string(),
        ));
    }

    let (path_and_query, resolved) = if raw.starts_with("//") {
        return Err(UpdateError::InvalidUrl(
            "Protocol-relative redirect URLs are not permitted".to_string(),
        ));
    } else if raw.starts_with('/') {
        (raw, format!("https://api.github.com{raw}"))
    } else if raw
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        let after_scheme = &raw[8..];
        let split_idx = after_scheme.find(['/', '?']).unwrap_or(after_scheme.len());
        let authority = &after_scheme[..split_idx];
        let rest = &after_scheme[split_idx..];

        if !authority.eq_ignore_ascii_case("api.github.com") {
            return Err(UpdateError::InvalidUrl(
                "Redirect URL authority must be api.github.com without userinfo or port"
                    .to_string(),
            ));
        }
        if !rest.starts_with('/') {
            return Err(UpdateError::InvalidUrl(
                "Redirect URL must include a non-empty '/' path".to_string(),
            ));
        }

        (rest, format!("https://api.github.com{rest}"))
    } else {
        return Err(UpdateError::InvalidUrl(
            "Redirect URL must use https://api.github.com/ or root-relative / path".to_string(),
        ));
    };

    if resolved.len() > MAX_RELEASE_URL_BYTES {
        return Err(UpdateError::InvalidUrl(
            "Resolved redirect URL exceeds maximum length".to_string(),
        ));
    }

    let (path, _query) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));
    if path.split('/').any(|segment| {
        let decoded = segment.replace("%2e", ".").replace("%2E", ".");
        decoded == "." || decoded == ".."
    }) {
        return Err(UpdateError::InvalidUrl(
            "Redirect URL path contains relative traversal segments".to_string(),
        ));
    }

    Ok(resolved)
}

/// Sanitizes GitHub release notes into bounded plain text safe for GPUI rendering.
pub fn sanitize_release_notes(raw: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut final_buf = String::with_capacity(normalized.len().min(MAX_RELEASE_NOTES_CHARS * 4));
    let mut nl_run = 0usize;
    let flush_newlines = |count: usize, out: &mut String| {
        if count == 0 {
            return;
        }
        let emit = if count > 3 { 2 } else { count };
        for _ in 0..emit {
            out.push('\n');
        }
    };

    for ch in normalized.chars() {
        if ch == '\n' {
            nl_run += 1;
            continue;
        }
        if matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') {
            continue;
        }
        if ch.is_control() && ch != '\t' {
            continue;
        }
        flush_newlines(nl_run, &mut final_buf);
        nl_run = 0;
        if ch == '\t' {
            final_buf.push_str("  ");
        } else {
            final_buf.push(ch);
        }
    }
    flush_newlines(nl_run, &mut final_buf);

    let trimmed = final_buf.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut char_indices = trimmed.char_indices();
    if let Some((byte_idx, _)) = char_indices.nth(MAX_RELEASE_NOTES_CHARS) {
        let truncated = trimmed[..byte_idx].trim_end();
        Some(format!(
            "{truncated}\n… (view full release notes on GitHub)"
        ))
    } else {
        Some(trimmed.to_string())
    }
}

/// Returns `true` when automatic startup checking is enabled and 24h have elapsed.
pub fn should_run_auto_check(settings: &UpdateSettings, now_epoch_secs: u64) -> bool {
    if !settings.auto_check_updates {
        return false;
    }
    match settings.last_checked_epoch_secs {
        None => true,
        Some(last) => now_epoch_secs.saturating_sub(last) >= UPDATE_CHECK_INTERVAL_SECS,
    }
}

/// Emits `If-None-Match` only when both a non-empty ETag and valid cached release exist.
pub fn build_conditional_etag(settings: &UpdateSettings) -> Option<&str> {
    let etag = settings.etag.as_deref().filter(|s| !s.trim().is_empty())?;
    let cached = settings.cached_latest_release.as_ref()?;
    if validate_release_url(&cached.html_url).is_err()
        || parse_semver_core(&cached.tag_name).is_none()
    {
        return None;
    }
    Some(etag)
}

/// Resolves an HTTP `304 Not Modified` response using cached release metadata.
pub fn resolve_check_outcome_from_304(
    settings: &mut UpdateSettings,
    current_version: &str,
    now_epoch_secs: u64,
) -> Result<UpdateCheckState, UpdateError> {
    let Some(cached) = settings.cached_latest_release.clone() else {
        return Err(UpdateError::InvalidJson(
            "304 Not Modified received without cached release metadata".to_string(),
        ));
    };
    if validate_release_url(&cached.html_url).is_err()
        || parse_semver_core(&cached.tag_name).is_none()
    {
        settings.cached_latest_release = None;
        settings.etag = None;
        return Err(UpdateError::InvalidUrl(
            "Cached release metadata failed validation".to_string(),
        ));
    }

    settings.last_checked_epoch_secs = Some(now_epoch_secs);
    Ok(classify_release_against_current(cached, current_version))
}

pub(super) fn classify_release_against_current(
    release: ReleaseInfo,
    current_version: &str,
) -> UpdateCheckState {
    if is_newer_version(&release.tag_name, current_version) {
        UpdateCheckState::UpdateAvailable(release)
    } else {
        UpdateCheckState::UpToDate {
            checked_version: current_version.to_string(),
            release: Some(release),
        }
    }
}

fn sanitize_assets(assets: Vec<ReleaseAsset>) -> Vec<ReleaseAsset> {
    assets
        .into_iter()
        .filter(|asset| {
            !asset.name.is_empty()
                && !asset.name.contains(['/', '\\', '\0'])
                && !asset.name.chars().any(char::is_control)
                && validate_release_url(&asset.browser_download_url).is_ok()
        })
        .collect()
}

fn sanitize_published_at(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub(super) fn sanitize_header_value(raw: Option<&str>, max_len: usize) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty()
        || trimmed.len() > max_len
        || !trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b))
    {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Parses and validates a GitHub `/releases/latest` JSON payload within the 256 KiB cap.
pub fn parse_github_release_json(bytes: &[u8]) -> Result<ReleaseInfo, UpdateError> {
    if bytes.len() > MAX_GITHUB_RESPONSE_BYTES {
        return Err(UpdateError::ResponseTooLarge);
    }
    let payload: GithubLatestReleasePayload =
        serde_json::from_slice(bytes).map_err(|e| UpdateError::InvalidJson(e.to_string()))?;

    if payload.draft || payload.prerelease {
        return Err(UpdateError::DraftOrPrerelease);
    }
    if parse_semver_core(&payload.tag_name).is_none() {
        return Err(UpdateError::InvalidVersion(payload.tag_name));
    }
    let html_url = validate_release_url(&payload.html_url)?;
    let body = payload.body.as_deref().and_then(sanitize_release_notes);
    let published_at = sanitize_published_at(payload.published_at.as_deref());
    let assets = sanitize_assets(payload.assets);

    Ok(ReleaseInfo {
        tag_name: payload.tag_name,
        html_url,
        body,
        published_at,
        assets,
    })
}

/// Parses a single-hop redirect `Location` header from `GITHUB_WEB_LATEST_URL`.
pub fn parse_redirect_location_release(location: &str) -> Result<ReleaseInfo, UpdateError> {
    let trimmed = location.trim();
    if trimmed.is_empty() {
        return Err(UpdateError::MissingRedirectLocation);
    }

    let candidate = if trimmed.starts_with('/') {
        format!("https://github.com{trimmed}")
    } else {
        trimmed.to_string()
    };

    let validated_url = validate_release_url(&candidate)?;
    let tag_prefix = "https://github.com/hwanjongyu/LogAnalysis/releases/tag/";
    let Some(raw_tag) = validated_url.strip_prefix(tag_prefix) else {
        return Err(UpdateError::InvalidUrl(
            "Fallback redirect did not point to a release tag URL".to_string(),
        ));
    };
    if raw_tag.is_empty() || raw_tag.contains('/') || parse_semver_core(raw_tag).is_none() {
        return Err(UpdateError::InvalidVersion(raw_tag.to_string()));
    }

    Ok(ReleaseInfo {
        tag_name: raw_tag.to_string(),
        html_url: validated_url,
        body: None,
        published_at: None,
        assets: Vec::new(),
    })
}

/// Stage 2 seam: maps `(os, arch, is_appimage)` to the release asset filename in `release.yml`.
pub fn platform_asset_name(os: &str, arch: &str, is_appimage: bool) -> Option<&'static str> {
    match (os, arch, is_appimage) {
        ("linux", "x86_64", true) => Some("LogAnalysis-x86_64.AppImage"),
        ("linux", "x86_64", false) => Some("LogAnalysis-linux-x86_64.tar.gz"),
        ("macos", "aarch64", _) => Some("LogAnalysis-macos-aarch64.zip"),
        ("macos", "x86_64", _) => Some("LogAnalysis-macos-x86_64.zip"),
        ("windows", "x86_64", _) => Some("LogAnalysis-windows-x86_64.zip"),
        _ => None,
    }
}

/// Stage 2 seam: parses a `SHA256SUMS.txt` file for the 32-byte SHA-256 digest of `asset_name`.
pub fn parse_sha256_sums(contents: &str, asset_name: &str) -> Option<[u8; 32]> {
    if asset_name.is_empty() {
        return None;
    }
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let hex_digest = parts.next()?.trim();
        let file_part = parts.next()?.trim_start();
        let file_name = file_part.strip_prefix('*').unwrap_or(file_part).trim();
        let normalized_file = file_name.strip_prefix("./").unwrap_or(file_name);
        if normalized_file != asset_name {
            continue;
        }
        return decode_sha256_hex(hex_digest);
    }
    None
}

fn decode_sha256_hex(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Monotonically advances the single-flight check generation counter.
#[inline]
pub fn next_update_check_gen(gen: &mut u64) -> u64 {
    *gen = gen.wrapping_add(1);
    *gen
}

/// Returns `true` when `expected_gen` still matches the active check generation.
#[inline]
pub fn is_update_check_current(current_gen: u64, expected_gen: u64) -> bool {
    current_gen == expected_gen
}

/// Returns the current UNIX timestamp in seconds.
pub fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Resolves the platform-appropriate path to `update_settings.json`.
pub fn update_settings_path() -> Option<PathBuf> {
    config_file_path("update_settings.json")
}

/// Loads `update_settings.json` with a 64 KiB read cap and corrupt/poisoned cache recovery.
pub fn load_update_settings_from_path(path: &Path) -> UpdateSettings {
    let Ok(data) = read_to_string_bounded(path, MAX_UPDATE_SETTINGS_BYTES) else {
        return UpdateSettings::default();
    };
    let Ok(mut settings) = serde_json::from_str::<UpdateSettings>(&data) else {
        return UpdateSettings::default();
    };

    if settings.version != 0 && settings.version != UPDATE_SETTINGS_VERSION {
        return UpdateSettings::default();
    }
    if settings.version == 0 {
        settings.version = UPDATE_SETTINGS_VERSION;
    }
    settings.etag = sanitize_header_value(settings.etag.as_deref(), 256);
    if let Some(cached) = settings.cached_latest_release.as_mut() {
        if validate_release_url(&cached.html_url).is_err()
            || parse_semver_core(&cached.tag_name).is_none()
        {
            settings.cached_latest_release = None;
            settings.etag = None;
        } else {
            cached.body = cached.body.as_deref().and_then(sanitize_release_notes);
            cached.published_at = sanitize_published_at(cached.published_at.as_deref());
            cached.assets = sanitize_assets(std::mem::take(&mut cached.assets));
        }
    }

    settings
}

/// Atomically writes `settings` as pretty JSON to `path`.
pub fn save_update_settings_to_path(path: &Path, settings: &UpdateSettings) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_file_atomically(path, &bytes)
}

pub(super) fn save_update_settings_serialized_with(
    snapshot: &UpdateSettings,
    path: &Path,
    save_gen: u64,
    registry: &PathSaveRegistry,
) -> std::io::Result<bool> {
    registry.save_if_current(path, save_gen, |p| {
        save_update_settings_to_path(p, snapshot)
    })
}

pub(super) fn save_update_settings_serialized(
    snapshot: &UpdateSettings,
    path: &Path,
    save_gen: u64,
) {
    if let Err(err) = save_update_settings_serialized_with(
        snapshot,
        path,
        save_gen,
        global_update_settings_save_registry(),
    ) {
        crate::logging::log_event(
            "UPDATE",
            &format!("Failed to persist update_settings.json: {err}"),
        );
    }
}

/// Merges disk-loaded `UpdateSettings` into `live` without overwriting
/// user preferences edited before startup disk load completed (`user_edit_gen > 0`)
/// or cache fields already populated by an earlier manual check.
pub fn merge_loaded_update_settings(
    live: &mut UpdateSettings,
    loaded: UpdateSettings,
    user_edit_gen: u64,
) {
    live.version = loaded.version;
    if user_edit_gen == 0 {
        live.auto_check_updates = loaded.auto_check_updates;
        live.skipped_version = loaded.skipped_version;
    }
    if live.last_checked_epoch_secs.is_none()
        && live.etag.is_none()
        && live.cached_latest_release.is_none()
    {
        live.last_checked_epoch_secs = loaded.last_checked_epoch_secs;
        live.etag = loaded.etag;
        live.cached_latest_release = loaded.cached_latest_release;
    }
}

/// Merges only HTTP check cache fields from `checked` into `live`,
/// preserving user-owned preferences (`auto_check_updates`, `skipped_version`).
pub fn merge_check_outcome_into_settings(live: &mut UpdateSettings, checked: UpdateSettings) {
    live.last_checked_epoch_secs = checked.last_checked_epoch_secs;
    live.etag = checked.etag;
    live.cached_latest_release = checked.cached_latest_release;
}

#[cfg(test)]
mod tests {
    use super::super::client::apply_fallback_release_to_settings;
    use super::{
        build_conditional_etag, format_published_date, is_newer_version, is_update_check_current,
        is_update_toast_dismissed, load_update_settings_from_path,
        merge_check_outcome_into_settings, merge_loaded_update_settings, next_update_check_gen,
        parse_github_release_json, parse_redirect_location_release, parse_semver_core,
        parse_sha256_sums, platform_asset_name, reconcile_dismissed_toast_tag,
        resolve_check_outcome_from_304, resolve_update_notification_visibility,
        sanitize_header_value, sanitize_release_notes, save_update_settings_serialized_with,
        save_update_settings_to_path, should_run_auto_check, should_show_status_update_pill,
        should_show_toolbar_update_badge, should_show_update_toast, tags_match,
        validate_github_api_redirect_url, validate_release_url, PathSaveRegistry, ReleaseInfo,
        SemVerCore, UpdateCheckState, UpdateError, UpdateNotificationVisibility, UpdateSettings,
        ALLOWED_RELEASE_URL_PREFIX, MAX_GITHUB_RESPONSE_BYTES, MAX_RELEASE_NOTES_CHARS,
        MAX_RELEASE_URL_BYTES, MAX_UPDATE_SETTINGS_BYTES, UPDATE_CHECK_INTERVAL_SECS,
        UPDATE_SETTINGS_VERSION,
    };
    use tempfile::TempDir;

    #[test]
    fn test_parse_semver_core_and_is_newer_version() {
        assert_eq!(parse_semver_core("0.2.5"), Some(SemVerCore(0, 2, 5)));
        assert_eq!(parse_semver_core("v0.2.6"), Some(SemVerCore(0, 2, 6)));
        assert_eq!(parse_semver_core("V1.2.3"), Some(SemVerCore(1, 2, 3)));
        assert_eq!(
            parse_semver_core("v0.2.6+build.42"),
            Some(SemVerCore(0, 2, 6))
        );
        assert_eq!(parse_semver_core("0.2.10"), Some(SemVerCore(0, 2, 10)));

        // Comparisons
        assert!(is_newer_version("v0.2.6", "0.2.5"));
        assert!(is_newer_version("V0.2.10", "0.2.9"));
        assert!(is_newer_version("1.0.0", "0.99.99"));
        assert!(!is_newer_version("V0.2.5", "0.2.5"));
        assert!(!is_newer_version("v0.2.4", "0.2.5"));
        assert!(!is_newer_version("v0.2.5+build.9", "0.2.5"));

        // Rejections: pre-releases, blank, non-numeric, 2-part, whitespace, invalid builds
        for bad in [
            "",
            "   ",
            "v0.3.0-rc.1",
            "v0.3.0-alpha",
            "0.2",
            "0.2.5.1",
            "v0.2.a",
            " v0.2.6",
            "v0.2.6 ",
            "vv0.2.6",
            "v0.2.6+",
            "+0.2.6",
        ] {
            assert_eq!(parse_semver_core(bad), None, "expected None for {bad:?}");
            assert!(!is_newer_version(bad, "0.2.5"));
        }
    }

    #[test]
    fn test_is_version_skipped_normalizes_leading_v() {
        let mut settings = UpdateSettings {
            skipped_version: Some("v0.2.6".to_string()),
            ..Default::default()
        };
        assert!(settings.is_version_skipped("v0.2.6"));
        assert!(settings.is_version_skipped("V0.2.6"));
        assert!(settings.is_version_skipped("0.2.6"));
        assert!(!settings.is_version_skipped("v0.2.7"));

        settings.skipped_version = Some("0.2.7".to_string());
        assert!(settings.is_version_skipped("v0.2.7"));
        assert!(settings.is_version_skipped("V0.2.7"));

        settings.skipped_version = None;
        assert!(!settings.is_version_skipped("v0.2.6"));
    }

    fn make_release(tag: &str) -> ReleaseInfo {
        ReleaseInfo {
            tag_name: tag.to_string(),
            html_url: format!("https://github.com/hwanjongyu/LogAnalysis/releases/tag/{tag}"),
            ..Default::default()
        }
    }

    #[test]
    fn test_tags_match_semver_and_raw_fallback() {
        assert!(tags_match("v0.2.8", "V0.2.8"));
        assert!(tags_match("v0.2.8", "0.2.8"));
        assert!(tags_match("0.2.8+build.1", "v0.2.8"));
        assert!(!tags_match("v0.2.8", "v0.2.9"));

        // Raw non-SemVer fallback
        assert!(tags_match("v2026-nightly", "V2026-nightly"));
        assert!(tags_match(" 2026-nightly ", "v2026-nightly"));
        assert!(!tags_match("v2026-nightly-a", "v2026-nightly-b"));

        // Empty / whitespace never match
        assert!(!tags_match("", ""));
        assert!(!tags_match("   ", "v"));
        assert!(!tags_match("v", "V"));

        // is_update_toast_dismissed delegates cleanly
        assert!(is_update_toast_dismissed(Some("v0.2.8"), "0.2.8+build.2"));
        assert!(!is_update_toast_dismissed(Some("v0.2.8"), "v0.2.9"));
        assert!(!is_update_toast_dismissed(None, "v0.2.8"));
    }

    #[test]
    fn test_should_show_update_toast_matrix() {
        let rel_028 = UpdateCheckState::UpdateAvailable(make_release("v0.2.8"));
        let rel_029 = UpdateCheckState::UpdateAvailable(make_release("v0.2.9"));
        let default_settings = UpdateSettings::default();

        // Non-available states -> hidden
        for state in [
            UpdateCheckState::Idle,
            UpdateCheckState::Checking,
            UpdateCheckState::UpToDate {
                checked_version: "0.2.8".to_string(),
                release: None,
            },
            UpdateCheckState::Error("network error".to_string()),
        ] {
            assert!(!should_show_update_toast(
                &state,
                &default_settings,
                None,
                false,
                false,
                false
            ));
        }

        // Available, unskipped, not dismissed, unobstructed -> visible
        assert!(should_show_update_toast(
            &rel_028,
            &default_settings,
            None,
            false,
            false,
            false
        ));

        // Skipped version -> hidden (case/prefix normalized)
        let skipped_settings = UpdateSettings {
            skipped_version: Some("0.2.8".to_string()),
            ..Default::default()
        };
        assert!(!should_show_update_toast(
            &rel_028,
            &skipped_settings,
            None,
            false,
            false,
            false
        ));
        assert!(should_show_update_toast(
            &rel_029,
            &skipped_settings,
            None,
            false,
            false,
            false
        ));

        // Dismissed toast tag -> hidden for matching tag, visible for newer tag
        assert!(!should_show_update_toast(
            &rel_028,
            &default_settings,
            Some("V0.2.8"),
            false,
            false,
            false
        ));
        assert!(should_show_update_toast(
            &rel_029,
            &default_settings,
            Some("v0.2.8"),
            false,
            false,
            false
        ));

        // Suppression flags: Zen mode, blocking modal, bookmark drawer
        assert!(!should_show_update_toast(
            &rel_028,
            &default_settings,
            None,
            true,
            false,
            false
        ));
        assert!(!should_show_update_toast(
            &rel_028,
            &default_settings,
            None,
            false,
            true,
            false
        ));
        assert!(!should_show_update_toast(
            &rel_028,
            &default_settings,
            None,
            false,
            false,
            true
        ));
    }

    #[test]
    fn test_should_show_toolbar_update_badge_and_status_pill() {
        let rel_028 = UpdateCheckState::UpdateAvailable(make_release("v0.2.8"));
        let default_settings = UpdateSettings::default();
        let skipped_settings = UpdateSettings {
            skipped_version: Some("0.2.8".to_string()),
            ..Default::default()
        };

        // Visible when UpdateAvailable and unskipped
        assert!(should_show_toolbar_update_badge(
            &rel_028,
            &default_settings,
            false
        ));
        assert!(should_show_status_update_pill(&rel_028, &default_settings));

        // Zen mode hides toolbar badge (status bar itself is unmounted in Zen mode)
        assert!(!should_show_toolbar_update_badge(
            &rel_028,
            &default_settings,
            true
        ));

        // Skipped version hides both
        assert!(!should_show_toolbar_update_badge(
            &rel_028,
            &skipped_settings,
            false
        ));
        assert!(!should_show_status_update_pill(&rel_028, &skipped_settings));

        // Non-available states hide both
        for state in [
            UpdateCheckState::Idle,
            UpdateCheckState::Checking,
            UpdateCheckState::UpToDate {
                checked_version: "0.2.8".to_string(),
                release: None,
            },
            UpdateCheckState::Error("err".to_string()),
        ] {
            assert!(!should_show_toolbar_update_badge(
                &state,
                &default_settings,
                false
            ));
            assert!(!should_show_status_update_pill(&state, &default_settings));
        }
    }

    #[test]
    fn test_resolve_update_notification_visibility_matrix() {
        let rel_028 = UpdateCheckState::UpdateAvailable(make_release("v0.2.8"));
        let default_settings = UpdateSettings::default();
        let skipped_settings = UpdateSettings {
            skipped_version: Some("v0.2.8".to_string()),
            ..Default::default()
        };

        // Primary discovery: all three surfaces visible
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_028,
                &default_settings,
                None,
                false,
                false,
                false
            ),
            UpdateNotificationVisibility {
                show_toast: true,
                show_toolbar_badge: true,
                show_status_pill: true,
            }
        );

        // Session dismissal: toast hides, badge and pill remain visible
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_028,
                &default_settings,
                Some("0.2.8"),
                false,
                false,
                false
            ),
            UpdateNotificationVisibility {
                show_toast: false,
                show_toolbar_badge: true,
                show_status_pill: true,
            }
        );

        // Blocking modal or bookmark drawer: toast hides, badge and pill stay visible
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_028,
                &default_settings,
                None,
                false,
                true,
                false
            ),
            UpdateNotificationVisibility {
                show_toast: false,
                show_toolbar_badge: true,
                show_status_pill: true,
            }
        );
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_028,
                &default_settings,
                None,
                false,
                false,
                true
            ),
            UpdateNotificationVisibility {
                show_toast: false,
                show_toolbar_badge: true,
                show_status_pill: true,
            }
        );

        // Zen mode: all three hidden
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_028,
                &default_settings,
                None,
                true,
                false,
                false
            ),
            UpdateNotificationVisibility {
                show_toast: false,
                show_toolbar_badge: false,
                show_status_pill: false,
            }
        );

        // Newer skipped check: UpdateAvailable(v0.2.9) bypasses skipped_version = v0.2.8 across all 3 surfaces
        let rel_029 = UpdateCheckState::UpdateAvailable(make_release("v0.2.9"));
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_029,
                &skipped_settings,
                None,
                false,
                false,
                false
            ),
            UpdateNotificationVisibility {
                show_toast: true,
                show_toolbar_badge: true,
                show_status_pill: true,
            }
        );

        // Skipped version: all three hidden
        assert_eq!(
            resolve_update_notification_visibility(
                &rel_028,
                &skipped_settings,
                None,
                false,
                false,
                false
            ),
            UpdateNotificationVisibility {
                show_toast: false,
                show_toolbar_badge: false,
                show_status_pill: false,
            }
        );
    }

    #[test]
    fn test_reconcile_dismissed_toast_tag_lifecycle() {
        let mut dismissed = Some("v0.2.8".to_string());

        // Checking preserves existing dismissed tag
        reconcile_dismissed_toast_tag(&mut dismissed, &UpdateCheckState::Checking, false);
        assert_eq!(dismissed.as_deref(), Some("v0.2.8"));

        // Matching UpdateAvailable (with normalized prefix) preserves dismissal when modal closed
        reconcile_dismissed_toast_tag(
            &mut dismissed,
            &UpdateCheckState::UpdateAvailable(make_release("0.2.8")),
            false,
        );
        assert_eq!(dismissed.as_deref(), Some("v0.2.8"));

        // Newer UpdateAvailable clears stale dismissal when modal closed
        reconcile_dismissed_toast_tag(
            &mut dismissed,
            &UpdateCheckState::UpdateAvailable(make_release("v0.2.9")),
            false,
        );
        assert_eq!(dismissed, None);

        // UpdateAvailable arriving while modal is open records the new tag immediately
        reconcile_dismissed_toast_tag(
            &mut dismissed,
            &UpdateCheckState::UpdateAvailable(make_release("v0.2.9")),
            true,
        );
        assert_eq!(dismissed.as_deref(), Some("v0.2.9"));

        // Older dismissed tag is overwritten with the newer tag when modal is open during check
        let mut older_dismissed = Some("v0.2.8".to_string());
        reconcile_dismissed_toast_tag(
            &mut older_dismissed,
            &UpdateCheckState::UpdateAvailable(make_release("v0.2.9")),
            true,
        );
        assert_eq!(older_dismissed.as_deref(), Some("v0.2.9"));

        // UpToDate / Error / Idle clear dismissed tag
        reconcile_dismissed_toast_tag(
            &mut dismissed,
            &UpdateCheckState::UpToDate {
                checked_version: "0.2.9".to_string(),
                release: None,
            },
            false,
        );
        assert_eq!(dismissed, None);

        dismissed = Some("v0.2.9".to_string());
        reconcile_dismissed_toast_tag(
            &mut dismissed,
            &UpdateCheckState::Error("timeout".to_string()),
            false,
        );
        assert_eq!(dismissed, None);

        dismissed = Some("v0.2.9".to_string());
        reconcile_dismissed_toast_tag(&mut dismissed, &UpdateCheckState::Idle, false);
        assert_eq!(dismissed, None);
    }

    #[test]
    fn test_should_run_auto_check_24h_throttle_and_clock_skew() {
        let mut settings = UpdateSettings::default();
        assert!(should_run_auto_check(&settings, 1_000_000));

        settings.auto_check_updates = false;
        assert!(!should_run_auto_check(&settings, 1_000_000));

        settings.auto_check_updates = true;
        settings.last_checked_epoch_secs = Some(1_000_000);
        // 86_399s elapsed -> throttled
        assert!(!should_run_auto_check(
            &settings,
            1_000_000 + UPDATE_CHECK_INTERVAL_SECS - 1
        ));
        // Exactly 86_400s elapsed -> allowed
        assert!(should_run_auto_check(
            &settings,
            1_000_000 + UPDATE_CHECK_INTERVAL_SECS
        ));
        // Clock skew (last > now) -> saturating_sub = 0 -> throttled safely
        assert!(!should_run_auto_check(&settings, 999_000));
    }

    #[test]
    fn test_build_conditional_etag_and_304_resolution() {
        let valid_release = ReleaseInfo {
            tag_name: "v0.2.6".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6".to_string(),
            body: Some("Bug fixes".to_string()),
            published_at: Some("2026-11-20T00:00:00Z".to_string()),
            assets: Vec::new(),
        };

        // Missing cached_latest_release -> must NOT send If-None-Match
        let mut settings = UpdateSettings {
            etag: Some("\"abc\"".to_string()),
            cached_latest_release: None,
            ..Default::default()
        };
        assert_eq!(build_conditional_etag(&settings), None);
        assert!(resolve_check_outcome_from_304(&mut settings, "0.2.5", 2000).is_err());

        // Valid etag + cached_latest_release -> emits ETag and resolves 304 to UpdateAvailable
        settings.cached_latest_release = Some(valid_release.clone());
        assert_eq!(build_conditional_etag(&settings), Some("\"abc\""));
        let outcome = resolve_check_outcome_from_304(&mut settings, "0.2.5", 5000).unwrap();
        assert_eq!(settings.last_checked_epoch_secs, Some(5000));
        assert_eq!(outcome, UpdateCheckState::UpdateAvailable(valid_release));

        // Same cached tag when running 0.2.6 -> resolves 304 to UpToDate
        let outcome_up_to_date =
            resolve_check_outcome_from_304(&mut settings, "0.2.6", 6000).unwrap();
        assert_eq!(settings.last_checked_epoch_secs, Some(6000));
        assert!(matches!(
            outcome_up_to_date,
            UpdateCheckState::UpToDate {
                checked_version,
                release: Some(_)
            } if checked_version == "0.2.6"
        ));
    }

    #[test]
    fn test_parse_github_release_json_valid_draft_prerelease_and_oversized() {
        let valid_json = br###"{
            "tag_name": "v0.2.6",
            "html_url": "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6",
            "body": "## Changes\r\n- Fast filtering\tOK",
            "published_at": "2026-11-20T12:34:56Z",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "LogAnalysis-x86_64.AppImage",
                    "browser_download_url": "https://github.com/hwanjongyu/LogAnalysis/releases/download/v0.2.6/LogAnalysis-x86_64.AppImage",
                    "size": 123456
                },
                {
                    "name": "spoofed.zip",
                    "browser_download_url": "https://evil.com/spoofed.zip",
                    "size": 99
                }
            ]
        }"###;

        let parsed = parse_github_release_json(valid_json).unwrap();
        assert_eq!(parsed.tag_name, "v0.2.6");
        assert_eq!(
            parsed.html_url,
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6"
        );
        assert_eq!(
            parsed.body.as_deref(),
            Some("## Changes\n- Fast filtering  OK")
        );
        assert_eq!(
            format_published_date(parsed.published_at.as_deref()),
            Some("2026-11-20".to_string())
        );
        // Only allowlisted asset URLs are retained
        assert_eq!(parsed.assets.len(), 1);
        assert_eq!(parsed.assets[0].name, "LogAnalysis-x86_64.AppImage");

        // Reject draft and prerelease
        let draft_json = br#"{"tag_name":"v0.2.6","html_url":"https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6","draft":true,"prerelease":false}"#;
        assert_eq!(
            parse_github_release_json(draft_json),
            Err(UpdateError::DraftOrPrerelease)
        );
        let pre_json = br#"{"tag_name":"v0.3.0-rc.1","html_url":"https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.3.0-rc.1","draft":false,"prerelease":true}"#;
        assert_eq!(
            parse_github_release_json(pre_json),
            Err(UpdateError::DraftOrPrerelease)
        );

        // Reject > 256 KiB payload
        let oversized = vec![b' '; MAX_GITHUB_RESPONSE_BYTES + 1];
        assert_eq!(
            parse_github_release_json(&oversized),
            Err(UpdateError::ResponseTooLarge)
        );
    }

    #[test]
    fn test_parse_redirect_location_release_and_fallback_settings() {
        let abs = parse_redirect_location_release(
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6",
        )
        .unwrap();
        assert_eq!(abs.tag_name, "v0.2.6");
        assert_eq!(abs.body, None);

        let rel =
            parse_redirect_location_release("/hwanjongyu/LogAnalysis/releases/tag/v0.2.7").unwrap();
        assert_eq!(rel.tag_name, "v0.2.7");
        assert_eq!(
            rel.html_url,
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.7"
        );

        // Spoofed or invalid redirect targets rejected
        assert!(parse_redirect_location_release(
            "https://evil.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6"
        )
        .is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/tag/v0.3.0-rc.1"
        )
        .is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/tag/v0.2.6?foo=bar"
        )
        .is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/tag/v0.2.6#frag"
        )
        .is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/tag/v0.2.6/extra"
        )
        .is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/tag/v0.2.6%2Fextra"
        )
        .is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/tag/v0.2.6+build1"
        )
        .is_err());
        assert!(parse_redirect_location_release("/hwanjongyu/LogAnalysis/releases").is_err());
        assert!(parse_redirect_location_release(
            "/hwanjongyu/LogAnalysis/releases/download/v0.2.6/app.zip"
        )
        .is_err());
        assert!(parse_redirect_location_release("").is_err());

        // Richer cached API ReleaseInfo is preserved on fallback for the same tag
        let mut settings = UpdateSettings {
            etag: Some("\"api-etag\"".to_string()),
            cached_latest_release: Some(ReleaseInfo {
                tag_name: "v0.2.6".to_string(),
                html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6"
                    .to_string(),
                body: Some("Rich notes".to_string()),
                published_at: Some("2026-11-20T00:00:00Z".to_string()),
                assets: Vec::new(),
            }),
            ..Default::default()
        };
        let state = apply_fallback_release_to_settings(&mut settings, abs, "0.2.5", 9000);
        assert_eq!(settings.etag.as_deref(), Some("\"api-etag\""));
        assert_eq!(settings.last_checked_epoch_secs, Some(9000));
        match state {
            UpdateCheckState::UpdateAvailable(info) => {
                assert_eq!(info.body.as_deref(), Some("Rich notes"));
            }
            other => panic!("expected UpdateAvailable, got {other:?}"),
        }
    }

    #[test]
    fn test_validate_release_url_allowlist() {
        for good in [
            "https://github.com/hwanjongyu/LogAnalysis/releases",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6",
            "https://github.com/hwanjongyu/LogAnalysis/releases/download/v0.2.6/LogAnalysis-x86_64.AppImage",
        ] {
            assert!(
                validate_release_url(good).is_ok(),
                "expected validate_release_url to allow {good:?}"
            );
        }

        for bad in [
            "",
            "http://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://evil.com/hwanjongyu/LogAnalysis/releases",
            "https://github.com/other/repo/releases",
            "https://user@github.com/hwanjongyu/LogAnalysis/releases",
            "https://github.com:8443/hwanjongyu/LogAnalysis/releases",
            "https://github.com/hwanjongyu/LogAnalysis/releases_evil",
            "https://github.com/hwanjongyu/LogAnalysis/releases/../other",
            "https://github.com/hwanjongyu/LogAnalysis/releases/./tag/v0.2.6",
            "https://github.com/hwanjongyu/LogAnalysis/releases\\tag",
            " https://github.com/hwanjongyu/LogAnalysis/releases",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6?foo=1",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6#frag",
            "https://github.com/hwanjongyu/LogAnalysis/releases/%2e%2e",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6%2Fextra",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6\u{00E9}",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6+build1",
            "https://github.com/hwanjongyu/LogAnalysis/releases/",
            "https://github.com/hwanjongyu/LogAnalysis/releases/new",
            "https://github.com/hwanjongyu/LogAnalysis/releases/latest",
            "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6/extra",
            "https://github.com/hwanjongyu/LogAnalysis/releases/download/v0.2.6/",
            "https://github.com/hwanjongyu/LogAnalysis/releases/download/v0.2.6/..",
            "https://github.com/hwanjongyu/LogAnalysis/releases/download/v0.2.6/.",
            "https://github.com/hwanjongyu/LogAnalysis/releases/download/not-semver/app.zip",
            "https://github.com/hwanjongyu/LogAnalysis/releases/download/v0.2.6/sub/app.zip",
        ] {
            assert!(
                validate_release_url(bad).is_err(),
                "expected validate_release_url to reject {bad:?}"
            );
        }
    }

    #[test]
    fn test_sanitize_release_notes_control_bidi_and_multibyte_truncation() {
        let raw = "Hello\r\n\r\n\r\n\r\n\r\nWorld\u{202E}!\x07\tEnd";
        assert_eq!(
            sanitize_release_notes(raw).as_deref(),
            Some("Hello\n\nWorld!  End")
        );
        assert_eq!(sanitize_release_notes("   \r\n\t\x00  "), None);

        // Multi-byte UTF-8 boundary check (CJK + emoji > 4000 chars)
        let long_cjk: String = "한🚀".repeat(2500); // 5000 chars
        let sanitized = sanitize_release_notes(&long_cjk).expect("non-empty");
        assert!(sanitized.ends_with("\n… (view full release notes on GitHub)"));
        let prefix = sanitized
            .strip_suffix("\n… (view full release notes on GitHub)")
            .unwrap();
        assert_eq!(prefix.chars().count(), MAX_RELEASE_NOTES_CHARS);
    }

    #[test]
    fn test_update_settings_persistence_corrupt_oversized_poisoned_and_gen_guard() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("update_settings.json");

        // Missing file -> default (auto_check_updates = true)
        let missing = load_update_settings_from_path(&path);
        assert_eq!(missing, UpdateSettings::default());
        assert!(missing.auto_check_updates);

        // Valid round-trip
        let settings = UpdateSettings {
            version: UPDATE_SETTINGS_VERSION,
            auto_check_updates: false,
            last_checked_epoch_secs: Some(123_456),
            etag: Some("\"etag-1\"".to_string()),
            cached_latest_release: Some(ReleaseInfo {
                tag_name: "v0.2.6".to_string(),
                html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6"
                    .to_string(),
                body: Some("Line 1\r\nLine 2".to_string()),
                published_at: Some("2026-11-20T00:00:00Z".to_string()),
                assets: Vec::new(),
            }),
            skipped_version: Some("v0.2.6".to_string()),
        };
        save_update_settings_to_path(&path, &settings).unwrap();
        let raw_json = std::fs::read_to_string(&path).unwrap();
        assert!(raw_json.contains("\"skipped_version\": \"v0.2.6\""));
        assert!(
            !raw_json.contains("dismissed_update_toast_tag"),
            "dismissed_update_toast_tag must never be serialized to update_settings.json"
        );
        let loaded = load_update_settings_from_path(&path);
        assert!(!loaded.auto_check_updates);
        assert_eq!(loaded.last_checked_epoch_secs, Some(123_456));
        assert_eq!(loaded.skipped_version.as_deref(), Some("v0.2.6"));
        assert_eq!(
            loaded
                .cached_latest_release
                .as_ref()
                .unwrap()
                .body
                .as_deref(),
            Some("Line 1\nLine 2")
        );

        // Unknown session fields in JSON are ignored cleanly without breaking UpdateSettings roundtrip
        let json_with_unknown_session_field = serde_json::json!({
            "version": UPDATE_SETTINGS_VERSION,
            "auto_check_updates": false,
            "skipped_version": "v0.2.8",
            "dismissed_update_toast_tag": "v0.2.8"
        });
        std::fs::write(
            &path,
            serde_json::to_vec(&json_with_unknown_session_field).unwrap(),
        )
        .unwrap();
        let loaded_with_unknown = load_update_settings_from_path(&path);
        assert!(!loaded_with_unknown.auto_check_updates);
        assert_eq!(
            loaded_with_unknown.skipped_version.as_deref(),
            Some("v0.2.8")
        );
        save_update_settings_to_path(&path, &loaded_with_unknown).unwrap();
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("dismissed_update_toast_tag"));

        // Corrupt JSON -> default
        std::fs::write(&path, "{not valid json").unwrap();
        assert_eq!(
            load_update_settings_from_path(&path),
            UpdateSettings::default()
        );

        // Oversized (> 64 KiB) -> default
        let oversized = vec![b' '; MAX_UPDATE_SETTINGS_BYTES + 1];
        std::fs::write(&path, oversized).unwrap();
        assert_eq!(
            load_update_settings_from_path(&path),
            UpdateSettings::default()
        );

        // Poisoned cached html_url -> cache + etag discarded while user flags survive
        let poisoned = UpdateSettings {
            auto_check_updates: false,
            etag: Some("\"stale\"".to_string()),
            cached_latest_release: Some(ReleaseInfo {
                tag_name: "v0.2.6".to_string(),
                html_url: "https://evil.com/phish".to_string(),
                body: Some("Evil".to_string()),
                published_at: None,
                assets: Vec::new(),
            }),
            ..Default::default()
        };
        save_update_settings_to_path(&path, &poisoned).unwrap();
        let sanitized = load_update_settings_from_path(&path);
        assert!(!sanitized.auto_check_updates);
        assert_eq!(sanitized.cached_latest_release, None);
        assert_eq!(sanitized.etag, None);

        // Serialized save generation guard skips stale save generations via PathSaveRegistry
        let registry = PathSaveRegistry::new();
        let (_slot_stale, stale_gen) = registry.next_generation_for(&path);
        let (_slot_fresh, fresh_gen) = registry.next_generation_for(&path);
        let stale =
            save_update_settings_serialized_with(&settings, &path, stale_gen, &registry).unwrap();
        assert!(!stale);

        let fresh =
            save_update_settings_serialized_with(&settings, &path, fresh_gen, &registry).unwrap();
        assert!(fresh);

        // Schema version bounds: 0 normalizes to UPDATE_SETTINGS_VERSION (1); 99 returns default
        let v0_json = serde_json::json!({
            "version": 0,
            "auto_check_updates": false,
            "skipped_version": "v0.2.5"
        });
        std::fs::write(&path, serde_json::to_vec(&v0_json).unwrap()).unwrap();
        let loaded_v0 = load_update_settings_from_path(&path);
        assert_eq!(loaded_v0.version, UPDATE_SETTINGS_VERSION);
        assert!(!loaded_v0.auto_check_updates);
        assert_eq!(loaded_v0.skipped_version.as_deref(), Some("v0.2.5"));

        let v99_json = serde_json::json!({
            "version": 99,
            "auto_check_updates": false,
            "skipped_version": "v9.9.9"
        });
        std::fs::write(&path, serde_json::to_vec(&v99_json).unwrap()).unwrap();
        assert_eq!(
            load_update_settings_from_path(&path),
            UpdateSettings::default()
        );
    }

    #[test]
    fn test_generation_guard_and_stage2_seams() {
        let mut gen = 0;
        let g1 = next_update_check_gen(&mut gen);
        assert_eq!(g1, 1);
        assert!(is_update_check_current(gen, g1));

        let g2 = next_update_check_gen(&mut gen);
        assert_eq!(g2, 2);
        assert!(!is_update_check_current(gen, g1));
        assert!(is_update_check_current(gen, g2));

        // Stage 2 platform asset names matching release.yml
        assert_eq!(
            platform_asset_name("linux", "x86_64", true),
            Some("LogAnalysis-x86_64.AppImage")
        );
        assert_eq!(
            platform_asset_name("linux", "x86_64", false),
            Some("LogAnalysis-linux-x86_64.tar.gz")
        );
        assert_eq!(
            platform_asset_name("macos", "aarch64", false),
            Some("LogAnalysis-macos-aarch64.zip")
        );
        assert_eq!(
            platform_asset_name("macos", "x86_64", false),
            Some("LogAnalysis-macos-x86_64.zip")
        );
        assert_eq!(
            platform_asset_name("windows", "x86_64", false),
            Some("LogAnalysis-windows-x86_64.zip")
        );
        assert_eq!(platform_asset_name("freebsd", "x86_64", false), None);

        // Stage 2 SHA256SUMS.txt parser
        let sums = "\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  LogAnalysis-linux-x86_64.tar.gz
fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210 *./LogAnalysis-x86_64.AppImage
";
        let tar_hash = parse_sha256_sums(sums, "LogAnalysis-linux-x86_64.tar.gz").unwrap();
        assert_eq!(tar_hash[0], 0x01);
        assert_eq!(tar_hash[31], 0xef);
        let appimage_hash = parse_sha256_sums(sums, "LogAnalysis-x86_64.AppImage").unwrap();
        assert_eq!(appimage_hash[0], 0xfe);
        assert_eq!(appimage_hash[31], 0x10);
        assert_eq!(parse_sha256_sums(sums, "missing.zip"), None);
    }

    #[test]
    fn test_merge_loaded_and_check_outcome_update_settings() {
        let disk_release = ReleaseInfo {
            tag_name: "v0.2.6".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6".to_string(),
            body: Some("Disk notes".to_string()),
            published_at: Some("2026-11-20T00:00:00Z".to_string()),
            assets: Vec::new(),
        };
        let loaded = UpdateSettings {
            version: 2,
            auto_check_updates: false,
            last_checked_epoch_secs: Some(1000),
            etag: Some("\"disk-etag\"".to_string()),
            cached_latest_release: Some(disk_release.clone()),
            skipped_version: Some("v0.2.6".to_string()),
        };

        // Case 1: user_edit_gen == 0 and empty live cache -> copies both user prefs and cache
        let mut live_clean = UpdateSettings::default();
        merge_loaded_update_settings(&mut live_clean, loaded.clone(), 0);
        assert_eq!(live_clean.version, 2);
        assert!(!live_clean.auto_check_updates);
        assert_eq!(live_clean.skipped_version.as_deref(), Some("v0.2.6"));
        assert_eq!(live_clean.last_checked_epoch_secs, Some(1000));
        assert_eq!(live_clean.etag.as_deref(), Some("\"disk-etag\""));
        assert_eq!(live_clean.cached_latest_release, Some(disk_release.clone()));

        // Case 2: user_edit_gen > 0 and live cache already populated by manual check ->
        // preserves live user edits AND live manual check cache
        let manual_release = ReleaseInfo {
            tag_name: "v0.2.7".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.7".to_string(),
            body: Some("Manual notes".to_string()),
            published_at: Some("2026-11-21T00:00:00Z".to_string()),
            assets: Vec::new(),
        };
        let mut live_edited = UpdateSettings {
            version: 1,
            auto_check_updates: true,
            last_checked_epoch_secs: Some(2000),
            etag: Some("\"manual-etag\"".to_string()),
            cached_latest_release: Some(manual_release.clone()),
            skipped_version: Some("v0.2.7".to_string()),
        };
        merge_loaded_update_settings(&mut live_edited, loaded.clone(), 1);
        assert_eq!(live_edited.version, 2);
        assert!(live_edited.auto_check_updates);
        assert_eq!(live_edited.skipped_version.as_deref(), Some("v0.2.7"));
        assert_eq!(live_edited.last_checked_epoch_secs, Some(2000));
        assert_eq!(live_edited.etag.as_deref(), Some("\"manual-etag\""));
        assert_eq!(
            live_edited.cached_latest_release,
            Some(manual_release.clone())
        );

        // Case 3: user_edit_gen > 0 with empty live cache -> preserves live user edits, adopts disk cache
        let mut live_edited_no_cache = UpdateSettings {
            version: 1,
            auto_check_updates: true,
            last_checked_epoch_secs: None,
            etag: None,
            cached_latest_release: None,
            skipped_version: None,
        };
        merge_loaded_update_settings(&mut live_edited_no_cache, loaded.clone(), 2);
        assert!(live_edited_no_cache.auto_check_updates);
        assert_eq!(live_edited_no_cache.skipped_version, None);
        assert_eq!(live_edited_no_cache.last_checked_epoch_secs, Some(1000));
        assert_eq!(live_edited_no_cache.etag.as_deref(), Some("\"disk-etag\""));
        assert_eq!(
            live_edited_no_cache.cached_latest_release,
            Some(disk_release)
        );

        // Case 4: user_edit_gen == 0 with already-populated manual check cache ->
        // loads disk user prefs without overwriting the live manual check cache
        let mut live_unmodified_with_cache = UpdateSettings {
            version: 1,
            auto_check_updates: true,
            last_checked_epoch_secs: Some(2500),
            etag: Some("\"live-manual-etag\"".to_string()),
            cached_latest_release: Some(manual_release.clone()),
            skipped_version: None,
        };
        merge_loaded_update_settings(&mut live_unmodified_with_cache, loaded, 0);
        assert_eq!(live_unmodified_with_cache.version, 2);
        assert!(!live_unmodified_with_cache.auto_check_updates);
        assert_eq!(
            live_unmodified_with_cache.skipped_version.as_deref(),
            Some("v0.2.6")
        );
        assert_eq!(
            live_unmodified_with_cache.last_checked_epoch_secs,
            Some(2500)
        );
        assert_eq!(
            live_unmodified_with_cache.etag.as_deref(),
            Some("\"live-manual-etag\"")
        );
        assert_eq!(
            live_unmodified_with_cache.cached_latest_release,
            Some(manual_release.clone())
        );

        // Case 5: merge_check_outcome_into_settings updates only HTTP cache fields, preserving user prefs
        let mut live_before_http = UpdateSettings {
            version: 7,
            auto_check_updates: false,
            last_checked_epoch_secs: Some(1000),
            etag: Some("\"old-etag\"".to_string()),
            cached_latest_release: None,
            skipped_version: Some("v0.2.6".to_string()),
        };
        let checked_snapshot = UpdateSettings {
            version: 1,
            auto_check_updates: true,
            last_checked_epoch_secs: Some(3000),
            etag: Some("\"new-etag\"".to_string()),
            cached_latest_release: Some(manual_release.clone()),
            skipped_version: None,
        };
        merge_check_outcome_into_settings(&mut live_before_http, checked_snapshot);
        assert_eq!(live_before_http.version, 7);
        assert!(!live_before_http.auto_check_updates);
        assert_eq!(live_before_http.skipped_version.as_deref(), Some("v0.2.6"));
        assert_eq!(live_before_http.last_checked_epoch_secs, Some(3000));
        assert_eq!(live_before_http.etag.as_deref(), Some("\"new-etag\""));
        assert_eq!(live_before_http.cached_latest_release, Some(manual_release));
    }

    #[test]
    fn test_p2a_3_semver_leading_zeros_etag_normalization_and_api_redirect_pinning() {
        // 1. SemVer leading-zero rejections vs valid single-digit zero / multi-digit non-zero components
        assert_eq!(parse_semver_core("0.0.0"), Some(SemVerCore(0, 0, 0)));
        assert_eq!(parse_semver_core("0.2.6"), Some(SemVerCore(0, 2, 6)));
        assert_eq!(parse_semver_core("1.10.20"), Some(SemVerCore(1, 10, 20)));
        for bad in [
            "v01.02.03",
            "01.0.0",
            "1.00.0",
            "1.2.03",
            "v0.02.6",
            "0.2.06",
            "00.0.1",
        ] {
            assert_eq!(parse_semver_core(bad), None, "expected None for {bad:?}");
        }

        // 2. sanitize_header_value & load_update_settings_from_path ETag normalization/rejection
        assert_eq!(
            sanitize_header_value(Some("  \"abc123\"  "), 256).as_deref(),
            Some("\"abc123\"")
        );
        assert_eq!(sanitize_header_value(Some("   "), 256), None);
        assert_eq!(sanitize_header_value(Some("étag"), 256), None);
        assert_eq!(sanitize_header_value(Some("abc\u{007f}"), 256), None);
        assert_eq!(sanitize_header_value(Some("\"abc\n\""), 256), None);
        let max_etag = "a".repeat(256);
        assert_eq!(
            sanitize_header_value(Some(&max_etag), 256).as_deref(),
            Some(max_etag.as_str())
        );
        let over_etag = "a".repeat(257);
        assert_eq!(sanitize_header_value(Some(&over_etag), 256), None);

        let dir = TempDir::new().unwrap();
        let settings_path = dir.path().join("update_settings.json");
        let valid_cached_release = ReleaseInfo {
            tag_name: "v0.2.6".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6".to_string(),
            body: None,
            published_at: None,
            assets: Vec::new(),
        };

        let padded_settings = UpdateSettings {
            version: UPDATE_SETTINGS_VERSION,
            etag: Some("  \"abc123\"  ".to_string()),
            cached_latest_release: Some(valid_cached_release.clone()),
            ..Default::default()
        };
        save_update_settings_to_path(&settings_path, &padded_settings).unwrap();
        let loaded_padded = load_update_settings_from_path(&settings_path);
        assert_eq!(loaded_padded.etag.as_deref(), Some("\"abc123\""));

        for bad_etag in ["étag".to_string(), "\"abc\r\n\"".to_string(), over_etag] {
            let poisoned_etag_settings = UpdateSettings {
                version: UPDATE_SETTINGS_VERSION,
                etag: Some(bad_etag.clone()),
                cached_latest_release: Some(valid_cached_release.clone()),
                ..Default::default()
            };
            save_update_settings_to_path(&settings_path, &poisoned_etag_settings).unwrap();
            let loaded = load_update_settings_from_path(&settings_path);
            assert_eq!(
                loaded.etag, None,
                "expected poisoned etag {bad_etag:?} to be stripped"
            );
            assert_eq!(
                loaded.cached_latest_release,
                Some(valid_cached_release.clone())
            );
        }

        // 3. validate_github_api_redirect_url host pinning, normalization, and rejection rules
        assert_eq!(
            validate_github_api_redirect_url(
                "https://api.github.com/repositories/1/releases/latest"
            ),
            Ok("https://api.github.com/repositories/1/releases/latest".to_string())
        );
        assert_eq!(
            validate_github_api_redirect_url(
                "HTTPS://API.GITHUB.COM/repositories/1/releases/latest"
            ),
            Ok("https://api.github.com/repositories/1/releases/latest".to_string())
        );
        assert_eq!(
            validate_github_api_redirect_url(
                "https://api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest?per_page=1"
            ),
            Ok(
                "https://api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest?per_page=1"
                    .to_string()
            )
        );
        assert_eq!(
            validate_github_api_redirect_url("/repos/hwanjongyu/LogAnalysis/releases/latest"),
            Ok("https://api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest".to_string())
        );

        let oversized_rel = format!("/{}", "a".repeat(MAX_RELEASE_URL_BYTES));
        let oversized_resolved_rel = format!("/{}", "a".repeat(MAX_RELEASE_URL_BYTES - 10));
        for bad_url in [
            "",
            "http://api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest",
            "https://github.com/hwanjongyu/LogAnalysis/releases/latest",
            "https://evil.com/repos/hwanjongyu/LogAnalysis/releases/latest",
            "//evil.com/repos/hwanjongyu/LogAnalysis/releases/latest",
            "https://user@api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest",
            "https://api.github.com:8443/repos/hwanjongyu/LogAnalysis/releases/latest",
            "https://api.github.com:443/repos/hwanjongyu/LogAnalysis/releases/latest",
            "https://api.github.com/repos/hwanjongyu/LogAnalysis/releases/latest#frag",
            "/repos/hwanjongyu/LogAnalysis/releases/latest#frag",
            r"https://api.github.com/repos\hwanjongyu/LogAnalysis/releases/latest",
            r"/repos\evil",
            "https://api.github.com/repos/./releases/latest",
            "https://api.github.com/repos/../releases/latest",
            "/repos/%2e/releases/latest",
            "/repos/%2E%2e/releases/latest",
            "/repos/.%2e/releases/latest",
            "/repos/%2e./releases/latest",
            "https://api.github.com",
            " https://api.github.com/repositories/1/releases/latest",
            "https://api.github.com/repositories/1\n/releases/latest",
            "https://api.github.com/repositories/é",
            &oversized_rel,
            &oversized_resolved_rel,
        ] {
            assert!(
                matches!(
                    validate_github_api_redirect_url(bad_url),
                    Err(UpdateError::InvalidUrl(_))
                ),
                "expected InvalidUrl for {bad_url:?}"
            );
        }
    }

    struct SplitMix64 {
        state: u64,
    }

    impl SplitMix64 {
        fn new(seed: u64) -> Self {
            Self { state: seed }
        }

        fn next_u64(&mut self) -> u64 {
            self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn next_usize(&mut self, bound: usize) -> usize {
            if bound == 0 {
                0
            } else {
                (self.next_u64() % (bound as u64)) as usize
            }
        }

        fn gen_url_like_string(&mut self) -> String {
            const PREFIXES: &[&str] = &[
                "",
                "https://github.com/hwanjongyu/LogAnalysis/releases",
                "https://github.com/hwanjongyu/LogAnalysis/releases/tag/",
                "https://github.com/hwanjongyu/LogAnalysis/releases/download/",
                "https://api.github.com/",
                "https://api.github.com:443/",
                "https://user@api.github.com/",
                "http://github.com/",
                "file:///",
                "//evil.com/",
                "/repos/hwanjongyu/LogAnalysis/",
            ];
            const TOKENS: &[&str] = &[
                "v0.2.6",
                "v1.2.3",
                "latest",
                ".",
                "..",
                "%2e",
                "%2E%2e",
                "?q=1",
                "#frag",
                "\\",
                "/",
                "LogAnalysis.zip",
                " ",
                "\n",
                "\0",
                "é",
                "a",
                "01",
            ];
            let mut s = PREFIXES[self.next_usize(PREFIXES.len())].to_string();
            let count = self.next_usize(6);
            for _ in 0..count {
                s.push_str(TOKENS[self.next_usize(TOKENS.len())]);
            }
            s
        }

        fn gen_tag_like_string(&mut self) -> String {
            const PARTS: &[&str] = &[
                "",
                "v",
                "V",
                "vv",
                "0",
                "01",
                "1",
                "2",
                "10",
                "99999999999999999999999",
                ".",
                "-rc.1",
                "+build.42",
                "+é",
                " ",
                "\t",
                "\n",
                "\0",
                "a",
            ];
            let count = self.next_usize(7);
            let mut s = String::new();
            for _ in 0..count {
                s.push_str(PARTS[self.next_usize(PARTS.len())]);
            }
            s
        }
    }

    #[test]
    fn prop_validate_release_url_invariants() {
        const SEED: u64 = 0xD1E2_F3A4_B5C6_1001;
        const ITERATIONS: usize = 1_000;
        let mut rng = SplitMix64::new(SEED);

        for iter in 0..ITERATIONS {
            let input = rng.gen_url_like_string();
            if let Ok(url) = validate_release_url(&input) {
                assert!(
                    url.len() <= MAX_RELEASE_URL_BYTES,
                    "seed={SEED:#x} iter={iter}: url too long for {input:?}"
                );
                assert!(
                    url.starts_with(ALLOWED_RELEASE_URL_PREFIX),
                    "seed={SEED:#x} iter={iter}: bad prefix {url:?} for {input:?}"
                );
                assert!(
                    !url.chars().any(|c| c.is_whitespace() || c.is_control()),
                    "seed={SEED:#x} iter={iter}: whitespace/control in {url:?}"
                );
                assert!(
                    !url.contains(['%', '?', '#', '\\']),
                    "seed={SEED:#x} iter={iter}: disallowed char in {url:?}"
                );
                assert!(
                    !url.split('/').any(|seg| seg == "." || seg == ".."),
                    "seed={SEED:#x} iter={iter}: traversal segment in {url:?}"
                );
            }
        }
    }

    #[test]
    fn prop_validate_github_api_redirect_url_invariants() {
        const SEED: u64 = 0xD1E2_F3A4_B5C6_1002;
        const ITERATIONS: usize = 1_000;
        let mut rng = SplitMix64::new(SEED);

        for iter in 0..ITERATIONS {
            let input = rng.gen_url_like_string();
            if let Ok(resolved) = validate_github_api_redirect_url(&input) {
                assert!(
                    resolved.is_ascii() && resolved.len() <= MAX_RELEASE_URL_BYTES,
                    "seed={SEED:#x} iter={iter}: invalid ASCII/length {resolved:?}"
                );
                assert!(
                    resolved.starts_with("https://api.github.com/"),
                    "seed={SEED:#x} iter={iter}: unpinned origin {resolved:?}"
                );
                assert!(
                    !resolved
                        .bytes()
                        .any(|b| b.is_ascii_whitespace() || b.is_ascii_control()),
                    "seed={SEED:#x} iter={iter}: whitespace/control in {resolved:?}"
                );
                assert!(
                    !resolved.contains(['#', '\\']),
                    "seed={SEED:#x} iter={iter}: fragment/backslash in {resolved:?}"
                );
                let (path, _) = resolved.split_once('?').unwrap_or((&resolved, ""));
                assert!(
                    !path.split('/').any(|seg| {
                        let decoded = seg.replace("%2e", ".").replace("%2E", ".");
                        decoded == "." || decoded == ".."
                    }),
                    "seed={SEED:#x} iter={iter}: traversal segment in {resolved:?}"
                );
            }
        }
    }

    #[test]
    fn prop_parse_semver_core_invariants() {
        const SEED: u64 = 0xD1E2_F3A4_B5C6_1003;
        const ITERATIONS: usize = 1_000;
        let mut rng = SplitMix64::new(SEED);

        for iter in 0..ITERATIONS {
            let input = rng.gen_tag_like_string();
            if let Some(SemVerCore(maj, min, pat)) = parse_semver_core(&input) {
                assert_eq!(
                    parse_semver_core(&format!("v{maj}.{min}.{pat}")),
                    Some(SemVerCore(maj, min, pat)),
                    "seed={SEED:#x} iter={iter}: roundtrip failed for {input:?}"
                );
                assert!(
                    !input.chars().any(|c| c.is_whitespace() || c.is_control()),
                    "seed={SEED:#x} iter={iter}: whitespace/control in {input:?}"
                );
                let stripped = input
                    .strip_prefix('v')
                    .or_else(|| input.strip_prefix('V'))
                    .unwrap_or(&input);
                assert!(
                    !stripped.contains('-'),
                    "seed={SEED:#x} iter={iter}: unexpected '-' in {input:?}"
                );
            }
        }
    }
}
