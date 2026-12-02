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

pub(super) fn fetch_fallback_redirect_release_with(
    agent: &ureq::Agent,
    web_latest_url: &str,
    user_agent: &str,
) -> Result<ReleaseInfo, UpdateError> {
    let head_resp = agent
        .head(web_latest_url)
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
        .get(web_latest_url)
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

pub(super) fn check_github_latest_release_with(
    agent: &ureq::Agent,
    api_latest_url: &str,
    web_latest_url: &str,
    api_origin_override: Option<&str>,
    mut settings: UpdateSettings,
    current_version: &str,
    now_epoch_secs: u64,
) -> Result<(UpdateSettings, UpdateCheckState), UpdateError> {
    let user_agent = format!("LogAnalysis/{current_version}");
    let conditional_etag = build_conditional_etag(&settings).map(str::to_string);
    let mut current_url = api_latest_url.to_string();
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
                let fallback_release =
                    fetch_fallback_redirect_release_with(agent, web_latest_url, &user_agent)?;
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
                let validated = validate_github_api_redirect_url(&loc)?;
                current_url = match api_origin_override {
                    Some(origin) => {
                        if let Some(rest) = validated.strip_prefix("https://api.github.com") {
                            format!("{origin}{rest}")
                        } else {
                            validated
                        }
                    }
                    None => validated,
                };
                redirect_hop += 1;
            }
            code => return Err(UpdateError::HttpStatus(code)),
        }
    }
}

/// Executes a blocking GitHub latest-release check (must run inside a background executor).
pub fn check_github_latest_release(
    settings: UpdateSettings,
    current_version: &str,
    timeout: Duration,
    now_epoch_secs: u64,
) -> Result<(UpdateSettings, UpdateCheckState), UpdateError> {
    let agent = build_ureq_agent(timeout, 0)?;
    check_github_latest_release_with(
        &agent,
        GITHUB_API_LATEST_URL,
        GITHUB_WEB_LATEST_URL,
        None,
        settings,
        current_version,
        now_epoch_secs,
    )
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    use super::{
        apply_fallback_release_to_settings, check_github_latest_release_with,
        MAX_FALLBACK_BODY_DRAIN_BYTES,
    };
    use crate::workspace::updater::model::{
        ReleaseInfo, UpdateCheckState, UpdateError, UpdateSettings, MAX_GITHUB_RESPONSE_BYTES,
    };

    #[derive(Clone, Debug)]
    struct RecordedRequest {
        method: String,
        target: String,
        headers: Vec<(String, String)>,
    }

    impl RecordedRequest {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }
    }

    struct MockHttpResponse {
        status_line: &'static str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        send_body: bool,
    }

    impl MockHttpResponse {
        fn new(
            status_line: &'static str,
            headers: Vec<(&str, &str)>,
            body: Vec<u8>,
            send_body: bool,
        ) -> Self {
            Self {
                status_line,
                headers: headers
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                body,
                send_body,
            }
        }
    }

    fn build_test_http_agent(timeout: Duration) -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .https_only(false)
            .max_redirects(0)
            .build()
            .into()
    }

    fn spawn_mock_http_server(
        responses: Vec<MockHttpResponse>,
    ) -> (String, thread::JoinHandle<Vec<RecordedRequest>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock http listener");
        let addr = listener.local_addr().expect("mock listener local_addr");
        let origin = format!("http://{addr}");

        let handle = thread::spawn(move || {
            let mut recorded = Vec::with_capacity(responses.len());
            for resp in responses {
                let (mut stream, _) = listener.accept().expect("accept mock connection");
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("set read timeout");

                let mut req_bytes = Vec::new();
                let mut chunk = [0u8; 1024];
                loop {
                    let n = stream.read(&mut chunk).expect("read mock request");
                    assert!(n > 0, "client closed before completing HTTP headers");
                    req_bytes.extend_from_slice(&chunk[..n]);
                    if req_bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }

                let header_end = req_bytes
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .expect("header terminator");
                let req_text = String::from_utf8_lossy(&req_bytes[..header_end]);
                let mut lines = req_text.split("\r\n");
                let request_line = lines.next().expect("HTTP request line");
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or_default().to_string();
                let target = parts.next().unwrap_or_default().to_string();
                let headers = lines
                    .filter_map(|line| {
                        line.split_once(':')
                            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                    })
                    .collect();
                recorded.push(RecordedRequest {
                    method,
                    target,
                    headers,
                });

                let mut raw_resp = format!("HTTP/1.1 {}\r\n", resp.status_line).into_bytes();
                for (k, v) in &resp.headers {
                    raw_resp.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
                }
                raw_resp.extend_from_slice(
                    format!(
                        "Content-Length: {}\r\nConnection: close\r\n\r\n",
                        resp.body.len()
                    )
                    .as_bytes(),
                );
                if resp.send_body {
                    raw_resp.extend_from_slice(&resp.body);
                }

                stream.write_all(&raw_resp).expect("write mock response");
                stream.flush().expect("flush mock response");
            }
            recorded
        });

        (origin, handle)
    }

    fn release_json(tag: &str, body: &str) -> Vec<u8> {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/hwanjongyu/LogAnalysis/releases/tag/{tag}","body":"{body}","published_at":"2026-12-01T00:00:00Z","draft":false,"prerelease":false,"assets":[]}}"#
        )
        .into_bytes()
    }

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

    #[test]
    fn test_http_200_ok_captures_trimmed_etag_and_returns_update_available() {
        let (origin, server) = spawn_mock_http_server(vec![MockHttpResponse::new(
            "200 OK",
            vec![
                ("Content-Type", "application/json"),
                ("ETag", "  \"v027-etag\"  "),
            ],
            release_json("v0.2.7", "Bug fixes"),
            true,
        )]);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let api_url = format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest");
        let web_url = format!("{origin}/hwanjongyu/LogAnalysis/releases/latest");

        let (updated, state) = check_github_latest_release_with(
            &agent,
            &api_url,
            &web_url,
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            12_345,
        )
        .expect("200 OK release check should succeed");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, "GET");
        assert_eq!(
            reqs[0].target,
            "/repos/hwanjongyu/LogAnalysis/releases/latest"
        );
        assert_eq!(
            reqs[0].header("Accept"),
            Some("application/vnd.github+json")
        );
        assert_eq!(reqs[0].header("X-GitHub-Api-Version"), Some("2022-11-28"));
        assert_eq!(updated.last_checked_epoch_secs, Some(12_345));
        assert_eq!(updated.etag.as_deref(), Some("\"v027-etag\""));
        assert!(matches!(
            state,
            UpdateCheckState::UpdateAvailable(ref info) if info.tag_name == "v0.2.7"
        ));
    }

    #[test]
    fn test_http_304_sends_if_none_match_and_returns_cached_up_to_date() {
        let (origin, server) = spawn_mock_http_server(vec![MockHttpResponse::new(
            "304 Not Modified",
            vec![],
            Vec::new(),
            false,
        )]);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let api_url = format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest");
        let web_url = format!("{origin}/hwanjongyu/LogAnalysis/releases/latest");

        let cached = ReleaseInfo {
            tag_name: "v0.2.6".to_string(),
            html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.6".to_string(),
            body: Some("Cached notes".to_string()),
            published_at: Some("2026-11-20T00:00:00Z".to_string()),
            assets: Vec::new(),
        };
        let initial_settings = UpdateSettings {
            etag: Some("\"v026-etag\"".to_string()),
            cached_latest_release: Some(cached.clone()),
            ..Default::default()
        };

        let (updated, state) = check_github_latest_release_with(
            &agent,
            &api_url,
            &web_url,
            Some(&origin),
            initial_settings,
            "0.2.6",
            22_222,
        )
        .expect("304 check should succeed with cached release");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].header("If-None-Match"), Some("\"v026-etag\""));
        assert_eq!(updated.last_checked_epoch_secs, Some(22_222));
        assert_eq!(
            state,
            UpdateCheckState::UpToDate {
                checked_version: "0.2.6".to_string(),
                release: Some(cached),
            }
        );
    }

    #[test]
    fn test_http_valid_redirect_hops_follow_relative_and_pinned_api_origin() {
        let (origin, server) = spawn_mock_http_server(vec![
            MockHttpResponse::new(
                "302 Found",
                vec![("Location", "/repos/hwanjongyu/LogAnalysis/releases/v2")],
                Vec::new(),
                true,
            ),
            MockHttpResponse::new(
                "301 Moved Permanently",
                vec![(
                    "Location",
                    "https://api.github.com/repositories/42/releases/latest",
                )],
                Vec::new(),
                true,
            ),
            MockHttpResponse::new(
                "200 OK",
                vec![("Content-Type", "application/json")],
                release_json("v0.2.7", "Redirected OK"),
                true,
            ),
        ]);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let api_url = format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest");
        let web_url = format!("{origin}/hwanjongyu/LogAnalysis/releases/latest");

        let (_, state) = check_github_latest_release_with(
            &agent,
            &api_url,
            &web_url,
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            33_333,
        )
        .expect("valid redirects should resolve to 200 OK");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 3);
        assert_eq!(
            reqs[0].target,
            "/repos/hwanjongyu/LogAnalysis/releases/latest"
        );
        assert_eq!(reqs[1].target, "/repos/hwanjongyu/LogAnalysis/releases/v2");
        assert_eq!(reqs[2].target, "/repositories/42/releases/latest");
        assert!(matches!(
            state,
            UpdateCheckState::UpdateAvailable(ref info) if info.tag_name == "v0.2.7"
        ));
    }

    #[test]
    fn test_http_malicious_redirect_is_rejected_without_second_request() {
        let (origin, server) = spawn_mock_http_server(vec![MockHttpResponse::new(
            "302 Found",
            vec![("Location", "https://evil.com/latest")],
            Vec::new(),
            true,
        )]);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let api_url = format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest");
        let web_url = format!("{origin}/hwanjongyu/LogAnalysis/releases/latest");

        let err = check_github_latest_release_with(
            &agent,
            &api_url,
            &web_url,
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            44_444,
        )
        .expect_err("malicious redirect must be rejected");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 1);
        assert!(matches!(err, UpdateError::InvalidUrl(_)));
    }

    #[test]
    fn test_http_missing_redirect_location_returns_error() {
        let (origin, server) = spawn_mock_http_server(vec![MockHttpResponse::new(
            "302 Found",
            vec![],
            Vec::new(),
            true,
        )]);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let api_url = format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest");
        let web_url = format!("{origin}/hwanjongyu/LogAnalysis/releases/latest");

        let err = check_github_latest_release_with(
            &agent,
            &api_url,
            &web_url,
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            55_555,
        )
        .expect_err("302 without Location must fail");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 1);
        assert_eq!(err, UpdateError::MissingRedirectLocation);
    }

    #[test]
    fn test_http_more_than_five_redirects_returns_http_status_302() {
        let hops = (0..6)
            .map(|i| {
                let loc: &'static str = match i {
                    0 => "/hop1",
                    1 => "/hop2",
                    2 => "/hop3",
                    3 => "/hop4",
                    4 => "/hop5",
                    _ => "/hop6",
                };
                let mut resp = MockHttpResponse::new("302 Found", vec![], Vec::new(), true);
                resp.headers.push(("Location".to_string(), loc.to_string()));
                resp
            })
            .collect();
        let (origin, server) = spawn_mock_http_server(hops);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let api_url = format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest");
        let web_url = format!("{origin}/hwanjongyu/LogAnalysis/releases/latest");

        let err = check_github_latest_release_with(
            &agent,
            &api_url,
            &web_url,
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            66_666,
        )
        .expect_err("6 redirect hops must fail with HttpStatus(302)");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 6);
        assert_eq!(err, UpdateError::HttpStatus(302));
    }

    #[test]
    fn test_http_403_and_429_rate_limit_fallbacks() {
        // Case A: 403 -> HEAD 302 fallback
        let (origin_a, server_a) = spawn_mock_http_server(vec![
            MockHttpResponse::new("403 Forbidden", vec![], b"rate limited".to_vec(), true),
            MockHttpResponse::new(
                "302 Found",
                vec![(
                    "Location",
                    "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8",
                )],
                Vec::new(),
                false,
            ),
        ]);
        let agent = build_test_http_agent(Duration::from_secs(5));
        let (updated_a, state_a) = check_github_latest_release_with(
            &agent,
            &format!("{origin_a}/repos/hwanjongyu/LogAnalysis/releases/latest"),
            &format!("{origin_a}/hwanjongyu/LogAnalysis/releases/latest"),
            Some(&origin_a),
            UpdateSettings::default(),
            "0.2.6",
            77_001,
        )
        .expect("403 -> HEAD 302 fallback should succeed");
        let reqs_a = server_a.join().expect("join server A");
        assert_eq!(reqs_a.len(), 2);
        assert_eq!(reqs_a[0].method, "GET");
        assert_eq!(reqs_a[1].method, "HEAD");
        assert_eq!(updated_a.last_checked_epoch_secs, Some(77_001));
        assert!(matches!(
            state_a,
            UpdateCheckState::UpdateAvailable(ref info) if info.tag_name == "v0.2.8"
        ));

        // Case B: 429 -> HEAD 405 -> GET 302 (with drained body <= 16 KiB) + preserves richer cache when tag matches
        let body_4k = vec![b'x'; 4096];
        let (origin_b, server_b) = spawn_mock_http_server(vec![
            MockHttpResponse::new("429 Too Many Requests", vec![], b"slow down".to_vec(), true),
            MockHttpResponse::new("405 Method Not Allowed", vec![], Vec::new(), false),
            MockHttpResponse::new(
                "302 Found",
                vec![(
                    "Location",
                    "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8",
                )],
                body_4k,
                true,
            ),
        ]);
        let cached_settings = UpdateSettings {
            etag: Some("\"kept-etag\"".to_string()),
            cached_latest_release: Some(ReleaseInfo {
                tag_name: "v0.2.8".to_string(),
                html_url: "https://github.com/hwanjongyu/LogAnalysis/releases/tag/v0.2.8"
                    .to_string(),
                body: Some("Rich cached notes".to_string()),
                published_at: Some("2026-12-01T00:00:00Z".to_string()),
                assets: Vec::new(),
            }),
            ..Default::default()
        };
        let (updated_b, state_b) = check_github_latest_release_with(
            &agent,
            &format!("{origin_b}/repos/hwanjongyu/LogAnalysis/releases/latest"),
            &format!("{origin_b}/hwanjongyu/LogAnalysis/releases/latest"),
            Some(&origin_b),
            cached_settings,
            "0.2.6",
            77_002,
        )
        .expect("429 -> HEAD 405 -> GET 302 fallback should succeed");
        let reqs_b = server_b.join().expect("join server B");
        assert_eq!(reqs_b.len(), 3);
        assert_eq!(reqs_b[0].method, "GET");
        assert_eq!(reqs_b[1].method, "HEAD");
        assert_eq!(reqs_b[2].method, "GET");
        assert_eq!(updated_b.etag.as_deref(), Some("\"kept-etag\""));
        assert!(matches!(
            state_b,
            UpdateCheckState::UpdateAvailable(ref info)
                if info.tag_name == "v0.2.8" && info.body.as_deref() == Some("Rich cached notes")
        ));
    }

    #[test]
    fn test_http_oversized_200_body_returns_response_too_large() {
        let oversized = vec![b'a'; MAX_GITHUB_RESPONSE_BYTES + 1];
        let (origin, server) = spawn_mock_http_server(vec![MockHttpResponse::new(
            "200 OK",
            vec![("Content-Type", "application/json")],
            oversized,
            true,
        )]);
        let agent = build_test_http_agent(Duration::from_secs(5));

        let err = check_github_latest_release_with(
            &agent,
            &format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest"),
            &format!("{origin}/hwanjongyu/LogAnalysis/releases/latest"),
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            88_888,
        )
        .expect_err("oversized 200 body must return ResponseTooLarge");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 1);
        assert_eq!(err, UpdateError::ResponseTooLarge);
    }

    #[test]
    fn test_http_500_returns_http_status_500() {
        let (origin, server) = spawn_mock_http_server(vec![MockHttpResponse::new(
            "500 Internal Server Error",
            vec![],
            b"internal error".to_vec(),
            true,
        )]);
        let agent = build_test_http_agent(Duration::from_secs(5));

        let err = check_github_latest_release_with(
            &agent,
            &format!("{origin}/repos/hwanjongyu/LogAnalysis/releases/latest"),
            &format!("{origin}/hwanjongyu/LogAnalysis/releases/latest"),
            Some(&origin),
            UpdateSettings::default(),
            "0.2.6",
            99_999,
        )
        .expect_err("500 response must return HttpStatus(500)");

        let reqs = server.join().expect("join mock server");
        assert_eq!(reqs.len(), 1);
        assert_eq!(err, UpdateError::HttpStatus(500));
    }
}
