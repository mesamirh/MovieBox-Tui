//! User-configured FTP/FTPS media servers (see the `moviebox-ftp` crate).
//!
//! Credentials arrive with each call (the app decrypts them from Android-Keystore-protected
//! storage just before calling) and are never stored or logged here.
use std::sync::Arc;
use std::time::Duration;

use moviebox_ftp::{
    CrawlLimits, FtpBridge, FtpConfig, FtpSession, FtpSourceError, MediaKind as FtpKind,
    RemoteEntry, ServerEncoding, TransferOutcome,
};

use crate::core::{MovieBoxCore, unix_now};
use crate::downloads::{DownloadControl, DownloadPhase, DownloadResult};
use crate::error::CoreError;
use crate::playback::PlaybackSession;
use crate::runtime::run;

const INDEX_MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FtpEncoding {
    Utf8,
    Latin1,
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct FtpServerConfig {
    pub host: String,
    pub port: u16,
    /// `None` for anonymous access.
    pub username: Option<String>,
    pub password: Option<String>,
    /// Explicit FTPS (`AUTH TLS`). Plain FTP sends credentials and data unencrypted.
    pub use_tls: bool,
    /// SHA-256 of a self-signed certificate the user chose to trust.
    pub pinned_cert_sha256: Option<String>,
    /// Default folder for browsing and searching, e.g. `/Movies`.
    pub root_dir: String,
    pub encoding: FtpEncoding,
    pub timeout_secs: u32,
}

impl std::fmt::Debug for FtpServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.to_config())
    }
}

impl FtpServerConfig {
    fn to_config(&self) -> FtpConfig {
        FtpConfig {
            host: self.host.trim().to_string(),
            port: self.port,
            username: self.username.clone().filter(|u| !u.trim().is_empty()),
            password: self.password.clone(),
            tls: self.use_tls,
            pinned_cert_sha256: self.pinned_cert_sha256.clone().filter(|p| !p.is_empty()),
            root_dir: if self.root_dir.trim().is_empty() {
                "/".to_string()
            } else {
                self.root_dir.trim().to_string()
            },
            encoding: match self.encoding {
                FtpEncoding::Utf8 => ServerEncoding::Utf8,
                FtpEncoding::Latin1 => ServerEncoding::Latin1,
            },
            connect_timeout: Duration::from_secs(u64::from(self.timeout_secs.clamp(3, 60))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FtpServerInfo {
    pub welcome: Option<String>,
    pub home_dir: Option<String>,
    pub supports_resume: bool,
    pub supports_machine_listing: bool,
    pub supports_utf8: bool,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FtpEntryKind {
    Folder,
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FtpMediaInfo {
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub year: Option<String>,
    pub quality: Option<String>,
    pub codec: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FtpEntry {
    pub name: String,
    pub path: String,
    pub kind: FtpEntryKind,
    pub size: Option<u64>,
    pub modified_secs: Option<i64>,
    pub media: Option<FtpMediaInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FtpSearchResult {
    pub entries: Vec<FtpEntry>,
    pub indexed_files: u32,
    pub scanned_folders: u32,
    /// The crawl hit a limit; narrow the start folder for complete results.
    pub partial: bool,
    pub index_age_secs: u64,
}

pub(crate) fn map_ftp_error(error: FtpSourceError) -> CoreError {
    let detail = error.user_message();
    match error {
        FtpSourceError::Authentication => CoreError::AuthenticationFailed { detail },
        FtpSourceError::UntrustedCertificate { sha256 } => {
            CoreError::UntrustedCertificate { detail, sha256 }
        }
        FtpSourceError::InvalidConfig(_) => CoreError::InvalidInput { detail },
        FtpSourceError::NotFound(_) => CoreError::NotFound { detail },
        FtpSourceError::Io(io) => CoreError::from_io("File error", &io),
        FtpSourceError::Cancelled => CoreError::Cancelled { detail },
        FtpSourceError::Connect(_) | FtpSourceError::Timeout | FtpSourceError::DataConnection => {
            CoreError::Network { detail }
        }
        FtpSourceError::Tls(_)
        | FtpSourceError::PermissionDenied
        | FtpSourceError::Busy
        | FtpSourceError::ResumeUnsupported
        | FtpSourceError::Server(_) => CoreError::Unavailable { detail },
    }
}

fn entry_from_remote(entry: RemoteEntry) -> FtpEntry {
    if entry.is_dir {
        return FtpEntry {
            name: entry.name,
            path: entry.path,
            kind: FtpEntryKind::Folder,
            size: None,
            modified_secs: entry.modified_secs,
            media: None,
        };
    }
    entry_for_file(
        entry.path,
        Some(entry.name),
        entry.size,
        entry.modified_secs,
    )
}

fn entry_for_file(
    path: String,
    name: Option<String>,
    size: Option<u64>,
    modified_secs: Option<i64>,
) -> FtpEntry {
    let info = moviebox_ftp::classify(&path);
    let kind = match info.kind {
        FtpKind::Video => FtpEntryKind::Video,
        FtpKind::Audio => FtpEntryKind::Audio,
        FtpKind::Subtitle => FtpEntryKind::Subtitle,
        FtpKind::Other => FtpEntryKind::Other,
    };
    let media = matches!(kind, FtpEntryKind::Video | FtpEntryKind::Audio).then(|| FtpMediaInfo {
        title: info.title,
        season: info.season,
        episode: info.episode,
        year: info.year,
        quality: info.quality,
        codec: info.codec,
        language: info.language,
    });
    FtpEntry {
        name: name.unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_string()),
        path,
        kind,
        size,
        modified_secs,
        media,
    }
}

fn validate_remote_path(path: &str) -> Result<(), CoreError> {
    if !path.starts_with('/') || path.contains(['\r', '\n', '\0']) || path.len() > 4096 {
        return Err(CoreError::invalid("Invalid server path."));
    }
    Ok(())
}

#[uniffi::export]
impl MovieBoxCore {
    /// Connects, logs in and reports what the server supports. Use it before saving a server.
    pub async fn ftp_test_connection(
        &self,
        server: FtpServerConfig,
    ) -> Result<FtpServerInfo, CoreError> {
        let config = server.to_config();
        run(async move {
            let mut session = FtpSession::connect(&config).await.map_err(map_ftp_error)?;
            let home_dir = session.pwd().await.ok();
            let info = FtpServerInfo {
                welcome: session.welcome.clone(),
                home_dir,
                supports_resume: session.capabilities.rest,
                supports_machine_listing: session.capabilities.mlsd,
                supports_utf8: session.capabilities.utf8,
                encrypted: session.tls_active,
            };
            session.quit().await;
            Ok(info)
        })
        .await
    }

    /// Lists a folder (folders first, natural order).
    pub async fn ftp_list(
        &self,
        server: FtpServerConfig,
        path: String,
    ) -> Result<Vec<FtpEntry>, CoreError> {
        validate_remote_path(&path)?;
        let config = server.to_config();
        run(async move {
            let mut session = FtpSession::connect(&config).await.map_err(map_ftp_error)?;
            let entries = session.list(&path).await.map_err(map_ftp_error)?;
            session.quit().await;
            Ok(entries
                .into_iter()
                .filter(|e| !e.name.starts_with('.'))
                .map(entry_from_remote)
                .collect())
        })
        .await
    }

    /// Searches the server's media files. The first search (or `refresh_index`) crawls the
    /// start folder within fixed limits; the index is then reused for six hours.
    pub async fn ftp_search(
        &self,
        server: FtpServerConfig,
        query: String,
        refresh_index: bool,
    ) -> Result<FtpSearchResult, CoreError> {
        let query = query.trim().to_string();
        if query.is_empty() {
            return Err(CoreError::invalid("Enter something to search for."));
        }
        let config = server.to_config();
        run(async move {
            let cache_dir = moviebox_tui::config::cache_dir();
            let key = config.cache_key();
            let cached = if refresh_index {
                None
            } else {
                let (dir, k) = (cache_dir.clone(), key.clone());
                tokio::task::spawn_blocking(move || {
                    moviebox_ftp::index::load_cached(&dir, &k, INDEX_MAX_AGE)
                })
                .await
                .ok()
                .flatten()
            };
            let index = match cached {
                Some(index) => index,
                None => {
                    let mut session = FtpSession::connect(&config).await.map_err(map_ftp_error)?;
                    let index = moviebox_ftp::index::build_index(
                        &mut session,
                        &key,
                        &config.root_dir,
                        CrawlLimits::default(),
                    )
                    .await;
                    session.quit().await;
                    let (dir, to_save) = (cache_dir.clone(), index.clone());
                    let _ = tokio::task::spawn_blocking(move || {
                        moviebox_ftp::index::save(&dir, &to_save)
                    })
                    .await;
                    index
                }
            };
            let entries = moviebox_ftp::index::search(&index, &query, 200)
                .into_iter()
                .map(|f| entry_for_file(f.path.clone(), None, f.size, f.modified_secs))
                .collect();
            Ok(FtpSearchResult {
                entries,
                indexed_files: u32::try_from(index.files.len()).unwrap_or(u32::MAX),
                scanned_folders: index.scanned_dirs,
                partial: index.partial,
                index_age_secs: unix_now().saturating_sub(index.built_at_secs),
            })
        })
        .await
    }

    /// Streams a file through the loopback FTP bridge. Check `is_seekable()` on the result.
    pub async fn ftp_open_playback(
        &self,
        server: FtpServerConfig,
        path: String,
    ) -> Result<Arc<PlaybackSession>, CoreError> {
        validate_remote_path(&path)?;
        let config = server.to_config();
        run(async move {
            let bridge = FtpBridge::start(config, path)
                .await
                .map_err(map_ftp_error)?;
            Ok(Arc::new(PlaybackSession::for_loopback(
                bridge.url(),
                "FTP".to_string(),
                bridge.seekable(),
                Box::new(bridge),
            )))
        })
        .await
    }

    /// Downloads a file to `destination` (absolute path), resuming a previous `.part` file
    /// when the server supports it.
    pub async fn ftp_download(
        &self,
        server: FtpServerConfig,
        path: String,
        destination: String,
        control: Arc<DownloadControl>,
    ) -> Result<DownloadResult, CoreError> {
        validate_remote_path(&path)?;
        if !std::path::Path::new(&destination).is_absolute() {
            return Err(CoreError::invalid(
                "The download folder must be an absolute path.",
            ));
        }
        let config = server.to_config();
        run(async move {
            control.set_phase(DownloadPhase::Downloading);
            let report = Arc::clone(&control);
            let outcome = moviebox_ftp::download_file(
                &config,
                &path,
                std::path::Path::new(&destination),
                control.pause_flag(),
                move |p| report.report(p.downloaded, p.total, p.bytes_per_second),
            )
            .await
            .map_err(map_ftp_error)?;
            let (completed, bytes) = match outcome {
                TransferOutcome::Completed { bytes } => (true, bytes),
                TransferOutcome::Paused { bytes } => (false, bytes),
            };
            if completed {
                control.set_phase(DownloadPhase::Finished);
            }
            Ok(DownloadResult {
                completed,
                file_path: destination,
                subtitle_path: None,
                bytes,
                release_filename: path.rsplit('/').next().unwrap_or_default().to_string(),
                quality_label: moviebox_ftp::classify(&path).quality,
                note: None,
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moviebox_ftp::testing::{MockFtpServer, MockOptions};

    fn server(port: u16) -> FtpServerConfig {
        FtpServerConfig {
            host: "127.0.0.1".into(),
            port,
            username: None,
            password: None,
            use_tls: false,
            pinned_cert_sha256: None,
            root_dir: "/".into(),
            encoding: FtpEncoding::Utf8,
            timeout_secs: 5,
        }
    }

    #[test]
    fn debug_output_redacts_passwords() {
        let mut s = server(21);
        s.username = Some("u".into());
        s.password = Some("topsecret".into());
        assert!(!format!("{s:?}").contains("topsecret"));
    }

    #[test]
    fn errors_map_to_actionable_variants() {
        assert!(matches!(
            map_ftp_error(FtpSourceError::Authentication),
            CoreError::AuthenticationFailed { .. }
        ));
        let pinned = map_ftp_error(FtpSourceError::UntrustedCertificate {
            sha256: Some("ab".into()),
        });
        assert!(matches!(
            pinned,
            CoreError::UntrustedCertificate {
                sha256: Some(_),
                ..
            }
        ));
        assert!(matches!(
            map_ftp_error(FtpSourceError::DataConnection),
            CoreError::Network { .. }
        ));
    }

    #[test]
    fn entries_are_classified() {
        let entry = entry_for_file(
            "/TV/Show/Season 1/Show.S01E03.720p.mkv".into(),
            None,
            Some(10),
            None,
        );
        assert_eq!(entry.kind, FtpEntryKind::Video);
        let media = entry.media.unwrap();
        assert_eq!((media.season, media.episode), (Some(1), Some(3)));
        assert_eq!(media.title, "Show");
        assert!(validate_remote_path("relative").is_err());
        assert!(validate_remote_path("/ok/path.mkv").is_ok());
    }

    #[test]
    fn playback_session_streams_through_the_bridge() {
        let rt = crate::runtime::runtime();
        let (port, _server) = rt.block_on(async {
            let s = MockFtpServer::start(
                vec![("/m/clip.mp4", vec![7u8; 4096])],
                MockOptions::default(),
            )
            .await;
            (s.port, s)
        });
        let config = server(port).to_config();
        let session = rt
            .block_on(async {
                FtpBridge::start(config, "/m/clip.mp4".into())
                    .await
                    .map(|b| (b.url(), b.seekable(), b))
            })
            .unwrap();
        let wrapped = PlaybackSession::for_loopback(
            session.0.clone(),
            "FTP".into(),
            session.1,
            Box::new(session.2),
        );
        assert!(wrapped.is_seekable());
        assert!(wrapped.url().starts_with("http://127.0.0.1:"));
        let body = rt.block_on(async {
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .get(wrapped.url())
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap()
        });
        assert_eq!(body.len(), 4096);
        wrapped.stop();
    }
}
