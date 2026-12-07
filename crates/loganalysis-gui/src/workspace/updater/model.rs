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
#[path = "model_tests.rs"]
mod tests;
