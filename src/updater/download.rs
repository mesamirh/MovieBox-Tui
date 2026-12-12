use std::path::Path;

use futures::StreamExt;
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
) -> Result<(), String> {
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

        return Ok(());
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
        let err = download_file("http://evil.example.com/x", &dest, None)
            .await
            .unwrap_err();
        assert!(
            err.contains("refusing non-https"),
            "unexpected error: {err}"
        );
        assert!(!dest.exists());

        let err = download_file("https://example.com/x", &dest, Some(u64::MAX))
            .await
            .unwrap_err();
        assert!(err.contains("oversized"), "unexpected error: {err}");
        assert!(!dest.exists());
    }
}
