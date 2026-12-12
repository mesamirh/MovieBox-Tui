pub mod addons;
pub mod bdix;
pub mod dramachi;
pub mod fourkhdhub;
pub mod models;
pub mod moviebox;
pub mod tv;

pub use tv as m3u;

pub use models::{
    AudioTrackOption, CatalogItem, Episode, MediaDetails, MediaType, PlaybackSource, ProviderError,
    ProviderKind, ProviderMediaId, Release, ResolutionIntent, Season, SourceMirror, SubtitleOption,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub supports_search: bool,
    pub supports_pagination: bool,
    pub supports_series: bool,
    pub supports_subtitles: bool,
    pub supports_homepage: bool,
}

impl Default for ProviderCapabilities {
    fn default() -> Self {
        Self {
            supports_search: true,
            supports_pagination: false,
            supports_series: true,
            supports_subtitles: true,
            supports_homepage: false,
        }
    }
}

pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: usize,
    ) -> impl Future<Output = Result<Vec<CatalogItem>, ProviderError>> + Send + 'a;
    fn details<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<MediaDetails, ProviderError>> + Send + 'a;
    fn episode_streams<'a>(
        &'a self,
        _id: &'a str,
        _season: usize,
        _episode: usize,
    ) -> impl Future<Output = Result<Vec<Release>, ProviderError>> + Send + 'a {
        async {
            Err(ProviderError::Unavailable(
                "episode streams unsupported by this provider".to_string(),
            ))
        }
    }
}

pub trait DynProvider: Send + Sync {
    fn id(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: usize,
    ) -> BoxFuture<'a, Result<Vec<CatalogItem>, ProviderError>>;
    fn details<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<MediaDetails, ProviderError>>;
    fn episode_streams<'a>(
        &'a self,
        id: &'a str,
        season: usize,
        episode: usize,
    ) -> BoxFuture<'a, Result<Vec<Release>, ProviderError>>;
}

impl<T: Provider> DynProvider for T {
    fn id(&self) -> ProviderKind {
        Provider::id(self)
    }

    fn capabilities(&self) -> ProviderCapabilities {
        Provider::capabilities(self)
    }

    fn search<'a>(
        &'a self,
        query: &'a str,
        page: usize,
    ) -> BoxFuture<'a, Result<Vec<CatalogItem>, ProviderError>> {
        Box::pin(Provider::search(self, query, page))
    }

    fn details<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<MediaDetails, ProviderError>> {
        Box::pin(Provider::details(self, id))
    }

    fn episode_streams<'a>(
        &'a self,
        id: &'a str,
        season: usize,
        episode: usize,
    ) -> BoxFuture<'a, Result<Vec<Release>, ProviderError>> {
        Box::pin(Provider::episode_streams(self, id, season, episode))
    }
}
