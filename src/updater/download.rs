use std::fmt::Write as _;
use std::path::Path;

use futures::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::check::{download_client, http_client};

const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 1024 * 1024;

fn validate_download_url(url: &str) -> Result<(), String> {
    let parsed =
        reqwest::Url::parse(url).map_err(|_| "refusing invalid download url".to_string())?;
    match parsed.scheme() {
        "https" => Ok(()),
        "http" => {
            let loopback = parsed.host_str().is_some_and(|host| {
                host.eq_ignore_ascii_case("localhost")
                    || host == "127.0.0.1"
                    || host == "::1"
                    || host == "[::1]"
            });
            if loopback {
                Ok(())
            } else {
                Err("refusing non-https download url".to_string())
            }
        }
        _ => Err("refusing non-https download url".to_string()),
    }
}

pub async fn download_file(
    url: &str,
    destination: &Path,
    expected_size: Option<u64>,
    progress: Option<&tokio::sync::mpsc::UnboundedSender<String>>,
) -> Result<String, String> {
    validate_download_url(url)?;
    if let Some(expected) = expected_size
        && expected > MAX_DOWNLOAD_BYTES
    {
        return Err(format!(
            "refusing oversized download ({expected} bytes > {MAX_DOWNLOAD_BYTES})"
        ));
    }

    let client = download_client()?;
    let mut attempts = 0;
    let max_attempts = 3;

    loop {
        attempts += 1;
        let resp = match client.get(url).send().await {
            Ok(resp) => resp,
            Err(e) => {
                if attempts < max_attempts {
                    tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64))
                        .await;
                    continue;
                }
                return Err(format!("download network error: {e}"));
            }
        };

        if !resp.status().is_success() {
            let status = resp.status();
            if attempts < max_attempts
                && (status.is_server_error() || status == reqwest::StatusCode::REQUEST_TIMEOUT)
            {
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64)).await;
                continue;
            }
            return Err(format!("download failed with status {status}"));
        }

        if let Some(len) = resp.content_length()
            && len > MAX_DOWNLOAD_BYTES
        {
            return Err(format!(
                "refusing oversized download ({len} bytes > {MAX_DOWNLOAD_BYTES})"
            ));
        }

        let mut file = match tokio::fs::File::create(destination).await {
            Ok(f) => f,
            Err(e) => return Err(format!("failed to create temp download file: {e}")),
        };

        let attempt_start = std::time::Instant::now();
        let total = resp.content_length().or(expected_size);
        let mut hasher = Sha256::new();
        let mut last_progress = std::time::Instant::now() - std::time::Duration::from_millis(250);

        let mut stream = resp.bytes_stream();
        let mut write_err = None;
        let mut written: u64 = 0;

        while let Some(chunk_res) =
            match tokio::time::timeout(std::time::Duration::from_secs(30), stream.next()).await {
                Ok(opt) => opt,
                Err(_) => {
                    write_err = Some("download stalled (30s idle timeout)".to_string());
                    None
                }
            }
        {
            match chunk_res {
                Ok(chunk) => {
                    written += chunk.len() as u64;
                    if written > MAX_DOWNLOAD_BYTES {
                        write_err = Some(format!("download exceeds {MAX_DOWNLOAD_BYTES} byte cap"));
                        break;
                    }
                    if let Err(e) = file.write_all(&chunk).await {
                        write_err = Some(format!("failed to write download data: {e}"));
                        break;
                    }
                    if super::update_cancel_requested() {
                        write_err = Some("update cancelled by user".to_string());
                        break;
                    }
                    let elapsed = attempt_start.elapsed();
                    if elapsed >= std::time::Duration::from_secs(30)
                        && written > 0
                        && (written as f64 / elapsed.as_secs_f64()) < 1024.0
                    {
                        write_err =
                            Some("download stalled (under 1 KB/s after 30s); aborting".to_string());
                        break;
                    }
                    hasher.update(&chunk);
                    if let Some(tx) = progress
                        && last_progress.elapsed() >= std::time::Duration::from_millis(200)
                    {
                        last_progress = std::time::Instant::now();
                        let msg = match total {
                            Some(t) if t > 0 => format!(
                                "Downloading... {}% ({:.1}/{:.1} MB)",
                                written * 100 / t,
                                written as f64 / 1e6,
                                t as f64 / 1e6
                            ),
                            _ => format!("Downloading... {:.1} MB", written as f64 / 1e6),
                        };
                        let _ = tx.send(msg);
                    }
                }
                Err(e) => {
                    write_err = Some(format!("download chunk stream error: {e}"));
                    break;
                }
            }
        }

        if write_err.is_none()
            && let Some(expected) = expected_size
            && expected != written
        {
            write_err = Some(format!(
                "download size mismatch: expected {expected} bytes, got {written}"
            ));
        }

        if let Some(err) = write_err {
            let _ = tokio::fs::remove_file(destination).await;
            if super::update_cancel_requested() {
                return Err(err);
            }
            if attempts < max_attempts {
                log::warn!(
                    "updater download chunk failed (attempt {attempts}/{max_attempts}): {err}; retrying"
                );
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64)).await;
                continue;
            }
            return Err(err);
        }

        if let Err(e) = file.flush().await {
            let _ = tokio::fs::remove_file(destination).await;
            return Err(format!("failed to flush download file: {e}"));
        }

        let mut hex_str = String::with_capacity(64);
        for byte in hasher.finalize() {
            let _ = write!(hex_str, "{byte:02x}");
        }
        return Ok(hex_str);
    }
}

pub async fn download_text(url: &str) -> Result<String, String> {
    validate_download_url(url)?;

    let client = http_client()?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("failed to download text: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "failed to download text, status: {}",
            resp.status()
        ));
    }

    crate::net::read_capped_text(resp, MAX_TEXT_BYTES)
        .await
        .map_err(|e| format!("failed to decode text response: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_download_url_rejects_non_https_and_prefix_tricks() {
        assert!(validate_download_url("https://github.com/x/y").is_ok());
        assert!(validate_download_url("http://127.0.0.1:8080/x").is_ok());
        assert!(validate_download_url("http://localhost/x").is_ok());
        assert!(validate_download_url("http://[::1]/x").is_ok());

        assert!(validate_download_url("http://evil.com/x").is_err());
        assert!(validate_download_url("http://localhost.evil.com/x").is_err());
        assert!(validate_download_url("http://127.0.0.1@evil.com/x").is_err());
        assert!(validate_download_url("http://127.0.0.1.evil.com/x").is_err());
        assert!(validate_download_url("ftp://127.0.0.1/x").is_err());
        assert!(validate_download_url("not a url").is_err());
    }

    #[tokio::test]
    async fn download_text_and_file_reject_plaintext_before_network() {
        let err = download_text("http://169.254.169.254/latest/meta-data/")
            .await
            .unwrap_err();
        assert!(
            err.contains("refusing non-https"),
            "unexpected error: {err}"
        );

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        let err = download_file("http://evil.example.com/x", &dest, None, None)
            .await
            .unwrap_err();
        assert!(
            err.contains("refusing non-https"),
            "unexpected error: {err}"
        );
        assert!(!dest.exists());

        let err = download_file("https://example.com/x", &dest, Some(u64::MAX), None)
            .await
            .unwrap_err();
        assert!(err.contains("oversized"), "unexpected error: {err}");
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn download_file_honours_update_cancel() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        crate::updater::reset_update_cancel();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 10000000\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            let chunk = [b'x'; 8192];
            loop {
                if socket.write_all(&chunk).await.is_err() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        let url = format!("http://127.0.0.1:{port}/asset.tar.gz");
        let download = tokio::spawn(async move {
            download_file(&url, &dest.clone(), Some(10_000_000), None).await
        });
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        crate::updater::request_update_cancel();
        let result = tokio::time::timeout(std::time::Duration::from_secs(10), download)
            .await
            .expect("download task hung after cancel")
            .unwrap();
        crate::updater::reset_update_cancel();

        let err = result.unwrap_err();
        assert!(err.contains("cancelled"), "unexpected error: {err}");
        assert!(!dir.path().join("out.bin").exists());
        server.abort();
    }
}
