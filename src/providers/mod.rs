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
use std::future::Future;
use std::pin::Pin;

macro_rules! delegate_provider {
    (
        $ty:ty, $kind:expr,
        search: $sname:ident($($sarg:tt)*) with [$q:ident, $p:ident],
        details: with [$d:ident],
        streams: $ename:ident($($earg:tt)*) with [$i:ident, $se:ident, $ep:ident]
    ) => {
        impl $crate::providers::Provider for $ty {
            fn id(&self) -> $crate::providers::models::ProviderKind {
                $kind
            }

            async fn search(
                &self,
                $q: &str,
                $p: usize,
            ) -> Result<Vec<$crate::providers::models::CatalogItem>, $crate::providers::models::ProviderError> {
                let _ = $p;
                self.$sname($($sarg)*).await.map_err($crate::providers::models::ProviderError::from)
            }

            async fn details(
                &self,
                $d: &str,
            ) -> Result<$crate::providers::models::MediaDetails, $crate::providers::models::ProviderError> {
                self.details($d).await.map_err($crate::providers::models::ProviderError::from)
            }

            async fn episode_streams(
                &self,
                $i: &str,
                $se: usize,
                $ep: usize,
            ) -> Result<Vec<$crate::providers::models::Release>, $crate::providers::models::ProviderError> {
                self.$ename($($earg)*).await.map_err($crate::providers::models::ProviderError::from)
            }
        }
    };
}
pub(crate) use delegate_provider;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderKind;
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
