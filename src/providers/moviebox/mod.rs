pub mod adapt;
pub mod client;
pub mod crypto;
pub mod session;
pub mod title;
pub mod ugc;

pub use title::clean_moviebox_title;

pub const STREAM_REFERER: &str = "https://sportslive.wine";
use crate::providers::models::{CatalogItem, MediaDetails, ProviderError, ProviderKind, Release};
use crate::providers::{Provider, ProviderCapabilities};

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

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_search: true,
            supports_pagination: true,
            supports_series: true,
            supports_subtitles: true,
            supports_homepage: true,
        }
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
}

impl crate::providers::ReleaseProvider for client::MovieBoxClient {
    async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let resource_path = episode_resource_path(id, season, episode);
        let details_path = format!("/wefeed-mobile-bff/subject-api/get?subjectId={id}");
        let (details_res, play_info_res, resources_res) = tokio::join!(
            self.get(&details_path),
            self.get_play_info(id, season, episode),
            self.get(&resource_path)
        );

        let mut detector_releases = Vec::new();
        let mut play_info_releases = Vec::new();
        let mut placeholders = 0;
        let mut play_info_error = None;
        let mut preview_seconds = None;
        let mut low_stream_height = None;

        match details_res {
            Ok(json) => {
                detector_releases = adapt::moviebox_detector_json_to_releases(
                    &json,
                    season,
                    episode,
                    self.user_agent(),
                );
            }
            Err(error) => log::warn!("moviebox subject details failed: {error}"),
        }

        match play_info_res {
            Ok(json) => {
                placeholders += placeholder_stream_count(&json);
                preview_seconds = adapt::play_info_preview_seconds(&json);
                low_stream_height = adapt::play_info_low_stream_height(&json);
                play_info_releases = adapt::moviebox_play_info_json_to_releases(
                    &json,
                    season,
                    episode,
                    self.user_agent(),
                );
            }
            Err(error) => {
                log::warn!("moviebox play-info failed: {error}");
                play_info_error = Some(error);
            }
        }

        let mut items = match resources_res {
            Ok(payload) => {
                let mut rows = extract_episode_rows(&payload, season, episode, None);
                let missing_resolutions = missing_collection_resolutions(&payload, &rows);
                if !missing_resolutions.is_empty() {
                    let fetches = missing_resolutions.into_iter().map(|res| async move {
                        let path =
                            episode_resource_path_with_resolution(id, season, episode, res);
                        match self.get(&path).await {
                            Ok(extra_payload) => {
                                extract_episode_rows(&extra_payload, season, episode, Some(res))
                            }
                            Err(error) => {
                                log::warn!(
                                    "moviebox resource/v2 for {id} s{season}e{episode} at {res}p failed: {error}"
                                );
                                Vec::new()
                            }
                        }
                    });
                    for extra_rows in futures::future::join_all(fetches).await {
                        rows.extend(extra_rows);
                    }
                }
                rows
            }
            Err(error) if detector_releases.is_empty() && play_info_releases.is_empty() => {
                log::warn!("moviebox resource listing failed: {error}");
                let page = episode.saturating_sub(1) / 20 + 1;
                self.fetch_resource_page(id, season, episode, 0, page)
                    .await
                    .map_err(ProviderError::from)?
                    .0
            }
            Err(error) => {
                log::warn!("moviebox resource listing failed: {error}");
                Vec::new()
            }
        };

        let ugc_filled = ugc::fill_missing_links(self, id, &mut items).await;

        let mut recovered_direct: Vec<(Release, Option<u64>)> = Vec::new();
        for (idx, item) in items.into_iter().enumerate() {
            let duration_secs = item_duration_secs(&item);
            let mut rel = adapt::moviebox_resource_item_to_release(&item);
            if (season != 0 || episode != 0)
                && (rel.season != Some(season) || rel.episode != Some(episode))
            {
                continue;
            }
            if ugc_filled.contains(&idx) {
                for mirror in &mut rel.mirrors {
                    mirror.direct_file = true;
                    mirror.headers =
                        vec![("User-Agent".to_string(), self.user_agent().to_string())];
                }
            } else if rel.mirrors.is_empty() {
                let raw_link = item
                    .get("resourceLink")
                    .or_else(|| item.get("url"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let is_notice = adapt::is_deprecation_notice_url(raw_link);
                let should_recover = raw_link.is_empty() || is_notice;
                let Some(resource_id) = rel
                    .resource_id
                    .as_deref()
                    .filter(|rid| !rid.is_empty() && *rid != "0")
                else {
                    continue;
                };
                if !should_recover {
                    continue;
                }
                if is_notice {
                    placeholders += 1;
                }
                let payload = match self.get_resource_position(id, resource_id, raw_link).await {
                    Ok(payload) => payload,
                    Err(error) => {
                        log::warn!("moviebox direct file recovery failed: {error}");
                        continue;
                    }
                };
                let Some(recovered) = adapt::moviebox_resource_position_json_to_release(
                    &payload,
                    &rel,
                    self.user_agent(),
                ) else {
                    continue;
                };
                rel = recovered;
            }
            if !rel.mirrors.is_empty() {
                recovered_direct.push((rel, duration_secs));
            }
        }

        filter_limited_play_info_releases(
            &mut play_info_releases,
            preview_seconds,
            low_stream_height,
            &recovered_direct,
            &detector_releases,
        );

        let mut releases = Vec::new();
        let mut seen_urls = std::collections::HashSet::new();
        for rel in detector_releases
            .into_iter()
            .chain(play_info_releases)
            .chain(recovered_direct.into_iter().map(|(rel, _)| rel))
        {
            if let Some(url) = rel.direct_url() {
                let base = url.split('?').next().unwrap_or(url).to_string();
                if !base.is_empty() && !seen_urls.insert(base) {
                    continue;
                }
            }
            releases.push(rel);
        }

        if releases.is_empty() {
            log::warn!(
                "moviebox returned no playable files for {id} s{season}e{episode} ({placeholders} placeholder clips)"
            );
            return Err(empty_streams_error(placeholders, play_info_error));
        }

        sort_releases(&mut releases);

        Ok(releases)
    }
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
        let v2_path = resource_position_path(subject_id, resource_id, failed_url);
        let v2_res = self.get(&v2_path).await;
        if let Ok(ref payload) = v2_res {
            if resource_position_has_usable_link(payload) {
                return v2_res;
            }
            log::warn!(
                "moviebox resource-position/v2 returned empty or upgrade notice for {resource_id}, falling back to v1"
            );
        } else if let Err(ref error) = v2_res {
            log::warn!(
                "moviebox resource-position/v2 failed for {resource_id} ({error}), falling back to v1"
            );
        }

        let v1_path = resource_position_v1_path(subject_id, resource_id, failed_url);
        match self.get(&v1_path).await {
            Ok(v1_payload) => Ok(v1_payload),
            Err(v1_err) => match v2_res {
                Ok(v2_payload) => Ok(v2_payload),
                Err(_) => Err(v1_err),
            },
        }
    }

    pub async fn get_play_info(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Value, ScraperError> {
        let path = if season == 0 && episode == 0 {
            format!(
                "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={}",
                subject_id
            )
        } else {
            format!(
                "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={}&se={}&ep={}",
                subject_id, season, episode
            )
        };
        self.get(&path).await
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
            subject_id
        );
        let mut details = self.get(&path).await?;

        let stype = details
            .get("subjectType")
            .and_then(|s| s.as_i64())
            .or_else(|| details.get("stype").and_then(|s| s.as_i64()))
            .unwrap_or(1);

        if stype == 2 {
            let season_path = format!(
                "/wefeed-mobile-bff/subject-api/season-info?subjectId={}",
                subject_id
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
            page, tab_id
        );
        self.get(&path).await
    }

    pub async fn get_resources(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        page: usize,
        resolution: Option<&str>,
        per_page: usize,
    ) -> Result<Value, ScraperError> {
        let res_param = if let Some(r) = resolution {
            if r.is_empty() {
                String::new()
            } else {
                format!("&resolution={}", r)
            }
        } else {
            String::new()
        };

        let path = if season == 0 && episode == 0 {
            format!(
                "/wefeed-mobile-bff/subject-api/resource?subjectId={}&page={}&perPage={}{}",
                subject_id, page, per_page, res_param
            )
        } else {
            format!(
                "/wefeed-mobile-bff/subject-api/resource?subjectId={}&se={}&ep={}&page={}&perPage={}{}",
                subject_id, season, episode, page, per_page, res_param
            )
        };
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

    pub async fn fetch_collection_resolutions(
        &self,
        subject_id: &str,
    ) -> Result<Vec<u32>, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&page=1&perPage=20",
            subject_id
        );
        let res = self.get(&path).await?;

        let mut resolutions = Vec::new();
        if let Some(cols) = res.get("collectionResolutions").and_then(|c| c.as_array()) {
            for col in cols {
                if let Some(r) = col.get("resolution").and_then(|v| v.as_u64()) {
                    if r > 0 {
                        resolutions.push(r as u32);
                    }
                }
            }
        }

        if resolutions.is_empty() {
            if let Some(list) = res.get("list").and_then(|l| l.as_array()) {
                for item in list {
                    if let Some(r) = item.get("resolution").and_then(|v| v.as_u64()) {
                        let res_u32 = r as u32;
                        if res_u32 > 0 && !resolutions.contains(&res_u32) {
                            resolutions.push(res_u32);
                        }
                    }
                }
            }
        }

        resolutions.sort_by(|a, b| b.cmp(a));

        if resolutions.is_empty() {
            resolutions = vec![1080, 720, 480, 360];
        }
        Ok(resolutions)
    }

    pub async fn get_ext_captions(
        &self,
        subject_id: &str,
        resource_id: &str,
    ) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/get-ext-captions?subjectId={}&resourceId={}",
            subject_id, resource_id
        );
        self.get(&path).await
    }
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
    let query = resource_position_query(subject_id, resource_id, failed_url);
    format!("/wefeed-mobile-bff/subject-api/resource-position/v2?{query}")
}

fn resource_position_v1_path(subject_id: &str, resource_id: &str, failed_url: &str) -> String {
    let query = resource_position_query(subject_id, resource_id, failed_url);
    format!("/wefeed-mobile-bff/subject-api/resource-position?{query}")
}

fn resource_position_has_usable_link(payload: &Value) -> bool {
    let data = payload.get("data").unwrap_or(payload);
    let Some(list) = data.get("list").and_then(Value::as_array) else {
        return false;
    };
    let Some(first) = list.first() else {
        return false;
    };
    let link = first
        .get("resourceLink")
        .or_else(|| first.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    !link.is_empty() && !adapt::is_deprecation_notice_url(link)
}

fn row_u64(item: &Value, key: &str) -> Option<u64> {
    item.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

fn item_duration_secs(item: &Value) -> Option<u64> {
    row_u64(item, "duration").filter(|&d| d > 0)
}

fn extract_episode_rows(
    payload: &Value,
    season: usize,
    episode: usize,
    expected_resolution: Option<u32>,
) -> Vec<Value> {
    let data = payload.get("data").unwrap_or(payload);
    let Some(list) = data.get("list").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter(|row| {
            let se_matches =
                row_u64(row, "se").is_none_or(|se| se as usize == season) || (season == 0 && episode == 0);
            let ep_matches =
                row_u64(row, "ep").is_none_or(|ep| ep as usize == episode) || (season == 0 && episode == 0);
            let res_matches = expected_resolution.is_none_or(|res| {
                row_u64(row, "resolution").is_some_and(|r| r as u32 == res)
            });
            se_matches && ep_matches && res_matches
        })
        .cloned()
        .collect()
}

fn missing_collection_resolutions(payload: &Value, existing_rows: &[Value]) -> Vec<u32> {
    let data = payload.get("data").unwrap_or(payload);
    let Some(cols) = data
        .get("collectionResolutions")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let present: std::collections::HashSet<u32> = existing_rows
        .iter()
        .filter_map(|row| row_u64(row, "resolution").map(|r| r as u32))
        .filter(|&r| r > 0)
        .collect();

    let mut missing = Vec::new();
    for col in cols {
        if let Some(res) = row_u64(col, "resolution").map(|r| r as u32) {
            if res > 0 && !present.contains(&res) && !missing.contains(&res) {
                missing.push(res);
            }
        }
    }
    missing
}

fn filter_limited_play_info_releases(
    play_info_releases: &mut Vec<Release>,
    preview_seconds: Option<u64>,
    low_stream_height: Option<u64>,
    recovered_direct: &[(Release, Option<u64>)],
    detector_releases: &[Release],
) {
    let has_longer_direct = if let Some(preview_secs) = preview_seconds {
        recovered_direct
            .iter()
            .any(|(rel, dur)| !rel.mirrors.is_empty() && dur.is_some_and(|d| d > preview_secs))
            || (!detector_releases.is_empty() && preview_secs > 0)
    } else {
        recovered_direct
            .iter()
            .any(|(rel, _)| !rel.mirrors.is_empty())
            || !detector_releases.is_empty()
    };

    if has_longer_direct {
        play_info_releases.retain(|rel| {
            !rel.direct_url()
                .is_some_and(adapt::is_preview_stream_url)
        });
    }

    if let Some(low_height) = low_stream_height {
        let has_taller_direct = recovered_direct
            .iter()
            .map(|(rel, _)| rel)
            .chain(detector_releases.iter())
            .any(|rel| !rel.mirrors.is_empty() && rel.resolution_u64() > low_height);
        if has_taller_direct {
            play_info_releases.retain(|rel| {
                !rel.direct_url()
                    .is_some_and(adapt::is_low_tier_stream_url)
            });
        }
    }
}

fn sort_releases(releases: &mut [Release]) {
    releases.sort_by(|left, right| {
        let left_preview = left.direct_url().is_some_and(adapt::is_preview_stream_url);
        let right_preview = right.direct_url().is_some_and(adapt::is_preview_stream_url);
        let left_low = left.direct_url().is_some_and(adapt::is_low_tier_stream_url);
        let right_low = right.direct_url().is_some_and(adapt::is_low_tier_stream_url);
        left_preview
            .cmp(&right_preview)
            .then_with(|| left_low.cmp(&right_low))
            .then_with(|| right.resolution_u64().cmp(&left.resolution_u64()))
            .then_with(|| right.size_bytes.cmp(&left.size_bytes))
    });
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
    resolution: u32,
) -> String {
    format!(
        "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={subject_id}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution={resolution}&se={season}&epFrom={episode}&epTo={episode}&isVip=true"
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
            subject_id, page, res_param
        )
    } else {
        format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&se={}&ep={}&page={}&perPage=20{}",
            subject_id, season, episode, page, res_param
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::models::SourceMirror;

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
            assert_eq!(params["resolution"], "0");
        }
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

        let v1_path = resource_position_v1_path("123", "456", origin);
        let v1_url = url::Url::parse(&format!("https://example.com{v1_path}")).unwrap();
        assert_eq!(
            v1_url.path(),
            "/wefeed-mobile-bff/subject-api/resource-position"
        );
    }

    #[test]
    fn test_resource_position_has_usable_link() {
        assert!(!resource_position_has_usable_link(&json!({"list": []})));
        assert!(!resource_position_has_usable_link(&json!({
            "list": [{"resourceLink": "https://macdn.aoneroom.com/other/2026/10/10/upgrade.mp4"}]
        })));
        assert!(resource_position_has_usable_link(&json!({
            "list": [{"resourceLink": "https://cdn.example.com/movie.mp4"}]
        })));
    }

    #[test]
    fn test_missing_collection_resolutions() {
        let payload = json!({
            "list": [{"se": 1, "ep": 1, "resolution": 480}],
            "collectionResolutions": [
                {"resolution": 480},
                {"resolution": 720},
                {"resolution": 1080}
            ]
        });
        let rows = extract_episode_rows(&payload, 1, 1, None);
        assert_eq!(missing_collection_resolutions(&payload, &rows), vec![720, 1080]);
    }

    #[test]
    fn test_filter_limited_play_info_replaces_preview_and_low_tier() {
        let make_rel = |url: &str, quality: &str| Release {
            provider: ProviderKind::MovieBox,
            filename: "Test".to_string(),
            quality: Some(quality.to_string()),
            codec: None,
            language: None,
            size_bytes: Some(1_000_000),
            season: Some(1),
            episode: Some(1),
            mirrors: vec![SourceMirror {
                label: "Direct".to_string(),
                resolver_url: url.to_string(),
                headers: vec![],
                direct_file: true,
            }],
            resource_id: None,
        };

        let mut play_info = vec![
            make_rel("https://cdn.example.com/preview/clip.mp4", "720p"),
            make_rel("https://cdn.example.com/low/360p/clip.mp4", "360p"),
        ];
        let recovered = vec![(
            make_rel("https://cdn.example.com/resource/full.mp4", "1080p"),
            Some(3600),
        )];

        filter_limited_play_info_releases(
            &mut play_info,
            Some(120),
            Some(360),
            &recovered,
            &[],
        );
        assert!(play_info.is_empty());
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
}
