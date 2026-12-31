pub mod adapt;
pub mod client;
pub mod crypto;
pub mod session;
pub mod title;

pub use title::clean_moviebox_title;

pub const STREAM_REFERER: &str = "https://sportslive.wine";
use crate::providers::Provider;
use crate::providers::models::{CatalogItem, MediaDetails, ProviderError, ProviderKind};

impl From<ScraperError> for ProviderError {
    fn from(err: ScraperError) -> Self {
        match err {
            ScraperError::Reqwest(e) => ProviderError::Network(e.to_string()),
            ScraperError::ApiStatus(429) => ProviderError::RateLimited(None),
            ScraperError::ApiStatus(404) => ProviderError::NotFound,
            ScraperError::ApiStatus(s) => ProviderError::Unavailable(format!("HTTP status {s}")),
            ScraperError::HostsExhausted => {
                ProviderError::Unavailable("All hosts exhausted".to_string())
            }
            ScraperError::Json(e) => ProviderError::Parsing(e.to_string()),
            ScraperError::MissingToken => ProviderError::Unavailable("Missing token".to_string()),
        }
    }
}

impl Provider for client::MovieBoxClient {
    fn id(&self) -> ProviderKind {
        ProviderKind::MovieBox
    }

    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        let json = self
            .search(query, page)
            .await
            .map_err(ProviderError::from)?;
        Ok(adapt::moviebox_search_json_to_catalog(&json))
    }

    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let json = self.get_details(id).await.map_err(ProviderError::from)?;
        adapt::moviebox_details_json_to_media_details(&json)
    }

    async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<crate::providers::models::Release>, ProviderError> {
        let resource_path = episode_resource_path(id, season, episode);
        let details_path = format!(
            "/wefeed-mobile-bff/subject-api/get?subjectId={}",
            enc_id(id)
        );
        let (details_res, play_info_res, resources_res) = tokio::join!(
            self.get(&details_path),
            self.get_play_info(id, season, episode),
            self.get_with_minimal_identity(&resource_path)
        );

        let known_duration = [
            resources_res
                .as_ref()
                .ok()
                .map(max_resource_duration)
                .unwrap_or(0),
            play_info_res
                .as_ref()
                .ok()
                .map(max_stream_duration)
                .unwrap_or(0),
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        let detail_url_hint = details_res.as_ref().ok().and_then(find_detail_url);

        let mut releases = Vec::new();
        let mut seen_urls = std::collections::HashSet::new();
        let mut placeholders = 0;
        let mut play_info_error = None;
        let mut play_info_limited = false;
        let mut preview_dropped = false;
        let mut play_duration = 0u64;

        match play_info_res {
            Ok(mut json) => {
                if play_info_is_limited(&json, known_duration) {
                    for prefix in PLAY_INFO_VIEWER_PREFIXES {
                        let viewer = format!("{prefix}.10:443");
                        if let Ok(candidate) = self
                            .get_play_info_with_viewer(id, season, episode, Some(&viewer))
                            .await
                        {
                            if !play_info_is_limited(&candidate, known_duration) {
                                json = candidate;
                                break;
                            }
                        }
                    }
                }
                play_info_limited = play_info_is_limited(&json, known_duration);
                play_duration = max_stream_duration(&json);
                placeholders += placeholder_stream_count(&json);
                if play_info_is_preview(&json, known_duration) {
                    preview_dropped = true;
                } else {
                    let heights = self.play_info_actual_heights(&json).await;
                    let play_releases = adapt::moviebox_play_info_json_to_releases_with_heights(
                        &json,
                        season,
                        episode,
                        self.user_agent(),
                        &heights,
                    );
                    for rel in play_releases {
                        let is_dash = rel.direct_url().is_some_and(crate::player::is_dash_url);
                        let known_heights =
                            rel.resource_id.as_deref().and_then(|id| heights.get(id));
                        let ruled_out = dash_height_ruled_out(known_heights, rel.resolution_u64());
                        if rel.size_bytes.is_some() || !is_dash || !ruled_out {
                            push_unique_release(&mut releases, &mut seen_urls, rel);
                        }
                    }
                }
            }
            Err(error) => {
                log::warn!("moviebox play-info failed: {error}");
                play_info_error = Some(error);
            }
        }

        match details_res {
            Ok(json) => {
                for rel in adapt::moviebox_detector_json_to_releases(
                    &json,
                    season,
                    episode,
                    self.user_agent(),
                ) {
                    push_unique_release(&mut releases, &mut seen_urls, rel);
                }
            }
            Err(error) => log::warn!("moviebox subject details failed: {error}"),
        }

        let mut items: Vec<Value> = Vec::new();
        let mut resource_payload: Option<Value> = None;
        match resources_res {
            Ok(payload) => {
                items = payload
                    .get("list")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                resource_payload = Some(payload);
            }
            Err(error) if releases.is_empty() => {
                log::warn!("moviebox resource listing failed: {error}");
            }
            Err(error) => {
                log::warn!("moviebox resource listing failed: {error}");
            }
        }

        if let Some(payload) = &resource_payload {
            let present: std::collections::HashSet<u64> = items
                .iter()
                .map(item_resolution_u64)
                .filter(|h| *h > 0)
                .collect();
            for res in adapt::collection_resolutions(payload) {
                if present.contains(&res) {
                    continue;
                }
                let path = episode_resource_path_with_resolution(id, season, episode, res);
                if let Ok(extra) = self.get_with_minimal_identity(&path).await {
                    if let Some(list) = extra.get("list").and_then(Value::as_array) {
                        for item in list {
                            if item_resolution_u64(item) == res {
                                items.push(item.clone());
                            }
                        }
                    }
                }
            }
        }

        let mut legacy_cache: std::collections::HashMap<u64, Vec<Value>> =
            std::collections::HashMap::new();
        let mut upload_subject: Option<Value> = None;
        let mut upload_subject_fetched = false;
        let mut upload_downloads: Option<Option<Value>> = None;
        for item in items {
            let mut rel = adapt::moviebox_resource_item_to_release(&item);
            if season != 0 || episode != 0 {
                if rel.season.is_some_and(|s| s != season)
                    || rel.episode.is_some_and(|e| e != episode)
                {
                    continue;
                }
                if rel.season.is_none() && season > 0 {
                    rel.season = Some(season);
                }
                if rel.episode.is_none() && episode > 0 {
                    rel.episode = Some(episode);
                }
            }
            if rel.mirrors.is_empty() {
                let resource_id = rel.resource_id.clone();
                let origin = item
                    .get("resourceLink")
                    .or_else(|| item.get("url"))
                    .and_then(Value::as_str)
                    .filter(|url| adapt::is_deprecation_notice_url(url));
                let mut recovered: Option<crate::providers::models::Release> = None;
                if let (Some(rid), Some(origin)) = (resource_id.as_deref(), origin) {
                    placeholders += 1;
                    recovered = self.recover_via_position(id, &rel, rid, origin).await;
                }
                if recovered.is_none() {
                    recovered = self
                        .recover_via_legacy_fill(id, season, episode, &rel, &mut legacy_cache)
                        .await;
                }
                if recovered.is_none() {
                    recovered = self
                        .recover_via_upload_fill(
                            id,
                            season,
                            episode,
                            &rel,
                            &mut upload_subject,
                            &mut upload_subject_fetched,
                            &mut upload_downloads,
                        )
                        .await;
                }
                if recovered.is_none() {
                    if let Some(rid) = resource_id
                        .as_deref()
                        .filter(|r| is_positive_resource_id(r))
                    {
                        recovered = self.recover_via_position(id, &rel, rid, "").await;
                    }
                }
                let Some(rec) = recovered else {
                    continue;
                };
                rel = rec;
            }
            push_unique_release(&mut releases, &mut seen_urls, rel);
        }

        let mut alt_keys: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        if play_info_limited {
            if let Ok(tv_payload) = self
                .get_tv_play_info(&tv_play_info_path(id, season, episode))
                .await
            {
                for rel in adapt::moviebox_tv_play_info_json_to_releases(
                    &tv_payload,
                    season,
                    episode,
                    self.user_agent(),
                    known_duration,
                    if preview_dropped { play_duration } else { 0 },
                ) {
                    if push_unique_release(&mut releases, &mut seen_urls, rel.clone())
                        && rel.direct_url().is_some_and(|url| !url.is_empty())
                    {
                        alt_keys.insert(alt_release_key(&rel));
                    }
                }
            }
        }

        let web_releases = match tokio::time::timeout(
            std::time::Duration::from_secs(WEBSITE_LOOKUP_DEADLINE_SECS),
            self.website_releases(
                id,
                season,
                episode,
                detail_url_hint.as_deref(),
                known_duration,
            ),
        )
        .await
        {
            Ok(releases) => releases,
            Err(_) => {
                log::warn!("moviebox website lookup timed out; using collected streams");
                Vec::new()
            }
        };
        for rel in web_releases {
            if push_unique_release(&mut releases, &mut seen_urls, rel.clone())
                && rel.direct_url().is_some_and(|url| !url.is_empty())
            {
                alt_keys.insert(alt_release_key(&rel));
            }
        }

        let survivors = self.hide_unplayable_streams(releases).await;
        let mut releases = dedupe_alt_releases_by_height(survivors, &alt_keys);

        if releases.is_empty() {
            log::warn!(
                "moviebox returned no playable files for {id} s{season}e{episode} ({placeholders} placeholder clips)"
            );
            return Err(empty_streams_error(placeholders, play_info_error));
        }

        releases.sort_by(|left, right| {
            right
                .resolution_u64()
                .cmp(&left.resolution_u64())
                .then_with(|| right.size_bytes.cmp(&left.size_bytes))
        });

        Ok(releases)
    }
}
fn has_cookie_header(release: &crate::providers::models::Release) -> bool {
    release.mirrors.iter().any(|mirror| {
        mirror
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("cookie"))
    })
}

fn push_unique_release(
    releases: &mut Vec<crate::providers::models::Release>,
    seen_urls: &mut std::collections::HashSet<String>,
    rel: crate::providers::models::Release,
) -> bool {
    let _ = seen_urls;
    if let Some(url) = rel.direct_url() {
        let base = url.split('?').next().unwrap_or(url).to_string();
        if !base.is_empty() {
            let quality = rel.quality.clone().unwrap_or_default();
            let duplicate_idx = releases.iter().position(|existing| {
                let Some(existing_url) = existing.direct_url() else {
                    return false;
                };
                if existing_url.split('?').next().unwrap_or(existing_url) != base {
                    return false;
                }
                let existing_quality = existing.quality.clone().unwrap_or_default();
                existing_quality == quality || existing_quality.is_empty() || quality.is_empty()
            });
            if let Some(idx) = duplicate_idx {
                if has_cookie_header(&rel) && !has_cookie_header(&releases[idx]) {
                    releases[idx] = rel;
                }
                return false;
            }
        }
    }
    releases.push(rel);
    true
}

const STREAM_OPEN_PROBE_TIMEOUT_SECS: u64 = 3;
const STREAM_OPEN_PROBE_CONCURRENCY: usize = 4;
const STREAM_OPEN_PROBE_MAX_URLS: usize = 16;
const WEBSITE_LOOKUP_DEADLINE_SECS: u64 = 6;
const WEBSITE_PLAY_MAX_BYTES: usize = 4 * 1024 * 1024;

fn dash_height_ruled_out(known_heights: Option<&Vec<u64>>, height: u64) -> bool {
    known_heights.is_some_and(|heights| !heights.contains(&height))
}

fn alt_release_key(rel: &crate::providers::models::Release) -> (String, String) {
    (
        rel.direct_url().unwrap_or_default().to_string(),
        rel.quality.clone().unwrap_or_default(),
    )
}

fn dedupe_alt_releases_by_height(
    releases: Vec<crate::providers::models::Release>,
    alt_keys: &std::collections::HashSet<(String, String)>,
) -> Vec<crate::providers::models::Release> {
    if alt_keys.is_empty() {
        return releases;
    }
    let base_heights: std::collections::HashSet<u64> = releases
        .iter()
        .filter(|rel| !alt_keys.contains(&alt_release_key(rel)))
        .map(|rel| rel.resolution_u64())
        .filter(|height| *height > 0)
        .collect();
    let mut seen_alt_heights: std::collections::HashSet<u64> = std::collections::HashSet::new();
    releases
        .into_iter()
        .filter(|rel| {
            if !alt_keys.contains(&alt_release_key(rel)) {
                return true;
            }
            let height = rel.resolution_u64();
            height == 0 || (!base_heights.contains(&height) && seen_alt_heights.insert(height))
        })
        .collect()
}

fn stream_probe_groups(
    releases: &[crate::providers::models::Release],
) -> Vec<(String, Vec<(String, String)>)> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut groups = Vec::new();
    for release in releases {
        let Some(mirror) = release.mirrors.first() else {
            continue;
        };
        let url = mirror.resolver_url.trim();
        if url.is_empty() || !crate::proxy::is_safe_proxy_url(url) {
            continue;
        }
        if seen.insert(url.to_string()) {
            groups.push((url.to_string(), mirror.headers.clone()));
        }
    }
    groups
}

fn stream_probe_status_is_dead(status: u16) -> bool {
    (400..500).contains(&status) && !matches!(status, 408 | 425 | 426 | 429)
}

fn stream_probe_outcome_is_dead(status: Option<u16>, timed_out: bool) -> bool {
    match status {
        Some(status) => stream_probe_status_is_dead(status),
        None => !timed_out,
    }
}

async fn probe_stream_url_dead(
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
) -> bool {
    let mut builder = client.get(url).header("Range", "bytes=0-0");
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("range") {
            builder = builder.header(name.as_str(), value.as_str());
        }
    }
    match tokio::time::timeout(
        std::time::Duration::from_secs(STREAM_OPEN_PROBE_TIMEOUT_SECS),
        builder.send(),
    )
    .await
    {
        Ok(Ok(resp)) => {
            let status = resp.status().as_u16();
            stream_probe_outcome_is_dead(Some(status), false)
        }
        Ok(Err(err)) => stream_probe_outcome_is_dead(None, err.is_timeout()),
        Err(_) => false,
    }
}

fn filter_dead_stream_rows(
    releases: Vec<crate::providers::models::Release>,
    dead_urls: &std::collections::HashSet<String>,
) -> Vec<crate::providers::models::Release> {
    if dead_urls.is_empty() {
        return releases;
    }
    let kept: Vec<crate::providers::models::Release> = releases
        .iter()
        .filter(|release| {
            !release
                .direct_url()
                .is_some_and(|url| dead_urls.contains(url))
        })
        .cloned()
        .collect();
    if kept.is_empty() {
        log::warn!("moviebox stream open probe failed for every row; keeping original list");
        return releases;
    }
    log::warn!(
        "moviebox hid {} stream row(s) that could not be opened",
        releases.len() - kept.len()
    );
    kept
}

use client::{MovieBoxClient, ScraperError};
use serde_json::{Value, json};

impl MovieBoxClient {
    pub async fn get_resource_position(
        &self,
        subject_id: &str,
        resource_id: &str,
        failed_url: &str,
    ) -> Result<Value, ScraperError> {
        self.get(&resource_position_path(subject_id, resource_id, failed_url))
            .await
    }

    pub async fn get_resource_position_v1(
        &self,
        subject_id: &str,
        resource_id: &str,
        failed_url: &str,
    ) -> Result<Value, ScraperError> {
        self.get(&resource_position_path_v1(
            subject_id,
            resource_id,
            failed_url,
        ))
        .await
    }

    pub async fn get_play_info(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Value, ScraperError> {
        let path = play_info_path(subject_id, season, episode);
        self.get_with_minimal_identity(&path).await
    }

    pub async fn get_play_info_with_viewer(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        viewer_address: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let path = play_info_path(subject_id, season, episode);
        self.get_with_minimal_viewer(&path, viewer_address).await
    }

    async fn verified_dash_releases(
        &self,
        releases: Vec<crate::providers::models::Release>,
    ) -> Vec<crate::providers::models::Release> {
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for rel in &releases {
            if let Some(url) = rel.direct_url() {
                if crate::player::is_dash_url(url) {
                    let base = url.split('?').next().unwrap_or(url).to_string();
                    *counts.entry(base).or_insert(0) += 1;
                }
            }
        }
        let mut probed: std::collections::HashMap<String, Vec<u64>> =
            std::collections::HashMap::new();
        let mut fetched = 0usize;
        for rel in &releases {
            if fetched >= 3 {
                break;
            }
            let Some(url) = rel.direct_url() else {
                continue;
            };
            if !crate::player::is_dash_url(url) {
                continue;
            }
            let base = url.split('?').next().unwrap_or(url).to_string();
            if counts.get(&base).copied().unwrap_or(0) < 2 || probed.contains_key(&base) {
                continue;
            }
            fetched += 1;
            let mut builder = self.http_client().get(url);
            if let Some(mirror) = rel.mirrors.first() {
                for (name, value) in &mirror.headers {
                    builder = builder.header(name.as_str(), value.as_str());
                }
            }
            if let Ok(resp) = builder.send().await {
                if resp.status().is_success() {
                    if let Ok(text) = crate::net::read_capped_text(resp, 4 * 1024 * 1024).await {
                        let heights = adapt::dash_manifest_heights(&text);
                        probed.insert(base, heights);
                    }
                }
            }
        }
        releases
            .into_iter()
            .filter(|rel| {
                if rel.size_bytes.is_some() {
                    return true;
                }
                let Some(url) = rel.direct_url() else {
                    return true;
                };
                if !crate::player::is_dash_url(url) {
                    return true;
                }
                let base = url.split('?').next().unwrap_or(url);
                if counts.get(base).copied().unwrap_or(0) < 2 {
                    return true;
                }
                !dash_height_ruled_out(probed.get(base), rel.resolution_u64())
            })
            .collect()
    }

    pub async fn play_info_actual_heights(
        &self,
        payload: &Value,
    ) -> std::collections::HashMap<String, Vec<u64>> {
        let mut map: std::collections::HashMap<String, Vec<u64>> = std::collections::HashMap::new();
        let data = payload.get("data").unwrap_or(payload);
        let Some(streams) = data.get("streams").and_then(Value::as_array) else {
            return map;
        };
        let mut fetched = 0usize;
        for stream in streams {
            if fetched >= 3 {
                break;
            }
            let Some(stream_id) = stream.get("id").and_then(value_id_string) else {
                continue;
            };
            let sign_cookie = stream
                .get("signCookie")
                .and_then(Value::as_str)
                .unwrap_or("");
            let manifest = adapt::resolve_dash_manifest_from_policy(sign_cookie).or_else(|| {
                let url = stream.get("url").and_then(Value::as_str).unwrap_or("");
                if url.starts_with("http")
                    && crate::proxy::is_safe_proxy_url(url)
                    && !adapt::is_deprecation_notice_url(url)
                    && crate::player::is_dash_url(url)
                {
                    Some(url.to_string())
                } else {
                    None
                }
            });
            let Some(manifest) = manifest else {
                continue;
            };
            fetched += 1;
            let mut builder = self
                .http_client()
                .get(&manifest)
                .header(reqwest::header::REFERER, STREAM_REFERER)
                .header(reqwest::header::USER_AGENT, self.user_agent());
            if !sign_cookie.is_empty() {
                let clean_cookie = sign_cookie
                    .trim_end_matches(';')
                    .split(';')
                    .map(|part| part.trim())
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("; ");
                builder = builder.header(reqwest::header::COOKIE, clean_cookie);
            }
            if let Ok(resp) = builder.send().await {
                if resp.status().is_success() {
                    if let Ok(text) = crate::net::read_capped_text(resp, 4 * 1024 * 1024).await {
                        let heights = adapt::dash_manifest_heights(&text);
                        map.insert(stream_id, heights);
                    }
                }
            }
        }
        map
    }

    async fn hide_unplayable_streams(
        &self,
        releases: Vec<crate::providers::models::Release>,
    ) -> Vec<crate::providers::models::Release> {
        if releases.len() <= 1 {
            return releases;
        }
        let mut groups = stream_probe_groups(&releases);
        if groups.is_empty() {
            return releases;
        }
        groups.truncate(STREAM_OPEN_PROBE_MAX_URLS);

        use futures::StreamExt;
        let client = self.http_client().clone();
        let mut probes = futures::stream::iter(groups)
            .map(|(url, headers)| {
                let client = client.clone();
                async move {
                    let dead = probe_stream_url_dead(&client, &url, &headers).await;
                    (url, dead)
                }
            })
            .buffer_unordered(STREAM_OPEN_PROBE_CONCURRENCY);
        let mut dead_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
        while let Some((url, dead)) = probes.next().await {
            if dead {
                dead_urls.insert(url);
            }
        }
        filter_dead_stream_rows(releases, &dead_urls)
    }

    async fn recover_via_position(
        &self,
        subject_id: &str,
        original: &crate::providers::models::Release,
        resource_id: &str,
        failed_url: &str,
    ) -> Option<crate::providers::models::Release> {
        if !is_positive_resource_id(resource_id) {
            return None;
        }
        if let Ok(payload) = self
            .get_resource_position(subject_id, resource_id, failed_url)
            .await
        {
            if let Some(recovered) = adapt::moviebox_resource_position_json_to_release(
                &payload,
                original,
                self.user_agent(),
            ) {
                return Some(recovered);
            }
        }
        if let Ok(payload) = self
            .get_resource_position_v1(subject_id, resource_id, failed_url)
            .await
        {
            if let Some(recovered) = adapt::moviebox_resource_position_json_to_release(
                &payload,
                original,
                self.user_agent(),
            ) {
                return Some(recovered);
            }
        }
        None
    }

    async fn recover_via_legacy_fill(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        original: &crate::providers::models::Release,
        cache: &mut std::collections::HashMap<u64, Vec<Value>>,
    ) -> Option<crate::providers::models::Release> {
        let resolution = original.resolution_u64();
        if resolution == 0 {
            return None;
        }
        let candidates: &Vec<Value> = match cache.entry(resolution) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let path = legacy_fill_path(subject_id, season, episode, resolution);
                let items = match self.get_with_minimal_identity(&path).await {
                    Ok(payload) => payload
                        .get("list")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                    Err(_) => Vec::new(),
                };
                entry.insert(items)
            }
        };
        for candidate in candidates {
            if let Some(filled) = adapt::legacy_fill_release(candidate, original, self.user_agent())
            {
                return Some(filled);
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    async fn recover_via_upload_fill(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        original: &crate::providers::models::Release,
        upload_subject: &mut Option<Value>,
        upload_subject_fetched: &mut bool,
        upload_downloads: &mut Option<Option<Value>>,
    ) -> Option<crate::providers::models::Release> {
        if !*upload_subject_fetched {
            *upload_subject_fetched = true;
            let path = format!(
                "/wefeed-mobile-bff/ugc/video/first-by-subject?subjectId={}",
                enc_id(subject_id)
            );
            *upload_subject = self.get_with_minimal_identity(&path).await.ok();
        }
        let subject = upload_subject.clone()?;
        let data = subject.get("data").unwrap_or(&subject).clone();
        if let Some(collection_id) = data
            .get("belongToCollection")
            .and_then(value_id_string)
            .filter(|v| !v.is_empty() && v != "0")
        {
            let path = format!(
                "/wefeed-mobile-bff/ugc/collection/download-list?collectionId={}&page=1&perPage=50",
                enc_id(&collection_id)
            );
            let payload = self.get_with_minimal_identity(&path).await.ok()?;
            let pdata = payload.get("data").unwrap_or(&payload);
            let items = pdata.get("items")?.as_array()?;
            for item in items {
                let title = item.get("epTitle").and_then(Value::as_str).unwrap_or("");
                if episode_key_from_title(title) == Some((season, episode)) {
                    return adapt::upload_fill_release(item, original, self.user_agent());
                }
            }
            return None;
        }
        let upload_id = data
            .get("ugcVideoId")
            .and_then(value_id_string)
            .filter(|v| !v.is_empty() && v != "0")?;
        if upload_downloads.is_none() {
            let path = format!(
                "/wefeed-mobile-bff/ugc/video/download?ugcVideoId={}",
                enc_id(&upload_id)
            );
            *upload_downloads = Some(self.get_with_minimal_identity(&path).await.ok());
        }
        let payload = upload_downloads.clone().flatten()?;
        let pdata = payload.get("data").unwrap_or(&payload);
        let items = pdata.get("items")?.as_array()?;
        for item in items {
            if let Some(filled) = adapt::upload_fill_release(item, original, self.user_agent()) {
                return Some(filled);
            }
        }
        None
    }

    async fn follow_page_redirects(&self, page_url: &str) -> String {
        if !crate::proxy::is_safe_proxy_url(page_url) {
            return String::new();
        }
        let mut current = page_url.to_string();
        for _ in 0..3 {
            let Ok(resp) = self.http_client().get(&current).send().await else {
                break;
            };
            if !resp.status().is_redirection() {
                break;
            }
            let Some(location) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
            else {
                break;
            };
            let next = url::Url::parse(&current)
                .ok()
                .and_then(|base| base.join(&location).ok())
                .map(|joined| joined.to_string());
            match next {
                Some(joined) => {
                    if !crate::proxy::is_safe_proxy_url(&joined) {
                        return String::new();
                    }
                    current = joined;
                }
                None => break,
            }
        }
        current
    }

    pub async fn website_releases(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        detail_url_hint: Option<&str>,
        known_duration: u64,
    ) -> Vec<crate::providers::models::Release> {
        let listed = detail_url_hint
            .filter(|u| crate::proxy::is_safe_proxy_url(u))
            .map(|u| u.to_string())
            .or_else(|| site_detail_url_for_id(subject_id))
            .unwrap_or_default();
        if listed.is_empty() {
            return Vec::new();
        }
        let current = self.follow_page_redirects(&listed).await;
        if current.is_empty() || !crate::proxy::is_safe_proxy_url(&current) {
            return Vec::new();
        }
        let mut combos: Vec<(String, String)> = Vec::new();
        let push_combo = |origin: String, page: String, combos: &mut Vec<(String, String)>| {
            if !origin.is_empty()
                && !page.is_empty()
                && crate::proxy::is_safe_proxy_url(&origin)
                && !combos.iter().any(|(o, pg)| *o == origin && *pg == page)
            {
                combos.push((origin, page));
            }
        };
        push_combo(origin_of(&current), current.clone(), &mut combos);
        push_combo(
            "https://h5-api.aoneroom.com".to_string(),
            current.clone(),
            &mut combos,
        );
        let fallback_page = if current == listed {
            match url::Url::parse(&listed) {
                Ok(parsed) => format!("https://moviebox01.com{}", parsed.path()),
                Err(_) => current.clone(),
            }
        } else {
            current.clone()
        };
        push_combo(
            "https://h5-api.aoneroom.com".to_string(),
            fallback_page,
            &mut combos,
        );

        for (origin, page) in combos {
            let base = website_play_base_url(&origin, subject_id, season, episode);
            let player = format!(
                "{base}&detailPath={}&streamSignType=1",
                enc_id(&detail_segment(&page))
            );
            let attempts = [
                (player.clone(), website_player_headers(&player, &page)),
                (base.clone(), website_required_headers(&page)),
            ];
            for (url, headers) in attempts {
                let Ok(resp) = self.http_client().get(&url).headers(headers).send().await else {
                    continue;
                };
                let status = resp.status().as_u16();
                let Ok(text) = crate::net::read_capped_text(resp, WEBSITE_PLAY_MAX_BYTES).await
                else {
                    continue;
                };
                let parsed: Option<Value> = serde_json::from_str(&text).ok();
                let refused = website_is_refused(status, &text, parsed.as_ref());
                if let Some(payload) = &parsed {
                    let releases = adapt::moviebox_website_play_json_to_releases(
                        payload,
                        season,
                        episode,
                        &page,
                        known_duration,
                    );
                    if !releases.is_empty() {
                        return self.verified_dash_releases(releases).await;
                    }
                }
                if !refused {
                    break;
                }
            }
        }
        Vec::new()
    }

    pub async fn search(&self, query: &str, page: usize) -> Result<Value, ScraperError> {
        let payload = json!({
            "keyword": query,
            "page": page,
            "perPage": 15,
            "subjectType": 0
        });
        self.post("/wefeed-mobile-bff/subject-api/search/v2", &payload)
            .await
    }

    pub async fn suggest(&self, query: &str) -> Result<Value, ScraperError> {
        self.search(query, 1).await
    }

    pub async fn get_details(&self, subject_id: &str) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/get?subjectId={}",
            enc_id(subject_id)
        );
        let mut details = self.get(&path).await?;

        let parse_stype = |v: &Value| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        };
        let stype = details
            .get("subjectType")
            .and_then(parse_stype)
            .or_else(|| details.get("stype").and_then(parse_stype))
            .unwrap_or(1);

        if stype == 2 {
            let season_path = format!(
                "/wefeed-mobile-bff/subject-api/season-info?subjectId={}",
                enc_id(subject_id)
            );
            if let Ok(season_info) = self.get(&season_path).await {
                if let Value::Object(ref mut map) = details {
                    map.insert("seasons".to_string(), season_info);
                }
            }
        }

        Ok(details)
    }

    pub async fn get_homepage(&self, tab_id: &str, page: usize) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/tab-operating?page={}&tabId={}&version=",
            page,
            enc_id(tab_id)
        );
        self.get(&path).await
    }

    pub async fn fetch_resource_page(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        resolution: u32,
        page: usize,
    ) -> Result<(Vec<Value>, Value), ScraperError> {
        let path = resource_page_path(subject_id, season, episode, resolution, page);

        let res = self.get(&path).await?;

        let items = res
            .get("list")
            .and_then(|l| l.as_array())
            .cloned()
            .unwrap_or_default();

        let pager = res.get("pager").cloned().unwrap_or_else(|| json!({}));

        Ok((items, pager))
    }

    pub async fn get_ext_captions(
        &self,
        subject_id: &str,
        resource_id: &str,
    ) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/get-ext-captions?subjectId={}&resourceId={}",
            enc_id(subject_id),
            enc_id(resource_id)
        );
        self.get(&path).await
    }
}

const PLAY_INFO_VIEWER_PREFIXES: [&str; 3] = ["145.112.0", "53.128.0", "83.48.0"];

fn play_info_path(subject_id: &str, season: usize, episode: usize) -> String {
    if season == 0 && episode == 0 {
        format!(
            "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={}",
            enc_id(subject_id)
        )
    } else {
        format!(
            "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={}&se={}&ep={}",
            enc_id(subject_id),
            season,
            episode
        )
    }
}

fn tv_play_info_path(subject_id: &str, season: usize, episode: usize) -> String {
    format!(
        "/wefeed-tv-bff/subject/play-info/v2?subjectId={}&se={}&ep={}",
        enc_id(subject_id),
        season,
        episode
    )
}

fn json_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|text| text.trim().parse::<u64>().ok()))
}

fn value_id_string(v: &Value) -> Option<String> {
    v.as_i64()
        .map(|n| n.to_string())
        .or_else(|| v.as_u64().map(|n| n.to_string()))
        .or_else(|| v.as_str().map(|text| text.to_string()))
}

fn item_resolution_u64(item: &Value) -> u64 {
    item.get("resolution")
        .and_then(json_u64)
        .or_else(|| {
            item.get("resolution").and_then(Value::as_str).map(|text| {
                let digits: String = text
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                digits.parse::<u64>().unwrap_or(0)
            })
        })
        .unwrap_or(0)
}

fn max_stream_duration(payload: &Value) -> u64 {
    let data = payload.get("data").unwrap_or(payload);
    data.get("streams")
        .and_then(Value::as_array)
        .map(|streams| {
            streams
                .iter()
                .filter_map(|stream| stream.get("duration").and_then(json_u64))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn max_resource_duration(payload: &Value) -> u64 {
    let data = payload.get("data").unwrap_or(payload);
    data.get("list")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("duration").and_then(json_u64))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn play_info_is_limited(payload: &Value, known_duration: u64) -> bool {
    let data = payload.get("data").unwrap_or(payload);
    if data
        .get("cdnThrottleLevel")
        .and_then(json_u64)
        .is_some_and(|level| level == 1)
    {
        return true;
    }
    play_info_is_preview(payload, known_duration)
}

fn play_info_is_preview(payload: &Value, known_duration: u64) -> bool {
    let data = payload.get("data").unwrap_or(payload);
    let Some(streams) = data.get("streams").and_then(Value::as_array) else {
        return false;
    };
    for stream in streams {
        let url = stream.get("url").and_then(Value::as_str).unwrap_or("");
        if url.contains("/preview/") {
            return true;
        }
        let sign_cookie = stream
            .get("signCookie")
            .and_then(Value::as_str)
            .unwrap_or("");
        if let Some(manifest) = adapt::resolve_dash_manifest_from_policy(sign_cookie) {
            if manifest.contains("/preview/") {
                return true;
            }
        }
    }
    let max_duration = max_stream_duration(payload);
    adapt::duration_far_below_expected(max_duration, known_duration)
}

fn find_detail_url(payload: &Value) -> Option<String> {
    fn search(value: &Value, depth: usize) -> Option<String> {
        if depth > 6 {
            return None;
        }
        match value {
            Value::Object(map) => {
                if let Some(url) = map
                    .get("detailUrl")
                    .and_then(Value::as_str)
                    .filter(|text| !text.trim().is_empty())
                {
                    return Some(url.to_string());
                }
                for child in map.values() {
                    if let Some(found) = search(child, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
            Value::Array(items) => {
                for child in items {
                    if let Some(found) = search(child, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    search(payload, 0)
}

fn site_detail_url_for_id(subject_id: &str) -> Option<String> {
    let mut remaining: u128 = subject_id.trim().parse().ok()?;
    if remaining == 0 {
        return None;
    }
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut tail = String::new();
    while remaining > 0 {
        let idx = (remaining % 62) as usize;
        tail.push(DIGITS[idx] as char);
        remaining /= 62;
    }
    Some(format!("https://moviebox01.com/detail/{tail}"))
}

fn origin_of(url: &str) -> String {
    url::Url::parse(url)
        .map(|parsed| parsed.origin().ascii_serialization())
        .unwrap_or_default()
}

fn detail_segment(page_url: &str) -> String {
    url::Url::parse(page_url)
        .ok()
        .and_then(|parsed| {
            parsed
                .path_segments()
                .and_then(|mut segments| segments.rfind(|seg| !seg.is_empty()))
                .map(|seg| seg.to_string())
        })
        .unwrap_or_default()
}

fn insert_header_lossy(map: &mut reqwest::header::HeaderMap, name: &str, value: &str) {
    let Ok(header_name) = reqwest::header::HeaderName::from_bytes(name.as_bytes()) else {
        return;
    };
    if let Ok(header_value) = reqwest::header::HeaderValue::from_str(value) {
        map.append(header_name, header_value);
    } else if let Ok(header_value) = reqwest::header::HeaderValue::from_bytes(value.as_bytes()) {
        map.append(header_name, header_value);
    }
}

fn website_play_base_url(origin: &str, subject_id: &str, season: usize, episode: usize) -> String {
    format!(
        "{origin}/wefeed-h5api-bff/subject/play?seep=all&subjectId={}&se={}&ep={}",
        enc_id(subject_id),
        season,
        episode
    )
}

fn website_player_headers(play_url: &str, page_url: &str) -> reqwest::header::HeaderMap {
    let mut map = reqwest::header::HeaderMap::new();
    let same_origin = origin_of(play_url) == origin_of(page_url);
    insert_header_lossy(&mut map, "accept", "application/json");
    insert_header_lossy(&mut map, "referer", page_url);
    insert_header_lossy(&mut map, "user-agent", adapt::WEB_USER_AGENT);
    insert_header_lossy(&mut map, "accept-language", "en-US,en;q=0.9");
    insert_header_lossy(
        &mut map,
        "sec-ch-ua",
        "\"Chromium\";v=\"159\", \"Not/A)Brand\";v=\"8\"",
    );
    insert_header_lossy(&mut map, "sec-ch-ua-mobile", "?1");
    insert_header_lossy(&mut map, "sec-ch-ua-platform", "\"Android\"");
    insert_header_lossy(&mut map, "sec-fetch-dest", "empty");
    insert_header_lossy(&mut map, "sec-fetch-mode", "cors");
    insert_header_lossy(
        &mut map,
        "sec-fetch-site",
        if same_origin {
            "same-origin"
        } else {
            "cross-site"
        },
    );
    insert_header_lossy(&mut map, "x-client-info", "{\"timezone\":\"Asia/Kolkata\"}");
    insert_header_lossy(&mut map, "x-no-high-risk-restrict", "0");
    insert_header_lossy(&mut map, "x-request-lang", "en");
    insert_header_lossy(&mut map, "x-source", "");
    insert_header_lossy(
        &mut map,
        "x-u-aid",
        &crate::providers::moviebox::crypto::random_uuid(),
    );
    insert_header_lossy(&mut map, "x-vip-restrict", "0");
    insert_header_lossy(&mut map, "x-fetc-url", "h5sec\u{a0}");
    insert_header_lossy(&mut map, "x-fetch-thief", "everyday\u{a0}");
    insert_header_lossy(&mut map, "x-fetch-thief1", "everyday1\u{a0}");
    if !same_origin {
        insert_header_lossy(&mut map, "origin", &origin_of(page_url));
    }
    map
}

fn website_required_headers(page_url: &str) -> reqwest::header::HeaderMap {
    let mut map = reqwest::header::HeaderMap::new();
    insert_header_lossy(&mut map, "accept", "application/json");
    insert_header_lossy(&mut map, "referer", page_url);
    insert_header_lossy(&mut map, "user-agent", adapt::WEB_USER_AGENT);
    insert_header_lossy(&mut map, "x-fetc-url", "h5sec\u{a0}");
    insert_header_lossy(&mut map, "x-fetch-thief", "everyday\u{a0}");
    insert_header_lossy(&mut map, "x-fetch-thief1", "everyday1\u{a0}");
    map
}

fn website_is_refused(status: u16, text: &str, payload: Option<&Value>) -> bool {
    if status == 401 || status == 403 {
        return true;
    }
    if text.contains("aoneroom.com/other/") || text.contains("aoneroom.com\\/other\\/") {
        return true;
    }
    let Some(payload) = payload else {
        return false;
    };
    let data = payload.get("data").unwrap_or(payload);
    for arr_name in ["streams", "dash"] {
        if let Some(arr) = data.get(arr_name).and_then(Value::as_array) {
            for stream in arr {
                let locked = stream
                    .get("vipLocked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let url = stream.get("url").and_then(Value::as_str).unwrap_or("");
                if locked && url.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

fn episode_key_from_title(title: &str) -> Option<(usize, usize)> {
    let upper = title.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'S' {
            let mut j = i + 1;
            let mut season_digits = String::new();
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                season_digits.push(bytes[j] as char);
                j += 1;
            }
            if !season_digits.is_empty() && j < bytes.len() && bytes[j] == b'E' {
                let mut k = j + 1;
                let mut episode_digits = String::new();
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    episode_digits.push(bytes[k] as char);
                    k += 1;
                }
                if !episode_digits.is_empty() {
                    if let (Ok(season), Ok(episode)) = (
                        season_digits.parse::<usize>(),
                        episode_digits.parse::<usize>(),
                    ) {
                        return Some((season, episode));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn legacy_fill_path(subject_id: &str, season: usize, episode: usize, resolution: u64) -> String {
    format!(
        "/wefeed-mobile-bff/subject-api/resource?subjectId={}&page=1&perPage=20&all=0&pagerMode=2&resolution={}&se={}&epFrom={}&epTo={}&isVip=true",
        enc_id(subject_id),
        resolution,
        season,
        episode,
        episode
    )
}

fn enc_id(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn is_positive_resource_id(resource_id: &str) -> bool {
    matches!(resource_id.parse::<i64>(), Ok(value) if value > 0)
}

fn resource_position_query(subject_id: &str, resource_id: &str, failed_url: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("subjectId", subject_id)
        .append_pair("resourceId", resource_id)
        .append_pair("failUrl", failed_url)
        .append_pair("failCode", "404")
        .append_pair("resourceNum", "0")
        .append_pair("isVip", "true")
        .finish()
}

fn resource_position_path(subject_id: &str, resource_id: &str, failed_url: &str) -> String {
    format!(
        "/wefeed-mobile-bff/subject-api/resource-position/v2?{}",
        resource_position_query(subject_id, resource_id, failed_url)
    )
}

fn resource_position_path_v1(subject_id: &str, resource_id: &str, failed_url: &str) -> String {
    format!(
        "/wefeed-mobile-bff/subject-api/resource-position?{}",
        resource_position_query(subject_id, resource_id, failed_url)
    )
}

pub const PLACEHOLDER_ONLY_MESSAGE: &str =
    "MovieBox is serving a placeholder clip instead of this title";

fn placeholder_stream_count(payload: &Value) -> usize {
    payload
        .get("data")
        .unwrap_or(payload)
        .get("streams")
        .and_then(Value::as_array)
        .map_or(0, |streams| {
            streams
                .iter()
                .filter_map(|stream| stream.get("url").and_then(Value::as_str))
                .filter(|url| adapt::is_deprecation_notice_url(url))
                .count()
        })
}

fn empty_streams_error(
    placeholders: usize,
    play_info_error: Option<ScraperError>,
) -> ProviderError {
    if placeholders > 0 {
        ProviderError::Unavailable(PLACEHOLDER_ONLY_MESSAGE.to_string())
    } else if let Some(error) = play_info_error {
        ProviderError::from(error)
    } else {
        ProviderError::Unavailable("No stream sources available".to_string())
    }
}

fn episode_resource_path(subject_id: &str, season: usize, episode: usize) -> String {
    episode_resource_path_with_resolution(subject_id, season, episode, 0)
}

fn episode_resource_path_with_resolution(
    subject_id: &str,
    season: usize,
    episode: usize,
    resolution: u64,
) -> String {
    format!(
        "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution={}&se={}&epFrom={}&epTo={}&isVip=true",
        enc_id(subject_id),
        resolution,
        season,
        episode,
        episode
    )
}

pub fn resource_page_path(
    subject_id: &str,
    season: usize,
    episode: usize,
    resolution: u32,
    page: usize,
) -> String {
    let res_param = if resolution == 0 {
        String::new()
    } else {
        format!("&resolution={}", resolution)
    };

    if season == 0 && episode == 0 {
        format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&page={}&perPage=20{}",
            enc_id(subject_id),
            page,
            res_param
        )
    } else {
        format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&se={}&ep={}&page={}&perPage=20{}",
            enc_id(subject_id),
            season,
            episode,
            page,
            res_param
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_episode_resource_path_targets_exact_episode() {
        for (season, episode) in [(0, 0), (5, 1), (2, 25)] {
            let path = episode_resource_path("123", season, episode);
            let url = url::Url::parse(&format!("https://example.com{path}")).unwrap();
            let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(url.path(), "/wefeed-mobile-bff/subject-api/resource/v2");
            assert_eq!(params["subjectId"], "123");
            assert_eq!(params["se"], season.to_string());
            assert_eq!(params["epFrom"], episode.to_string());
            assert_eq!(params["epTo"], episode.to_string());
            assert_eq!(params["page"], "1");
        }
    }

    #[test]
    fn test_is_positive_resource_id() {
        assert!(is_positive_resource_id("4124147181320290752"));
        assert!(!is_positive_resource_id("0"));
        assert!(!is_positive_resource_id("-3048411739470527815"));
        assert!(!is_positive_resource_id(""));
    }

    #[test]
    fn test_resource_position_path_encodes_failed_url() {
        let origin = "https://cdn.example.com/notice.mp4?sign=a+b&t=123";
        let path = resource_position_path("123", "456", origin);
        let url = url::Url::parse(&format!("https://example.com{path}")).unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(
            url.path(),
            "/wefeed-mobile-bff/subject-api/resource-position/v2"
        );
        assert_eq!(params["subjectId"], "123");
        assert_eq!(params["resourceId"], "456");
        assert_eq!(params["failUrl"], origin);
        assert_eq!(params["failCode"], "404");
        assert_eq!(params["resourceNum"], "0");
        assert_eq!(params["isVip"], "true");
        assert_eq!(params.len(), 6);
    }

    #[test]
    fn test_resource_page_path_movie() {
        let path = resource_page_path("12345", 0, 0, 0, 1);
        assert_eq!(
            path,
            "/wefeed-mobile-bff/subject-api/resource?subjectId=12345&page=1&perPage=20"
        );
    }

    #[test]
    fn test_resource_page_path_series_with_se_and_ep() {
        let path = resource_page_path("67890", 2, 5, 0, 1);
        assert_eq!(
            path,
            "/wefeed-mobile-bff/subject-api/resource?subjectId=67890&se=2&ep=5&page=1&perPage=20"
        );
    }

    #[test]
    fn test_resource_page_path_with_resolution() {
        let path = resource_page_path("67890", 1, 10, 1080, 2);
        assert_eq!(
            path,
            "/wefeed-mobile-bff/subject-api/resource?subjectId=67890&se=1&ep=10&page=2&perPage=20&resolution=1080"
        );
    }

    #[test]
    fn test_placeholder_stream_count_detects_upgrade_clip() {
        let payload = json!({"data": {"streams": [
            {"url": "https://macdn.aoneroom.com/other/2026/10/10/80da52722ee7de7a4303290af6783424.mp4"},
            {"url": "https://bcdn.hakunaymatata.com/resource/real.mp4"},
        ]}});
        assert_eq!(placeholder_stream_count(&payload), 1);
        assert_eq!(placeholder_stream_count(&json!({})), 0);
    }

    #[test]
    fn test_website_headers_include_fetch_thief1() {
        let page = "https://moviebox01.com/detail/0GZltla0ZUa";
        let player = website_player_headers(
            "https://h5-api.aoneroom.com/wefeed-h5api-bff/subject/play?subjectId=1&se=0&ep=0",
            page,
        );
        let required = website_required_headers(page);
        for headers in [&player, &required] {
            assert_eq!(
                headers.get("x-fetch-thief1").map(|value| value.as_bytes()),
                Some("everyday1\u{a0}".as_bytes())
            );
        }
    }

    #[test]
    fn test_website_play_url_includes_seep_all() {
        assert_eq!(
            website_play_base_url("https://h5-api.aoneroom.com", "1", 0, 0),
            "https://h5-api.aoneroom.com/wefeed-h5api-bff/subject/play?seep=all&subjectId=1&se=0&ep=0"
        );
    }

    #[test]
    fn test_empty_streams_error_explains_placeholder_only_titles() {
        let err = empty_streams_error(2, Some(ScraperError::HostsExhausted));
        assert_eq!(
            err.to_string(),
            format!("Provider is temporarily unavailable: {PLACEHOLDER_ONLY_MESSAGE}")
        );
        assert!(!err.to_string().contains("No stream sources"));
    }

    #[test]
    fn test_empty_streams_error_surfaces_api_failure() {
        let err = empty_streams_error(0, Some(ScraperError::ApiStatus(503)));
        assert_eq!(
            err.to_string(),
            "Provider is temporarily unavailable: HTTP status 503"
        );
        let err = empty_streams_error(0, None);
        assert!(err.to_string().contains("No stream sources"));
    }

    #[test]
    fn test_play_info_is_limited_detection() {
        let preview = json!({
            "streams": [{
                "url": "https://sbcdn.example.com/preview/1/index.mpd",
                "duration": 900,
                "resolutions": "1080,720,480"
            }]
        });
        assert!(play_info_is_limited(&preview, 8086));
        let throttled = json!({
            "cdnThrottleLevel": 1,
            "streams": [{
                "url": "https://sbcdn.example.com/low/480p/1/index.mpd",
                "duration": 8086
            }]
        });
        assert!(play_info_is_limited(&throttled, 8086));
        let shortened = json!({
            "streams": [{
                "url": "https://cdn.example.com/dash/x/index.mpd",
                "duration": 900
            }]
        });
        assert!(play_info_is_limited(&shortened, 8086));
        let full = json!({
            "cdnThrottleLevel": 0,
            "streams": [{
                "url": "https://sbcdn.example.com/low/480p/1/index.mpd",
                "duration": 8086
            }]
        });
        assert!(!play_info_is_limited(&full, 8086));
        assert!(!play_info_is_limited(&full, 0));
    }

    #[test]
    fn test_play_info_preview_detection() {
        let preview = json!({
            "streams": [{
                "url": "https://sbcdn.example.com/preview/1/index.mpd",
                "duration": 900,
                "resolutions": "1080,720,480"
            }]
        });
        assert!(play_info_is_preview(&preview, 8536));
        assert!(play_info_is_preview(&preview, 0));
        let shortened = json!({
            "streams": [{
                "url": "https://cdn.example.com/dash/x/index.mpd",
                "duration": 900
            }]
        });
        assert!(play_info_is_preview(&shortened, 8536));
        assert!(!play_info_is_preview(&shortened, 0));
        let full = json!({
            "cdnThrottleLevel": 0,
            "streams": [{
                "url": "https://sbcdn.example.com/low/480p/1/index.mpd",
                "duration": 8536
            }]
        });
        assert!(!play_info_is_preview(&full, 8536));
        assert!(!play_info_is_preview(&full, 0));
    }

    #[test]
    fn test_site_detail_url_for_id_matches_listed() {
        assert_eq!(
            site_detail_url_for_id("3524689677854955800").as_deref(),
            Some("https://moviebox01.com/detail/GP9Smmc7nc4")
        );
        assert!(site_detail_url_for_id("not-a-number").is_none());
    }

    #[test]
    fn test_push_unique_keeps_distinct_dash_qualities() {
        let make = |quality: &str| {
            let mut rel = adapt::moviebox_play_info_json_to_releases(
                &json!({"streams": [{
                    "id": "1",
                    "url": "https://cdn.example.com/dash/x/index.mpd",
                    "resolutions": quality.trim_end_matches('p'),
                    "duration": 8000,
                    "size": "1000000"
                }]}),
                0,
                0,
                "TestAgent/1.0",
            )
            .remove(0);
            rel.quality = Some(quality.to_string());
            rel
        };
        let mut releases = Vec::new();
        let mut seen = std::collections::HashSet::new();
        push_unique_release(&mut releases, &mut seen, make("1080p"));
        push_unique_release(&mut releases, &mut seen, make("720p"));
        push_unique_release(&mut releases, &mut seen, make("720p"));
        assert_eq!(releases.len(), 2);
    }

    #[test]
    fn test_play_info_headers_beat_detector_and_resource_duplicates() {
        let stream_url = "https://sbcdn7.hakunaymatata.com/low/480p/21508460/v1/377798/index.mpd";
        let detector_payload = json!({
            "title": "Obsession",
            "resourceDetectors": [{
                "downloadUrl": stream_url,
                "resourceLink": "Obsession 480P",
                "resourceId": "1001"
            }]
        });
        let play_info_payload = json!({
            "data": {
                "title": "Obsession",
                "streams": [{
                    "id": "1001",
                    "url": stream_url,
                    "resolutions": "480",
                    "format": "MP4",
                    "signCookie": "Edge-Cache-Cookie=urlprefix=aHR0cHM6Ly9zYmNkbjc:sign=abc:t=1999999999"
                }]
            }
        });

        let mut releases = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for rel in
            adapt::moviebox_detector_json_to_releases(&detector_payload, 0, 0, "TestAgent/1.0")
        {
            push_unique_release(&mut releases, &mut seen, rel);
        }
        for rel in
            adapt::moviebox_play_info_json_to_releases(&play_info_payload, 0, 0, "TestAgent/1.0")
        {
            push_unique_release(&mut releases, &mut seen, rel);
        }

        assert_eq!(releases.len(), 1);
        assert!(has_cookie_header(&releases[0]));
        assert!(
            releases[0].mirrors[0]
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("referer"))
        );
    }

    #[test]
    fn test_stream_probe_classification() {
        for status in [
            200u16, 206, 301, 302, 307, 308, 408, 425, 426, 429, 500, 503,
        ] {
            assert!(
                !stream_probe_status_is_dead(status),
                "status {status} should be kept"
            );
            assert!(!stream_probe_outcome_is_dead(Some(status), false));
        }
        for status in [400u16, 401, 403, 404, 405, 410, 416] {
            assert!(
                stream_probe_status_is_dead(status),
                "status {status} should be dead"
            );
        }
        assert!(!stream_probe_outcome_is_dead(None, true));
        assert!(stream_probe_outcome_is_dead(None, false));
    }

    #[test]
    fn test_stream_probe_groups_dedupe_by_url() {
        let make_dash = |quality: &str| {
            let mut rel = adapt::moviebox_play_info_json_to_releases(
                &json!({"streams": [{
                    "id": "1",
                    "url": "https://cdn.example.com/dash/x/index.mpd",
                    "resolutions": quality.trim_end_matches('p'),
                    "duration": 8000,
                    "size": "1000000"
                }]}),
                0,
                0,
                "TestAgent/1.0",
            )
            .remove(0);
            rel.quality = Some(quality.to_string());
            rel
        };
        let mp4 = adapt::moviebox_play_info_json_to_releases(
            &json!({"streams": [{
                "id": "2",
                "url": "https://cdn.example.com/files/movie.mp4",
                "resolutions": "720",
                "duration": 8000,
                "size": "1000000"
            }]}),
            0,
            0,
            "TestAgent/1.0",
        )
        .remove(0);
        let releases = vec![make_dash("1080p"), make_dash("720p"), mp4];
        let groups = stream_probe_groups(&releases);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "https://cdn.example.com/dash/x/index.mpd");
        assert_eq!(groups[1].0, "https://cdn.example.com/files/movie.mp4");
    }

    #[test]
    fn test_filter_dead_rows_keeps_original_when_all_dead() {
        let make = |url: &str, quality: &str| {
            let mut rel = adapt::moviebox_play_info_json_to_releases(
                &json!({"streams": [{
                    "id": "1",
                    "url": url,
                    "resolutions": quality.trim_end_matches('p'),
                    "duration": 8000,
                    "size": "1000000"
                }]}),
                0,
                0,
                "TestAgent/1.0",
            )
            .remove(0);
            rel.quality = Some(quality.to_string());
            rel
        };
        let dash_url = "https://cdn.example.com/dash/x/index.mpd";
        let mp4_url = "https://cdn.example.com/files/movie.mp4";
        let releases = vec![
            make(dash_url, "1080p"),
            make(dash_url, "720p"),
            make(mp4_url, "720p"),
        ];
        let mut dead: std::collections::HashSet<String> = std::collections::HashSet::new();
        dead.insert(dash_url.to_string());
        let filtered = filter_dead_stream_rows(releases.clone(), &dead);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].direct_url(), Some(mp4_url));

        dead.insert(mp4_url.to_string());
        let kept_all = filter_dead_stream_rows(releases.clone(), &dead);
        assert_eq!(kept_all.len(), releases.len());

        let untouched =
            filter_dead_stream_rows(releases.clone(), &std::collections::HashSet::new());
        assert_eq!(untouched.len(), releases.len());
    }

    #[test]
    fn test_dash_height_ruled_out_only_on_successful_read() {
        assert!(!dash_height_ruled_out(None, 720));
        let heights = vec![1080, 720, 480];
        assert!(!dash_height_ruled_out(Some(&heights), 720));
        assert!(dash_height_ruled_out(Some(&heights), 360));
        assert!(dash_height_ruled_out(Some(&Vec::new()), 720));
    }

    #[test]
    fn test_dedupe_alt_releases_preserves_base_choices() {
        let make = |url: &str, quality: &str| {
            let mut rel = adapt::moviebox_play_info_json_to_releases(
                &json!({"streams": [{
                    "id": "1",
                    "url": url,
                    "resolutions": quality.trim_end_matches('p'),
                    "duration": 8000,
                    "size": "1000000"
                }]}),
                0,
                0,
                "TestAgent/1.0",
            )
            .remove(0);
            rel.quality = Some(quality.to_string());
            rel
        };
        let mobile_1080 = "https://cdn.example.com/a/movie.mp4";
        let resource_1080 = "https://cdn.example.com/r/movie.mp4";
        let web_1080 = "https://cdn.example.com/b/movie.mp4";
        let web_720 = "https://cdn.example.com/b/movie720.mp4";
        let web_720_dup = "https://cdn.example.com/c/movie720.mp4";
        let releases = vec![
            make(mobile_1080, "1080p"),
            make(resource_1080, "1080p"),
            make(web_1080, "1080p"),
            make(web_720, "720p"),
            make(web_720_dup, "720p"),
        ];
        let mut alt_keys: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        for rel in &releases[2..] {
            alt_keys.insert(alt_release_key(rel));
        }
        let deduped = dedupe_alt_releases_by_height(releases.clone(), &alt_keys);
        assert_eq!(deduped.len(), 3);
        assert_eq!(deduped[0].direct_url(), Some(mobile_1080));
        assert_eq!(deduped[1].direct_url(), Some(resource_1080));
        assert_eq!(deduped[2].direct_url(), Some(web_720));

        let survivors = vec![releases[2].clone(), releases[3].clone()];
        let deduped = dedupe_alt_releases_by_height(survivors, &alt_keys);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].direct_url(), Some(web_1080));
    }
}
