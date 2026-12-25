use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{OriginalUri, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::sync::broadcast;

use crate::config::Config;
use crate::favorites::FavoriteItem;
use crate::history::WatchHistoryItem;
use crate::providers::models::{
    MediaDetails, PlaybackSource, ProviderKind, Release, ResolutionIntent,
};
use crate::providers::tv::parser::M3UParser;

use super::auth::now_millis;
use super::downloads::DownloadRequest;
use super::error::ApiError;
use super::state::AppState;

const ALLOWED_CONFIG_KEYS: &[&str] = &[
    "auto_update",
    "active_mode",
    "active_provider",
    "active_theme",
    "moviebox_enabled",
    "fourkhdhub_enabled",
    "dramachi_enabled",
    "bdix_circleftp_enabled",
    "bdix_dhakaflix_enabled",
    "streaming_enabled",
    "tv_enabled",
    "addons_enabled",
    "download_dir",
];

// ---------------------------------------------------------------------------
// Health & auth
// ---------------------------------------------------------------------------

pub async fn health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "name": "moviebox-web",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

#[derive(Deserialize)]
pub struct LoginRequest {
    password: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    if let Some(remaining) = state.auth.lock_remaining() {
        return Err(ApiError::too_many_requests(format!(
            "too many failed attempts, try again in {}s",
            remaining.as_secs().max(1)
        )));
    }
    if !state.auth.verify_password(&body.password) {
        state.auth.record_failure();
        return Err(ApiError::unauthorized("invalid password"));
    }
    state.auth.record_success();
    let token = state.auth.issue_session();
    let cookie = state.auth.session_cookie(&token);
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|e| ApiError::internal(e.to_string()))?,
    );
    Ok(response)
}

pub async fn logout(State(state): State<AppState>) -> Result<Response, ApiError> {
    let cookie = state.auth.clear_cookie();
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|e| ApiError::internal(e.to_string()))?,
    );
    Ok(response)
}

pub async fn auth_status(State(_state): State<AppState>, _headers: HeaderMap) -> Json<Value> {
    Json(json!({ "authenticated": true }))
}

// ---------------------------------------------------------------------------
// Config & providers
// ---------------------------------------------------------------------------

pub async fn get_config(State(state): State<AppState>) -> Json<Config> {
    Json(state.config_snapshot())
}

pub async fn patch_config(
    State(state): State<AppState>,
    Json(patch): Json<Value>,
) -> Result<Json<Config>, ApiError> {
    let Some(obj) = patch.as_object() else {
        return Err(ApiError::bad_request("body must be a JSON object"));
    };
    let unknown: Vec<&str> = obj
        .keys()
        .map(String::as_str)
        .filter(|key| !ALLOWED_CONFIG_KEYS.contains(key))
        .collect();
    if !unknown.is_empty() {
        return Err(ApiError::bad_request(format!(
            "unknown or read-only config keys: {}",
            unknown.join(", ")
        )));
    }

    // Validate everything before touching shared state.
    let mut provider: Option<ProviderKind> = None;
    for (key, value) in obj {
        match key.as_str() {
            "auto_update"
            | "moviebox_enabled"
            | "fourkhdhub_enabled"
            | "dramachi_enabled"
            | "bdix_circleftp_enabled"
            | "bdix_dhakaflix_enabled"
            | "streaming_enabled"
            | "tv_enabled"
            | "addons_enabled" => {
                if !value.is_boolean() {
                    return Err(ApiError::bad_request(format!("{key} must be a boolean")));
                }
            }
            "active_provider" => {
                let Some(raw) = value.as_str() else {
                    return Err(ApiError::bad_request("active_provider must be a string"));
                };
                provider = Some(
                    ProviderKind::parse(raw)
                        .ok_or_else(|| ApiError::bad_request("unknown provider"))?,
                );
            }
            "active_mode" => {
                let Some(raw) = value.as_str() else {
                    return Err(ApiError::bad_request("active_mode must be a string"));
                };
                if !matches!(raw, "streaming" | "tv" | "addons") {
                    return Err(ApiError::bad_request(
                        "active_mode must be streaming, tv or addons",
                    ));
                }
            }
            "active_theme" => {
                if !value.is_string() {
                    return Err(ApiError::bad_request("active_theme must be a string"));
                }
            }
            "download_dir" => {
                let Some(raw) = value.as_str() else {
                    return Err(ApiError::bad_request("download_dir must be a string"));
                };
                let trimmed = raw.trim();
                if !trimmed.is_empty() && !std::path::Path::new(trimmed).is_absolute() {
                    return Err(ApiError::bad_request(
                        "download_dir must be an absolute path or empty",
                    ));
                }
            }
            _ => {}
        }
    }

    let updated = state.update_config(|cfg| {
        for (key, value) in obj {
            match key.as_str() {
                "auto_update" => cfg.auto_update = value.as_bool().unwrap_or(cfg.auto_update),
                "moviebox_enabled" => {
                    cfg.moviebox_enabled = value.as_bool().unwrap_or(cfg.moviebox_enabled)
                }
                "fourkhdhub_enabled" => {
                    cfg.fourkhdhub_enabled = value.as_bool().unwrap_or(cfg.fourkhdhub_enabled)
                }
                "dramachi_enabled" => {
                    cfg.dramachi_enabled = value.as_bool().unwrap_or(cfg.dramachi_enabled)
                }
                "bdix_circleftp_enabled" => {
                    cfg.bdix_circleftp_enabled =
                        value.as_bool().unwrap_or(cfg.bdix_circleftp_enabled)
                }
                "bdix_dhakaflix_enabled" => {
                    cfg.bdix_dhakaflix_enabled =
                        value.as_bool().unwrap_or(cfg.bdix_dhakaflix_enabled)
                }
                "streaming_enabled" => {
                    cfg.streaming_enabled = value.as_bool().unwrap_or(cfg.streaming_enabled)
                }
                "tv_enabled" => cfg.tv_enabled = value.as_bool().unwrap_or(cfg.tv_enabled),
                "addons_enabled" => {
                    cfg.addons_enabled = value.as_bool().unwrap_or(cfg.addons_enabled)
                }
                "active_mode" => {
                    if let Some(raw) = value.as_str() {
                        cfg.active_mode = raw.to_string();
                    }
                }
                "active_provider" => {
                    if let Some(kind) = provider {
                        cfg.active_provider = kind;
                    }
                }
                "active_theme" => {
                    if let Some(raw) = value.as_str() {
                        cfg.active_theme = raw.to_string();
                    }
                }
                "download_dir" => {
                    if let Some(raw) = value.as_str() {
                        let trimmed = raw.trim();
                        cfg.download_dir = if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        };
                    }
                }
                _ => {}
            }
        }
    });
    Ok(Json(updated))
}

fn provider_enabled(cfg: &Config, kind: ProviderKind) -> bool {
    match kind {
        ProviderKind::MovieBox => cfg.moviebox_enabled,
        ProviderKind::FourKHdHub => cfg.fourkhdhub_enabled,
        ProviderKind::Dramachi => cfg.dramachi_enabled,
        ProviderKind::BdixCircleFtp => cfg.bdix_circleftp_enabled,
        ProviderKind::BdixDhakaFlix => cfg.bdix_dhakaflix_enabled,
        ProviderKind::Addons => cfg.addons_enabled,
    }
}

fn ensure_provider_enabled(state: &AppState, kind: ProviderKind) -> Result<(), ApiError> {
    if provider_enabled(&state.config_snapshot(), kind) {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!(
            "provider {} is disabled in settings",
            kind.cache_key()
        )))
    }
}

pub async fn list_providers(State(state): State<AppState>) -> Json<Value> {
    let cfg = state.config_snapshot();
    let mut items = Vec::new();
    for kind in ProviderKind::ENABLED
        .into_iter()
        .chain([ProviderKind::Addons])
    {
        items.push(json!({
            "id": kind.cache_key(),
            "label": kind.label(),
            "enabled": provider_enabled(&cfg, kind),
            "available": state.service.has_provider(kind),
        }));
    }
    Json(json!({ "items": items, "active": cfg.active_provider.cache_key() }))
}

// ---------------------------------------------------------------------------
// Browse
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HomeQuery {
    tab: Option<String>,
    page: Option<usize>,
}

pub async fn home(
    State(state): State<AppState>,
    Query(query): Query<HomeQuery>,
) -> Result<Json<Value>, ApiError> {
    let tab = query
        .tab
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "2".to_string());
    let page = query.page.unwrap_or(1).clamp(1, 50);
    let (items, metrics) = match state.service.homepage(&tab, page).await {
        Ok(result) => result,
        Err(error) => {
            // The MovieBox feed can be unavailable from hosted environments.
            // Offer the existing 4KHDHub front page when that provider is enabled.
            if page == 1
                && matches!(tab.as_str(), "2" | "1" | "3")
                && state.config_snapshot().fourkhdhub_enabled
                && let Ok(mut items) = state.service.fourk_homepage().await
            {
                use crate::providers::models::MediaType;
                match tab.as_str() {
                    "1" => items.retain(|item| matches!(item.media_type, MediaType::Movie)),
                    "3" => items.retain(|item| matches!(item.media_type, MediaType::Series)),
                    _ => {}
                }
                if !items.is_empty() {
                    return Ok(Json(json!({
                        "tab": tab, "page": page, "items": items,
                        "metrics": {}, "source": "fourkhdhub"
                    })));
                }
            }
            return Err(ApiError::bad_gateway(format!(
                "MovieBox feed unavailable: {error}"
            )));
        }
    };
    Ok(Json(json!({
        "tab": tab,
        "page": page,
        "items": items,
        "metrics": metrics,
        "source": "moviebox",
    })))
}

#[derive(Deserialize)]
pub struct SearchQuery {
    provider: Option<String>,
    q: String,
    page: Option<usize>,
}

pub async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Value>, ApiError> {
    let q = query.q.trim();
    if q.is_empty() {
        return Err(ApiError::bad_request("q is required"));
    }
    let cfg = state.config_snapshot();
    let provider = match query.provider.as_deref().filter(|p| !p.trim().is_empty()) {
        Some(raw) => ProviderKind::parse(raw)
            .ok_or_else(|| ApiError::bad_request(format!("unknown provider: {raw}")))?,
        None => cfg.active_provider,
    };
    ensure_provider_enabled(&state, provider)?;
    let page = query.page.unwrap_or(1).clamp(1, 50);
    let items = state.service.search_typed(provider, q, page).await?;
    Ok(Json(json!({
        "provider": provider.cache_key(),
        "page": page,
        "items": items,
    })))
}

#[derive(Deserialize)]
pub struct SuggestQuery {
    q: String,
}

pub async fn suggest(
    State(state): State<AppState>,
    Query(query): Query<SuggestQuery>,
) -> Result<Json<Value>, ApiError> {
    let q = query.q.trim();
    if q.is_empty() {
        return Ok(Json(json!({ "items": [] })));
    }
    let items = state.service.suggest(q).await?;
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct DetailsQuery {
    provider: String,
    id: String,
}

pub async fn details(
    State(state): State<AppState>,
    Query(query): Query<DetailsQuery>,
) -> Result<Json<MediaDetails>, ApiError> {
    let provider = ProviderKind::parse(&query.provider)
        .ok_or_else(|| ApiError::bad_request("unknown provider"))?;
    ensure_provider_enabled(&state, provider)?;
    if query.id.trim().is_empty() {
        return Err(ApiError::bad_request("id is required"));
    }
    let details = state.service.details_typed(provider, &query.id).await?;
    Ok(Json(details))
}

#[derive(Deserialize)]
pub struct StreamsQuery {
    provider: String,
    id: String,
    season: Option<usize>,
    episode: Option<usize>,
    is_series: Option<bool>,
}

pub async fn streams(
    State(state): State<AppState>,
    Query(query): Query<StreamsQuery>,
) -> Result<Json<Value>, ApiError> {
    let provider = ProviderKind::parse(&query.provider)
        .ok_or_else(|| ApiError::bad_request("unknown provider"))?;
    ensure_provider_enabled(&state, provider)?;
    if query.id.trim().is_empty() {
        return Err(ApiError::bad_request("id is required"));
    }
    let season = query.season.unwrap_or(0);
    let episode = query.episode.unwrap_or(0);

    if provider == ProviderKind::Addons {
        let addons: Vec<_> = crate::config::load_addons()
            .into_iter()
            .filter(|addon| addon.enabled)
            .collect();
        let (releases, warnings) = state
            .service
            .aggregate_addon_streams(
                &addons,
                &query.id,
                season,
                episode,
                query.is_series.unwrap_or(false),
            )
            .await?;
        return Ok(Json(json!({ "releases": releases, "warnings": warnings })));
    }

    let releases: Vec<Release> = state
        .service
        .episode_streams(provider, &query.id, season, episode)
        .await?;
    Ok(Json(json!({ "releases": releases, "warnings": [] })))
}

// ---------------------------------------------------------------------------
// Playback tickets & stream proxy
// ---------------------------------------------------------------------------

/// Resolves a release into a playable/downloadable source, mirroring the TUI flow.
pub(crate) async fn resolve_source(
    service: &crate::service::MovieBoxService,
    provider: ProviderKind,
    id: &str,
    season: usize,
    episode: usize,
    release_index: usize,
    intent: ResolutionIntent,
) -> Result<PlaybackSource, ApiError> {
    let releases = service
        .episode_streams(provider, id, season, episode)
        .await?;
    let release = releases
        .get(release_index)
        .ok_or_else(|| ApiError::bad_request("release_index out of range"))?;
    let mirror = release
        .mirrors
        .first()
        .ok_or_else(|| ApiError::bad_request("release has no mirrors"))?;
    let max_height = Some(release.resolution_u64()).filter(|&height| height > 0);

    // Only 4KHDHub releases need resolver work (hubcloud/hubdrive links).
    // MovieBox, Addons, Dramachi and BDIX mirrors are already direct URLs.
    if provider != ProviderKind::FourKHdHub {
        return Ok(PlaybackSource {
            provider,
            url: mirror.resolver_url.clone(),
            headers: mirror.headers.clone(),
            subtitle: None,
            source_label: mirror.label.clone(),
            max_height,
        });
    }

    let source = tokio::time::timeout(
        Duration::from_secs(18),
        service.resolve_fourk_release(release, intent),
    )
    .await
    .map_err(|_| ApiError::bad_gateway("resolver timed out"))?
    .map_err(ApiError::from)?;
    Ok(source)
}

fn stream_kind(url: &str) -> &'static str {
    if crate::player::is_dash_url(url) {
        "dash"
    } else if url
        .split('?')
        .next()
        .is_some_and(|path| path.to_ascii_lowercase().ends_with(".m3u8"))
    {
        "hls"
    } else {
        "mp4"
    }
}

fn ticket_stream_path(ticket_id: &str, url: &str) -> String {
    if let Some(rest) = url.strip_prefix("https://") {
        format!("/api/stream/{ticket_id}/https/{rest}")
    } else if let Some(rest) = url.strip_prefix("http://") {
        format!("/api/stream/{ticket_id}/http/{rest}")
    } else {
        format!("/api/stream/{ticket_id}/https/{url}")
    }
}

async fn create_ticket_response(
    state: &AppState,
    source: PlaybackSource,
    title: String,
) -> Result<Json<Value>, ApiError> {
    let kind = stream_kind(&source.url);
    let stream_path = ticket_stream_path("PENDING", &source.url);
    let subtitle = source.subtitle.clone();
    let provider = source.provider;
    let source_label = source.source_label.clone();
    let max_height = source.max_height;

    let store = state.tickets.clone();
    let ticket = tokio::task::spawn_blocking(move || store.create(&source, title))
        .await
        .map_err(|e| ApiError::internal(format!("ticket task failed: {e}")))?
        .map_err(ApiError::bad_gateway)?;

    let stream_url = stream_path.replacen("PENDING", &ticket.id, 1);
    let subtitle_url = subtitle.map(|sub| {
        let encoded =
            percent_encoding::utf8_percent_encode(&sub, percent_encoding::NON_ALPHANUMERIC);
        format!("/api/stream/{}/sub/{encoded}", ticket.id)
    });

    Ok(Json(json!({
        "ticket": ticket.id,
        "kind": kind,
        "stream_url": stream_url,
        "subtitle_url": subtitle_url,
        "title": ticket.title,
        "provider": provider.cache_key(),
        "source_label": source_label,
        "max_height": max_height,
    })))
}

#[derive(Deserialize)]
pub struct PlayRequest {
    provider: ProviderKind,
    id: String,
    #[serde(default)]
    season: usize,
    #[serde(default)]
    episode: usize,
    #[serde(default)]
    release_index: usize,
    #[serde(default)]
    title: Option<String>,
}

pub async fn play(
    State(state): State<AppState>,
    Json(req): Json<PlayRequest>,
) -> Result<Json<Value>, ApiError> {
    ensure_provider_enabled(&state, req.provider)?;
    if req.id.trim().is_empty() {
        return Err(ApiError::bad_request("id is required"));
    }
    let source = resolve_source(
        &state.service,
        req.provider,
        &req.id,
        req.season,
        req.episode,
        req.release_index,
        ResolutionIntent::Playback,
    )
    .await?;
    let title = req
        .title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| req.id.clone());
    create_ticket_response(&state, source, title).await
}

#[derive(Deserialize)]
pub struct TvPlayRequest {
    url: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    title: Option<String>,
}

pub async fn play_tv(
    State(state): State<AppState>,
    Json(req): Json<TvPlayRequest>,
) -> Result<Json<Value>, ApiError> {
    let url = req.url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::bad_request("url must be http or https"));
    }
    let source = PlaybackSource {
        provider: ProviderKind::Addons,
        url: url.to_string(),
        headers: req.headers,
        subtitle: None,
        source_label: "Live TV".to_string(),
        max_height: None,
    };
    let title = req.title.unwrap_or_else(|| "Live TV".to_string());
    create_ticket_response(&state, source, title).await
}

/// Reverse-proxies a ticket-scoped request to the local sidecar process.
pub async fn stream(
    State(state): State<AppState>,
    Path((ticket_id, _rest)): Path<(String, String)>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if method != Method::GET && method != Method::HEAD {
        return Err(ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "only GET and HEAD are supported",
        ));
    }
    let ticket = state
        .tickets
        .get(&ticket_id)
        .ok_or_else(|| ApiError::not_found("stream ticket not found or expired"))?;

    let prefix = format!("/api/stream/{ticket_id}");
    let rest = uri.path().strip_prefix(&prefix).unwrap_or("/");
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    let upstream = format!("{}/{}{}{}", ticket.base_url(), ticket.token, rest, query);

    let mut request = state.stream_client.request(method.clone(), &upstream);
    if let Some(range) = headers.get(header::RANGE) {
        request = request.header(header::RANGE, range);
    }
    let upstream_resp = request
        .send()
        .await
        .map_err(|e| ApiError::bad_gateway(format!("stream proxy error: {e}")))?;

    let status =
        StatusCode::from_u16(upstream_resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut builder = Response::builder().status(status);
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
        header::CACHE_CONTROL,
        header::LAST_MODIFIED,
        header::ETAG,
    ] {
        if let Some(value) = upstream_resp.headers().get(&name) {
            builder = builder.header(name, value.clone());
        }
    }
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(upstream_resp.bytes_stream())
    };
    builder
        .body(body)
        .map_err(|e| ApiError::internal(e.to_string()))
}

#[derive(Deserialize)]
pub struct ImageQuery {
    url: String,
}

pub async fn image(
    State(state): State<AppState>,
    Query(query): Query<ImageQuery>,
) -> Result<Response, ApiError> {
    let url = query.url.trim();
    if url.is_empty() || url.len() > 2048 {
        return Err(ApiError::bad_request("invalid url"));
    }
    let Some(bytes) = state.service.fetch_poster_bytes(url).await else {
        return Err(ApiError::not_found("image unavailable"));
    };
    let mime = sniff_image_mime(&bytes);
    let mut response = Response::new(Body::from(bytes));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    Ok(response)
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

// ---------------------------------------------------------------------------
// History & favorites
// ---------------------------------------------------------------------------

pub async fn get_history(State(state): State<AppState>) -> Json<Value> {
    let items = match state.history.lock() {
        Ok(history) => history.recent.clone(),
        Err(poisoned) => poisoned.into_inner().recent.clone(),
    };
    Json(json!({ "items": items }))
}

#[derive(Deserialize)]
pub struct ProgressRequest {
    provider: String,
    subject_id: String,
    title: String,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    stype: i64,
    #[serde(default)]
    release_year: String,
    #[serde(default)]
    season: usize,
    #[serde(default)]
    episode: usize,
    #[serde(default)]
    progress_seconds: u64,
    #[serde(default)]
    duration_seconds: Option<u64>,
    #[serde(default)]
    completed: bool,
}

pub async fn put_history_progress(
    State(state): State<AppState>,
    Json(req): Json<ProgressRequest>,
) -> Result<Json<Value>, ApiError> {
    if req.provider.trim().is_empty() || req.subject_id.trim().is_empty() {
        return Err(ApiError::bad_request(
            "provider and subject_id are required",
        ));
    }
    let item = WatchHistoryItem {
        provider: req.provider,
        subject_id: req.subject_id,
        title: req.title,
        cover_url: req.cover_url,
        stype: req.stype,
        release_year: req.release_year,
        season: req.season,
        episode: req.episode,
        timestamp: now_millis(),
        duration_seconds: req.duration_seconds,
        progress_seconds: req.progress_seconds,
        completed: req.completed,
        stream_filename: None,
    };
    let mut history = match state.history.lock() {
        Ok(history) => history,
        Err(poisoned) => poisoned.into_inner(),
    };
    history.update_progress(
        item,
        req.progress_seconds,
        req.duration_seconds,
        req.completed,
    );
    history.save();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct HistoryDeleteQuery {
    provider: String,
    subject_id: String,
    #[serde(default)]
    season: usize,
    #[serde(default)]
    episode: usize,
}

pub async fn delete_history(
    State(state): State<AppState>,
    Query(query): Query<HistoryDeleteQuery>,
) -> Result<Json<Value>, ApiError> {
    let mut history = match state.history.lock() {
        Ok(history) => history,
        Err(poisoned) => poisoned.into_inner(),
    };
    history.remove(
        &query.provider,
        &query.subject_id,
        query.season,
        query.episode,
    );
    history.save();
    Ok(Json(json!({ "ok": true })))
}

pub async fn clear_history(State(state): State<AppState>) -> Json<Value> {
    let mut history = match state.history.lock() {
        Ok(history) => history,
        Err(poisoned) => poisoned.into_inner(),
    };
    history.clear();
    Json(json!({ "ok": true }))
}

pub async fn get_favorites(State(state): State<AppState>) -> Json<Value> {
    let items = match state.favorites.lock() {
        Ok(favorites) => favorites.items.clone(),
        Err(poisoned) => poisoned.into_inner().items.clone(),
    };
    Json(json!({ "items": items }))
}

#[derive(Deserialize)]
pub struct FavoriteRequest {
    provider: ProviderKind,
    id: String,
}

pub async fn toggle_favorite(
    State(state): State<AppState>,
    Json(req): Json<FavoriteRequest>,
) -> Result<Json<Value>, ApiError> {
    ensure_provider_enabled(&state, req.provider)?;
    if req.id.trim().is_empty() {
        return Err(ApiError::bad_request("id is required"));
    }
    let details = state.service.details_typed(req.provider, &req.id).await?;
    let item = FavoriteItem::from_details(req.provider.cache_key(), &details);
    let mut favorites = match state.favorites.lock() {
        Ok(favorites) => favorites,
        Err(poisoned) => poisoned.into_inner(),
    };
    let favorited = favorites.toggle(item);
    favorites.save();
    Ok(Json(json!({
        "favorited": favorited,
        "items": favorites.items,
    })))
}

#[derive(Deserialize)]
pub struct FavoriteDeleteQuery {
    provider: String,
    subject_id: String,
}

pub async fn delete_favorite(
    State(state): State<AppState>,
    Query(query): Query<FavoriteDeleteQuery>,
) -> Result<Json<Value>, ApiError> {
    let mut favorites = match state.favorites.lock() {
        Ok(favorites) => favorites,
        Err(poisoned) => poisoned.into_inner(),
    };
    let existing = favorites
        .items
        .iter()
        .find(|item| item.provider == query.provider && item.subject_id == query.subject_id)
        .cloned();
    if let Some(item) = existing {
        favorites.remove(&item.identity());
        favorites.save();
    }
    Ok(Json(json!({ "ok": true, "items": favorites.items })))
}

pub async fn clear_favorites(State(state): State<AppState>) -> Json<Value> {
    let mut favorites = match state.favorites.lock() {
        Ok(favorites) => favorites,
        Err(poisoned) => poisoned.into_inner(),
    };
    favorites.clear();
    Json(json!({ "ok": true }))
}

// ---------------------------------------------------------------------------
// Addons & Live TV
// ---------------------------------------------------------------------------

pub async fn get_addons() -> Json<Value> {
    Json(json!({ "items": crate::config::load_addons() }))
}

#[derive(Deserialize)]
pub struct AddonInstallRequest {
    manifest_url: String,
}

pub async fn install_addon(
    State(state): State<AppState>,
    Json(req): Json<AddonInstallRequest>,
) -> Result<Json<Value>, ApiError> {
    let url = req.manifest_url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::bad_request("manifest_url must be http or https"));
    }
    let manifest = state.service.fetch_addon_manifest(url).await?;
    let addon = crate::providers::addons::InstalledAddon::from_manifest(url.to_string(), &manifest);
    let mut addons = crate::config::load_addons();
    if let Some(existing) = addons
        .iter_mut()
        .find(|item| item.manifest_url == addon.manifest_url)
    {
        *existing = addon;
    } else {
        addons.push(addon);
    }
    crate::config::save_addons(&addons);
    Ok(Json(json!({ "items": addons })))
}

#[derive(Deserialize)]
pub struct AddonToggleRequest {
    manifest_url: String,
    enabled: bool,
}

pub async fn toggle_addon(Json(req): Json<AddonToggleRequest>) -> Result<Json<Value>, ApiError> {
    let mut addons = crate::config::load_addons();
    let Some(addon) = addons
        .iter_mut()
        .find(|item| item.manifest_url == req.manifest_url)
    else {
        return Err(ApiError::not_found("addon not installed"));
    };
    addon.enabled = req.enabled;
    crate::config::save_addons(&addons);
    Ok(Json(json!({ "items": addons })))
}

#[derive(Deserialize)]
pub struct AddonDeleteQuery {
    manifest_url: String,
}

pub async fn delete_addon(Query(query): Query<AddonDeleteQuery>) -> Result<Json<Value>, ApiError> {
    let mut addons = crate::config::load_addons();
    let before = addons.len();
    addons.retain(|item| item.manifest_url != query.manifest_url);
    if addons.len() == before {
        return Err(ApiError::not_found("addon not installed"));
    }
    crate::config::save_addons(&addons);
    Ok(Json(json!({ "items": addons })))
}

pub async fn get_tv_playlists() -> Json<Value> {
    Json(json!({ "playlists": crate::config::load_tv_playlists() }))
}

#[derive(Deserialize)]
pub struct TvPlaylistsRequest {
    playlists: Vec<String>,
}

pub async fn put_tv_playlists(
    Json(req): Json<TvPlaylistsRequest>,
) -> Result<Json<Value>, ApiError> {
    let playlists: Vec<String> = req
        .playlists
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if playlists.len() > 32 {
        return Err(ApiError::bad_request("too many playlists (max 32)"));
    }
    crate::config::save_tv_playlists(&playlists);
    Ok(Json(json!({ "playlists": playlists })))
}

pub async fn get_tv_channels() -> Json<Value> {
    let playlists = crate::config::load_tv_playlists();
    let parser = M3UParser::new();
    let mut channels = Vec::new();
    let mut warnings = Vec::new();
    for playlist in playlists {
        match parser.fetch_playlist(&playlist).await {
            Ok(found) => channels.extend(found),
            Err(err) => warnings.push(format!("{playlist}: {err}")),
        }
    }
    Json(json!({ "channels": channels, "warnings": warnings }))
}

// ---------------------------------------------------------------------------
// Downloads & events
// ---------------------------------------------------------------------------

pub async fn list_downloads(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "items": state.downloads.list() }))
}

pub async fn start_download(
    State(state): State<AppState>,
    Json(req): Json<DownloadRequest>,
) -> Result<Json<Value>, ApiError> {
    ensure_provider_enabled(&state, req.provider)?;
    let view = state.downloads.start(&state, req)?;
    Ok(Json(json!(view)))
}

pub async fn pause_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!(state.downloads.pause(&id)?)))
}

pub async fn resume_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!(state.downloads.resume(&state, &id)?)))
}

pub async fn cancel_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!(state.downloads.cancel(&id).await?)))
}

#[derive(Deserialize)]
pub struct RemoveDownloadQuery {
    #[serde(default)]
    delete_file: bool,
}

pub async fn remove_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<RemoveDownloadQuery>,
) -> Result<Json<Value>, ApiError> {
    state.downloads.remove(&id, query.delete_file).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn download_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let (path, name) = state
        .downloads
        .file(&id)
        .ok_or_else(|| ApiError::not_found("completed download not found"))?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| ApiError::not_found(format!("file unavailable: {e}")))?;
    let len = file.metadata().await.map(|m| m.len()).ok();
    let stream = futures::stream::unfold(file, |mut file| async move {
        let mut buf = vec![0u8; 64 * 1024];
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<Bytes, std::io::Error>(Bytes::from(buf)), file))
            }
            Err(err) => Some((Err(err), file)),
        }
    });
    let safe_name = name.replace(['"', '\r', '\n'], "_");
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe_name}\""),
        );
    if let Some(len) = len {
        builder = builder.header(header::CONTENT_LENGTH, len);
    }
    builder
        .body(Body::from_stream(stream))
        .map_err(|e| ApiError::internal(e.to_string()))
}

pub async fn events(
    State(state): State<AppState>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.downloads.subscribe();
    let stream = futures::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(message) => {
                    return Some((Ok(Event::default().event("download").data(message)), rx));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

/// Convenience map used by the router for query-string parsing defaults.
#[allow(dead_code)]
fn _assert_query_types(_: HashMap<String, String>) {}
