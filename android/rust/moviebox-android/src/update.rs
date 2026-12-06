//! In-app update check for the Android APK (separate from upstream's desktop self-updater).
//!
//! Each Android release on GitHub carries an `android-release.json` asset describing the
//! build: application id, `versionCode`, minimum SDK, expected signing-certificate digests
//! and one APK per ABI with its SHA-256. This module finds the newest release for the
//! configured repository/tag prefix, checks it is a newer build of *this* application, and
//! downloads the matching APK while verifying its SHA-256. Signing-certificate continuity and
//! installation are handled by the app through Android's PackageManager/PackageInstaller —
//! nothing is ever installed silently.
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::core::MovieBoxCore;
use crate::downloads::{DownloadControl, DownloadPhase};
use crate::error::CoreError;
use crate::runtime::run;

pub(crate) const METADATA_ASSET: &str = "android-release.json";
const MAX_APK_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AppUpdateSource {
    pub owner: String,
    pub repo: String,
    /// Only tags starting with this prefix are Android releases (e.g. `android-v`).
    pub tag_prefix: String,
    pub include_prereleases: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AppRelease {
    pub tag: String,
    pub title: String,
    pub notes: String,
    pub html_url: String,
    pub prerelease: bool,
    pub version_name: String,
    pub version_code: u64,
    pub min_sdk: u32,
    pub application_id: String,
    /// Expected SHA-256 digests (hex) of the release signing certificate(s).
    pub signing_cert_sha256: Vec<String>,
    pub apk_name: String,
    pub apk_url: String,
    pub apk_size: u64,
    pub apk_sha256: String,
    pub apk_abi: String,
    pub upstream_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseMetadata {
    pub schema: u32,
    pub application_id: String,
    pub version_name: String,
    pub version_code: u64,
    pub min_sdk: u32,
    #[serde(default)]
    pub signing_cert_sha256: Vec<String>,
    #[serde(default)]
    pub upstream: Option<UpstreamInfo>,
    pub apks: Vec<ApkInfo>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UpstreamInfo {
    pub version: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ApkInfo {
    pub abi: String,
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

fn http_client() -> Result<reqwest::Client, CoreError> {
    moviebox_tui::net::http_client_builder()
        .user_agent(concat!("MovieBox-Tui-Android/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| CoreError::internal("Could not create the HTTP client."))
}

fn is_hex_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Picks the APK for `abi`, falling back to a universal build.
pub(crate) fn pick_apk<'a>(metadata: &'a ReleaseMetadata, abi: &str) -> Option<&'a ApkInfo> {
    metadata
        .apks
        .iter()
        .find(|a| a.abi == abi)
        .or_else(|| metadata.apks.iter().find(|a| a.abi == "universal"))
}

/// Validates release metadata against the installed app. Returns a reason when unusable.
pub(crate) fn validate_metadata(
    metadata: &ReleaseMetadata,
    application_id: &str,
    current_version_code: u64,
    device_sdk: u32,
) -> Result<(), &'static str> {
    if metadata.schema != 1 {
        return Err("unsupported metadata schema");
    }
    if metadata.application_id != application_id {
        return Err("different application id");
    }
    if metadata.version_code <= current_version_code {
        return Err("not newer");
    }
    if metadata.min_sdk > device_sdk {
        return Err("requires a newer Android version");
    }
    if metadata.apks.iter().any(|a| !is_hex_digest(&a.sha256)) {
        return Err("invalid apk digest");
    }
    if metadata
        .signing_cert_sha256
        .iter()
        .any(|d| !is_hex_digest(&d.replace(':', "")))
    {
        return Err("invalid certificate digest");
    }
    Ok(())
}

#[uniffi::export]
impl MovieBoxCore {
    /// Looks for a newer Android release. Returns `None` when the installed build is current.
    pub async fn check_app_update(
        &self,
        source: AppUpdateSource,
        application_id: String,
        current_version_code: u64,
        device_sdk: u32,
        abi: String,
    ) -> Result<Option<AppRelease>, CoreError> {
        let valid_name = |s: &str| {
            !s.is_empty()
                && s.len() <= 100
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        if !valid_name(&source.owner) || !valid_name(&source.repo) {
            return Err(CoreError::invalid("Invalid update repository."));
        }
        run(async move {
            let client = http_client()?;
            let url = format!(
                "https://api.github.com/repos/{}/{}/releases?per_page=30",
                source.owner, source.repo
            );
            let response = client
                .get(&url)
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| CoreError::from_reqwest(&e))?;
            match response.status().as_u16() {
                200 => {}
                403 | 429 => {
                    return Err(CoreError::RateLimited {
                        detail: "GitHub is rate limiting update checks. Try again later."
                            .to_string(),
                        retry_after_secs: None,
                    });
                }
                404 => return Err(CoreError::not_found("The update repository was not found.")),
                status => {
                    return Err(CoreError::unavailable(format!(
                        "GitHub returned HTTP {status}."
                    )));
                }
            }
            let releases: Vec<GithubRelease> =
                response.json().await.map_err(|_| CoreError::Parsing {
                    detail: "Unexpected response from GitHub.".to_string(),
                })?;

            let mut best: Option<AppRelease> = None;
            for release in releases
                .into_iter()
                .filter(|r| !r.draft && r.tag_name.starts_with(&source.tag_prefix))
                .filter(|r| source.include_prereleases || !r.prerelease)
            {
                let Some(meta_asset) = release.assets.iter().find(|a| a.name == METADATA_ASSET)
                else {
                    continue;
                };
                if meta_asset.size > 256 * 1024 {
                    continue;
                }
                let metadata: ReleaseMetadata =
                    match client.get(&meta_asset.browser_download_url).send().await {
                        Ok(r) if r.status().is_success() => match r.json().await {
                            Ok(m) => m,
                            Err(_) => continue,
                        },
                        _ => continue,
                    };
                if let Err(reason) =
                    validate_metadata(&metadata, &application_id, current_version_code, device_sdk)
                {
                    log::info!("skipping release {}: {reason}", release.tag_name);
                    continue;
                }
                let Some(apk) = pick_apk(&metadata, &abi) else {
                    continue;
                };
                let Some(asset) = release.assets.iter().find(|a| a.name == apk.name) else {
                    continue;
                };
                if asset.size != apk.size
                    || !moviebox_tui::net::is_http_url(&asset.browser_download_url)
                {
                    continue;
                }
                if best
                    .as_ref()
                    .is_some_and(|b| b.version_code >= metadata.version_code)
                {
                    continue;
                }
                best = Some(AppRelease {
                    title: release
                        .name
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| release.tag_name.clone()),
                    tag: release.tag_name.clone(),
                    notes: release.body.clone().unwrap_or_default(),
                    html_url: release.html_url.clone(),
                    prerelease: release.prerelease,
                    version_name: metadata.version_name.clone(),
                    version_code: metadata.version_code,
                    min_sdk: metadata.min_sdk,
                    application_id: metadata.application_id.clone(),
                    signing_cert_sha256: metadata
                        .signing_cert_sha256
                        .iter()
                        .map(|d| d.replace(':', "").to_ascii_lowercase())
                        .collect(),
                    apk_name: apk.name.clone(),
                    apk_url: asset.browser_download_url.clone(),
                    apk_size: apk.size,
                    apk_sha256: apk.sha256.to_ascii_lowercase(),
                    apk_abi: apk.abi.clone(),
                    upstream_version: metadata.upstream.as_ref().and_then(|u| u.version.clone()),
                });
            }
            Ok(best)
        })
        .await
    }

    /// Downloads the APK of `release` to `destination`, verifying size and SHA-256. A file
    /// that fails verification is deleted and an error is returned.
    pub async fn download_app_update(
        &self,
        release: AppRelease,
        destination: String,
        control: Arc<DownloadControl>,
    ) -> Result<String, CoreError> {
        if !Path::new(&destination).is_absolute() {
            return Err(CoreError::invalid(
                "The update must be saved to an absolute path.",
            ));
        }
        if !is_hex_digest(&release.apk_sha256)
            || release.apk_size == 0
            || release.apk_size > MAX_APK_BYTES
        {
            return Err(CoreError::invalid("The release metadata is invalid."));
        }
        run(async move {
            use futures::StreamExt;
            use tokio::io::AsyncWriteExt;

            control.set_phase(DownloadPhase::Downloading);
            let client = moviebox_tui::net::http_client_builder_base()
                .user_agent(concat!("MovieBox-Tui-Android/", env!("CARGO_PKG_VERSION")))
                .read_timeout(Duration::from_secs(60))
                .build()
                .map_err(|_| CoreError::internal("Could not create the HTTP client."))?;
            let response = client
                .get(&release.apk_url)
                .send()
                .await
                .map_err(|e| CoreError::from_reqwest(&e))?;
            if !response.status().is_success() {
                return Err(CoreError::unavailable(format!(
                    "The download server returned HTTP {}.",
                    response.status().as_u16()
                )));
            }
            let partial = format!("{destination}.part");
            let mut file = tokio::fs::File::create(&partial)
                .await
                .map_err(|e| CoreError::from_io("Cannot save the update", &e))?;
            let mut hasher = Sha256::new();
            let mut written = 0u64;
            let started = std::time::Instant::now();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| CoreError::from_reqwest(&e))?;
                written += chunk.len() as u64;
                if written > release.apk_size {
                    drop(file);
                    let _ = tokio::fs::remove_file(&partial).await;
                    return Err(CoreError::invalid(
                        "The downloaded file is larger than announced.",
                    ));
                }
                hasher.update(&chunk);
                file.write_all(&chunk)
                    .await
                    .map_err(|e| CoreError::from_io("Cannot save the update", &e))?;
                control.report(
                    written,
                    Some(release.apk_size),
                    written as f64 / started.elapsed().as_secs_f64().max(0.1),
                );
                if control.pause_requested() {
                    drop(file);
                    let _ = tokio::fs::remove_file(&partial).await;
                    return Err(CoreError::Cancelled {
                        detail: "Update download cancelled.".to_string(),
                    });
                }
            }
            file.flush()
                .await
                .map_err(|e| CoreError::from_io("Cannot save the update", &e))?;
            drop(file);
            let digest = hex(&hasher.finalize());
            if written != release.apk_size || !digest.eq_ignore_ascii_case(&release.apk_sha256) {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(CoreError::invalid(
                    "The downloaded update failed its integrity check and was deleted.",
                ));
            }
            tokio::fs::rename(&partial, &destination)
                .await
                .map_err(|e| CoreError::from_io("Cannot save the update", &e))?;
            control.set_phase(DownloadPhase::Finished);
            Ok(destination)
        })
        .await
    }
}

/// SHA-256 of a local file as lowercase hex (used to re-check a staged APK).
#[uniffi::export]
pub fn sha256_file(path: String) -> Result<String, CoreError> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(&path).map_err(|e| CoreError::from_io("Cannot read the file", &e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| CoreError::from_io("Cannot read the file", &e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(json: &str) -> ReleaseMetadata {
        serde_json::from_str(json).unwrap()
    }

    const META: &str = r#"{
        "schema": 1,
        "applicationId": "io.github.movieboxtui.android",
        "versionName": "0.2.0",
        "versionCode": 2000,
        "minSdk": 26,
        "signingCertSha256": ["AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89"],
        "upstream": {"version": "0.1.30", "commit": "b93f4fc"},
        "apks": [
            {"abi": "arm64-v8a", "name": "app-arm64.apk", "sha256": "0000000000000000000000000000000000000000000000000000000000000000", "size": 10},
            {"abi": "universal", "name": "app-universal.apk", "sha256": "1111111111111111111111111111111111111111111111111111111111111111", "size": 20}
        ]
    }"#;

    #[test]
    fn metadata_validation_guards_identity_version_and_sdk() {
        let m = metadata(META);
        assert!(validate_metadata(&m, "io.github.movieboxtui.android", 1000, 34).is_ok());
        assert_eq!(
            validate_metadata(&m, "com.other.app", 1000, 34),
            Err("different application id")
        );
        assert_eq!(
            validate_metadata(&m, "io.github.movieboxtui.android", 2000, 34),
            Err("not newer")
        );
        assert_eq!(
            validate_metadata(&m, "io.github.movieboxtui.android", 1000, 24),
            Err("requires a newer Android version")
        );
    }

    /// The file android/scripts/release_metadata.py produces (its test regenerates it), so the
    /// release workflow and the updater agree on one format.
    #[test]
    fn release_script_output_is_accepted() {
        let m = metadata(include_str!(
            "../../../scripts/testdata/android-release.sample.json"
        ));
        assert!(validate_metadata(&m, "io.github.movieboxtui.android", 1000, 26).is_ok());
        assert_eq!(m.version_name, "0.2.0");
        assert_eq!(
            m.upstream.as_ref().and_then(|u| u.version.as_deref()),
            Some("0.1.30")
        );
        let arm = pick_apk(&m, "arm64-v8a").unwrap();
        assert_eq!(arm.name, "MovieBox-Tui-android-0.2.0-arm64-v8a.apk");
        assert_eq!(arm.size, 15);
        assert!(pick_apk(&m, "armeabi-v7a").is_none());
    }

    #[test]
    fn apk_selection_falls_back_to_universal() {
        let m = metadata(META);
        assert_eq!(pick_apk(&m, "arm64-v8a").unwrap().name, "app-arm64.apk");
        assert_eq!(pick_apk(&m, "x86_64").unwrap().name, "app-universal.apk");
    }

    #[test]
    fn bad_digests_are_rejected() {
        let bad = META.replace(
            "0000000000000000000000000000000000000000000000000000000000000000",
            "nothex",
        );
        assert_eq!(
            validate_metadata(&metadata(&bad), "io.github.movieboxtui.android", 1, 34),
            Err("invalid apk digest")
        );
    }

    #[test]
    fn file_hashing_matches_known_vector() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(path.to_string_lossy().into_owned()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
