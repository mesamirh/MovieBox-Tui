use std::time::Duration;

use crate::providers::models::{
    CatalogItem, Episode, MediaDetails, MediaType, ProviderKind, ProviderMediaId, Release, Season,
    SourceMirror,
};

use super::parser::{CircleFtpSearchResponse, circleftp_search_to_catalog};

pub type CircleFtpError = crate::providers::bdix::common::BdixError;

type PostCache =
    std::sync::Arc<std::sync::Mutex<Option<(String, std::time::Instant, serde_json::Value)>>>;

#[derive(Clone)]
pub struct CircleFtpClient {
    client: reqwest::Client,
    base_url: String,
    post_cache: PostCache,
}

impl Default for CircleFtpClient {
    fn default() -> Self {
        Self::new()
    }
}

pub const BASE_URL: &str = "http://new.circleftp.net:5000";
pub const API_URL: &str = "http://new.circleftp.net:5000/api";
pub const POSTS_URL: &str = "http://new.circleftp.net:5000/api/posts";
pub const UPLOADS_URL: &str = "http://new.circleftp.net:5000/uploads/";

impl CircleFtpClient {
    pub fn new() -> Self {
        Self {
            client: build_client(),
            base_url: API_URL.to_string(),
            post_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    async fn fetch_post(&self, id: &str) -> Result<serde_json::Value, CircleFtpError> {
        if let Ok(lock) = self.post_cache.lock()
            && let Some((cached_id, ts, val)) = lock.as_ref()
            && cached_id == id
            && ts.elapsed() < Duration::from_secs(60)
        {
            return Ok(val.clone());
        }
        let url = format!("{}/posts/{}", self.base_url, id);
        let resp = self.client.get(&url).send().await?.error_for_status()?;
        let json: serde_json::Value = crate::net::read_capped(resp, 8 * 1024 * 1024)
            .await
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
            .map_err(CircleFtpError::Parse)?;
        if let Ok(mut lock) = self.post_cache.lock() {
            *lock = Some((id.to_string(), std::time::Instant::now(), json.clone()));
        }
        Ok(json)
    }

    pub async fn search(&self, query: &str) -> Result<Vec<CatalogItem>, CircleFtpError> {
        let mut url = reqwest::Url::parse(&format!("{}/posts", self.base_url))
            .map_err(|e| CircleFtpError::Parse(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("searchTerm", query)
            .append_pair("order", "desc");

        let resp = self.client.get(url).send().await?.error_for_status()?;

        let search_resp: CircleFtpSearchResponse = crate::net::read_capped(resp, 8 * 1024 * 1024)
            .await
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
            .map_err(CircleFtpError::Parse)?;
        Ok(circleftp_search_to_catalog(&search_resp))
    }

    pub async fn details(&self, id: &str) -> Result<MediaDetails, CircleFtpError> {
        let json = self.fetch_post(id).await?;

        let title = json
            .get("title")
            .or(json.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let r#type = json.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let media_type =
            if r#type.eq_ignore_ascii_case("series") || r#type.eq_ignore_ascii_case("tv") {
                MediaType::Series
            } else {
                MediaType::Movie
            };
        let year = json.get("year").and_then(|v| {
            if v.is_number() {
                Some(v.to_string())
            } else {
                v.as_str().map(|s| s.to_string())
            }
        });

        let poster_url = json
            .get("image")
            .or(json.get("imageSm"))
            .and_then(|v| v.as_str())
            .map(|s| crate::providers::models::absolutize_url(UPLOADS_URL, s));

        let mut seasons = Vec::new();
        if media_type == MediaType::Series {
            if let Some(content) = json.get("content").and_then(|v| v.as_array()) {
                for (s_idx, s_val) in content.iter().enumerate() {
                    let mut episodes = Vec::new();
                    if let Some(ep_arr) = s_val.get("episodes").and_then(|v| v.as_array()) {
                        for (e_idx, e_val) in ep_arr.iter().enumerate() {
                            let ep_title = e_val
                                .get("title")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            episodes.push(Episode {
                                season: s_idx + 1,
                                number: e_idx + 1,
                                title: ep_title,
                                overview: None,
                            });
                        }
                    }
                    seasons.push(Season {
                        number: s_idx + 1,
                        episodes,
                    });
                }
            }
        }

        let description = json
            .get("metaData")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let duration = json
            .get("watchTime")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let mut genres = Vec::new();
        if let Some(cats) = json.get("categories").and_then(|v| v.as_array()) {
            for cat in cats {
                if let Some(name) = cat.get("name").and_then(|v| v.as_str()) {
                    genres.push(name.to_string());
                }
            }
        }

        let title_full = json.get("title").and_then(|v| v.as_str()).unwrap_or("");

        let t_lower = title_full.to_lowercase();

        let audios = crate::providers::bdix::common::detect_audio_language(title_full);

        let prints = [
            ("cam", "CAM"),
            ("hdcam", "CAM"),
            ("hdtc", "HDTC"),
            ("tc", "HDTC"),
            ("hdrip", "HDRip"),
            ("hd rip", "HDRip"),
            ("webrip", "WEBRip"),
            ("web-rip", "WEBRip"),
            ("webdl", "WEB-DL"),
            ("web-dl", "WEB-DL"),
            ("bluray", "BluRay"),
            ("brrip", "BluRay"),
        ]
        .iter()
        .find(|(k, _)| t_lower.contains(k))
        .map(|(_, v)| v.to_string());

        Ok(MediaDetails {
            has_resource: None,
            id: ProviderMediaId {
                provider: ProviderKind::BdixCircleFtp,
                value: id.to_string(),
            },
            title,
            media_type,
            year,
            description,
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints,
            audios,
            poster_url,
            duration,
            genres,
            seasons,
            dubs: vec![],
        })
    }

    async fn fetch_size(&self, link: &str) -> Option<u64> {
        if reqwest::Url::parse(link)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .as_deref()
            != Some("new.circleftp.net")
        {
            return None;
        }
        tokio::time::timeout(Duration::from_millis(1200), self.client.head(link).send())
            .await
            .ok()?
            .ok()?
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()
    }

    pub async fn releases(
        &self,
        id: &str,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<Release>, CircleFtpError> {
        let json = self.fetch_post(id).await?;

        let mut releases = Vec::new();
        let r#type = json.get("type").and_then(|v| v.as_str()).unwrap_or("");

        let quality_str = json.get("quality").and_then(|v| v.as_str()).unwrap_or("");
        let quality = crate::providers::bdix::common::detect_resolution(quality_str);

        let title_str = json.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let codec = crate::providers::bdix::common::detect_codec(title_str);
        let language = crate::providers::bdix::common::detect_audio_language(title_str);

        if r#type.eq_ignore_ascii_case("series") || r#type.eq_ignore_ascii_case("tv") {
            if let (Some(target_s), Some(target_e)) = (season, episode) {
                if let Some(content) = json.get("content").and_then(|v| v.as_array()) {
                    if let Some(s_val) = content.get(target_s.saturating_sub(1)) {
                        if let Some(ep_arr) = s_val.get("episodes").and_then(|v| v.as_array()) {
                            if let Some(e_val) = ep_arr.get(target_e.saturating_sub(1)) {
                                if let Some(link) = e_val.get("link").and_then(|v| v.as_str())
                                    && let Some(resolved) = resolve_link(link)
                                {
                                    let filename = decode_link_segment(&resolved);
                                    let size_bytes = self.fetch_size(&resolved).await;

                                    releases.push(Release {
                                        provider: ProviderKind::BdixCircleFtp,
                                        filename,
                                        quality: quality.clone(),
                                        codec: codec.clone(),
                                        language: language.clone(),
                                        size_bytes,
                                        season: Some(target_s),
                                        episode: Some(target_e),
                                        mirrors: vec![SourceMirror {
                                            label: "CircleFTP".to_string(),
                                            resolver_url: resolved,
                                            headers: Vec::new(),
                                            direct_file: true,
                                        }],
                                        resource_id: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else {
            if let Some(content) = json.get("content").and_then(|v| v.as_str())
                && let Some(resolved) = resolve_link(content)
            {
                let filename = decode_link_segment(&resolved);
                let size_bytes = self.fetch_size(&resolved).await;

                releases.push(Release {
                    provider: ProviderKind::BdixCircleFtp,
                    filename,
                    quality: quality.clone(),
                    codec: codec.clone(),
                    language: language.clone(),
                    size_bytes,
                    season: None,
                    episode: None,
                    mirrors: vec![SourceMirror {
                        label: "CircleFTP".to_string(),
                        resolver_url: resolved,
                        headers: Vec::new(),
                        direct_file: true,
                    }],
                    resource_id: None,
                });
            }
        }

        if releases.is_empty() {
            return Err(CircleFtpError::Parse(format!(
                "circleftp response for {id} had no playable link (type '{}')",
                r#type
            )));
        }
        Ok(releases)
    }
}

fn resolve_link(link: &str) -> Option<String> {
    let trimmed = link.trim();
    if crate::net::is_http_url(trimmed) {
        let parsed = reqwest::Url::parse(trimmed).ok()?;
        if parsed.host_str() == Some("new.circleftp.net") {
            return Some(trimmed.to_string());
        }
        return None;
    }
    let base = reqwest::Url::parse(BASE_URL).ok()?;
    let joined = base.join(trimmed).ok()?;
    if joined.host_str() == Some("new.circleftp.net") {
        Some(joined.to_string())
    } else {
        None
    }
}

fn decode_link_segment(link: &str) -> String {
    let segment = link.split('/').next_back().unwrap_or("Video File");
    percent_encoding::percent_decode_str(segment)
        .decode_utf8_lossy()
        .into_owned()
}

fn build_client() -> reqwest::Client {
    crate::providers::bdix::common::build_bdix_client(None)
}
