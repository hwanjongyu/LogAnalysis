use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use super::model::{
    build_conditional_etag, classify_release_against_current, parse_github_release_json,
    parse_redirect_location_release, parse_semver_core, resolve_check_outcome_from_304,
    sanitize_header_value, validate_github_api_redirect_url, ReleaseInfo, UpdateCheckState,
    UpdateError, UpdateSettings, GITHUB_API_LATEST_URL, GITHUB_WEB_LATEST_URL,
    MAX_GITHUB_RESPONSE_BYTES,
};

/// Maximum bytes drained from the non-API fallback `GET` response body.
const MAX_FALLBACK_BODY_DRAIN_BYTES: usize = 16 * 1024;

fn build_ureq_agent(timeout: Duration, max_redirects: u32) -> Result<ureq::Agent, UpdateError> {
    let cert_result = rustls_native_certs::load_native_certs();
    let certs: Vec<ureq::tls::Certificate<'static>> = cert_result
        .certs
        .into_iter()
        .map(|c| ureq::tls::Certificate::from_der(c.as_ref()).to_owned())
        .collect();
    if certs.is_empty() {
        return Err(UpdateError::TlsUnavailable);
    }

    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls_config = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::Specific(Arc::new(certs)))
        .unversioned_rustls_crypto_provider(crypto)
        .build();

    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .https_only(true)
        .max_redirects(max_redirects)
        .tls_config(tls_config)
        .build();

    Ok(config.into())
}

fn read_bounded_body(
    response: &mut ureq::http::Response<ureq::Body>,
    max_bytes: usize,
) -> Result<Vec<u8>, UpdateError> {
    let mut buf = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    if buf.len() > max_bytes {
        return Err(UpdateError::ResponseTooLarge);
    }
    Ok(buf)
}

fn fetch_fallback_redirect_release(
    timeout: Duration,
    user_agent: &str,
) -> Result<ReleaseInfo, UpdateError> {
    let agent = build_ureq_agent(timeout, 0)?;

    let head_resp = agent
        .head(GITHUB_WEB_LATEST_URL)
        .header("User-Agent", user_agent)
        .call()
        .map_err(|e| UpdateError::Network(e.to_string()))?;

    let head_status = head_resp.status().as_u16();
    let head_location = head_resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    if matches!(head_status, 301 | 302 | 303 | 307 | 308) {
        if let Some(loc) = head_location {
            return parse_redirect_location_release(&loc);
        }
    }

    if head_status != 405 && head_location.is_some() {
        return Err(UpdateError::HttpStatus(head_status));
    }

    let mut get_resp = agent
        .get(GITHUB_WEB_LATEST_URL)
        .header("User-Agent", user_agent)
        .call()
        .map_err(|e| UpdateError::Network(e.to_string()))?;

    let get_status = get_resp.status().as_u16();
    let get_location = get_resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    // Drain at most 16 KiB cleanly before dropping the body.
    let mut drain_buf = [0u8; 4096];
    let mut reader = get_resp
        .body_mut()
        .as_reader()
        .take(MAX_FALLBACK_BODY_DRAIN_BYTES as u64);
    while matches!(reader.read(&mut drain_buf), Ok(n) if n > 0) {}

    if !matches!(get_status, 301 | 302 | 303 | 307 | 308) {
        return Err(UpdateError::HttpStatus(get_status));
    }
    let Some(loc) = get_location else {
        return Err(UpdateError::MissingRedirectLocation);
    };
    parse_redirect_location_release(&loc)
}

/// Applies the result of a fallback release lookup while preserving richer cached API data/ETag.
pub fn apply_fallback_release_to_settings(
    settings: &mut UpdateSettings,
    fallback_release: ReleaseInfo,
    current_version: &str,
    now_epoch_secs: u64,
) -> UpdateCheckState {
    settings.last_checked_epoch_secs = Some(now_epoch_secs);

    let effective_release = match settings.cached_latest_release.as_ref() {
        Some(existing)
            if parse_semver_core(&existing.tag_name)
                == parse_semver_core(&fallback_release.tag_name)
                && (existing.body.is_some() || !existing.assets.is_empty()) =>
        {
            existing.clone()
        }
        _ => {
            settings.cached_latest_release = Some(fallback_release.clone());
            fallback_release
        }
    };

    classify_release_against_current(effective_release, current_version)
}

/// Executes a blocking GitHub latest-release check (must run inside a background executor).
pub fn check_github_latest_release(
    mut settings: UpdateSettings,
    current_version: &str,
    timeout: Duration,
    now_epoch_secs: u64,
) -> Result<(UpdateSettings, UpdateCheckState), UpdateError> {
    let user_agent = format!("LogAnalysis/{current_version}");
    let agent = build_ureq_agent(timeout, 0)?;
    let conditional_etag = build_conditional_etag(&settings).map(str::to_string);
    let mut current_url = GITHUB_API_LATEST_URL.to_string();
    let mut redirect_hop = 0usize;

    loop {
        let mut req = agent
            .get(&current_url)
            .header("User-Agent", &user_agent)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");

        if let Some(etag) = conditional_etag.as_deref() {
            req = req.header("If-None-Match", etag);
        }

        let mut response = req
            .call()
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        let status = response.status().as_u16();

        match status {
            200 => {
                let new_etag = sanitize_header_value(
                    response.headers().get("etag").and_then(|v| v.to_str().ok()),
                    256,
                );
                let bytes = read_bounded_body(&mut response, MAX_GITHUB_RESPONSE_BYTES)?;
                let release = parse_github_release_json(&bytes)?;
                settings.last_checked_epoch_secs = Some(now_epoch_secs);
                settings.etag = new_etag;
                settings.cached_latest_release = Some(release.clone());
                let state = classify_release_against_current(release, current_version);
                return Ok((settings, state));
            }
            304 => {
                let state =
                    resolve_check_outcome_from_304(&mut settings, current_version, now_epoch_secs)?;
                return Ok((settings, state));
            }
            403 | 429 => {
                let fallback_release = fetch_fallback_redirect_release(timeout, &user_agent)?;
                let state = apply_fallback_release_to_settings(
                    &mut settings,
                    fallback_release,
                    current_version,
                    now_epoch_secs,
                );
                return Ok((settings, state));
            }
            301 | 302 | 303 | 307 | 308 => {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                drop(response);
                if redirect_hop >= 5 {
                    return Err(UpdateError::HttpStatus(status));
                }
                let Some(loc) = location else {
                    return Err(UpdateError::MissingRedirectLocation);
                };
                current_url = validate_github_api_redirect_url(&loc)?;
                redirect_hop += 1;
            }
            code => return Err(UpdateError::HttpStatus(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_fallback_release_to_settings, MAX_FALLBACK_BODY_DRAIN_BYTES};
    use crate::workspace::updater::model::{ReleaseInfo, UpdateCheckState, UpdateSettings};

    #[test]
    fn test_apply_fallback_release_to_settings_preserves_richer_cache() {
        assert_eq!(MAX_FALLBACK_BODY_DRAIN_BYTES, 16 * 1024);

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
        let fallback = ReleaseInfo {
            tag_name: "v0.2.6".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6".to_string(),
            body: None,
            published_at: None,
            assets: Vec::new(),
        };
        let state = apply_fallback_release_to_settings(&mut settings, fallback, "0.2.5", 9000);
        assert_eq!(settings.etag.as_deref(), Some("\"api-etag\""));
        assert_eq!(settings.last_checked_epoch_secs, Some(9000));
        assert!(matches!(
            state,
            UpdateCheckState::UpdateAvailable(info) if info.body.as_deref() == Some("Rich notes")
        ));

        // Different newer tag replaces cached_latest_release with fallback
        let newer = ReleaseInfo {
            tag_name: "v0.2.7".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.7".to_string(),
            body: None,
            published_at: None,
            assets: Vec::new(),
        };
        let state2 =
            apply_fallback_release_to_settings(&mut settings, newer.clone(), "0.2.6", 9100);
        assert_eq!(settings.cached_latest_release, Some(newer.clone()));
        assert_eq!(state2, UpdateCheckState::UpdateAvailable(newer));
    }
}
