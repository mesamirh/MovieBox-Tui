//! Resumable FTP downloads.
//!
//! Data goes to `<destination>.part`. When a partial file exists and the server supports
//! `REST STREAM`, the transfer continues from its length; otherwise it restarts from zero
//! (resume support is never assumed). Interrupted connections are retried a few times. The
//! finished file is checked against `SIZE` (when the server reports it) before the rename.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::FtpConfig;
use crate::error::FtpSourceError;
use crate::session::FtpSession;

const ATTEMPTS: usize = 4;
const CHUNK: usize = 128 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransferProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub bytes_per_second: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferOutcome {
    Completed { bytes: u64 },
    Paused { bytes: u64 },
}

pub fn partial_path(destination: &Path) -> PathBuf {
    let mut name = destination
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".part");
    destination.with_file_name(name)
}

async fn file_len(path: &Path) -> u64 {
    tokio::fs::metadata(path)
        .await
        .map(|m| m.len())
        .unwrap_or(0)
}

pub async fn download_file(
    config: &FtpConfig,
    remote_path: &str,
    destination: &Path,
    pause: Arc<AtomicBool>,
    mut progress: impl FnMut(TransferProgress),
) -> Result<TransferOutcome, FtpSourceError> {
    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let partial = partial_path(destination);
    let started = Instant::now();
    let mut started_bytes = None;
    let mut last_error = FtpSourceError::Connect("no attempt made".to_string());

    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(1 << attempt.min(4))).await;
        }
        if pause.load(Ordering::Relaxed) {
            return Ok(TransferOutcome::Paused {
                bytes: file_len(&partial).await,
            });
        }
        let mut session = match FtpSession::connect(config).await {
            Ok(session) => session,
            Err(
                e @ (FtpSourceError::Authentication
                | FtpSourceError::InvalidConfig(_)
                | FtpSourceError::UntrustedCertificate { .. }),
            ) => return Err(e),
            Err(e) => {
                last_error = e;
                continue;
            }
        };
        let total = session.size(remote_path).await?;
        let mut offset = file_len(&partial).await;
        if total.is_some_and(|t| offset > t) || (offset > 0 && !session.capabilities.rest) {
            // Cannot continue this partial file: start over.
            tokio::fs::File::create(&partial).await?;
            offset = 0;
        }
        if total.is_some_and(|t| offset == t && t > 0) {
            session.quit().await;
            tokio::fs::rename(&partial, destination).await?;
            return Ok(TransferOutcome::Completed { bytes: offset });
        }
        started_bytes.get_or_insert(offset);

        let mut transfer = match session.open_read(remote_path, offset).await {
            Ok(t) => t,
            Err(e @ (FtpSourceError::NotFound(_) | FtpSourceError::PermissionDenied)) => {
                return Err(e);
            }
            Err(e) => {
                last_error = e;
                continue;
            }
        };
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&partial)
            .await?;
        let mut downloaded = offset;
        let mut buf = vec![0u8; CHUNK];
        let mut last_report = Instant::now() - Duration::from_secs(1);
        let mut interrupted = false;
        loop {
            if pause.load(Ordering::Relaxed) {
                file.flush().await?;
                return Ok(TransferOutcome::Paused { bytes: downloaded });
            }
            let read = match tokio::time::timeout(Duration::from_secs(60), transfer.read(&mut buf))
                .await
            {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => n,
                Ok(Err(e)) => {
                    last_error = FtpSourceError::Io(e);
                    interrupted = true;
                    break;
                }
                Err(_) => {
                    last_error = FtpSourceError::Timeout;
                    interrupted = true;
                    break;
                }
            };
            file.write_all(&buf[..read]).await?;
            downloaded += read as u64;
            if last_report.elapsed() >= Duration::from_millis(250) {
                last_report = Instant::now();
                let gained = downloaded.saturating_sub(started_bytes.unwrap_or(0));
                progress(TransferProgress {
                    downloaded,
                    total,
                    bytes_per_second: gained as f64 / started.elapsed().as_secs_f64().max(0.1),
                });
            }
        }
        file.flush().await?;
        drop(file);
        if interrupted {
            continue;
        }
        let finished = session.finish_read(transfer).await;
        session.quit().await;
        if let Err(e) = finished {
            last_error = e;
            continue;
        }
        let on_disk = file_len(&partial).await;
        if total.is_some_and(|t| on_disk != t) {
            last_error = FtpSourceError::Server(format!("transfer ended at {on_disk} bytes"));
            continue;
        }
        progress(TransferProgress {
            downloaded: on_disk,
            total,
            bytes_per_second: 0.0,
        });
        tokio::fs::rename(&partial, destination).await?;
        return Ok(TransferOutcome::Completed { bytes: on_disk });
    }
    Err(last_error)
}
