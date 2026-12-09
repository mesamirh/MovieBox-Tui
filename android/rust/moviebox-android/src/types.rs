//! Records and enums of the Android-facing API (version [`crate::version::API_VERSION`]).
//!
//! These types are deliberately decoupled from upstream's internal models: upstream may
//! reshape `CatalogItem`, `Release`, ... freely, and only the conversion functions in this
//! module need to follow. Kotlin code depends on these types alone.
use moviebox_tui::providers::moviebox::adapt::{
    HomepageEntry, HomepageSection, HomepageSectionKind,
};
use moviebox_tui::providers::{
    CatalogItem, Episode, MediaDetails, MediaType, ProviderKind, Release, Season,
};

/// Content providers known to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ProviderId {
    MovieBox,
    FourKHdHub,
    Dramachi,
    BdixCircleFtp,
    BdixDhakaFlix,
    Addons,
}

impl ProviderId {
    pub const ALL: [ProviderId; 6] = [
        ProviderId::MovieBox,
        ProviderId::FourKHdHub,
        ProviderId::Dramachi,
        ProviderId::BdixCircleFtp,
        ProviderId::BdixDhakaFlix,
        ProviderId::Addons,
    ];

    pub(crate) fn kind(self) -> ProviderKind {
        match self {
            ProviderId::MovieBox => ProviderKind::MovieBox,
            ProviderId::FourKHdHub => ProviderKind::FourKHdHub,
            ProviderId::Dramachi => ProviderKind::Dramachi,
            ProviderId::BdixCircleFtp => ProviderKind::BdixCircleFtp,
            ProviderId::BdixDhakaFlix => ProviderKind::BdixDhakaFlix,
            ProviderId::Addons => ProviderKind::Addons,
        }
    }

    pub(crate) fn from_kind(kind: ProviderKind) -> Self {
        match kind {
            ProviderKind::MovieBox => ProviderId::MovieBox,
            ProviderKind::FourKHdHub => ProviderId::FourKHdHub,
            ProviderKind::Dramachi => ProviderId::Dramachi,
            ProviderKind::BdixCircleFtp => ProviderId::BdixCircleFtp,
            ProviderKind::BdixDhakaFlix => ProviderId::BdixDhakaFlix,
            ProviderKind::Addons => ProviderId::Addons,
        }
    }
}

/// Stable string key of a provider (`"moviebox"`, `"fourkhdhub"`, ...), identical to the
/// keys upstream writes into `history.json` / `favorites.json`. Safe to persist.
#[uniffi::export]
pub fn provider_key(provider: ProviderId) -> String {
    provider.kind().cache_key().to_string()
}

/// Parses a persisted provider key (or label) back into a [`ProviderId`].
#[uniffi::export]
pub fn provider_from_key(key: String) -> Option<ProviderId> {
    ProviderKind::parse(&key).map(ProviderId::from_kind)
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProviderInfo {
    pub id: ProviderId,
    pub key: String,
    pub label: String,
    pub enabled: bool,
    pub supports_search: bool,
    pub supports_pagination: bool,
    pub supports_series: bool,
    pub supports_subtitles: bool,
    pub supports_home: bool,
    pub supports_suggestions: bool,
    /// Only reachable from Bangladeshi BDIX ISP networks.
    pub requires_bdix_network: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum MediaKind {
    Movie,
    Series,
}

impl MediaKind {
    pub(crate) fn from_media_type(media_type: MediaType) -> Self {
        match media_type {
            MediaType::Movie => MediaKind::Movie,
            MediaType::Series => MediaKind::Series,
        }
    }

    pub(crate) fn stype(self) -> i64 {
        match self {
            MediaKind::Movie => 1,
            MediaKind::Series => 2,
        }
    }

    pub(crate) fn from_stype(stype: i64) -> Self {
        if stype == 2 {
            MediaKind::Series
        } else {
            MediaKind::Movie
        }
    }
}

/// A title as shown in rows, grids and search results.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaCard {
    pub provider: ProviderId,
    pub id: String,
    pub title: String,
    pub kind: MediaKind,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    /// Wide artwork for featured carousels, when the provider supplies one.
    pub backdrop_url: Option<String>,
    pub season_count: Option<u32>,
    pub genre: Option<String>,
    pub rating: Option<String>,
}

impl MediaCard {
    pub(crate) fn from_catalog(item: CatalogItem) -> Self {
        MediaCard {
            provider: ProviderId::from_kind(item.id.provider),
            id: item.id.value,
            title: item.title,
            kind: MediaKind::from_media_type(item.media_type),
            year: item.year.filter(|y| !y.trim().is_empty()),
            poster_url: item.poster_url.filter(|u| !u.trim().is_empty()),
            backdrop_url: None,
            season_count: item.season_count.map(to_u32),
            genre: None,
            rating: None,
        }
    }

    fn from_home_entry(entry: HomepageEntry) -> Self {
        let mut card = MediaCard::from_catalog(entry.item);
        card.backdrop_url = entry.backdrop_url;
        card.genre = entry.genre;
        card.rating = entry.rating;
        card
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HomeSectionKind {
    /// Featured carousel with wide artwork.
    Featured,
    /// One category of a ranked list (for example "Anime" under "Trending TV Series").
    Ranking,
    /// Announced titles that cannot be played yet.
    Upcoming,
    /// A regular row of titles.
    Row,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HomeSection {
    pub title: String,
    pub group_title: Option<String>,
    pub kind: HomeSectionKind,
    pub items: Vec<MediaCard>,
}

impl HomeSection {
    pub(crate) fn from_upstream(section: HomepageSection) -> Self {
        HomeSection {
            title: section.title,
            group_title: section.group_title,
            kind: match section.kind {
                HomepageSectionKind::Featured => HomeSectionKind::Featured,
                HomepageSectionKind::Ranking => HomeSectionKind::Ranking,
                HomepageSectionKind::Upcoming => HomeSectionKind::Upcoming,
                HomepageSectionKind::Row => HomeSectionKind::Row,
            },
            items: section
                .entries
                .into_iter()
                .map(MediaCard::from_home_entry)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EpisodeInfo {
    pub season: u32,
    pub number: u32,
    pub title: Option<String>,
    pub overview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeasonInfo {
    pub number: u32,
    pub episodes: Vec<EpisodeInfo>,
}

/// An alternative audio language. On MovieBox each dub is a separate title id.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AudioVariant {
    pub id: String,
    pub language: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaDetailsInfo {
    pub provider: ProviderId,
    pub id: String,
    pub title: String,
    pub kind: MediaKind,
    pub year: Option<String>,
    pub description: Option<String>,
    pub tagline: Option<String>,
    pub imdb_rating: Option<String>,
    pub director: Option<String>,
    pub stars: Option<String>,
    pub duration: Option<String>,
    pub genres: Vec<String>,
    pub poster_url: Option<String>,
    pub seasons: Vec<SeasonInfo>,
    pub audio_variants: Vec<AudioVariant>,
    /// Ids of every language variant of this title (used to find more subtitles).
    pub sibling_ids: Vec<String>,
}

impl MediaDetailsInfo {
    pub(crate) fn from_upstream(details: MediaDetails) -> Self {
        let sibling_ids = details.sibling_ids();
        let kind = if details.is_series() {
            MediaKind::Series
        } else {
            MediaKind::Movie
        };
        MediaDetailsInfo {
            provider: ProviderId::from_kind(details.id.provider),
            id: details.id.value,
            title: details.title,
            kind,
            year: non_empty(details.year),
            description: non_empty(details.description),
            tagline: non_empty(details.tagline),
            imdb_rating: non_empty(details.imdb_rating),
            director: non_empty(details.director),
            stars: non_empty(details.stars),
            duration: non_empty(details.duration),
            genres: details.genres,
            poster_url: non_empty(details.poster_url),
            seasons: details.seasons.into_iter().map(season_info).collect(),
            audio_variants: details
                .dubs
                .into_iter()
                .filter(|dub| !dub.subject_id.is_empty())
                .map(|dub| AudioVariant {
                    id: dub.subject_id,
                    language: dub.language,
                    label: dub.label,
                })
                .collect(),
            sibling_ids,
        }
    }
}

fn season_info(season: Season) -> SeasonInfo {
    SeasonInfo {
        number: to_u32(season.number),
        episodes: season.episodes.into_iter().map(episode_info).collect(),
    }
}

fn episode_info(episode: Episode) -> EpisodeInfo {
    EpisodeInfo {
        season: to_u32(episode.season),
        number: to_u32(episode.number),
        title: non_empty(episode.title),
        overview: non_empty(episode.overview),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StreamFormat {
    /// MPEG-DASH manifest; played through the in-process StreamRelay.
    Dash,
    /// HLS playlist.
    Hls,
    /// A single progressive file (MP4, MKV, ...), or not known until resolved.
    Progressive,
}

impl StreamFormat {
    pub(crate) fn detect(url: &str) -> Self {
        let clean = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .to_ascii_lowercase();
        if moviebox_tui::player::is_dash_url(url) {
            StreamFormat::Dash
        } else if clean.ends_with(".m3u8") || clean.contains("/hls/") {
            StreamFormat::Hls
        } else {
            StreamFormat::Progressive
        }
    }
}

/// Which title/episode to list streams for.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StreamQuery {
    pub provider: ProviderId,
    pub id: String,
    /// `0` for movies.
    pub season: u32,
    /// `0` for movies.
    pub episode: u32,
    pub title: String,
    /// [`MediaDetailsInfo::sibling_ids`]; lets MovieBox find subtitles across dubs.
    pub sibling_ids: Vec<String>,
    /// Bypass the on-disk stream cache.
    pub force_refresh: bool,
}

/// One playable variant of a title. `handle` is an opaque, in-memory reference: streams
/// carry signed URLs and cookies that never leave the native layer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StreamOption {
    pub handle: String,
    pub provider: ProviderId,
    pub label: String,
    pub quality: Option<String>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub size_bytes: Option<u64>,
    pub filename: String,
    pub source_label: String,
    pub format: StreamFormat,
    pub season: u32,
    pub episode: u32,
    /// Whether [`crate::MovieBoxCore::subtitles`] can return external subtitles.
    pub has_external_subtitles: bool,
}

impl StreamOption {
    pub(crate) fn from_release(
        handle: String,
        release: &Release,
        season: u32,
        episode: u32,
    ) -> Self {
        let mirror = release.mirrors.first();
        let format = mirror
            .filter(|m| m.direct_file || release.provider != ProviderKind::FourKHdHub)
            .map(|m| StreamFormat::detect(&m.resolver_url))
            .unwrap_or(StreamFormat::Progressive);
        let height = release
            .quality
            .as_deref()
            .filter(|_| !release.is_multi_resolution())
            .map(|_| release.resolution_u64())
            .and_then(|h| u32::try_from(h).ok());
        StreamOption {
            handle,
            provider: ProviderId::from_kind(release.provider),
            label: stream_label(release),
            quality: release.quality.clone(),
            height,
            codec: release.codec.clone(),
            language: release.language.clone(),
            size_bytes: release.size_bytes,
            filename: release.filename.clone(),
            source_label: release.source_label().to_string(),
            format,
            season: release.season.map(to_u32).unwrap_or(season),
            episode: release.episode.map(to_u32).unwrap_or(episode),
            has_external_subtitles: release.provider == ProviderKind::MovieBox
                && release
                    .resource_id
                    .as_deref()
                    .is_some_and(|r| !r.is_empty()),
        }
    }
}

fn stream_label(release: &Release) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(quality) = release.quality.as_deref().filter(|q| !q.trim().is_empty()) {
        if release.is_multi_resolution() {
            parts.push("Adaptive".to_string());
        } else {
            parts.push(quality.trim().to_string());
        }
    }
    if let Some(codec) = release.codec.as_deref().filter(|c| !c.trim().is_empty()) {
        parts.push(codec.trim().to_ascii_uppercase());
    }
    if let Some(language) = release.language.as_deref().filter(|l| !l.trim().is_empty()) {
        parts.push(language.trim().to_string());
    }
    if let Some(size) = release.size_bytes.filter(|&s| s > 0) {
        parts.push(format_size(size));
    }
    if parts.is_empty() {
        release.source_label().to_string()
    } else {
        parts.join(" · ")
    }
}

pub(crate) fn format_size(bytes: u64) -> String {
    const GB: f64 = 1_073_741_824.0;
    const MB: f64 = 1_048_576.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else {
        format!("{:.0} MB", (b / MB).max(1.0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubtitleTrack {
    pub label: String,
    /// ISO 639-1 code when it can be derived from the label.
    pub language_code: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

pub(crate) fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use moviebox_tui::providers::SourceMirror;

    fn release(provider: ProviderKind, quality: Option<&str>, url: &str) -> Release {
        Release {
            provider,
            filename: "Show.S01E02.mkv".into(),
            quality: quality.map(str::to_string),
            codec: Some("hevc".into()),
            language: None,
            size_bytes: Some(1_610_612_736),
            season: None,
            episode: None,
            mirrors: vec![SourceMirror {
                label: "CDN".into(),
                resolver_url: url.into(),
                headers: vec![],
                direct_file: true,
            }],
            resource_id: Some("42".into()),
        }
    }

    #[test]
    fn provider_keys_roundtrip() {
        for provider in ProviderId::ALL {
            assert_eq!(provider_from_key(provider_key(provider)), Some(provider));
        }
        assert_eq!(provider_key(ProviderId::FourKHdHub), "fourkhdhub");
        assert_eq!(provider_from_key("nope".into()), None);
    }

    #[test]
    fn stream_option_describes_release() {
        let option = StreamOption::from_release(
            "h1".into(),
            &release(
                ProviderKind::MovieBox,
                Some("1080p"),
                "https://cdn.example/a/index.mpd?x=1",
            ),
            1,
            2,
        );
        assert_eq!(option.format, StreamFormat::Dash);
        assert_eq!(option.height, Some(1080));
        assert_eq!(option.label, "1080p · HEVC · 1.5 GB");
        assert_eq!((option.season, option.episode), (1, 2));
        assert!(option.has_external_subtitles);
    }

    #[test]
    fn unresolved_fourkhdhub_mirrors_are_progressive_and_multi_res_has_no_height() {
        let mut r = release(
            ProviderKind::FourKHdHub,
            Some("multi"),
            "https://hubcloud.example/x",
        );
        r.mirrors[0].direct_file = false;
        let option = StreamOption::from_release("h".into(), &r, 0, 0);
        assert_eq!(option.format, StreamFormat::Progressive);
        assert_eq!(option.height, None);
        assert!(option.label.starts_with("Adaptive"));
        assert!(!option.has_external_subtitles);
    }

    #[test]
    fn stream_format_detection() {
        assert_eq!(
            StreamFormat::detect("https://x/y/master.m3u8?t=1"),
            StreamFormat::Hls
        );
        assert_eq!(StreamFormat::detect("https://x/dash/y"), StreamFormat::Dash);
        assert_eq!(
            StreamFormat::detect("http://x/movie.mkv"),
            StreamFormat::Progressive
        );
    }
}
