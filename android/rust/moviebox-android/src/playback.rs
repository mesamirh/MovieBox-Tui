//! Playback sessions for Media3 ExoPlayer.
//!
//! Mirrors the desktop rule in `tui/app/playback.rs`: every DASH manifest is served through
//! StreamRelay (cookie forwarding, `max_height` pruning, 95 KB chunked segment fetches that
//! avoid the CDN's per-request rate limit); every other stream is opened directly by the
//! player with its request headers, which the app scopes per host exactly like
//! `proxy::should_forward_header` (all headers to the stream host, only `User-Agent` and
//! `Referer` elsewhere).
use std::sync::{Arc, Mutex};
use std::time::Duration;

use moviebox_ftp::FtpBridge;
use moviebox_tui::providers::{PlaybackSource, ProviderKind, ResolutionIntent};
use moviebox_tui::proxy::StreamRelay;

use crate::core::{MovieBoxCore, is_http_url};
use crate::error::CoreError;
use crate::runtime::run;
use crate::types::{HttpHeader, StreamFormat};

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(20);

/// A loopback server that feeds the player (StreamRelay for DASH, the FTP bridge for FTP).
pub(crate) trait LoopbackServer: Send {
    fn stop(&self);
}

impl LoopbackServer for StreamRelay {
    fn stop(&self) {
        self.shutdown();
    }
}

impl LoopbackServer for FtpBridge {
    fn stop(&self) {
        self.shutdown();
    }
}

#[derive(uniffi::Object)]
pub struct PlaybackSession {
    url: String,
    headers: Vec<(String, String)>,
    header_host: Option<String>,
    format: StreamFormat,
    source_label: String,
    seekable: bool,
    relay: Mutex<Option<Box<dyn LoopbackServer>>>,
}

impl PlaybackSession {
    pub(crate) fn for_loopback(
        url: String,
        source_label: String,
        seekable: bool,
        server: Box<dyn LoopbackServer>,
    ) -> Self {
        PlaybackSession {
            url,
            headers: Vec::new(),
            header_host: None,
            format: StreamFormat::Progressive,
            source_label,
            seekable,
            relay: Mutex::new(Some(server)),
        }
    }
}

#[uniffi::export]
impl PlaybackSession {
    /// The URL to hand to the player (a `127.0.0.1` relay URL for DASH).
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// Request headers for direct (non-relayed) playback. Empty when relayed.
    pub fn request_headers(&self) -> Vec<HttpHeader> {
        self.headers
            .iter()
            .map(|(name, value)| HttpHeader {
                name: name.clone(),
                value: value.clone(),
            })
            .collect()
    }

    /// Host (`authority`) that may receive every header; other hosts only receive
    /// `User-Agent` and `Referer`.
    pub fn header_host(&self) -> Option<String> {
        self.header_host.clone()
    }

    pub fn format(&self) -> StreamFormat {
        self.format
    }

    /// MIME type hint for the player, when the format is known.
    pub fn mime_type(&self) -> Option<String> {
        match self.format {
            StreamFormat::Dash => Some("application/dash+xml".to_string()),
            StreamFormat::Hls => Some("application/x-mpegURL".to_string()),
            StreamFormat::Progressive => None,
        }
    }

    pub fn source_label(&self) -> String {
        self.source_label.clone()
    }

    /// `false` when the source cannot seek (an FTP server without `REST`): the player
    /// should hide seeking and the app can suggest downloading instead.
    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    pub fn is_relayed(&self) -> bool {
        self.relay
            .lock()
            .map(|relay| relay.is_some())
            .unwrap_or(false)
    }

    /// Stops the relay (if any). Call when the player is released. Idempotent.
    /// (Kotlin's `close()` from `AutoCloseable` also stops it by releasing the object.)
    pub fn stop(&self) {
        if let Ok(mut relay) = self.relay.lock()
            && let Some(relay) = relay.take()
        {
            relay.stop();
        }
    }
}

impl Drop for PlaybackSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[uniffi::export]
impl MovieBoxCore {
    /// Resolves a stream handle into something the player can open.
    pub async fn open_playback(
        &self,
        stream_handle: String,
    ) -> Result<Arc<PlaybackSession>, CoreError> {
        let stream = self.stream(&stream_handle)?;
        let service = self.service.clone();
        run(async move {
            let resolve = service.resolve_playback(&stream.release, ResolutionIntent::Playback);
            let source = match tokio::time::timeout(RESOLVE_TIMEOUT, resolve).await {
                Ok(Ok(source)) => source,
                Ok(Err(error)) => return Err(CoreError::from_provider(error, stream.provider)),
                Err(_) => {
                    return Err(CoreError::network(format!(
                        "{} took too long to respond.",
                        stream.provider.label()
                    )));
                }
            };
            session_for_source(source).await
        })
        .await
    }

    /// Opens an arbitrary `http(s)` media URL (Live TV channels, addon links) with
    /// optional headers. DASH URLs are still relayed.
    pub async fn open_url_playback(
        &self,
        url: String,
        headers: Vec<HttpHeader>,
    ) -> Result<Arc<PlaybackSession>, CoreError> {
        if !is_http_url(&url) {
            return Err(CoreError::invalid("Only http(s) streams can be played."));
        }
        let source = PlaybackSource {
            provider: ProviderKind::Addons,
            url: url.trim().to_string(),
            headers: headers.into_iter().map(|h| (h.name, h.value)).collect(),
            subtitle: None,
            source_label: "Direct".to_string(),
            max_height: None,
        };
        run(session_for_source(source)).await
    }
}

async fn session_for_source(source: PlaybackSource) -> Result<Arc<PlaybackSession>, CoreError> {
    if !is_http_url(&source.url) {
        return Err(CoreError::unavailable(
            "The provider returned an address that cannot be played.",
        ));
    }
    let format = StreamFormat::detect(&source.url);
    if format == StreamFormat::Dash {
        let relay =
            StreamRelay::start(&source.url, source.headers.clone(), None, source.max_height)
                .await
                .map_err(|e| {
                    CoreError::internal(format!("Could not start the stream relay ({}).", e.kind()))
                })?;
        let url = relay.local_url(&source.url);
        log::info!(
            "dash playback via relay on port {} for {}",
            relay.port(),
            moviebox_tui::logging::sanitize_url(&source.url)
        );
        return Ok(Arc::new(PlaybackSession {
            url,
            headers: Vec::new(),
            header_host: None,
            format,
            source_label: source.source_label,
            seekable: true,
            relay: Mutex::new(Some(Box::new(relay))),
        }));
    }
    Ok(Arc::new(PlaybackSession {
        header_host: authority(&source.url),
        url: source.url,
        headers: source.headers,
        format,
        source_label: source.source_label,
        seekable: true,
        relay: Mutex::new(None),
    }))
}

fn authority(url: &str) -> Option<String> {
    url::Url::parse(url).ok().and_then(|parsed| {
        let host = parsed.host_str()?.to_string();
        Some(match parsed.port() {
            Some(port) => format!("{host}:{port}"),
            None => host,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(url: &str) -> PlaybackSource {
        PlaybackSource {
            provider: ProviderKind::MovieBox,
            url: url.to_string(),
            headers: vec![
                ("Cookie".to_string(), "CloudFront-Policy=secret".to_string()),
                ("User-Agent".to_string(), "UA".to_string()),
            ],
            subtitle: None,
            source_label: "Direct".to_string(),
            max_height: Some(720),
        }
    }

    #[test]
    fn dash_sources_are_relayed_without_exposing_headers() {
        let session = futures::executor::block_on(run(session_for_source(source(
            "https://cdn.example/v/index.mpd?token=1",
        ))))
        .expect("session");
        assert!(session.is_relayed());
        assert!(session.url().starts_with("http://127.0.0.1:"));
        assert!(
            session
                .url()
                .ends_with("/https/cdn.example/v/index.mpd?token=1")
        );
        assert!(session.request_headers().is_empty());
        assert_eq!(session.mime_type().as_deref(), Some("application/dash+xml"));
        session.stop();
        assert!(!session.is_relayed());
    }

    #[test]
    fn progressive_sources_keep_headers_scoped_to_their_host() {
        let session = futures::executor::block_on(run(session_for_source(source(
            "https://media.example:8443/movie.mp4",
        ))))
        .expect("session");
        assert!(!session.is_relayed());
        assert_eq!(session.url(), "https://media.example:8443/movie.mp4");
        assert_eq!(session.header_host().as_deref(), Some("media.example:8443"));
        assert_eq!(session.request_headers().len(), 2);
        assert_eq!(session.format(), StreamFormat::Progressive);
    }

    #[test]
    fn non_http_sources_are_rejected() {
        let result =
            futures::executor::block_on(run(session_for_source(source("file:///etc/passwd"))));
        assert!(matches!(result, Err(CoreError::Unavailable { .. })));
    }
}
