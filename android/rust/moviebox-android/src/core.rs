//! `MovieBoxCore`: the single native entry point the Android app holds for its lifetime.
//!
//! Catalog operations (home feed, search, details, streams, subtitles) live here; playback,
//! library, Live TV, downloads and updates add further `#[uniffi::export] impl` blocks in
//! their own modules.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use moviebox_tui::config::{Config, DirectoryOverrides};
use moviebox_tui::favorites::FavoritesManager;
use moviebox_tui::history::HistoryManager;
use moviebox_tui::providers::moviebox::adapt::HomepageSection;
use moviebox_tui::providers::{ProviderKind, Release};
use moviebox_tui::service::MovieBoxService;

use crate::error::CoreError;
use crate::registry::{RegisteredStream, ReleaseRegistry};
use crate::runtime::{self, run, run_blocking};
use crate::types::{
    HomeSection, MediaCard, MediaDetailsInfo, ProviderId, ProviderInfo, StreamOption, StreamQuery,
    SubtitleTrack,
};

const HOME_CACHE_FRESH_SECS: u64 = 60 * 60;
const HOME_CACHE_KEEP_SECS: u64 = 7 * 24 * 60 * 60;
const SUBTITLE_LOOKUP_TIMEOUT: Duration = Duration::from_secs(15);

/// Storage locations, normally the app's `filesDir`/`cacheDir` sub-directories.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreConfig {
    /// Settings, addons and playlist sources (`config.json`, ...).
    pub config_dir: String,
    /// History, favorites and logs.
    pub data_dir: String,
    /// Provider caches, subtitles, playlists. The OS may clear it.
    pub cache_dir: String,
    /// Write upstream's rotating, URL-sanitised log file under `<data_dir>/logs`.
    pub file_logging: bool,
}

static INITIALISED_WITH: OnceLock<CoreConfig> = OnceLock::new();

#[derive(uniffi::Object)]
pub struct MovieBoxCore {
    pub(crate) service: MovieBoxService,
    pub(crate) registry: ReleaseRegistry,
    pub(crate) favorites: Mutex<FavoritesManager>,
    pub(crate) history: Mutex<HistoryManager>,
    pub(crate) config: CoreConfig,
}

#[uniffi::export]
impl MovieBoxCore {
    /// Initialises the engine. The directories are pinned for the life of the process; a
    /// second instance must use the same configuration.
    #[uniffi::constructor]
    pub fn new(config: CoreConfig) -> Result<Arc<Self>, CoreError> {
        initialise_process(&config)?;
        let _runtime = runtime::runtime().enter();
        let service = MovieBoxService::new();
        let favorites = FavoritesManager::new();
        let history = HistoryManager::new();
        log::info!(
            "android core ready | api {} | upstream {}",
            crate::version::API_VERSION,
            env!("MOVIEBOX_UPSTREAM_VERSION")
        );
        Ok(Arc::new(MovieBoxCore {
            service,
            registry: ReleaseRegistry::new(),
            favorites: Mutex::new(favorites),
            history: Mutex::new(history),
            config,
        }))
    }

    /// All providers with their capabilities and the user's enabled state.
    pub fn providers(&self) -> Vec<ProviderInfo> {
        let config = moviebox_tui::config::load();
        ProviderId::ALL
            .iter()
            .map(|&id| {
                let kind = id.kind();
                let caps = self.service.capabilities(kind);
                ProviderInfo {
                    id,
                    key: kind.cache_key().to_string(),
                    label: kind.label().to_string(),
                    enabled: provider_enabled(&config, kind),
                    supports_search: caps.supports_search,
                    supports_pagination: caps.supports_pagination,
                    supports_series: caps.supports_series,
                    supports_subtitles: caps.supports_subtitles,
                    supports_home: caps.supports_homepage,
                    supports_suggestions: kind == ProviderKind::MovieBox,
                    requires_bdix_network: kind.is_bdix(),
                }
            })
            .collect()
    }

    /// Enables or disables a provider in the shared `config.json`.
    pub fn set_provider_enabled(&self, provider: ProviderId, enabled: bool) {
        let mut config = moviebox_tui::config::load();
        match provider.kind() {
            ProviderKind::MovieBox => config.moviebox_enabled = enabled,
            ProviderKind::FourKHdHub => config.fourkhdhub_enabled = enabled,
            ProviderKind::Dramachi => config.dramachi_enabled = enabled,
            ProviderKind::BdixCircleFtp => config.bdix_circleftp_enabled = enabled,
            ProviderKind::BdixDhakaFlix => config.bdix_dhakaflix_enabled = enabled,
            ProviderKind::Addons => config.addons_enabled = enabled,
        }
        moviebox_tui::config::save(&config);
    }

    /// The MovieBox home feed as titled sections. A copy younger than one hour is served
    /// from disk unless `force_refresh` is set; when the network fails, an older copy (up to
    /// a week) is returned so the app still opens offline.
    pub async fn home_sections(
        &self,
        page: u32,
        force_refresh: bool,
    ) -> Result<Vec<HomeSection>, CoreError> {
        let service = self.service.clone();
        run(async move {
            let page = page.max(1) as usize;
            let path = home_cache_path(page);
            let read_path = path.clone();
            let cached = tokio::task::spawn_blocking(move || {
                moviebox_tui::cache::get_typed_cache::<CachedHome>(&read_path, HOME_CACHE_KEEP_SECS)
            })
            .await
            .ok()
            .flatten()
            .filter(|c| !c.sections.is_empty());
            let now = unix_now();
            if !force_refresh
                && let Some(fresh) = cached
                    .as_ref()
                    .filter(|c| now.saturating_sub(c.fetched_at) < HOME_CACHE_FRESH_SECS)
            {
                return Ok(convert_sections(fresh.sections.clone()));
            }
            match service.homepage_sections("", page).await {
                Ok(sections) => {
                    let entry = CachedHome {
                        fetched_at: now,
                        sections: sections.clone(),
                    };
                    tokio::task::spawn_blocking(move || {
                        moviebox_tui::cache::set_typed_cache(&path, HOME_CACHE_KEEP_SECS, &entry);
                    });
                    Ok(convert_sections(sections))
                }
                Err(error) => {
                    log::warn!("home feed request failed: {}", redact_error(&error));
                    cached
                        .map(|stale| convert_sections(stale.sections))
                        .ok_or_else(|| CoreError::network("Cannot reach MovieBox."))
                }
            }
        })
        .await
    }

    /// Search-as-you-type suggestions (MovieBox only).
    pub async fn suggest(&self, query: String) -> Result<Vec<String>, CoreError> {
        let query = query.trim().to_string();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let service = self.service.clone();
        run(async move {
            service.suggest(&query).await.map_err(|error| {
                log::debug!("suggest failed: {}", redact_error(&error));
                CoreError::network("Suggestions are unavailable.")
            })
        })
        .await
    }

    /// Searches one provider. Results are cached on disk for 24 hours like the TUI does.
    pub async fn search(
        &self,
        provider: ProviderId,
        query: String,
        page: u32,
    ) -> Result<Vec<MediaCard>, CoreError> {
        let query = query.trim().to_string();
        if query.is_empty() {
            return Err(CoreError::invalid("Enter something to search for."));
        }
        if query.chars().count() > 200 {
            return Err(CoreError::invalid("The search text is too long."));
        }
        let service = self.service.clone();
        let kind = provider.kind();
        run(async move {
            let page = page.max(1) as usize;
            let (q, p) = (query.clone(), page);
            let cached = tokio::task::spawn_blocking(move || {
                moviebox_tui::cache::get_provider_search_cache_typed(kind, &q, p)
            })
            .await
            .ok()
            .flatten();
            if let Some(items) = cached.filter(|items| !items.is_empty()) {
                return Ok(items.into_iter().map(MediaCard::from_catalog).collect());
            }
            let items = service
                .search_typed(kind, &query, page)
                .await
                .map_err(|e| CoreError::from_provider(e, kind))?;
            if !items.is_empty() {
                let to_cache = items.clone();
                tokio::task::spawn_blocking(move || {
                    moviebox_tui::cache::set_provider_search_cache_typed(
                        kind, &query, page, &to_cache,
                    );
                });
            }
            Ok(items.into_iter().map(MediaCard::from_catalog).collect())
        })
        .await
    }

    /// Full details of a title. Cached for 24 hours unless `force_refresh` is set.
    pub async fn details(
        &self,
        provider: ProviderId,
        id: String,
        force_refresh: bool,
    ) -> Result<MediaDetailsInfo, CoreError> {
        validate_id(&id)?;
        let service = self.service.clone();
        let kind = provider.kind();
        run(async move {
            cached_details(&service, kind, &id, force_refresh)
                .await
                .map(MediaDetailsInfo::from_upstream)
        })
        .await
    }

    /// Lists the playable variants of a movie or an episode.
    pub async fn streams(&self, query: StreamQuery) -> Result<Vec<StreamOption>, CoreError> {
        validate_id(&query.id)?;
        let service = self.service.clone();
        let kind = query.provider.kind();
        let releases = run(async move {
            let (season, episode) = (query.season as usize, query.episode as usize);
            if !query.force_refresh {
                let cache_id = query.id.clone();
                let cached = tokio::task::spawn_blocking(move || {
                    moviebox_tui::cache::get_provider_stream_cache_typed(
                        kind, &cache_id, season, episode,
                    )
                })
                .await
                .ok()
                .flatten();
                if let Some(releases) = cached.filter(|r| !r.is_empty()) {
                    return Ok((query, releases));
                }
            }
            let releases = service
                .episode_streams_typed(kind, &query.id, season, episode)
                .await
                .map_err(|e| CoreError::from_provider(e, kind))?;
            let releases: Vec<Release> = releases
                .into_iter()
                .filter(|r| !r.mirrors.is_empty())
                .collect();
            if !releases.is_empty() {
                let (cache_id, to_cache) = (query.id.clone(), releases.clone());
                tokio::task::spawn_blocking(move || {
                    moviebox_tui::cache::set_provider_stream_cache_typed(
                        kind, &cache_id, season, episode, &to_cache,
                    );
                });
            }
            Ok((query, releases))
        })
        .await;
        let (query, releases) = releases?;
        if releases.is_empty() {
            return Err(CoreError::not_found(
                "No streams were found for this title.",
            ));
        }
        Ok(releases
            .into_iter()
            .map(|release| {
                let stream = RegisteredStream {
                    provider: kind,
                    subject_id: query.id.clone(),
                    title: query.title.clone(),
                    season: query.season as usize,
                    episode: query.episode as usize,
                    sibling_ids: query.sibling_ids.clone(),
                    release: release.clone(),
                };
                let handle = self.registry.insert(stream);
                StreamOption::from_release(handle, &release, query.season, query.episode)
            })
            .collect())
    }

    /// External subtitles for a stream (MovieBox captions, merged across language variants).
    pub async fn subtitles(&self, stream_handle: String) -> Result<Vec<SubtitleTrack>, CoreError> {
        let stream = self.stream(&stream_handle)?;
        let Some(resource_id) = stream
            .release
            .resource_id
            .clone()
            .filter(|r| !r.is_empty() && stream.provider == ProviderKind::MovieBox)
        else {
            return Ok(Vec::new());
        };
        let service = self.service.clone();
        run(async move {
            let lookup = service.get_ext_captions(
                &stream.subject_id,
                &resource_id,
                &stream.sibling_ids,
                stream.season,
                stream.episode,
            );
            let options = match tokio::time::timeout(SUBTITLE_LOOKUP_TIMEOUT, lookup).await {
                Ok(Ok(options)) => options,
                Ok(Err(error)) => {
                    log::warn!("subtitle lookup failed: {}", redact_error(&error));
                    return Err(CoreError::unavailable("Subtitles are unavailable."));
                }
                Err(_) => return Err(CoreError::network("Subtitle lookup timed out.")),
            };
            Ok(options
                .into_iter()
                .map(|option| {
                    let label = moviebox_tui::tui::text::sanitize_language_label(&option.name);
                    let label = if label.trim().is_empty() {
                        option.name.clone()
                    } else {
                        label
                    };
                    SubtitleTrack {
                        language_code: moviebox_tui::providers::moviebox::title::language_to_code(
                            &label,
                        )
                        .map(str::to_string),
                        label,
                        url: option.url,
                    }
                })
                .collect())
        })
        .await
    }

    /// Downloads one subtitle track next to the provider cache and returns its local path,
    /// so the player can side-load it without needing the stream's request headers.
    pub async fn fetch_subtitle(
        &self,
        stream_handle: String,
        track: SubtitleTrack,
    ) -> Result<String, CoreError> {
        if !is_http_url(&track.url) {
            return Err(CoreError::invalid("Unsupported subtitle address."));
        }
        let stream = self.stream(&stream_handle)?;
        let service = self.service.clone();
        run(async move {
            let headers = stream
                .release
                .mirrors
                .first()
                .map(|m| m.headers.clone())
                .unwrap_or_default();
            let name = format!("{} {}", stream.title, track.label);
            service
                .download_subtitle_file(&track.url, &headers, Some(&name))
                .await
                .map(|path| path.to_string_lossy().into_owned())
                .map_err(|error| CoreError::network(format!("Subtitle download failed ({error}).")))
        })
        .await
    }

    /// Path of the current log file (for "Share logs"). URLs and home paths in it are
    /// already sanitised by upstream logging.
    pub fn log_file_path(&self) -> Option<String> {
        if !self.config.file_logging {
            return None;
        }
        let path = moviebox_tui::logging::log_file_path();
        path.exists().then(|| path.to_string_lossy().into_owned())
    }

    /// Size of the provider cache directory in bytes.
    pub async fn cache_size_bytes(&self) -> Result<u64, CoreError> {
        run_blocking(|| Ok(directory_size(&moviebox_tui::config::cache_dir()))).await
    }

    /// Clears provider caches, posters, playlists and temporary subtitles.
    pub async fn clear_cache(&self) -> Result<(), CoreError> {
        run_blocking(|| {
            moviebox_tui::cache::clear_all_cache()
                .map_err(|e| CoreError::storage(format!("Could not clear the cache: {e}")))
        })
        .await
    }
}

impl MovieBoxCore {
    pub(crate) fn stream(&self, handle: &str) -> Result<Arc<RegisteredStream>, CoreError> {
        self.registry
            .get(handle)
            .ok_or_else(|| CoreError::not_found("This stream has expired. Refresh the list."))
    }
}

fn initialise_process(config: &CoreConfig) -> Result<(), CoreError> {
    let dirs = [&config.config_dir, &config.data_dir, &config.cache_dir];
    for dir in dirs {
        if dir.trim().is_empty() || !Path::new(dir).is_absolute() {
            return Err(CoreError::invalid(
                "Storage directories must be absolute paths.",
            ));
        }
    }
    if let Some(existing) = INITIALISED_WITH.get() {
        if existing.config_dir != config.config_dir
            || existing.data_dir != config.data_dir
            || existing.cache_dir != config.cache_dir
        {
            return Err(CoreError::invalid(
                "The core is already initialised with different directories.",
            ));
        }
        return Ok(());
    }
    for dir in dirs {
        std::fs::create_dir_all(dir)
            .map_err(|e| CoreError::from_io("Cannot create app storage", &e))?;
    }
    moviebox_tui::config::set_directory_overrides(DirectoryOverrides {
        config_dir: Some(PathBuf::from(&config.config_dir)),
        data_dir: Some(PathBuf::from(&config.data_dir)),
        cache_dir: Some(PathBuf::from(&config.cache_dir)),
    });
    if INITIALISED_WITH.set(config.clone()).is_err() {
        return Ok(());
    }
    if config.file_logging {
        moviebox_tui::logging::init();
    }
    cap_log_level();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic in native core: {info}");
        moviebox_tui::logging::flush();
        previous(info);
    }));
    Ok(())
}

/// Never lets trace output reach the shareable log file, whatever MOVIEBOX_LOG says:
/// suppaftp traces raw control-channel commands, including `PASS <password>`.
fn cap_log_level() {
    log::set_max_level(log::max_level().min(log::LevelFilter::Debug));
}

fn provider_enabled(config: &Config, kind: ProviderKind) -> bool {
    match kind {
        ProviderKind::MovieBox => config.moviebox_enabled,
        ProviderKind::FourKHdHub => config.fourkhdhub_enabled,
        ProviderKind::Dramachi => config.dramachi_enabled,
        ProviderKind::BdixCircleFtp => config.bdix_circleftp_enabled,
        ProviderKind::BdixDhakaFlix => config.bdix_dhakaflix_enabled,
        ProviderKind::Addons => config.addons_enabled,
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedHome {
    fetched_at: u64,
    sections: Vec<HomepageSection>,
}

fn convert_sections(sections: Vec<HomepageSection>) -> Vec<HomeSection> {
    sections
        .into_iter()
        .map(HomeSection::from_upstream)
        .collect()
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn home_cache_path(page: usize) -> PathBuf {
    moviebox_tui::config::cache_dir()
        .join("android")
        .join(format!("home_sections_{page}.cache"))
}

fn validate_id(id: &str) -> Result<(), CoreError> {
    if id.trim().is_empty() || id.len() > 512 {
        return Err(CoreError::invalid("Invalid title id."));
    }
    Ok(())
}

pub(crate) fn is_http_url(url: &str) -> bool {
    moviebox_tui::net::is_http_url(url.trim())
}

/// Upstream error strings can embed request URLs; keep only their sanitised form.
pub(crate) fn redact_error(error: &str) -> String {
    error
        .split_whitespace()
        .map(|word| {
            let trimmed = word.trim_matches(|c| c == '(' || c == ')' || c == ',');
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                moviebox_tui::logging::sanitize_url(trimmed)
            } else {
                word.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Title details from the 24-hour cache (unless `force_refresh`), else from the provider; a
/// fresh answer is cached.
pub(crate) async fn cached_details(
    service: &MovieBoxService,
    kind: ProviderKind,
    id: &str,
    force_refresh: bool,
) -> Result<moviebox_tui::providers::MediaDetails, CoreError> {
    if !force_refresh {
        let cache_id = id.to_string();
        let cached = tokio::task::spawn_blocking(move || {
            moviebox_tui::cache::get_provider_details_cache_typed(kind, &cache_id)
        })
        .await
        .ok()
        .flatten();
        if let Some(details) = cached {
            return Ok(details);
        }
    }
    let details = service
        .details_typed(kind, id)
        .await
        .map_err(|e| CoreError::from_provider(e, kind))?;
    let (cache_id, to_cache) = (id.to_string(), details.clone());
    tokio::task::spawn_blocking(move || {
        moviebox_tui::cache::set_provider_details_cache_typed(kind, &cache_id, &to_cache);
    });
    Ok(details)
}

pub(crate) fn directory_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => directory_size(&entry.path()),
            Ok(_) => entry.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_error_strips_signed_urls() {
        let raw =
            "error sending request for url (https://cdn.example/a/b.mpd?Policy=SECRET&Signature=X)";
        let redacted = redact_error(raw);
        assert!(!redacted.contains("SECRET"));
        assert!(redacted.contains("error sending request"));
    }

    #[test]
    fn trace_logging_is_always_capped() {
        log::set_max_level(log::LevelFilter::Trace);
        cap_log_level();
        assert_eq!(log::max_level(), log::LevelFilter::Debug);
        log::set_max_level(log::LevelFilter::Warn);
        cap_log_level();
        assert_eq!(log::max_level(), log::LevelFilter::Warn);
    }

    #[test]
    fn relative_directories_are_rejected() {
        let config = CoreConfig {
            config_dir: "relative".into(),
            data_dir: "/tmp/x".into(),
            cache_dir: "/tmp/y".into(),
            file_logging: false,
        };
        assert!(matches!(
            initialise_process(&config),
            Err(CoreError::InvalidInput { .. })
        ));
    }
}
