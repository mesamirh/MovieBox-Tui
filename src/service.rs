use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::models::BrowseMetrics;
use crate::providers::DynProvider;
use crate::providers::bdix::circleftp::CircleFtpClient;
use crate::providers::bdix::dhakaflix::client::DhakaFlixClient;
use crate::providers::fourkhdhub::FourKHdHubClient;
use crate::providers::models::{CatalogItem, MediaDetails, ProviderError, ProviderKind};
use crate::providers::moviebox::client::MovieBoxClient;

#[derive(Clone)]
pub struct MovieBoxService {
    providers: HashMap<ProviderKind, Arc<dyn DynProvider>>,
    moviebox_client: MovieBoxClient,
    fourk_client: Option<FourKHdHubClient>,
    addon_client: crate::providers::addons::AddonClient,
    http_client: reqwest::Client,
}

impl Default for MovieBoxService {
    fn default() -> Self {
        Self::new()
    }
}

impl MovieBoxService {
    pub fn new() -> Self {
        let http_client = crate::net::build_http_client(|| {
            crate::net::http_client_builder().timeout(std::time::Duration::from_secs(15))
        });

        let moviebox_client = MovieBoxClient::new();
        let fourk_client = match FourKHdHubClient::new() {
            Ok(client) => Some(client),
            Err(e) => {
                log::warn!("4KHDHub provider disabled: {e}");
                None
            }
        };
        let circleftp_client = CircleFtpClient::new();
        let dhakaflix_client = DhakaFlixClient::new();
        let addon_client = crate::providers::addons::AddonClient::new();
        let dramachi_client = crate::providers::dramachi::DramachiClient::new();

        let mut providers: HashMap<ProviderKind, Arc<dyn DynProvider>> = HashMap::new();

        let mb_arc = Arc::new(moviebox_client.clone());
        providers.insert(ProviderKind::MovieBox, mb_arc);

        if let Some(ref fourk) = fourk_client {
            let fourk_arc = Arc::new(fourk.clone());
            providers.insert(ProviderKind::FourKHdHub, fourk_arc);
        }

        let cf_arc = Arc::new(circleftp_client);
        providers.insert(ProviderKind::BdixCircleFtp, cf_arc);

        let df_arc = Arc::new(dhakaflix_client);
        providers.insert(ProviderKind::BdixDhakaFlix, df_arc);

        providers.insert(ProviderKind::Addons, Arc::new(addon_client.clone()));

        let dramachi_arc = Arc::new(dramachi_client);
        providers.insert(ProviderKind::Dramachi, dramachi_arc);

        Self {
            providers,
            moviebox_client,
            fourk_client,
            addon_client,
            http_client,
        }
    }

    pub fn with_provider(mut self, provider: Arc<dyn DynProvider>) -> Self {
        self.providers.insert(provider.id(), provider);
        self
    }

    pub fn has_provider(&self, provider: ProviderKind) -> bool {
        self.providers.contains_key(&provider)
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http_client
    }

    pub fn user_agent(&self) -> &str {
        self.moviebox_client.user_agent()
    }

    pub async fn init_moviebox(&self) -> Result<(), String> {
        self.moviebox_client.init().await.map_err(|e| e.to_string())
    }

    pub async fn suggest(&self, query: &str) -> Result<Vec<String>, String> {
        let payload = self
            .moviebox_client
            .suggest(query)
            .await
            .map_err(|e| e.to_string())?;
        Ok(crate::providers::moviebox::adapt::moviebox_suggest_json_to_strings(&payload))
    }

    pub async fn search_typed(
        &self,
        provider: ProviderKind,
        query: &str,
        page: usize,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        let adapter = self
            .providers
            .get(&provider)
            .ok_or_else(|| ProviderError::Unavailable(format!("{provider:?} is unavailable")))?;
        adapter.search(query, page).await
    }

    pub async fn episode_streams(
        &self,
        provider: ProviderKind,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<crate::providers::models::Release>, ProviderError> {
        let adapter = self
            .providers
            .get(&provider)
            .ok_or_else(|| ProviderError::Unavailable(format!("{provider:?} is unavailable")))?;
        adapter.episode_streams(id, season, episode).await
    }

    pub async fn resolve_fourk_release(
        &self,
        release: &crate::providers::models::Release,
        intent: crate::providers::ResolutionIntent,
    ) -> Result<crate::providers::models::PlaybackSource, ProviderError> {
        let fourk = self.fourk_client.as_ref().ok_or_else(|| {
            ProviderError::Unavailable("4KHDHub provider is unavailable".to_string())
        })?;
        fourk
            .resolve_release(release, intent)
            .await
            .map_err(Into::into)
    }

    pub async fn fetch_addon_manifest(
        &self,
        url: &str,
    ) -> Result<crate::providers::addons::AddonManifest, String> {
        self.addon_client.fetch_manifest(url).await
    }

    pub async fn aggregate_addon_streams(
        &self,
        addons: &[crate::providers::addons::InstalledAddon],
        id: &str,
        season: usize,
        episode: usize,
        is_series: bool,
    ) -> Result<(Vec<crate::providers::models::Release>, Vec<String>), String> {
        crate::providers::addons::aggregate_streams(
            &self.addon_client,
            addons,
            id,
            season,
            episode,
            is_series,
        )
        .await
    }

    pub async fn fetch_addon_catalog(
        &self,
        manifest_url: &str,
        r#type: &str,
        catalog_id: &str,
        extra: Option<&str>,
    ) -> Result<Vec<CatalogItem>, String> {
        let manifest_clone = manifest_url.to_string();
        let type_clone = r#type.to_string();
        let cat_id_clone = catalog_id.to_string();
        let extra_clone = extra.map(str::to_string);
        if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
            crate::cache::get_addon_catalog_cache_typed(
                &manifest_clone,
                &type_clone,
                &cat_id_clone,
                extra_clone.as_deref(),
            )
        })
        .await
        {
            return Ok(cached);
        }

        let base_url = crate::providers::addons::AddonClient::base_addon_url(manifest_url);
        let metas = self
            .addon_client
            .fetch_catalog(&base_url, r#type, catalog_id, extra)
            .await
            .map_err(|e| e.to_string())?;

        let items: Vec<CatalogItem> = metas
            .iter()
            .map(crate::providers::addons::adapter::meta_to_catalog_item)
            .collect();

        let manifest_clone = manifest_url.to_string();
        let type_clone = r#type.to_string();
        let cat_id_clone = catalog_id.to_string();
        let extra_clone = extra.map(str::to_string);
        let items_clone = items.clone();
        tokio::task::spawn_blocking(move || {
            crate::cache::set_addon_catalog_cache_typed(
                &manifest_clone,
                &type_clone,
                &cat_id_clone,
                extra_clone.as_deref(),
                &items_clone,
            );
        });
        Ok(items)
    }

    pub async fn details_typed(
        &self,
        provider: ProviderKind,
        subject_id: &str,
    ) -> Result<MediaDetails, ProviderError> {
        let adapter = self
            .providers
            .get(&provider)
            .ok_or_else(|| ProviderError::Unavailable(format!("{provider:?} is unavailable")))?;
        adapter.details(subject_id).await
    }

    pub async fn homepage(
        &self,
        tab_id: &str,
        page: usize,
    ) -> Result<
        (
            Vec<CatalogItem>,
            std::collections::HashMap<String, BrowseMetrics>,
        ),
        String,
    > {
        let payload = self
            .moviebox_client
            .get_homepage(tab_id, page)
            .await
            .map_err(|e| e.to_string())?;
        Ok(crate::providers::moviebox::adapt::moviebox_homepage_json_to_catalog(&payload))
    }

    pub async fn get_ext_captions(
        &self,
        subject_id: &str,
        resource_id: &str,
        sibling_ids: &[String],
        season: usize,
        episode: usize,
    ) -> Result<Vec<crate::providers::models::SubtitleOption>, String> {
        if !subject_id.is_empty() && !resource_id.is_empty() {
            let sid = subject_id.to_string();
            let rid = resource_id.to_string();
            if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
                crate::cache::get_captions_cache_typed(&sid, &rid)
            })
            .await
            {
                if !cached.is_empty() || sibling_ids.is_empty() {
                    return Ok(cached);
                }
            }
        }

        let mut all_captions = Vec::new();
        let mut seen_urls = std::collections::HashSet::new();

        let primary_fut = self
            .moviebox_client
            .get_ext_captions(subject_id, resource_id);
        let mut sibling_futs = Vec::new();
        for sib in sibling_ids.iter().take(3) {
            if !sib.is_empty() && sib != subject_id {
                let client = &self.moviebox_client;
                sibling_futs.push(async move {
                    tokio::time::timeout(std::time::Duration::from_secs(6), async move {
                        let page = if episode > 0 { (episode - 1) / 20 + 1 } else { 1 };
                        if let Ok((items, _)) =
                            client.fetch_resource_page(sib, season, episode, 0, page).await
                        {
                            let matched_item = find_matching_resource_item(&items, season, episode);
                            if let Some(item) = matched_item {
                                let item_rid = item
                                    .get("resourceId")
                                    .or_else(|| item.get("id"))
                                    .and_then(|v| {
                                        if let Some(n) = v.as_i64() {
                                            Some(n.to_string())
                                        } else if let Some(n) = v.as_u64() {
                                            Some(n.to_string())
                                        } else {
                                            v.as_str().map(|s| s.to_string())
                                        }
                                    });
                                if let Some(rid) = item_rid {
                                    if let Ok(res_payload) = client.get_ext_captions(sib, &rid).await
                                    {
                                        return crate::providers::moviebox::adapt::captions_json_to_options(
                                            &res_payload,
                                        );
                                    }
                                }
                            }
                        }
                        Vec::new()
                    })
                    .await
                    .unwrap_or_default()
                });
            }
        }

        let (primary_res, sibling_results) =
            tokio::join!(primary_fut, futures::future::join_all(sibling_futs));
        let primary_err = match primary_res {
            Ok(payload) => {
                Self::append_unique_captions(
                    &mut all_captions,
                    &mut seen_urls,
                    crate::providers::moviebox::adapt::captions_json_to_options(&payload),
                );
                None
            }
            Err(e) => Some(e.to_string()),
        };
        let siblings_complete =
            sibling_ids.is_empty() || sibling_results.iter().all(|r| !r.is_empty());
        for res in sibling_results {
            Self::append_unique_captions(&mut all_captions, &mut seen_urls, res);
        }
        let mut deduplicated: Vec<crate::providers::models::SubtitleOption> = Vec::new();
        let mut seen_languages = std::collections::HashSet::new();
        for sub in all_captions {
            let sanitized_lang = crate::tui::text::sanitize_language_label(&sub.name);
            if seen_languages.insert(sanitized_lang) {
                deduplicated.push(sub);
            }
        }

        deduplicated.sort_by(|a, b| {
            let clean_a = crate::tui::text::sanitize_language_label(&a.name);
            let clean_b = crate::tui::text::sanitize_language_label(&b.name);
            if clean_a.eq_ignore_ascii_case("english") {
                std::cmp::Ordering::Less
            } else if clean_b.eq_ignore_ascii_case("english") {
                std::cmp::Ordering::Greater
            } else {
                clean_a.cmp(&clean_b)
            }
        });
        if !subject_id.is_empty()
            && !resource_id.is_empty()
            && !deduplicated.is_empty()
            && primary_err.is_none()
            && siblings_complete
        {
            let sid = subject_id.to_string();
            let rid = resource_id.to_string();
            let to_cache = deduplicated.clone();
            tokio::task::spawn_blocking(move || {
                crate::cache::set_captions_cache_typed(&sid, &rid, &to_cache);
            });
        }

        if deduplicated.is_empty()
            && let Some(err) = primary_err
        {
            return Err(err);
        }

        Ok(deduplicated)
    }

    fn append_unique_captions(
        target: &mut Vec<crate::providers::models::SubtitleOption>,
        seen_urls: &mut std::collections::HashSet<String>,
        opts: Vec<crate::providers::models::SubtitleOption>,
    ) {
        for opt in opts {
            if seen_urls.insert(opt.url.clone()) {
                target.push(opt);
            }
        }
    }
    pub async fn fetch_poster_bytes(&self, url: &str) -> Option<Vec<u8>> {
        if !crate::proxy::is_safe_proxy_url(url) {
            log::warn!(
                "blocked poster fetch to unsafe URL host: {}",
                crate::logging::sanitize_url(url)
            );
            return None;
        }
        const MAX_POSTER_BYTES: usize = 5 * 1024 * 1024;
        let mut response = self
            .http_client
            .get(url)
            .header("User-Agent", crate::net::APP_HTTP_USER_AGENT)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let content_len = response.content_length();
        if content_len.is_some_and(|len| len > MAX_POSTER_BYTES as u64) {
            log::warn!(
                "poster at {} exceeds size limit ({} bytes), skipping",
                crate::logging::sanitize_url(url),
                content_len.unwrap_or(0)
            );
            return None;
        }
        let mut buf = Vec::with_capacity(
            content_len
                .map(|l| (l as usize).min(MAX_POSTER_BYTES))
                .unwrap_or(64 * 1024),
        );
        while let Ok(Some(chunk)) = response.chunk().await {
            if buf.len().saturating_add(chunk.len()) > MAX_POSTER_BYTES {
                return None;
            }
            buf.extend_from_slice(&chunk);
        }
        if buf.is_empty() { None } else { Some(buf) }
    }

    pub async fn fetch_and_decode_cached_poster(
        &self,
        namespace: &str,
        id: &str,
        url: &str,
    ) -> Option<Arc<image::DynamicImage>> {
        self.fetch_and_decode_cached_poster_cancellable(namespace, id, Some(url), None)
            .await
    }

    pub async fn fetch_and_decode_cached_poster_cancellable(
        &self,
        namespace: &str,
        id: &str,
        url: Option<&str>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Option<Arc<image::DynamicImage>> {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return None;
        }
        let ns = namespace.to_string();
        let id_owned = id.to_string();
        if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || {
            crate::cache::get_namespaced_image_cache(&ns, &id_owned)
        })
        .await
        {
            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
                return None;
            }
            let upgrade_cache = bytes.len() > 256 * 1024;
            if let Some((img, compact)) =
                decode_poster_internal(Arc::from(bytes), upgrade_cache).await
            {
                if let Some(compact_bytes) = compact {
                    let ns = namespace.to_string();
                    let id_owned = id.to_string();
                    tokio::task::spawn_blocking(move || {
                        crate::cache::set_namespaced_image_cache(&ns, &id_owned, &compact_bytes);
                    });
                }
                return Some(img);
            }
        }
        let url = url.filter(|u| !u.is_empty())?;
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return None;
        }
        let bytes = Arc::<[u8]>::from(self.fetch_poster_bytes(url).await?);
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return None;
        }
        let (img, compact) = decode_poster_internal(Arc::clone(&bytes), true).await?;
        let ns = namespace.to_string();
        let id_owned = id.to_string();
        tokio::task::spawn_blocking(move || {
            let to_store = compact.as_deref().unwrap_or(&bytes);
            crate::cache::set_namespaced_image_cache(&ns, &id_owned, to_store);
        });
        Some(img)
    }

    pub async fn download_subtitle_file(
        &self,
        url: &str,
        headers: &[(String, String)],
        preferred_filename: Option<&str>,
    ) -> Result<PathBuf, String> {
        let bytes = fetch_subtitle_bytes(&self.http_client, url, headers, 8).await?;

        let extension = subtitle_extension_from_url(url);
        let base_dir = resolve_subtitle_dir();
        let _ = tokio::fs::create_dir_all(&base_dir).await;

        let url_clean = url.split(['?', '#']).next().unwrap_or(url);
        let url_tag = &crate::cache::md5_hex(url_clean)[..8];
        let file_stem = if let Some(pref) = preferred_filename {
            let base = crate::download::safe_file_stem(pref);
            format!("{base}_{url_tag}")
        } else {
            format!(
                "{}_{}_{url_tag}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            )
        };
        let path = base_dir.join(format!("{file_stem}.{extension}"));
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|e| format!("write error ({})", e.kind()))?;

        Ok(path)
    }
}

pub async fn fetch_subtitle_bytes(
    http_client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    let mut request = http_client.get(url);
    let sub_host = crate::proxy::extract_host_authority(url);
    let referer_host = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
        .and_then(|(_, val)| crate::proxy::extract_host_authority(val));
    let same_host = sub_host.is_some() && sub_host == referer_host;
    for (name, value) in headers {
        if crate::proxy::should_forward_header(same_host, name) {
            request = request.header(name.as_str(), value.as_str());
        }
    }

    if !crate::proxy::is_safe_proxy_url(url) {
        return Err("blocked unsafe URL".to_string());
    }
    const MAX_SUBTITLE_BYTES: usize = 20 * 1024 * 1024;
    let body = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), async {
        let response = request.send().await.map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        crate::net::read_capped(response, MAX_SUBTITLE_BYTES).await
    })
    .await
    .map_err(|_| "timed out".to_string())?
    .map_err(|e| {
        if e.contains("exceeds") {
            "subtitle too large".to_string()
        } else if e.starts_with("HTTP ") {
            e
        } else if e.contains("timed out") || e.contains("timeout") {
            "timed out".to_string()
        } else {
            "connection failed".to_string()
        }
    })?;
    Ok(body)
}

type PosterDecodeResult = Option<(Arc<image::DynamicImage>, Option<Vec<u8>>)>;

struct PosterDecodeJob {
    bytes: Arc<[u8]>,
    reencode: bool,
    tx: tokio::sync::oneshot::Sender<PosterDecodeResult>,
}

static POSTER_DECODER_TX: std::sync::LazyLock<tokio::sync::mpsc::UnboundedSender<PosterDecodeJob>> =
    std::sync::LazyLock::new(|| {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PosterDecodeJob>();
        let _ = std::thread::Builder::new()
            .name("poster-decode".to_string())
            .spawn(move || {
                while let Some(job) = rx.blocking_recv() {
                    let result = decode_poster_blocking(&job.bytes, job.reencode);
                    let _ = job.tx.send(result);
                }
            });
        tx
    });

pub async fn decode_poster(bytes: Vec<u8>) -> Option<Arc<image::DynamicImage>> {
    decode_poster_arc(Arc::from(bytes)).await
}

async fn decode_poster_arc(bytes: Arc<[u8]>) -> Option<Arc<image::DynamicImage>> {
    decode_poster_internal(bytes, false)
        .await
        .map(|(img, _)| img)
}

async fn decode_poster_internal(bytes: Arc<[u8]>, reencode: bool) -> PosterDecodeResult {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if POSTER_DECODER_TX
        .send(PosterDecodeJob {
            bytes,
            reencode,
            tx,
        })
        .is_err()
    {
        return None;
    }
    rx.await.ok().flatten()
}

fn encode_compact_poster(img: &image::DynamicImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    if img.color().has_alpha() {
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .ok()?;
    } else {
        let rgb = img.to_rgb8();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
        image::ImageEncoder::write_image(
            encoder,
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    }
    if out.is_empty() { None } else { Some(out) }
}

fn decode_poster_blocking(bytes: &[u8], reencode: bool) -> PosterDecodeResult {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let cursor = std::io::Cursor::new(bytes);
    let mut reader = image::ImageReader::new(cursor).with_guessed_format().ok()?;
    reader.limits(limits);
    let img = match reader.decode() {
        Ok(img) => img,
        Err(e) => {
            log::warn!("poster decode rejected ({} bytes): {e}", bytes.len());
            return None;
        }
    };
    const MAX_DIM: u32 = 512;
    const PRESCALE_DIM: u32 = 1024;
    let max_side = img.width().max(img.height());
    let downscaled = if max_side <= MAX_DIM {
        img
    } else if max_side > PRESCALE_DIM {
        let coarse = img.resize(
            PRESCALE_DIM,
            PRESCALE_DIM,
            image::imageops::FilterType::Nearest,
        );
        drop(img);
        coarse.resize(MAX_DIM, MAX_DIM, image::imageops::FilterType::Triangle)
    } else {
        img.resize(MAX_DIM, MAX_DIM, image::imageops::FilterType::Triangle)
    };
    let compact_bytes = if reencode && max_side > MAX_DIM {
        encode_compact_poster(&downscaled)
    } else {
        None
    };
    Some((Arc::new(downscaled), compact_bytes))
}

pub fn metric_value(item: &serde_json::Value, keys: &[&str]) -> Option<f64> {
    let mut containers = vec![item];
    if let Some(metadata) = item.get("metadata") {
        containers.push(metadata);
    }
    if let Some(meta) = item.get("meta") {
        containers.push(meta);
    }

    containers.into_iter().find_map(|container| {
        keys.iter().find_map(|key| {
            let value = container.get(*key)?;
            value
                .as_f64()
                .or_else(|| value.as_i64().map(|number| number as f64))
                .or_else(|| value.as_str().and_then(|text| text.parse::<f64>().ok()))
        })
    })
}

pub fn extract_browse_metrics(item: &serde_json::Value) -> BrowseMetrics {
    BrowseMetrics {
        trending: metric_value(
            item,
            &["__browse_rank", "imdb_trending", "imdbTrending", "trending"],
        ),
        rating: metric_value(
            item,
            &["imdbRatingValue", "imdbRate", "imdb_rating", "imdbRating"],
        ),
        recent_rating: metric_value(
            item,
            &[
                "imdb_rating_30d",
                "imdbRating30Days",
                "imdbRatingLast30Days",
                "imdb_rating_recent",
                "imdbRatingValue",
                "imdbRate",
            ],
        ),
        popularity: metric_value(
            item,
            &[
                "__browse_rank",
                "imdb_popularity",
                "imdbPopularity",
                "popularity",
                "viewers",
            ],
        ),
    }
}

pub fn resolve_subtitle_dir() -> PathBuf {
    if crate::config::is_termux_environment() {
        if let Some(home) = dirs::home_dir() {
            let storage = home.join("storage/downloads/moviebox_subs");
            if home.join("storage/downloads").exists() {
                let _ = std::fs::create_dir_all(&storage);
                return storage;
            }
        }
    }
    crate::config::cache_dir().join("subs")
}

pub fn subtitle_extension_from_url(url: &str) -> &'static str {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    match clean.rsplit('.').next() {
        Some(ext) if ext.eq_ignore_ascii_case("srt") => "srt",
        Some(ext) if ext.eq_ignore_ascii_case("vtt") => "vtt",
        Some(ext) if ext.eq_ignore_ascii_case("ass") => "ass",
        Some(ext) if ext.eq_ignore_ascii_case("ssa") => "ssa",
        Some(ext) if ext.eq_ignore_ascii_case("sub") => "sub",
        _ => "srt",
    }
}

pub fn ensure_moviebox_subdir(path: &Path) -> PathBuf {
    let is_already_mb = path
        .file_name()
        .map(|name| {
            let s = name.to_string_lossy();
            s.eq_ignore_ascii_case("MovieBox-TUI") || s.eq_ignore_ascii_case("MovieBox")
        })
        .unwrap_or(false);

    if is_already_mb {
        path.to_path_buf()
    } else {
        path.join("MovieBox-TUI")
    }
}

pub fn resolve_download_dir(custom_dir: Option<&Path>) -> PathBuf {
    if let Some(custom) = custom_dir {
        if std::fs::create_dir_all(custom).is_ok() {
            let probe = custom.join(format!(".mb_probe_{}", std::process::id()));
            if std::fs::write(&probe, b"ok").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return ensure_moviebox_subdir(custom);
            }
        }
    }

    let base_dir = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."));

    if crate::config::is_termux_environment() {
        if let Some(home) = dirs::home_dir() {
            let android_storage = home.join("storage/downloads");
            if android_storage.exists() {
                return ensure_moviebox_subdir(&android_storage);
            }
        }
    }

    ensure_moviebox_subdir(&base_dir)
}

pub fn find_matching_resource_item(
    items: &[serde_json::Value],
    season: usize,
    episode: usize,
) -> Option<&serde_json::Value> {
    items.iter().find(|item| {
        let parse_num = |k: &str| -> Option<usize> {
            item.get(k).and_then(|v| {
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .or_else(|| v.as_i64().and_then(|n| usize::try_from(n).ok()))
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
        };
        let se = parse_num("se");
        let ep_num = parse_num("ep");
        (season == 0 && episode == 0) || (se == Some(season) && ep_num == Some(episode))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_decode_poster_caps_dimensions() {
        let mut buffer = std::io::Cursor::new(Vec::new());
        let img = image::DynamicImage::new_rgb8(800, 600);
        img.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
        let bytes = buffer.into_inner();

        let decoded = decode_poster(bytes.clone()).await.unwrap();
        assert!(decoded.width() <= 512);
        assert!(decoded.height() <= 512);
        assert_eq!(decoded.width(), 512);
        assert_eq!(decoded.height(), 384);

        let (re_img, compact) = decode_poster_internal(Arc::from(bytes), true)
            .await
            .unwrap();
        assert_eq!(re_img.width(), 512);
        let compact_bytes = compact.expect("oversized image should emit compact bytes");
        assert!(!compact_bytes.is_empty());
        let re_decoded = decode_poster(compact_bytes).await.unwrap();
        assert_eq!(re_decoded.width(), 512);
        assert_eq!(re_decoded.height(), 384);
    }

    #[test]
    fn test_find_matching_resource_item_integer_and_string_values() {
        let items = vec![
            serde_json::json!({
                "id": "1001",
                "se": 1,
                "ep": 1
            }),
            serde_json::json!({
                "id": "1002",
                "se": "2",
                "ep": "5"
            }),
        ];

        let matched = find_matching_resource_item(&items, 2, 5);
        assert!(matched.is_some());
        assert_eq!(matched.unwrap().get("id").unwrap().as_str(), Some("1002"));
    }

    #[test]
    fn test_find_matching_resource_item_series_does_not_fall_back_to_episode_one() {
        let items = vec![
            serde_json::json!({
                "id": "1001",
                "se": 1,
                "ep": 1
            }),
            serde_json::json!({
                "id": "1002",
                "se": 1,
                "ep": 2
            }),
        ];

        let matched = find_matching_resource_item(&items, 2, 3);
        assert!(matched.is_none());
    }

    #[test]
    fn test_find_matching_resource_item_movie_matches_first() {
        let items = vec![
            serde_json::json!({
                "id": "movie_res_1"
            }),
            serde_json::json!({
                "id": "movie_res_2"
            }),
        ];

        let matched = find_matching_resource_item(&items, 0, 0);
        assert!(matched.is_some());
        assert_eq!(
            matched.unwrap().get("id").unwrap().as_str(),
            Some("movie_res_1")
        );
    }

    #[test]
    fn test_subtitle_extension_from_url_strips_signed_query_and_fragment() {
        assert_eq!(
            subtitle_extension_from_url(
                "https://cacdn.hakunaymatata.com/subtitle/5cc122.vtt?Policy=eyJ&Signature=abc&Key-Pair-Id=KMH"
            ),
            "vtt"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/track.ASS?token=123#cue1"),
            "ass"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/track.ssa"),
            "ssa"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/track.sub?exp=999"),
            "sub"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/unknown?format=text"),
            "srt"
        );
    }

    #[tokio::test]
    async fn test_service_dispatches_through_injected_provider_adapter() {
        struct FakeMovieBoxProvider;

        impl crate::providers::Provider for FakeMovieBoxProvider {
            fn id(&self) -> ProviderKind {
                ProviderKind::MovieBox
            }

            async fn search(
                &self,
                query: &str,
                page: usize,
            ) -> Result<Vec<CatalogItem>, ProviderError> {
                Ok(vec![CatalogItem {
                    id: crate::providers::models::ProviderMediaId {
                        provider: ProviderKind::MovieBox,
                        value: format!("fake-{query}-{page}"),
                    },
                    title: format!("Fake {query}"),
                    year: Some("2026".to_string()),
                    media_type: crate::providers::models::MediaType::Movie,
                    poster_url: None,
                    season_count: None,
                }])
            }

            async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
                Ok(MediaDetails {
                    has_resource: None,
                    id: crate::providers::models::ProviderMediaId {
                        provider: ProviderKind::MovieBox,
                        value: id.to_string(),
                    },
                    title: "Fake Detail".to_string(),
                    media_type: crate::providers::models::MediaType::Movie,
                    year: None,
                    description: None,
                    tagline: None,
                    imdb_rating: None,
                    director: None,
                    stars: None,
                    prints: None,
                    audios: None,
                    poster_url: None,
                    duration: None,
                    genres: Vec::new(),
                    seasons: Vec::new(),
                    dubs: Vec::new(),
                })
            }
        }

        let service = MovieBoxService::new().with_provider(Arc::new(FakeMovieBoxProvider));
        let results = service
            .search_typed(ProviderKind::MovieBox, "matrix", 2)
            .await
            .expect("search should succeed");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id.value, "fake-matrix-2");

        let details = service
            .details_typed(ProviderKind::MovieBox, "fake-matrix-2")
            .await
            .expect("details should succeed");
        assert_eq!(details.title, "Fake Detail");
    }

    #[tokio::test]
    async fn test_service_dispatches_through_injected_release_provider() {
        struct FakeReleaseProvider;

        impl crate::providers::Provider for FakeReleaseProvider {
            fn id(&self) -> ProviderKind {
                ProviderKind::Dramachi
            }

            async fn search(
                &self,
                _query: &str,
                _page: usize,
            ) -> Result<Vec<CatalogItem>, ProviderError> {
                Ok(Vec::new())
            }

            async fn details(&self, _id: &str) -> Result<MediaDetails, ProviderError> {
                Err(ProviderError::NotFound)
            }

            async fn episode_streams(
                &self,
                id: &str,
                season: usize,
                episode: usize,
            ) -> Result<Vec<crate::providers::models::Release>, ProviderError> {
                Ok(vec![crate::providers::models::Release {
                    provider: ProviderKind::Dramachi,
                    filename: format!("{id}-S{season:02}E{episode:02}.mp4"),
                    quality: Some("1080p".to_string()),
                    codec: None,
                    language: None,
                    size_bytes: None,
                    season: Some(season),
                    episode: Some(episode),
                    mirrors: Vec::new(),
                    resource_id: None,
                }])
            }
        }

        let service = MovieBoxService::new().with_provider(Arc::new(FakeReleaseProvider));
        let releases = service
            .episode_streams(ProviderKind::Dramachi, "drama-1", 1, 3)
            .await
            .expect("episode_streams should succeed");
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].filename, "drama-1-S01E03.mp4");
    }
}
