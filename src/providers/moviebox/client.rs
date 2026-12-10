use crate::providers::moviebox::adapt::resolve_dash_manifest_from_policy;
use crate::providers::moviebox::crypto::{
    BD_IP_PREFIX, DE_IP_PREFIX, ES_IP_PREFIX, NL_IP_PREFIX, SignedHeaderOptions,
    WITHHELD_FORWARDED_FOR, build_signed_headers_with_options, random_host_octet,
};
use crate::providers::moviebox::session::{
    MovieBoxSession, clear_persisted_session, load_persisted_session, save_session,
};
use reqwest::Response;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const HOST_POOL: &[&str] = &[
    "https://api6.aoneroom.com",
    "https://api5.aoneroom.com",
    "https://api4.aoneroom.com",
    "https://api4sg.aoneroom.com",
    "https://api3.aoneroom.com",
    "https://api6sg.aoneroom.com",
    "https://api.inmoviebox.com",
];

const RETRY_STATUS_CODES: &[u16] = &[403, 406, 407, 429, 500, 502, 503, 504];
const REGION_BLOCK_MESSAGE: &str = "Service not available in current region";
const GATED_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const CLOUDFRONT_RACE_BUDGET: Duration = Duration::from_secs(5);
const CLOUDFRONT_HOST_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const UGC_SUBJECT_CACHE_CAPACITY: usize = 64;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LinkProfile {
    AddressWithheld,
    ViewerInNl,
    ViewerInDe,
    ViewerInEs,
}

impl LinkProfile {
    const ALL: [Self; 4] = [
        Self::AddressWithheld,
        Self::ViewerInNl,
        Self::ViewerInDe,
        Self::ViewerInEs,
    ];

    fn viewer_address(self, host_octet: u8) -> Option<String> {
        match self {
            Self::AddressWithheld => None,
            Self::ViewerInNl => Some(format!("{NL_IP_PREFIX}.{host_octet}:443")),
            Self::ViewerInDe => Some(format!("{DE_IP_PREFIX}.{host_octet}:443")),
            Self::ViewerInEs => Some(format!("{ES_IP_PREFIX}.{host_octet}:443")),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::AddressWithheld => "address withheld",
            Self::ViewerInNl => "viewer address in NL",
            Self::ViewerInDe => "viewer address in DE",
            Self::ViewerInEs => "viewer address in ES",
        }
    }
}

#[derive(Debug)]
struct LinkProfiles {
    preferred: LinkProfile,
    retry_at: HashMap<LinkProfile, Instant>,
}

impl LinkProfiles {
    fn new() -> Self {
        Self {
            preferred: LinkProfile::AddressWithheld,
            retry_at: HashMap::new(),
        }
    }

    fn preferred(&self) -> LinkProfile {
        self.preferred
    }

    fn attempt_order(&self, now: Instant) -> Vec<LinkProfile> {
        let first = self.preferred;
        let mut order = Vec::with_capacity(LinkProfile::ALL.len());
        order.push(first);
        for profile in LinkProfile::ALL {
            if profile != first
                && self
                    .retry_at
                    .get(&profile)
                    .is_none_or(|&retry_at| now >= retry_at)
            {
                order.push(profile);
            }
        }
        order
    }

    fn record_withheld_everywhere(&mut self, withheld: &[LinkProfile], now: Instant) {
        let retry_at = now + GATED_COOLDOWN;
        let first = self.preferred;
        for &profile in withheld {
            if profile != first {
                self.retry_at.insert(profile, retry_at);
            }
        }
    }

    fn record_links(&mut self, issuing: LinkProfile, withheld: &[LinkProfile], now: Instant) {
        if withheld.is_empty() {
            return;
        }
        let retry_at = now + GATED_COOLDOWN;
        for &profile in withheld {
            self.retry_at.insert(profile, retry_at);
        }
        self.retry_at.remove(&issuing);
        self.preferred = issuing;
    }
}

#[derive(Debug, Clone)]
struct RequestHeaderOverrides {
    forwarded_for: String,
    viewer_address: Option<String>,
    withhold_carrier: bool,
    location_withheld: bool,
}

impl RequestHeaderOverrides {
    fn default_for(spoofed_ip: &str) -> Self {
        Self {
            forwarded_for: spoofed_ip.to_string(),
            viewer_address: None,
            withhold_carrier: false,
            location_withheld: false,
        }
    }

    fn for_location_withheld(path_and_query: &str, profile: LinkProfile, host_octet: u8) -> Self {
        Self {
            forwarded_for: WITHHELD_FORWARDED_FOR.to_string(),
            viewer_address: profile.viewer_address(host_octet),
            withhold_carrier: !is_resource_position_path(path_and_query),
            location_withheld: true,
        }
    }

    fn for_bd_throttle_retry(path_and_query: &str, profile: LinkProfile, host_octet: u8) -> Self {
        Self {
            forwarded_for: format!("{BD_IP_PREFIX}.{host_octet}"),
            viewer_address: profile.viewer_address(host_octet),
            withhold_carrier: !is_resource_position_path(path_and_query),
            location_withheld: true,
        }
    }

    fn as_signed_options(&self) -> SignedHeaderOptions<'_> {
        SignedHeaderOptions {
            forwarded_for: &self.forwarded_for,
            viewer_address: self.viewer_address.as_deref(),
            withhold_carrier: self.withhold_carrier,
        }
    }
}

#[derive(Clone)]
pub struct MovieBoxClient {
    client: reqwest::Client,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_base_idx: Arc<AtomicUsize>,
    user_agent: String,
    client_info: String,
    spoofed_ip: String,
    country_host_octet: u8,
    link_profiles: Arc<Mutex<LinkProfiles>>,
    region_blocked: Arc<AtomicBool>,
    cloudfront_host_retry_at: Arc<Mutex<HashMap<&'static str, Instant>>>,
    ugc_uploads_cache: Arc<Mutex<lru::LruCache<String, Value>>>,
}

impl Default for MovieBoxClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MovieBoxClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(3))
            .tcp_keepalive(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .build()
            .unwrap_or_default();

        let (user_agent, client_info) =
            crate::providers::moviebox::crypto::generate_client_info_and_ua();
        let spoofed_ip = crate::providers::moviebox::crypto::random_spoofed_ip();
        let country_host_octet = random_host_octet();
        let ugc_cap = NonZeroUsize::new(UGC_SUBJECT_CACHE_CAPACITY).unwrap_or(NonZeroUsize::MIN);

        Self {
            client,
            session: Arc::new(RwLock::new(None)),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            user_agent,
            client_info,
            spoofed_ip,
            country_host_octet,
            link_profiles: Arc::new(Mutex::new(LinkProfiles::new())),
            region_blocked: Arc::new(AtomicBool::new(false)),
            cloudfront_host_retry_at: Arc::new(Mutex::new(HashMap::new())),
            ugc_uploads_cache: Arc::new(Mutex::new(lru::LruCache::new(ugc_cap))),
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub(crate) fn cached_ugc_upload(&self, subject_id: &str) -> Option<Value> {
        let mut cache = self
            .ugc_uploads_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.get(subject_id).cloned()
    }

    pub(crate) fn cache_ugc_upload(&self, subject_id: &str, upload: Value) {
        let mut cache = self
            .ugc_uploads_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.put(subject_id.to_string(), upload);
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
        let overrides = self.non_stream_header_overrides(path);
        let (val, _) = self
            .request_hosts_with_options("POST", path, Some(body_str), None, &overrides)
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
        clear_persisted_session();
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
            *write_guard = Some(session.clone());
            save_session(&session);
        }
    }

    pub async fn get(&self, path_and_query: &str) -> Result<Value, ScraperError> {
        self.request("GET", path_and_query, None).await
    }

    pub async fn post(&self, path_and_query: &str, body: &Value) -> Result<Value, ScraperError> {
        let body_str = serde_json::to_string(body)?;
        self.request("POST", path_and_query, Some(&body_str)).await
    }

    fn preferred_link_profile(&self) -> LinkProfile {
        self.link_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .preferred()
    }

    fn non_stream_header_overrides(&self, path_and_query: &str) -> RequestHeaderOverrides {
        if self.region_blocked.load(Ordering::Relaxed) {
            RequestHeaderOverrides::for_location_withheld(
                path_and_query,
                self.preferred_link_profile(),
                self.country_host_octet,
            )
        } else {
            RequestHeaderOverrides::default_for(&self.spoofed_ip)
        }
    }

    async fn request(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let token = self.ensure_session().await?;

        match self
            .dispatch_request(method, path_and_query, body, Some(&token))
            .await
        {
            Err(ScraperError::ApiStatus(401 | 403)) | Err(ScraperError::HostsExhausted) => {
                self.invalidate_session();
                let fresh_token = self.ensure_session().await?;
                self.dispatch_request(method, path_and_query, body, Some(&fresh_token))
                    .await
            }
            result => result,
        }
    }

    async fn dispatch_request(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<Value, ScraperError> {
        if !limits_streams_by_location(path_and_query) {
            let overrides = self.non_stream_header_overrides(path_and_query);
            match self
                .request_hosts_with_options(method, path_and_query, body, auth_token, &overrides)
                .await
            {
                Ok((val, _)) => return Ok(val),
                Err(err)
                    if overrides.location_withheld
                        && is_safe_method(method)
                        && matches!(
                            err,
                            ScraperError::ApiStatus(403 | 429) | ScraperError::HostsExhausted
                        ) =>
                {
                    log::warn!(
                        "moviebox: {path_and_query} failed with location withheld ({err}), retrying with default address"
                    );
                    let fallback = RequestHeaderOverrides::default_for(&self.spoofed_ip);
                    let (val, _) = self
                        .request_hosts_with_options(
                            method,
                            path_and_query,
                            body,
                            auth_token,
                            &fallback,
                        )
                        .await?;
                    return Ok(val);
                }
                Err(err) => return Err(err),
            }
        }

        let (mut data, mut winning_host) = match self
            .proceed_with_link_profiles(method, path_and_query, body, auth_token)
            .await
        {
            Ok(res) => res,
            Err(err) => {
                log::warn!(
                    "moviebox: stream endpoint failed with location withheld ({err}), resending with default address"
                );
                let fallback = RequestHeaderOverrides::default_for(&self.spoofed_ip);
                self.request_hosts_with_options(method, path_and_query, body, auth_token, &fallback)
                    .await?
            }
        };

        if is_play_info_path(path_and_query) {
            if is_cdn_throttled(&data) {
                log::warn!(
                    "moviebox: play-info answered with cdnThrottleLevel > 0, retrying with BD address"
                );
                let bd_overrides = RequestHeaderOverrides::for_bd_throttle_retry(
                    path_and_query,
                    self.preferred_link_profile(),
                    self.country_host_octet,
                );
                match self
                    .request_hosts_with_options(
                        method,
                        path_and_query,
                        body,
                        auth_token,
                        &bd_overrides,
                    )
                    .await
                {
                    Ok((retry_data, retry_host)) if !is_cdn_throttled(&retry_data) => {
                        data = retry_data;
                        winning_host = retry_host;
                    }
                    Ok(_) => {
                        log::warn!(
                            "moviebox: BD retry for play-info was still throttled, keeping first answer"
                        );
                    }
                    Err(error) => {
                        log::warn!(
                            "moviebox: BD retry for play-info failed ({error}), keeping first answer"
                        );
                    }
                }
            }

            if is_edge_cache_only_play_info(&data) {
                if let Some(unpaced) = self
                    .race_cloudfront_play_info(path_and_query, auth_token, winning_host)
                    .await
                {
                    data = unpaced;
                }
            }
        }

        Ok(data)
    }

    async fn proceed_with_link_profiles(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<(Value, &'static str), ScraperError> {
        let attempts = if is_safe_method(method) && lists_resource_links(path_and_query) {
            self.link_profiles
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .attempt_order(Instant::now())
        } else {
            vec![self.preferred_link_profile()]
        };

        let mut withheld = Vec::new();
        let mut last_answer: Option<(Value, &'static str)> = None;

        for profile in &attempts {
            let overrides = RequestHeaderOverrides::for_location_withheld(
                path_and_query,
                *profile,
                self.country_host_octet,
            );
            let (data, host) = self
                .request_hosts_with_options(method, path_and_query, body, auth_token, &overrides)
                .await?;

            if !lists_resource_links(path_and_query) || !are_links_withheld(path_and_query, &data) {
                if !withheld.is_empty() {
                    let mut profiles = self
                        .link_profiles
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let changed = profiles.preferred() != *profile;
                    profiles.record_links(*profile, &withheld, Instant::now());
                    if changed {
                        log::info!(
                            "moviebox: links withheld with {:?}, issued with {}, now preferred",
                            withheld,
                            profile.label()
                        );
                    }
                }
                return Ok((data, host));
            }

            withheld.push(*profile);
            if withheld.len() == attempts.len() {
                let rows = data
                    .get("list")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                log::warn!(
                    "moviebox: {} of {} rows have no link with every profile {:?}",
                    count_rows_without_link(rows),
                    rows.len(),
                    withheld
                );
                self.link_profiles
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_withheld_everywhere(&withheld, Instant::now());
            }
            last_answer = Some((data, host));
        }

        last_answer.ok_or(ScraperError::HostsExhausted)
    }

    async fn race_cloudfront_play_info(
        &self,
        path_and_query: &str,
        auth_token: Option<&str>,
        initial_host: &'static str,
    ) -> Option<Value> {
        let now = Instant::now();
        let ready_hosts: Vec<&'static str> = {
            let mut retry_map = self
                .cloudfront_host_retry_at
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if is_aoneroom_host(initial_host) {
                retry_map.insert(initial_host, now + CLOUDFRONT_HOST_COOLDOWN);
            }
            HOST_POOL
                .iter()
                .copied()
                .filter(|&host| {
                    is_aoneroom_host(host)
                        && host != initial_host
                        && retry_map
                            .get(host)
                            .is_none_or(|&retry_at| now >= retry_at)
                })
                .collect()
        };

        if ready_hosts.is_empty() {
            log::info!(
                "moviebox: play-info every remaining aoneroom.com host is cooling down, staying on Edge-Cache"
            );
            return None;
        }

        let started = Instant::now();
        let deadline = tokio::time::Instant::now() + CLOUDFRONT_RACE_BUDGET;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(&'static str, Option<Value>)>();
        let preferred_profile = self.preferred_link_profile();
        let mut unanswered: HashSet<&'static str> = ready_hosts.iter().copied().collect();

        for &host in &ready_hosts {
            let client = self.clone();
            let path = path_and_query.to_string();
            let token = auth_token.map(str::to_string);
            let tx = tx.clone();
            tokio::spawn(async move {
                let result = client
                    .fetch_cloudfront_play_info_from_host(
                        host,
                        &path,
                        token.as_deref(),
                        preferred_profile,
                        started,
                    )
                    .await;
                let _ = tx.send((host, result));
            });
        }
        drop(tx);

        while !unanswered.is_empty() {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some((host, Some(data)))) => {
                    unanswered.remove(host);
                    if let Some(idx) = HOST_POOL.iter().position(|&h| h == host) {
                        self.active_base_idx.store(idx, Ordering::Relaxed);
                    }
                    return Some(data);
                }
                Ok(Some((host, None))) => {
                    unanswered.remove(host);
                }
                Ok(None) | Err(_) => break,
            }
        }

        if !unanswered.is_empty() {
            let retry_at = Instant::now() + CLOUDFRONT_HOST_COOLDOWN;
            let mut retry_map = self
                .cloudfront_host_retry_at
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for host in unanswered {
                retry_map.insert(host, retry_at);
            }
        }

        log::info!(
            "moviebox: play-info no unpaced CloudFront CDN from {:?} within {} ms, staying on Edge-Cache",
            ready_hosts,
            CLOUDFRONT_RACE_BUDGET.as_millis()
        );
        None
    }

    async fn fetch_cloudfront_play_info_from_host(
        &self,
        host: &'static str,
        path_and_query: &str,
        auth_token: Option<&str>,
        profile: LinkProfile,
        started: Instant,
    ) -> Option<Value> {
        let url = format!("{host}{path_and_query}");
        let overrides = RequestHeaderOverrides::for_location_withheld(
            path_and_query,
            profile,
            self.country_host_octet,
        );
        let headers = build_signed_headers_with_options(
            "GET",
            &url,
            None,
            auth_token,
            &self.user_agent,
            &self.client_info,
            overrides.as_signed_options(),
        );

        let resp = match self
            .client
            .get(&url)
            .headers(headers)
            .timeout(CLOUDFRONT_RACE_BUDGET)
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(error) => {
                log::warn!(
                    "moviebox: play-info race on {host} failed after {} ms: {error}",
                    started.elapsed().as_millis()
                );
                self.cool_down_cloudfront_host(host);
                return None;
            }
        };

        self.absorb_x_user(resp.headers()).await;
        if !resp.status().is_success() {
            log::warn!(
                "moviebox: play-info race on {host} returned HTTP {}",
                resp.status().as_u16()
            );
            self.cool_down_cloudfront_host(host);
            return None;
        }

        let data = match self.parse_response(resp).await {
            Ok(data) => data,
            Err(error) => {
                log::warn!("moviebox: play-info race on {host} parse failed: {error}");
                self.cool_down_cloudfront_host(host);
                return None;
            }
        };

        let elapsed = started.elapsed();
        if has_cloudfront_policy(&data) {
            if elapsed <= CLOUDFRONT_RACE_BUDGET {
                self.cloudfront_host_retry_at
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(host);
            }
            log::info!(
                "moviebox: play-info from {host} returned unpaced CloudFront CDN in {} ms",
                elapsed.as_millis()
            );
            return Some(data);
        }

        log::info!(
            "moviebox: play-info from {host} was not unpaced CloudFront ({} ms)",
            elapsed.as_millis()
        );
        self.cool_down_cloudfront_host(host);
        None
    }

    fn cool_down_cloudfront_host(&self, host: &'static str) {
        self.cloudfront_host_retry_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(host, Instant::now() + CLOUDFRONT_HOST_COOLDOWN);
    }

    async fn send_single_host(
        &self,
        method: &str,
        url: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
        overrides: &RequestHeaderOverrides,
    ) -> Result<Response, reqwest::Error> {
        let headers = build_signed_headers_with_options(
            method,
            url,
            body,
            auth_token,
            &self.user_agent,
            &self.client_info,
            overrides.as_signed_options(),
        );

        let mut builder = match method {
            "POST" => self.client.post(url),
            _ => self.client.get(url),
        };
        builder = builder.headers(headers);
        if let Some(b) = body {
            builder = builder.body(b.to_string());
        }
        builder.send().await
    }

    async fn request_hosts_with_options(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
        overrides: &RequestHeaderOverrides,
    ) -> Result<(Value, &'static str), ScraperError> {
        let start_idx = self.active_base_idx.load(Ordering::Relaxed);
        let mut backoff_ms: u64 = 50;

        for i in 0..HOST_POOL.len() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = 50;
            }
            let idx = (start_idx + i) % HOST_POOL.len();
            let base = HOST_POOL[idx];
            let url = format!("{base}{path_and_query}");

            let effective_overrides =
                if !overrides.location_withheld && self.region_blocked.load(Ordering::Relaxed) {
                    RequestHeaderOverrides::for_location_withheld(
                        path_and_query,
                        self.preferred_link_profile(),
                        self.country_host_octet,
                    )
                } else {
                    overrides.clone()
                };

            match self
                .send_single_host(method, &url, body, auth_token, &effective_overrides)
                .await
            {
                Ok(resp) => {
                    self.absorb_x_user(resp.headers()).await;
                    let status = resp.status().as_u16();

                    if status == 403 {
                        let resp_body = resp.text().await.unwrap_or_default();
                        if resp_body.contains(REGION_BLOCK_MESSAGE) {
                            log::warn!(
                                "moviebox host {idx} returned regional 403 ({REGION_BLOCK_MESSAGE}), withholding client location: {}",
                                crate::logging::sanitize_url(&url)
                            );
                            self.region_blocked.store(true, Ordering::Relaxed);

                            if !effective_overrides.location_withheld {
                                let retry_overrides =
                                    RequestHeaderOverrides::for_location_withheld(
                                        path_and_query,
                                        self.preferred_link_profile(),
                                        self.country_host_octet,
                                    );
                                if let Ok(retry_resp) = self
                                    .send_single_host(
                                        method,
                                        &url,
                                        body,
                                        auth_token,
                                        &retry_overrides,
                                    )
                                    .await
                                {
                                    self.absorb_x_user(retry_resp.headers()).await;
                                    if retry_resp.status().is_success() {
                                        self.active_base_idx.store(idx, Ordering::Relaxed);
                                        if let Ok(val) = self.parse_response(retry_resp).await {
                                            return Ok((val, base));
                                        }
                                    }
                                }
                            }
                        } else {
                            log::warn!(
                                "moviebox host {idx} returned retryable status 403: {}",
                                crate::logging::sanitize_url(&url)
                            );
                        }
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
                        Ok(val) => return Ok((val, base)),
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

        let raw_text = match resp.text().await {
            Ok(t) => t,
            Err(e) => return Err(ScraperError::Reqwest(e)),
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

fn is_safe_method(method: &str) -> bool {
    method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD")
}

fn is_aoneroom_host(base_url: &str) -> bool {
    base_url.ends_with(".aoneroom.com")
}

fn strip_query(path_and_query: &str) -> &str {
    let without_query = path_and_query
        .split(['?', '#'])
        .next()
        .unwrap_or(path_and_query);
    without_query.trim_end_matches('/')
}

fn matches_subject_api_endpoint(path_and_query: &str, endpoint: &str) -> bool {
    let path = strip_query(path_and_query);
    let needle = format!("/wefeed-mobile-bff/subject-api/{endpoint}");
    let Some(idx) = path.find(&needle) else {
        return false;
    };
    let tail = &path[idx + needle.len()..];
    if tail.is_empty() {
        return true;
    }
    let Some(version) = tail.strip_prefix("/v") else {
        return false;
    };
    !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn is_play_info_path(path_and_query: &str) -> bool {
    matches_subject_api_endpoint(path_and_query, "play-info")
}

pub(crate) fn is_resource_list_path(path_and_query: &str) -> bool {
    matches_subject_api_endpoint(path_and_query, "resource")
}

pub(crate) fn is_resource_position_path(path_and_query: &str) -> bool {
    matches_subject_api_endpoint(path_and_query, "resource-position")
}

pub(crate) fn lists_resource_links(path_and_query: &str) -> bool {
    is_resource_list_path(path_and_query) || is_resource_position_path(path_and_query)
}

pub(crate) fn limits_streams_by_location(path_and_query: &str) -> bool {
    is_play_info_path(path_and_query) || lists_resource_links(path_and_query)
}

fn is_row_without_link(row: Option<&Value>) -> bool {
    row.and_then(Value::as_object).is_some_and(|obj| {
        obj.get("resourceLink")
            .is_some_and(|v| v.as_str().unwrap_or("").is_empty())
    })
}

fn count_rows_without_link(rows: &[Value]) -> usize {
    rows.iter()
        .filter(|row| is_row_without_link(Some(*row)))
        .count()
}

fn are_links_withheld(path_and_query: &str, data: &Value) -> bool {
    if is_play_info_path(path_and_query) {
        return false;
    }
    let Some(rows) = data.get("list").and_then(Value::as_array) else {
        return false;
    };
    if is_resource_position_path(path_and_query) {
        return rows.is_empty() || is_row_without_link(rows.first());
    }
    count_rows_without_link(rows) > 0
}

fn is_cdn_throttled(data: &Value) -> bool {
    let payload = data.get("data").unwrap_or(data);
    payload
        .get("cdnThrottleLevel")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_u64().map(|n| n as i64))
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .unwrap_or(0)
        > 0
}

fn has_cloudfront_policy(data: &Value) -> bool {
    let payload = data.get("data").unwrap_or(data);
    let Some(streams) = payload.get("streams").and_then(Value::as_array) else {
        return false;
    };
    streams.iter().any(|stream| {
        if stream
            .get("format")
            .and_then(Value::as_str)
            .is_some_and(|f| f.eq_ignore_ascii_case("HLS"))
        {
            return false;
        }
        let cookie = stream
            .get("signCookie")
            .and_then(Value::as_str)
            .unwrap_or("");
        cookie.contains("CloudFront-Policy=")
            && resolve_dash_manifest_from_policy(cookie).is_some()
    })
}

fn is_edge_cache_only_play_info(data: &Value) -> bool {
    if has_cloudfront_policy(data) {
        return false;
    }
    let payload = data.get("data").unwrap_or(data);
    let Some(streams) = payload.get("streams").and_then(Value::as_array) else {
        return false;
    };
    let mut saw_edge_cache = false;
    for stream in streams {
        if stream
            .get("format")
            .and_then(Value::as_str)
            .is_some_and(|f| f.eq_ignore_ascii_case("HLS"))
        {
            continue;
        }
        let cookie = stream
            .get("signCookie")
            .and_then(Value::as_str)
            .unwrap_or("");
        if cookie.contains("Edge-Cache-Cookie=") {
            saw_edge_cache = true;
        }
    }
    saw_edge_cache
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use serde_json::json;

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

    #[test]
    fn test_endpoint_classification() {
        assert!(is_play_info_path(
            "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId=1"
        ));
        assert!(is_resource_list_path(
            "/wefeed-mobile-bff/subject-api/resource/v2?subjectId=1"
        ));
        assert!(is_resource_list_path(
            "/wefeed-mobile-bff/subject-api/resource?subjectId=1"
        ));
        assert!(is_resource_position_path(
            "/wefeed-mobile-bff/subject-api/resource-position/v2?subjectId=1"
        ));
        assert!(is_resource_position_path(
            "/wefeed-mobile-bff/subject-api/resource-position?subjectId=1"
        ));
        assert!(!limits_streams_by_location(
            "/wefeed-mobile-bff/subject-api/get?subjectId=1"
        ));
        assert!(!limits_streams_by_location(
            "/wefeed-mobile-bff/ugc/video/first-by-subject?subjectId=1"
        ));
    }

    #[test]
    fn test_link_profiles_rotation_and_cooldown() {
        let mut profiles = LinkProfiles::new();
        let t0 = Instant::now();
        assert_eq!(
            profiles.attempt_order(t0),
            vec![
                LinkProfile::AddressWithheld,
                LinkProfile::ViewerInNl,
                LinkProfile::ViewerInDe,
                LinkProfile::ViewerInEs,
            ]
        );

        profiles.record_links(
            LinkProfile::ViewerInDe,
            &[LinkProfile::AddressWithheld, LinkProfile::ViewerInNl],
            t0,
        );
        assert_eq!(profiles.preferred(), LinkProfile::ViewerInDe);
        assert_eq!(
            profiles.attempt_order(t0 + Duration::from_secs(60)),
            vec![LinkProfile::ViewerInDe, LinkProfile::ViewerInEs]
        );
        assert_eq!(
            profiles.attempt_order(t0 + GATED_COOLDOWN),
            vec![
                LinkProfile::ViewerInDe,
                LinkProfile::AddressWithheld,
                LinkProfile::ViewerInNl,
                LinkProfile::ViewerInEs,
            ]
        );
    }

    #[test]
    fn test_are_links_withheld() {
        let empty_row = json!({"list": [{"resourceId": "1", "resourceLink": ""}]});
        let filled_row =
            json!({"list": [{"resourceId": "1", "resourceLink": "https://cdn.example/a.mp4"}]});
        let empty_list = json!({"list": []});

        assert!(are_links_withheld(
            "/wefeed-mobile-bff/subject-api/resource/v2?subjectId=1",
            &empty_row
        ));
        assert!(!are_links_withheld(
            "/wefeed-mobile-bff/subject-api/resource/v2?subjectId=1",
            &filled_row
        ));
        assert!(are_links_withheld(
            "/wefeed-mobile-bff/subject-api/resource-position/v2?subjectId=1",
            &empty_list
        ));
        assert!(!are_links_withheld(
            "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId=1",
            &empty_row
        ));
    }

    #[test]
    fn test_cdn_throttle_and_edge_cache_detection() {
        assert!(is_cdn_throttled(&json!({"cdnThrottleLevel": 2})));
        assert!(!is_cdn_throttled(&json!({"cdnThrottleLevel": 0})));

        let edge_only = json!({
            "streams": [{
                "format": "MP4",
                "signCookie": "Edge-Cache-Cookie=urlprefix=aHR0cHM6Ly9zYmNkbjMuaGFrdW5heW1hdGF0YS5jb20vZGFzaC9pdGVtMQ:sign=abc:t=123"
            }]
        });
        assert!(is_edge_cache_only_play_info(&edge_only));
        assert!(!has_cloudfront_policy(&edge_only));

        let policy_json =
            r#"{"Statement":[{"Resource":"https://sacdn.hakunaymatata.com/dash/item1/*"}]}"#;
        let b64 = base64::engine::general_purpose::STANDARD.encode(policy_json.as_bytes());
        let cf_payload = json!({
            "streams": [{
                "format": "MP4",
                "signCookie": format!("CloudFront-Policy={b64};CloudFront-Signature=abc;")
            }]
        });
        assert!(has_cloudfront_policy(&cf_payload));
        assert!(!is_edge_cache_only_play_info(&cf_payload));
    }
}
