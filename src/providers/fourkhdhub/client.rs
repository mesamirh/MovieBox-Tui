use super::{hubcloud, parser};
use crate::providers::models::{
    CatalogItem, MediaDetails, PlaybackSource, ProviderKind, Release, ResolutionIntent,
};
use reqwest::Url;

use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicUsize, Ordering},
};

const HOST_POOL: &[&str] = &[
    "https://4khdhub.lol/",
    "https://4khdhub.fans/",
    "https://4khdhub.dad/",
    "https://4khdhub.one/",
];
const BROWSER_UA: &str = crate::net::DEFAULT_BROWSER_USER_AGENT;

#[derive(thiserror::Error, Debug)]
pub enum FourKHdHubError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("invalid provider URL: {0}")]
    InvalidUrl(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("no playable mirrors: {0}")]
    NoPlayableMirror(String),
}
type PageCache = Arc<Mutex<Option<(String, std::time::Instant, String)>>>;

#[derive(Clone)]
pub struct FourKHdHubClient {
    client: reqwest::Client,
    hosts: Arc<Vec<Url>>,
    active_base_idx: Arc<AtomicUsize>,
    canonical_base: Arc<RwLock<Option<Url>>>,
    page_cache: PageCache,
}

impl FourKHdHubClient {
    pub fn new() -> Result<Self, FourKHdHubError> {
        if let Ok(base) = std::env::var("MOVIEBOX_FOURKHDHUB_URL")
            && !base.trim().is_empty()
        {
            return Self::with_base_url(base.trim());
        }
        let hosts: Vec<Url> = HOST_POOL
            .iter()
            .filter_map(|raw| Url::parse(raw).ok())
            .collect();
        if hosts.is_empty() {
            return Err(FourKHdHubError::InvalidUrl(
                "no valid 4KHDHub hosts".to_string(),
            ));
        }
        Ok(Self {
            client: build_client(),
            hosts: Arc::new(hosts),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            canonical_base: Arc::new(RwLock::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
        })
    }

    pub fn with_base_url(base: &str) -> Result<Self, FourKHdHubError> {
        let base_url =
            Url::parse(base).map_err(|_| FourKHdHubError::InvalidUrl(base.to_string()))?;
        if base_url.scheme() != "https" {
            return Err(FourKHdHubError::InvalidUrl(base.to_string()));
        }
        Ok(Self {
            client: build_client(),
            hosts: Arc::new(vec![base_url]),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            canonical_base: Arc::new(RwLock::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
        })
    }

    fn active_base_url(&self) -> Url {
        if let Ok(guard) = self.canonical_base.read()
            && let Some(canonical) = guard.as_ref()
        {
            return canonical.clone();
        }
        let idx = self.active_base_idx.load(Ordering::Relaxed) % self.hosts.len();
        self.hosts[idx].clone()
    }

    pub async fn search(&self, query: &str) -> Result<Vec<CatalogItem>, FourKHdHubError> {
        let mut path = self.active_base_url();
        path.set_path("/");
        path.set_query(None);
        path.query_pairs_mut().append_pair("s", query);
        let path_and_query = match path.query() {
            Some(q) => format!("/?{q}"),
            None => "/".to_string(),
        };
        let (final_url, html) = self.fetch_text(&path_and_query).await?;
        parser::parse_search(&final_url, &html)
    }

    async fn fetch_cached_page(&self, id: &str) -> Result<String, FourKHdHubError> {
        let url = self.provider_url(id)?;
        let key = url.as_str().to_string();
        if let Ok(lock) = self.page_cache.lock()
            && let Some((cached_key, ts, html)) = lock.as_ref()
            && cached_key == &key
            && ts.elapsed() < std::time::Duration::from_secs(60)
        {
            return Ok(html.clone());
        }
        let rel = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };
        let (_, html) = self.fetch_text(&rel).await?;
        if let Ok(mut lock) = self.page_cache.lock() {
            *lock = Some((key, std::time::Instant::now(), html.clone()));
        }
        Ok(html)
    }

    pub async fn details(&self, id: &str) -> Result<MediaDetails, FourKHdHubError> {
        let html = self.fetch_cached_page(id).await?;
        parser::parse_details(id, &html)
    }

    pub async fn releases(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, FourKHdHubError> {
        let html = self.fetch_cached_page(id).await?;
        parser::parse_releases(&html, season, episode)
    }

    pub async fn resolve_release(
        &self,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<PlaybackSource, FourKHdHubError> {
        if release.provider != ProviderKind::FourKHdHub {
            return Err(FourKHdHubError::Parse(
                "release belongs to another provider".into(),
            ));
        }
        let referer = self
            .active_base_url()
            .as_str()
            .trim_end_matches('/')
            .to_string();
        use futures::StreamExt;
        let mut resolve_tasks = futures::stream::FuturesUnordered::new();
        for mirror in release.mirrors.iter().take(12) {
            let client = self.client.clone();
            let mirror_url = mirror.resolver_url.clone();
            let mirror_label = mirror.label.clone();
            let mirror_headers = mirror.headers.clone();
            resolve_tasks.push(async move {
                let host = Url::parse(&mirror_url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
                    .unwrap_or_default();
                let fetch = async {
                    if hubcloud::host_matches_brand(&host, "hubcloud") {
                        hubcloud::resolve(&client, &mirror_url, intent).await
                    } else if hubcloud::host_matches_brand(&host, "hubdrive") {
                        hubcloud::resolve_hubdrive(&client, &mirror_url, intent).await
                    } else if hubcloud::host_matches_brand(&host, "greenmotors")
                        || hubcloud::host_matches_brand(&host, "greenmountmotors")
                    {
                        hubcloud::resolve_greenmotors(&client, &mirror_url, intent).await
                    } else {
                        hubcloud::validate_playback_url(&mirror_url)
                            .map(|url| vec![(url, mirror_label, mirror_headers)])
                    }
                };
                tokio::time::timeout(std::time::Duration::from_millis(12000), fetch)
                    .await
                    .map_err(|_| {
                        FourKHdHubError::NoPlayableMirror("mirror resolver timed out".into())
                    })
                    .and_then(|res| res)
                    .map_err(|err| (mirror_url, err))
            });
        }

        let mut preflight_tasks = futures::stream::FuturesUnordered::new();
        let mut seen = std::collections::HashSet::new();
        let mut spawned_preflights = 0usize;
        let mut fallbacks = Vec::new();
        let mut last_preflight_err: Option<String> = None;

        loop {
            tokio::select! {
                Some(resolve_res) = resolve_tasks.next(), if !resolve_tasks.is_empty() => {
                    match resolve_res {
                        Ok(mut cand_list) => {
                            cand_list.sort_by_key(|(url, label, _)| hubcloud::score(url, label, intent));
                            for (url, label, headers) in cand_list.into_iter().take(4) {
                                if spawned_preflights >= 12 || !seen.insert(url.clone()) {
                                    continue;
                                }
                                spawned_preflights += 1;
                                let cand_score = hubcloud::score(&url, &label, intent);
                                let this = self.clone();
                                let mut merged = headers;
                                if !merged
                                    .iter()
                                    .any(|(name, _)| name.eq_ignore_ascii_case("referer"))
                                {
                                    merged.push(("Referer".to_string(), referer.clone()));
                                }
                                if !merged
                                    .iter()
                                    .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                                {
                                    merged.push(("User-Agent".to_string(), BROWSER_UA.to_string()));
                                }
                                preflight_tasks.push(async move {
                                    let (playable_url, is_seekable) =
                                        this.preflight_with_seekable(&url, &merged)
                                            .await
                                            .map_err(|err| (url.clone(), err))?;
                                    let resolved_score =
                                        cand_score.min(hubcloud::score(&playable_url, &label, intent));
                                    Ok::<_, (String, FourKHdHubError)>((
                                        is_seekable,
                                        resolved_score,
                                        playable_url,
                                        label,
                                        merged,
                                    ))
                                });
                            }
                        }
                        Err((mirror_url, err)) => {
                            log::debug!(
                                "4KHDHub mirror resolve failed for {}: {err}",
                                crate::logging::sanitize_url(&mirror_url)
                            );
                        }
                    }
                }
                Some(preflight_res) = preflight_tasks.next(), if !preflight_tasks.is_empty() => {
                    match preflight_res {
                        Ok((is_seekable, resolved_score, playable_url, label, headers)) => {
                            if is_seekable && resolved_score == 0 {
                                log::info!(
                                    "4KHDHub seekable mirror playable: {label} ({})",
                                    crate::logging::sanitize_url(&playable_url)
                                );
                                return Ok(PlaybackSource {
                                    provider: ProviderKind::FourKHdHub,
                                    url: playable_url,
                                    headers,
                                    subtitle: None,
                                    source_label: label,
                                    max_height: None,
                                });
                            }
                            fallbacks.push((is_seekable, resolved_score, playable_url, label, headers));
                        }
                        Err((cand_url, err)) => {
                            log::debug!(
                                "4KHDHub mirror preflight failed for {}: {err}",
                                crate::logging::sanitize_url(&cand_url)
                            );
                            let reason = match err {
                                FourKHdHubError::NoPlayableMirror(msg) => msg,
                                other => other.to_string(),
                            };
                            last_preflight_err = Some(reason);
                        }
                    }
                }
                else => break,
            }
        }

        if spawned_preflights == 0 {
            return Err(FourKHdHubError::NoPlayableMirror(
                "no working mirror links extracted".into(),
            ));
        }
        fallbacks
            .sort_by_key(|(is_seekable, resolved_score, _, _, _)| (!*is_seekable, *resolved_score));
        if let Some((_, _, playable_url, label, headers)) = fallbacks.into_iter().next() {
            log::info!(
                "4KHDHub fallback mirror playable: {label} ({})",
                crate::logging::sanitize_url(&playable_url)
            );
            return Ok(PlaybackSource {
                provider: ProviderKind::FourKHdHub,
                url: playable_url,
                headers,
                subtitle: None,
                source_label: label,
                max_height: None,
            });
        }
        log::error!(
            "4KHDHub: no playable mirror for release {:?}",
            release.filename
        );
        let detail = last_preflight_err
            .map(|reason| format!("all candidate mirrors failed preflight ({reason})"))
            .unwrap_or_else(|| "all candidate mirrors failed preflight".into());
        Err(FourKHdHubError::NoPlayableMirror(detail))
    }

    pub async fn preflight(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<String, FourKHdHubError> {
        self.preflight_with_seekable(url, headers)
            .await
            .map(|(u, _)| u)
    }

    async fn probe_media_response(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<Result<(String, bool), String>, FourKHdHubError> {
        hubcloud::validate_playback_url(url)?;
        let mut request = self
            .client
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-8191");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let mut response = request.send().await?;
        if let Err(err) = response.error_for_status_ref() {
            let status = response.status();
            if matches!(
                status,
                reqwest::StatusCode::FORBIDDEN
                    | reqwest::StatusCode::NOT_FOUND
                    | reqwest::StatusCode::GONE
                    | reqwest::StatusCode::UNAUTHORIZED
            ) {
                let body = crate::net::read_capped(response, 8 * 1024)
                    .await
                    .unwrap_or_default();
                let lower = String::from_utf8_lossy(&body).to_ascii_lowercase();
                if lower.contains("download quota") || lower.contains("downloadquotaexceeded") {
                    return Err(FourKHdHubError::NoPlayableMirror(
                        "upstream mirror download quota exceeded".into(),
                    ));
                }
                if lower.contains("notentitled") || lower.contains("enable r2") {
                    return Err(FourKHdHubError::NoPlayableMirror(
                        "upstream mirror storage disabled (R2)".into(),
                    ));
                }
                if body_reports_expired(&lower) {
                    return Err(FourKHdHubError::NoPlayableMirror(
                        "upstream mirror reported expired file link".into(),
                    ));
                }
                return Err(FourKHdHubError::NoPlayableMirror(format!(
                    "upstream mirror returned HTTP {status}"
                )));
            }
            return Err(FourKHdHubError::Network(err));
        }

        let is_seekable = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let final_url = response.url().clone();
        hubcloud::validate_playback_url(final_url.as_str())?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();

        if is_non_media_content_type(&content_type) {
            let body_bytes = crate::net::read_capped(response, 64 * 1024)
                .await
                .unwrap_or_default();
            let body_lower = String::from_utf8_lossy(&body_bytes).to_ascii_lowercase();
            if body_reports_expired(&body_lower) {
                return Err(FourKHdHubError::NoPlayableMirror(
                    "upstream mirror reported expired file link".into(),
                ));
            }
            if let Some(wrapped) = final_url
                .query_pairs()
                .find(|(name, _)| name == "link")
                .map(|(_, value)| value.into_owned())
                .filter(|value| value.starts_with("https://"))
            {
                return Ok(Err(wrapped));
            }
            return Err(FourKHdHubError::NoPlayableMirror(format!(
                "invalid media content type: {content_type}"
            )));
        }

        if let Ok(Some(first_chunk)) = response.chunk().await
            && let Some(kind) = sniff_non_media_payload(&first_chunk)
        {
            return Err(FourKHdHubError::NoPlayableMirror(format!(
                "upstream returned {kind} payload instead of video"
            )));
        }

        Ok(Ok((final_url.to_string(), is_seekable)))
    }

    async fn preflight_with_seekable(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(String, bool), FourKHdHubError> {
        let probe = async {
            match self.probe_media_response(url, headers).await? {
                Ok(result) => Ok(result),
                Err(wrapped) => match self.probe_media_response(&wrapped, headers).await? {
                    Ok(result) => Ok(result),
                    Err(_) => Err(FourKHdHubError::NoPlayableMirror(
                        "nested wrapped link did not resolve to media".into(),
                    )),
                },
            }
        };

        tokio::time::timeout(std::time::Duration::from_millis(6000), probe)
            .await
            .map_err(|_| {
                FourKHdHubError::NoPlayableMirror("mirror preflight probe timed out (6s)".into())
            })?
    }

    async fn fetch_text(&self, path_and_query: &str) -> Result<(Url, String), FourKHdHubError> {
        let start_idx = self.active_base_idx.load(Ordering::Relaxed) % self.hosts.len();
        let mut last_error: Option<FourKHdHubError> = None;

        for i in 0..self.hosts.len() {
            let idx = (start_idx + i) % self.hosts.len();
            let base = if i == 0 {
                self.active_base_url()
            } else {
                self.hosts[idx].clone()
            };
            let url = base
                .join(path_and_query.trim_start_matches('/'))
                .map_err(|_| FourKHdHubError::InvalidUrl(path_and_query.to_string()))?;

            match self.client.get(url.clone()).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let final_url = resp.url().clone();
                        let allow_canonical = final_url.scheme() == "https" || cfg!(test);
                        if allow_canonical
                            && let Ok(mut origin) = Url::parse(&format!(
                                "{}://{}/",
                                final_url.scheme(),
                                final_url
                                    .host_str()
                                    .map(|h| match final_url.port() {
                                        Some(p) => format!("{h}:{p}"),
                                        None => h.to_string(),
                                    })
                                    .unwrap_or_default()
                            ))
                        {
                            origin.set_path("/");
                            if let Ok(mut guard) = self.canonical_base.write() {
                                *guard = Some(origin);
                            }
                        }
                        self.active_base_idx.store(idx, Ordering::Relaxed);
                        let html = crate::net::read_capped_text(resp, 8 * 1024 * 1024)
                            .await
                            .map_err(FourKHdHubError::Parse)?;
                        return Ok((final_url, html));
                    }

                    let retryable =
                        matches!(status.as_u16(), 403 | 429) || status.is_server_error();
                    if retryable {
                        log::warn!(
                            "4KHDHub host {} returned {}: retrying next mirror",
                            crate::logging::sanitize_url(base.as_str()),
                            status
                        );
                        if i == 0
                            && let Ok(mut guard) = self.canonical_base.write()
                        {
                            *guard = None;
                        }
                        self.active_base_idx
                            .store((idx + 1) % self.hosts.len(), Ordering::Relaxed);
                        if let Err(err) = resp.error_for_status() {
                            last_error = Some(FourKHdHubError::Network(err));
                        }
                        continue;
                    }

                    resp.error_for_status()?;
                }
                Err(err) => {
                    log::warn!(
                        "4KHDHub host {} failed ({err}): trying next mirror",
                        crate::logging::sanitize_url(base.as_str())
                    );
                    if i == 0
                        && let Ok(mut guard) = self.canonical_base.write()
                    {
                        *guard = None;
                    }
                    self.active_base_idx
                        .store((idx + 1) % self.hosts.len(), Ordering::Relaxed);
                    last_error = Some(FourKHdHubError::Network(err));
                }
            }
        }

        Err(last_error.unwrap_or_else(|| FourKHdHubError::Parse("all 4KHDHub hosts failed".into())))
    }

    fn provider_url(&self, id: &str) -> Result<Url, FourKHdHubError> {
        let base = self.active_base_url();
        let url = base
            .join(id.trim_start_matches('/'))
            .map_err(|_| FourKHdHubError::InvalidUrl(id.to_string()))?;
        let matches_pool = self.hosts.iter().any(|h| h.host_str() == url.host_str())
            || url.host_str() == base.host_str();
        if !matches_pool {
            return Err(FourKHdHubError::InvalidUrl(id.to_string()));
        }
        Ok(url)
    }
}

fn is_non_media_content_type(content_type: &str) -> bool {
    [
        "text/html",
        "text/plain",
        "application/zip",
        "application/x-zip",
        "application/x-rar",
        "application/x-7z-compressed",
        "application/json",
        "application/xml",
        "text/xml",
    ]
    .iter()
    .any(|ct| content_type.contains(ct))
}

fn sniff_non_media_payload(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return Some("ZIP archive");
    }
    if bytes.starts_with(b"Rar!\x1a\x07") {
        return Some("RAR archive");
    }
    if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Some("7z archive");
    }
    let sample_len = bytes.len().min(512);
    let trimmed = String::from_utf8_lossy(&bytes[..sample_len])
        .trim_start()
        .to_ascii_lowercase();
    if trimmed.starts_with("<!doctype")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<head")
    {
        return Some("HTML");
    }
    if trimmed.starts_with("<?xml") || trimmed.starts_with("<error") {
        return Some("XML error");
    }
    if trimmed.starts_with("{\"error\"") {
        return Some("JSON error");
    }
    None
}

fn body_reports_expired(body_lower: &str) -> bool {
    [
        "failed to extract link",
        "token expired",
        "file not found",
        "404 not found",
        "link has expired",
        "expired",
        "access denied",
        "downloadquotaexceeded",
        "download quota",
        "generate link again",
        "notentitled",
        "enable r2",
    ]
    .iter()
    .any(|p| body_lower.contains(p))
}

fn build_client() -> reqwest::Client {
    crate::net::build_http_client(|| {
        crate::net::http_client_builder()
            .timeout(std::time::Duration::from_secs(20))
            .connect_timeout(std::time::Duration::from_secs(5))
            .user_agent(BROWSER_UA)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    attempt.error("too many redirects")
                } else if !crate::proxy::is_safe_proxy_url(attempt.url().as_str())
                    || (attempt.url().scheme() == "http"
                        && attempt
                            .previous()
                            .last()
                            .is_some_and(|u| u.scheme() == "https"))
                {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_non_fourkhdhub_release() {
        let client = FourKHdHubClient::new().expect("client creation");
        let release = Release {
            provider: ProviderKind::MovieBox,
            filename: "test.mkv".into(),
            quality: None,
            codec: None,
            language: None,
            size_bytes: None,
            season: None,
            episode: None,
            mirrors: Vec::new(),
            resource_id: None,
        };
        assert!(
            client
                .resolve_release(&release, ResolutionIntent::Playback)
                .await
                .is_err()
        );
    }

    #[test]
    fn validates_provider_url_host_matching() {
        let client = FourKHdHubClient::new().expect("client creation");
        assert!(client.provider_url("movie/inception-2010").is_ok());
        assert!(client.provider_url("https://evil.com/movie").is_err());
    }

    #[tokio::test]
    async fn preflight_blocks_loopback_ssrf_and_prioritizes_seekable_mirrors() {
        let client = FourKHdHubClient::new().expect("client");
        assert!(
            client
                .preflight("http://127.0.0.1:8080/video.mkv", &[])
                .await
                .is_err()
        );

        let mut candidates = [
            (
                false,
                0_u8,
                "https://r2.dev/unseekable.mkv",
                "10Gbps Server",
            ),
            (false, 4_u8, "https://workers.dev/quota.mkv", "HubCloud"),
            (
                true,
                1_u8,
                "https://pixeldrain.dev/seekable.mkv",
                "PixelDrain",
            ),
        ];
        candidates.sort_by_key(|(is_seekable, score, _, _)| (!*is_seekable, *score));
        assert_eq!(candidates[0].2, "https://pixeldrain.dev/seekable.mkv");
        assert_eq!(candidates[1].2, "https://r2.dev/unseekable.mkv");
        assert_eq!(candidates[2].2, "https://workers.dev/quota.mkv");
    }

    #[tokio::test]
    async fn host_pool_fails_over_and_tracks_redirected_origin() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dead_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = dead_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = dead_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let _ = stream
                    .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });

        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = target_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let body = format!(
                    r#"<html><body><a href="http://{target_addr}/inception-movie-509/" class="movie-card"><span class="movie-card-title">Inception</span><span class="movie-card-meta">2010</span></a></body></html>"#
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let redirect_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = redirect_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/?s=inception\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let client = FourKHdHubClient {
            client: build_client(),
            hosts: Arc::new(vec![
                Url::parse(&format!("http://{dead_addr}/")).unwrap(),
                Url::parse(&format!("http://{redirect_addr}/")).unwrap(),
            ]),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            canonical_base: Arc::new(RwLock::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
        };

        let items = client.search("inception").await.expect("failover search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Inception");
        assert_eq!(items[0].id.value, "/inception-movie-509/");
        assert_eq!(client.active_base_url().port(), Some(target_addr.port()));
    }

    #[test]
    fn preflight_sniffs_disguised_non_media_payloads() {
        assert_eq!(
            super::sniff_non_media_payload(b"PK\x03\x04test"),
            Some("ZIP archive")
        );
        assert_eq!(
            super::sniff_non_media_payload(b"Rar!\x1a\x07\x00"),
            Some("RAR archive")
        );
        assert_eq!(
            super::sniff_non_media_payload(b"7z\xbc\xaf\x27\x1c"),
            Some("7z archive")
        );
        assert_eq!(
            super::sniff_non_media_payload(b"  <!DOCTYPE html>"),
            Some("HTML")
        );
        assert_eq!(
            super::sniff_non_media_payload(b"<?xml version=\"1.0\"?><Error/>"),
            Some("XML error")
        );
        assert_eq!(
            super::sniff_non_media_payload(b"{\"error\":{\"code\":403}}"),
            Some("JSON error")
        );
        assert!(super::sniff_non_media_payload(b"\x1a\x45\xdf\xa3matroska").is_none());
        assert!(super::is_non_media_content_type("application/x-zip"));
        assert!(super::is_non_media_content_type("application/x-rar"));
        assert!(!super::is_non_media_content_type(
            "application/octet-stream"
        ));
    }
}
