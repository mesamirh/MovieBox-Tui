//! FTP/FTPS network media source for MovieBox-Tui front ends.
//!
//! The existing BDIX providers (CircleFTP, DhakaFlix) are HTTP services despite their names;
//! this crate adds *direct* FTP access to servers the user configures (home NAS, ISP or
//! campus FTP libraries): browsing, a cached search index, streaming through a loopback HTTP
//! bridge with seeking, and resumable downloads. It has no Android or UI dependencies, so
//! the desktop TUI can use it as well.
//!
//! Security model:
//! - connects only to the configured host; data connections use EPSV or the control peer's
//!   address (addresses inside PASV replies are ignored);
//! - passwords are supplied per call, never persisted or logged (`FtpConfig`'s `Debug` and
//!   cache keys omit them), and CR/LF is rejected to prevent command injection;
//! - explicit FTPS with normal certificate verification, or a user-approved certificate pin
//!   for self-signed servers. Plain FTP is unencrypted; front ends must warn before saving
//!   credentials for it.

pub mod bridge;
pub mod classify;
pub mod config;
pub mod error;
pub mod index;
pub mod session;
mod tls;
pub mod transfer;

#[cfg(any(test, feature = "mock-server"))]
pub mod testing;

#[cfg(test)]
mod integration_tests;

pub use bridge::FtpBridge;
pub use classify::{MediaInfo, MediaKind, classify};
pub use config::{FtpConfig, ServerEncoding};
pub use error::FtpSourceError;
pub use index::{CrawlLimits, FtpIndex, IndexedFile};
pub use session::{Capabilities, FtpSession, RemoteEntry};
pub use transfer::{TransferOutcome, TransferProgress, download_file, partial_path};
