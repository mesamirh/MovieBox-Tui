//! Android-facing API over the MovieBox-Tui engine.
//!
//! This crate is the only code the Kotlin app talks to. It exposes a small, versioned
//! surface ([`version::API_VERSION`]) through UniFFI and adapts upstream types, so upstream
//! may refactor its internals without breaking the app. See `docs/android/architecture.md`.

uniffi::setup_scaffolding!();

mod bdix;
mod core;
mod dash;
mod downloads;
mod error;
mod fmp4;
mod ftp;
mod library;
mod playback;
mod registry;
mod runtime;
mod samples;
mod stream_info;
mod tv;
mod types;
mod update;
mod version;

pub use crate::bdix::BdixStatus;
pub use crate::core::{CoreConfig, MovieBoxCore};
pub use crate::downloads::{
    DownloadControl, DownloadPhase, DownloadRequest, DownloadResult, DownloadSnapshot,
};
pub use crate::error::CoreError;
pub use crate::ftp::{
    FtpEncoding, FtpEntry, FtpEntryKind, FtpMediaInfo, FtpSearchResult, FtpServerConfig,
    FtpServerInfo,
};
pub use crate::library::{FavoriteEntry, HistoryEntry, WatchTarget};
pub use crate::playback::PlaybackSession;
pub use crate::stream_info::StreamInfo;
pub use crate::tv::{EpgProgramme, TvChannel, TvPlaylistContent};
pub use crate::types::{
    AudioVariant, EpisodeInfo, HomeSection, HomeSectionKind, HttpHeader, MediaCard,
    MediaDetailsInfo, MediaKind, ProviderId, ProviderInfo, SeasonInfo, StreamFormat, StreamOption,
    StreamQuery, SubtitleTrack, provider_from_key, provider_key,
};
pub use crate::update::{AppRelease, AppUpdateSource, sha256_file};
pub use crate::version::{API_VERSION, CoreVersionInfo, core_version_info};
