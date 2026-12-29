use crate::providers::moviebox::crypto::{
    DEFAULT_VIEWER_ADDRESS, build_signed_headers_with_viewer, minimal_client_info_and_ua,
    random_hex, random_uuid,
};
use crate::providers::moviebox::session::{
    MovieBoxSession, clear_persisted_session, load_persisted_session, save_session,
};
use reqwest::Response;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

const HOST_POOL: &[&str] = &[
    "https://api6.aoneroom.com",
    "https://api5.aoneroom.com",
    "https://api4.aoneroom.com",
    "https://api4sg.aoneroom.com",
    "https://api3.aoneroom.com",
    "https://api6sg.aoneroom.com",
    "https://api.inmoviebox.com",
];

const RETRY_STATUS_CODES: &[u16] = &[406, 407, 429, 500, 502, 503, 504];

fn viewer_address_attempts(
    prefer_withheld: bool,
    use_minimal_identity: bool,
) -> [Option<&'static str>; 2] {
    if prefer_withheld || use_minimal_identity {
        [Some(DEFAULT_VIEWER_ADDRESS), None]
    } else {
        [None, Some(DEFAULT_VIEWER_ADDRESS)]
    }
}

fn tv_client_info() -> String {
    format!(
        r#"{{"device_id":"{}","os_version":"13","gaid":"{}","package_name":"com.community.mbox.tv","version_code":50040023}}"#,
        random_hex(32),
        random_uuid()
    )
}

#[derive(thiserror::Error, Debug)]
pub enum ScraperError {
    #[error("Reqwest error: {0}")]
    Reqwest(#[from] reqwest::Error),
    #[error("API error status: {0}")]
    ApiStatus(u16),
    #[error("All hosts exhausted")]
    HostsExhausted,
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Missing expected token")]
    MissingToken,
}

#[derive(Clone)]
pub struct MovieBoxClient {
    client: reqwest::Client,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_base_idx: Arc<AtomicUsize>,
    prefer_withheld_viewer: Arc<AtomicBool>,
    user_agent: String,
    client_info: String,
    minimal_user_agent: String,
    minimal_client_info: String,
    spoofed_ip: String,
}

impl Default for MovieBoxClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MovieBoxClient {
    pub fn new() -> Self {
        let client = crate::net::build_http_client(|| {
            crate::net::http_client_builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(12))
                .connect_timeout(std::time::Duration::from_secs(3))
                .tcp_keepalive(std::time::Duration::from_secs(30))
                .pool_idle_timeout(std::time::Duration::from_secs(90))
                .pool_max_idle_per_host(4)
        });

        let (user_agent, client_info) =
            crate::providers::moviebox::crypto::generate_client_info_and_ua();
        let (minimal_user_agent, minimal_client_info) = minimal_client_info_and_ua(&client_info);
        let spoofed_ip = crate::providers::moviebox::crypto::random_spoofed_ip();

        Self {
            client,
            session: Arc::new(RwLock::new(None)),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            prefer_withheld_viewer: Arc::new(AtomicBool::new(false)),
            user_agent,
            client_info,
            minimal_user_agent,
            minimal_client_info,
            spoofed_ip,
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    fn request_identity(&self, use_minimal_identity: bool) -> (&str, &str) {
        if use_minimal_identity {
            (&self.minimal_user_agent, &self.minimal_client_info)
        } else {
            (&self.user_agent, &self.client_info)
        }
    }

    pub async fn init(&self) -> Result<(), ScraperError> {
        self.ensure_session().await.map(|_| ())
    }

    pub async fn ensure_session(&self) -> Result<String, ScraperError> {
        if let Some(session) = self
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if session.is_valid() {
                return Ok(session.token.clone());
            }
        }

        if let Some(persisted) = load_persisted_session() {
            if persisted.is_valid() {
                let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
                *write_guard = Some(persisted.clone());
                return Ok(persisted.token);
            }
        }

        let _guard = self.init_lock.lock().await;

        if let Some(session) = self
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if session.is_valid() {
                return Ok(session.token.clone());
            }
        }

        let session = self.fetch_fresh_session().await?;
        let token = session.token.clone();

        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        *write_guard = Some(session.clone());
        save_session(&session);

        Ok(token)
    }

    async fn fetch_fresh_session(&self) -> Result<MovieBoxSession, ScraperError> {
        let path = "/wefeed-mobile-bff/user-api/visitor-login";
        let body_str = "{}";
        let val = self
            .request_hosts("POST", path, Some(body_str), None, false)
            .await?;

        let token = val
            .get("token")
            .and_then(|t| t.as_str())
            .filter(|t| !t.trim().is_empty())
            .ok_or(ScraperError::MissingToken)?;

        let explicit_uid = val.get("uid").or_else(|| val.get("userId")).and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        });

        Ok(MovieBoxSession::from_token_and_payload(
            token.to_string(),
            explicit_uid,
        ))
    }

    pub fn invalidate_session(&self) {
        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        *write_guard = None;
        drop(write_guard);
        clear_persisted_session();
    }

    fn invalidate_if_matches(&self, sent_token: &str) {
        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        let still_current = write_guard.as_ref().is_some_and(|s| s.token == sent_token);
        if still_current {
            *write_guard = None;
        }
        drop(write_guard);
        if still_current {
            clear_persisted_session();
        }
    }

    async fn absorb_x_user(&self, headers: &reqwest::header::HeaderMap) {
        let Some(x_user_val) = headers.get("x-user") else {
            return;
        };
        let Ok(x_user_str) = x_user_val.to_str() else {
            return;
        };
        let Ok(json): Result<Value, _> = serde_json::from_str(x_user_str) else {
            return;
        };
        let Some(token) = json.get("token").and_then(|t| t.as_str()) else {
            return;
        };
        if !token.is_empty() {
            {
                let guard = self.session.read().unwrap_or_else(|e| e.into_inner());
                if guard.as_ref().is_some_and(|s| s.token == token) {
                    return;
                }
            }
            let uid = json
                .get("uid")
                .or_else(|| json.get("userId"))
                .and_then(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                });
            let session = MovieBoxSession::from_token_and_payload(token.to_string(), uid);
            let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
            let stale = match (&*write_guard, session.expires_at) {
                (Some(current), Some(new_exp)) => {
                    current.expires_at.is_some_and(|cur| new_exp < cur)
                }
                _ => false,
            };
            if stale {
                return;
            }
            *write_guard = Some(session.clone());
            drop(write_guard);
            save_session(&session);
        }
    }

    pub async fn get(&self, path_and_query: &str) -> Result<Value, ScraperError> {
        self.request("GET", path_and_query, None).await
    }

    pub async fn get_with_minimal_identity(
        &self,
        path_and_query: &str,
    ) -> Result<Value, ScraperError> {
        self.request_with_identity("GET", path_and_query, None, true)
            .await
    }

    pub async fn get_with_minimal_viewer(
        &self,
        path_and_query: &str,
        viewer_address: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let token = self.ensure_session().await?;
        match self
            .request_hosts_with_viewer(
                "GET",
                path_and_query,
                None,
                Some(&token),
                viewer_address,
                true,
            )
            .await
        {
            Err(ScraperError::ApiStatus(403)) => {
                self.invalidate_if_matches(&token);
                let fresh_token = self.ensure_session().await?;
                self.request_hosts_with_viewer(
                    "GET",
                    path_and_query,
                    None,
                    Some(&fresh_token),
                    viewer_address,
                    true,
                )
                .await
            }
            result => result,
        }
    }

    pub async fn get_tv_play_info(&self, path_and_query: &str) -> Result<Value, ScraperError> {
        let info = tv_client_info();
        let login_url = "https://tv.aoneroom.com/wefeed-tv-bff/user/visitor-login";
        let login_val = self
            .tv_request("POST", login_url, Some("{}"), None, &info)
            .await?;
        let token = login_val
            .get("token")
            .and_then(|t| t.as_str())
            .filter(|t| !t.trim().is_empty())
            .ok_or(ScraperError::MissingToken)?;
        let url = format!("https://tv.aoneroom.com{path_and_query}");
        self.tv_request("GET", &url, None, Some(token), &info).await
    }

    async fn tv_request(
        &self,
        method: &str,
        url: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
        client_info: &str,
    ) -> Result<Value, ScraperError> {
        let headers = build_signed_headers_with_viewer(
            method,
            url,
            body,
            auth_token,
            &self.user_agent,
            client_info,
            "unknown",
            None,
        );
        let mut builder = match method {
            "POST" => self.client.post(url),
            _ => self.client.get(url),
        };
        builder = builder.headers(headers);
        if let Some(b) = body {
            builder = builder.body(b.to_string());
        }
        let resp = builder.send().await?;
        self.parse_response(resp).await
    }

    pub async fn post(&self, path_and_query: &str, body: &Value) -> Result<Value, ScraperError> {
        let body_str = serde_json::to_string(body)?;
        self.request("POST", path_and_query, Some(&body_str)).await
    }

    async fn request(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
    ) -> Result<Value, ScraperError> {
        self.request_with_identity(method, path_and_query, body, false)
            .await
    }

    async fn request_with_identity(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        use_minimal_identity: bool,
    ) -> Result<Value, ScraperError> {
        let token = self.ensure_session().await?;

        match self
            .request_hosts(
                method,
                path_and_query,
                body,
                Some(&token),
                use_minimal_identity,
            )
            .await
        {
            Err(ScraperError::ApiStatus(401 | 403)) => {
                self.invalidate_if_matches(&token);
                let fresh_token = self.ensure_session().await?;
                self.request_hosts(
                    method,
                    path_and_query,
                    body,
                    Some(&fresh_token),
                    use_minimal_identity,
                )
                .await
            }
            result => result,
        }
    }

    async fn request_hosts(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
        use_minimal_identity: bool,
    ) -> Result<Value, ScraperError> {
        let prefer_withheld = self.prefer_withheld_viewer.load(Ordering::Relaxed);
        let mut last_error = None;
        for viewer_address in viewer_address_attempts(prefer_withheld, use_minimal_identity) {
            match self
                .request_hosts_with_viewer(
                    method,
                    path_and_query,
                    body,
                    auth_token,
                    viewer_address,
                    use_minimal_identity,
                )
                .await
            {
                Ok(val) => {
                    if !use_minimal_identity {
                        let used_withheld = viewer_address.is_some();
                        if used_withheld != prefer_withheld {
                            self.prefer_withheld_viewer
                                .store(used_withheld, Ordering::Relaxed);
                        }
                    }
                    return Ok(val);
                }
                Err(error @ ScraperError::ApiStatus(403)) => last_error = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last_error.unwrap_or(ScraperError::ApiStatus(403)))
    }

    async fn request_hosts_with_viewer(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
        viewer_address: Option<&str>,
        use_minimal_identity: bool,
    ) -> Result<Value, ScraperError> {
        let start_idx = self.active_base_idx.load(Ordering::Relaxed);
        let mut backoff_ms: u64 = 50;

        for i in 0..HOST_POOL.len() {
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                backoff_ms = 50;
            }
            let idx = (start_idx + i) % HOST_POOL.len();
            let base = HOST_POOL[idx];
            let url = format!("{}{}", base, path_and_query);

            let (request_user_agent, request_client_info) =
                self.request_identity(use_minimal_identity);
            let headers = build_signed_headers_with_viewer(
                method,
                &url,
                body,
                auth_token,
                request_user_agent,
                request_client_info,
                &self.spoofed_ip,
                viewer_address,
            );

            let mut builder = match method {
                "POST" => self.client.post(&url),
                _ => self.client.get(&url),
            };

            builder = builder.headers(headers);
            if let Some(b) = body {
                builder = builder.body(b.to_string());
            }

            match builder.send().await {
                Ok(resp) => {
                    self.absorb_x_user(resp.headers()).await;
                    let status = resp.status().as_u16();

                    if resp.status().is_redirection() {
                        log::warn!(
                            "moviebox host {idx} returned redirect {status}: {}",
                            crate::logging::sanitize_url(&url)
                        );
                        self.active_base_idx
                            .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                        continue;
                    }

                    if RETRY_STATUS_CODES.contains(&status) {
                        log::warn!(
                            "moviebox host {idx} returned retryable status {status}: {}",
                            crate::logging::sanitize_url(&url)
                        );
                        self.active_base_idx
                            .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                        if status == 429 {
                            backoff_ms = resp
                                .headers()
                                .get(reqwest::header::RETRY_AFTER)
                                .and_then(|v| v.to_str().ok())
                                .and_then(|v| v.parse::<u64>().ok())
                                .map(|secs| secs.saturating_mul(1000).min(3000))
                                .unwrap_or(400);
                        }
                        continue;
                    }

                    self.active_base_idx.store(idx, Ordering::Relaxed);

                    match self.parse_response(resp).await {
                        Ok(val) => return Ok(val),
                        Err(e @ ScraperError::ApiStatus(code)) => {
                            log::warn!(
                                "moviebox host {idx} returned terminal status {code}: {}",
                                crate::logging::sanitize_url(&url)
                            );
                            return Err(e);
                        }
                        Err(error) => {
                            log::warn!(
                                "moviebox host {idx} parse failed: {error} [{}]",
                                crate::logging::sanitize_url(&url)
                            );
                            continue;
                        }
                    }
                }
                Err(error) => {
                    log::warn!(
                        "moviebox host {idx} request failed: {error} [{}]",
                        crate::logging::sanitize_url(&url)
                    );
                    self.active_base_idx
                        .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                    continue;
                }
            }
        }

        log::error!("moviebox: all hosts exhausted for [redacted]");
        Err(ScraperError::HostsExhausted)
    }

    async fn parse_response(&self, resp: Response) -> Result<Value, ScraperError> {
        let status = resp.status();
        if !status.is_success() {
            return Err(ScraperError::ApiStatus(status.as_u16()));
        }

        let raw_text = match crate::net::read_capped_text(resp, 16 * 1024 * 1024).await {
            Ok(t) => t,
            Err(e) => {
                log::warn!("moviebox response read failed: {e}");
                return Err(ScraperError::HostsExhausted);
            }
        };

        let body_val: Value =
            match tokio::task::spawn_blocking(move || serde_json::from_str(&raw_text)).await {
                Ok(Ok(v)) => v,
                Ok(Err(e)) => return Err(ScraperError::Json(e)),
                Err(_) => {
                    return Err(ScraperError::HostsExhausted);
                }
            };

        if let Some(data) = body_val.get("data") {
            Ok(data.clone())
        } else {
            Ok(body_val)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_viewer_attempts_try_stock_first_with_sticky_fallback() {
        assert_eq!(
            viewer_address_attempts(false, false),
            [None, Some("0.0.0.0:443")]
        );
        assert_eq!(
            viewer_address_attempts(true, false),
            [Some("0.0.0.0:443"), None]
        );
        assert_eq!(
            viewer_address_attempts(false, true),
            [Some("0.0.0.0:443"), None]
        );
        assert_eq!(
            viewer_address_attempts(true, true),
            [Some("0.0.0.0:443"), None]
        );
    }

    #[test]
    fn test_request_identity_selects_minimal_only_when_flagged() {
        let client = MovieBoxClient::new();
        let (full_ua, full_info) = client.request_identity(false);
        assert_eq!(full_ua, client.user_agent.as_str());
        assert_eq!(full_info, client.client_info.as_str());

        let (minimal_ua, minimal_info) = client.request_identity(true);
        assert_eq!(minimal_ua, client.minimal_user_agent.as_str());
        assert_eq!(minimal_info, client.minimal_client_info.as_str());
        assert_ne!(minimal_info, full_info);

        let full_parsed: Value = serde_json::from_str(full_info).expect("valid full JSON");
        let minimal_parsed: Value = serde_json::from_str(minimal_info).expect("valid minimal JSON");
        assert_eq!(minimal_parsed["version_code"], full_parsed["version_code"]);
        assert_eq!(minimal_parsed["os_version"], full_parsed["os_version"]);
        assert_eq!(minimal_parsed["device_id"], full_parsed["device_id"]);
        assert_eq!(minimal_parsed["gaid"], full_parsed["gaid"]);
        for dropped in ["version_name", "model", "sp_code", "X-Play-Mode"] {
            assert!(
                minimal_parsed.get(dropped).is_none(),
                "unexpected field {dropped}"
            );
            assert!(
                full_parsed.get(dropped).is_some(),
                "missing field {dropped}"
            );
        }

        for (use_minimal, expect_version_name) in [(false, true), (true, false)] {
            let (ua, info) = client.request_identity(use_minimal);
            let headers = build_signed_headers_with_viewer(
                "GET",
                "https://api.example.com/path",
                None,
                Some("tok"),
                ua,
                info,
                &client.spoofed_ip,
                Some(DEFAULT_VIEWER_ADDRESS),
            );
            assert_eq!(
                headers
                    .get(reqwest::header::USER_AGENT)
                    .and_then(|v| v.to_str().ok()),
                Some(ua)
            );
            let wire_info = headers
                .get("x-client-info")
                .and_then(|v| v.to_str().ok())
                .expect("x-client-info header present");
            let wire_parsed: Value = serde_json::from_str(wire_info).expect("valid wire JSON");
            assert_eq!(wire_parsed["version_code"], full_parsed["version_code"]);
            assert_eq!(wire_parsed["os_version"], full_parsed["os_version"]);
            assert_eq!(
                wire_parsed.get("version_name").is_some(),
                expect_version_name
            );
        }
    }

    #[tokio::test]
    async fn test_client_in_memory_session_reuse() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new(
            "token_123".to_string(),
            Some("u1".to_string()),
            Some(u64::MAX),
        );
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session.clone());
        }

        let token1 = client.ensure_session().await.expect("ensure session 1");
        assert_eq!(token1, "token_123");

        let token2 = client.ensure_session().await.expect("ensure session 2");
        assert_eq!(token2, "token_123");
    }

    #[tokio::test]
    async fn test_client_invalidation_clears_session() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new("token_abc".to_string(), None, Some(u64::MAX));
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session);
        }

        assert!(client.session.read().unwrap().is_some());
        client.invalidate_session();
        assert!(client.session.read().unwrap().is_none());
    }

    #[tokio::test]
    async fn test_client_concurrent_session_reuse() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new("concurrent_token".to_string(), None, Some(u64::MAX));
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session);
        }

        let mut handles = Vec::new();
        for _ in 0..10 {
            let c = client.clone();
            handles.push(tokio::spawn(async move { c.ensure_session().await }));
        }

        for h in handles {
            let res = h.await.expect("task join").expect("token result");
            assert_eq!(res, "concurrent_token");
        }
    }
}
